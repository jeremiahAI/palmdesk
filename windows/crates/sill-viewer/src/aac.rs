//! FDK AAC at 48 kHz stereo: the AAC-ELD decoder the playout and the recording each run, and the
//! AAC-LC encoder a recording's sound track is written with (what the phones write: 160 kbps).
use anyhow::{Result, ensure};
use fdk_aac_sys::*;

pub const RATE: usize = 48_000;
pub const CHANNELS: usize = 2;
/// AAC-LC's frame: 1024 samples per channel.
pub const LC_FRAME: usize = 1024;
pub const LC_BITRATE: u32 = 160_000;

pub struct Decoder(HANDLE_AACDECODER);
// The handle is only ever used by the one thread that owns the decoder.
unsafe impl Send for Decoder {}
impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { aacDecoder_Close(self.0) }
    }
}
impl Decoder {
    /// `asc`: the AudioSpecificConfig (`sound::audio_specific_config` of the host's cookie).
    pub fn new(asc: &[u8]) -> Result<Self> {
        let decoder = Self(unsafe { aacDecoder_Open(TRANSPORT_TYPE_TT_MP4_RAW, 1) });
        ensure!(!decoder.0.is_null(), "FDK returned a null decoder");
        let mut asc = asc.to_vec();
        let mut ptr = asc.as_mut_ptr();
        let len = asc.len() as u32;
        let status = unsafe { aacDecoder_ConfigRaw(decoder.0, &mut ptr, &len) };
        ensure!(status == 0, "AAC-ELD cookie refused: {status:#x}");
        Ok(decoder)
    }
    /// One packet to interleaved stereo in `out`; the frames it gave.
    pub fn decode(&mut self, packet: &[u8], out: &mut [i16]) -> Result<usize> {
        let mut bytes = packet.to_vec();
        let mut ptr = bytes.as_mut_ptr();
        let size = bytes.len() as u32;
        let mut valid = size;
        let status = unsafe { aacDecoder_Fill(self.0, &mut ptr, &size, &mut valid) };
        ensure!(status == 0, "AAC-ELD fill: {status:#x}");
        let status =
            unsafe { aacDecoder_DecodeFrame(self.0, out.as_mut_ptr(), out.len() as i32, 0) };
        ensure!(status == 0, "AAC-ELD decode: {status:#x}");
        let info = unsafe { &*aacDecoder_GetStreamInfo(self.0) };
        ensure!(
            info.numChannels == CHANNELS as i32 && info.sampleRate == RATE as i32,
            "AAC-ELD stream is {} ch at {} Hz",
            info.numChannels,
            info.sampleRate
        );
        Ok((info.frameSize.max(0) as usize).min(out.len() / CHANNELS))
    }
}

/// An FDK encoder at 48 kHz stereo, raw frames (no ADTS).
pub struct Encoder {
    handle: HANDLE_AACENCODER,
    /// The AudioSpecificConfig its frames need (the MP4's esds).
    pub asc: Vec<u8>,
    /// Samples per channel of the encoder's own delay: a decoder's output lags its input by this.
    pub delay: usize,
    /// Samples per channel one `encode` takes.
    pub frame: usize,
    out: Vec<u8>,
}
unsafe impl Send for Encoder {}
impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            aacEncClose(&mut self.handle);
        }
    }
}
impl Encoder {
    /// AAC-LC at `LC_BITRATE`, for the recording.
    pub fn lc() -> Result<Self> {
        Self::new(2, LC_BITRATE, None)
    }
    /// `aot` 2 is AAC-LC, 39 AAC-ELD (the hosts' codec, for tests); `frame` sets ELD's 480 or 512.
    pub fn new(aot: u32, bitrate: u32, frame: Option<u32>) -> Result<Self> {
        let mut handle: HANDLE_AACENCODER = std::ptr::null_mut();
        let status = unsafe { aacEncOpen(&mut handle, 0, CHANNELS as u32) };
        ensure!(status == 0 && !handle.is_null(), "AAC encoder open: {status:#x}");
        let mut encoder = Self {
            handle,
            asc: vec![],
            delay: 0,
            frame: 0,
            out: vec![],
        };
        let mut params = vec![
            (AACENC_PARAM_AACENC_AOT, aot),
            (AACENC_PARAM_AACENC_SAMPLERATE, RATE as u32),
            (AACENC_PARAM_AACENC_CHANNELMODE, 2),
            (AACENC_PARAM_AACENC_CHANNELORDER, 1),
            (AACENC_PARAM_AACENC_BITRATE, bitrate),
            (AACENC_PARAM_AACENC_TRANSMUX, TRANSPORT_TYPE_TT_MP4_RAW as u32),
            (AACENC_PARAM_AACENC_AFTERBURNER, 1),
        ];
        if let Some(f) = frame {
            params.push((AACENC_PARAM_AACENC_GRANULE_LENGTH, f));
        }
        for (param, value) in params {
            let status = unsafe { aacEncoder_SetParam(handle, param, value) };
            ensure!(status == 0, "AAC encoder parameter {param:#x}={value}: {status:#x}");
        }
        let status = unsafe {
            aacEncEncode(
                handle,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
            )
        };
        ensure!(status == 0, "AAC encoder init: {status:#x}");
        let mut info: AACENC_InfoStruct = unsafe { std::mem::zeroed() };
        let status = unsafe { aacEncInfo(handle, &mut info) };
        ensure!(status == 0, "AAC encoder info: {status:#x}");
        encoder.asc = info.confBuf[..info.confSize as usize].to_vec();
        encoder.delay = info.nDelay as usize;
        encoder.frame = info.frameLength as usize;
        encoder.out = vec![0; (info.maxOutBufBytes as usize).max(8192)];
        Ok(encoder)
    }
    /// One frame of interleaved stereo (`frame` samples per channel), or `None` to drain the
    /// encoder at the end; the coded frame it gave, if one is ready (none while it fills, and an
    /// empty Vec once drained).
    pub fn encode(&mut self, pcm: Option<&[i16]>) -> Result<Option<Vec<u8>>> {
        let mut in_ptr = pcm.map_or(std::ptr::null_mut(), |p| p.as_ptr() as *mut std::ffi::c_void);
        let mut in_id = AACENC_BufferIdentifier_IN_AUDIO_DATA as i32;
        let mut in_size = pcm.map_or(0, |p| (p.len() * 2) as i32);
        let mut in_el = 2i32;
        let input = AACENC_BufDesc {
            numBufs: 1,
            bufs: &mut in_ptr,
            bufferIdentifiers: &mut in_id,
            bufSizes: &mut in_size,
            bufElSizes: &mut in_el,
        };
        let mut out_ptr = self.out.as_mut_ptr() as *mut std::ffi::c_void;
        let mut out_id = AACENC_BufferIdentifier_OUT_BITSTREAM_DATA as i32;
        let mut out_size = self.out.len() as i32;
        let mut out_el = 1i32;
        let output = AACENC_BufDesc {
            numBufs: 1,
            bufs: &mut out_ptr,
            bufferIdentifiers: &mut out_id,
            bufSizes: &mut out_size,
            bufElSizes: &mut out_el,
        };
        let args = AACENC_InArgs {
            numInSamples: pcm.map_or(-1, |p| p.len() as i32),
            numAncBytes: 0,
        };
        let mut result: AACENC_OutArgs = unsafe { std::mem::zeroed() };
        let status = unsafe { aacEncEncode(self.handle, &input, &output, &args, &mut result) };
        if status == AACENC_ERROR_AACENC_ENCODE_EOF {
            return Ok(Some(vec![]));
        }
        ensure!(status == 0, "AAC encode: {status:#x}");
        let n = result.numOutBytes.max(0) as usize;
        Ok((n > 0).then(|| self.out[..n].to_vec()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A host's sound, ELD-encoded here, decodes; the recording's LC encoder takes it and drains.
    #[test]
    fn eld_in_lc_out() {
        let mut eld = Encoder::new(39, 128_000, Some(480)).unwrap();
        assert_eq!(eld.frame, 480);
        let mut decoder = Decoder::new(&eld.asc).unwrap();
        let mut lc = Encoder::lc().unwrap();
        assert_eq!((lc.frame, lc.asc.as_slice()), (LC_FRAME, &[0x11, 0x90][..]));
        assert!(lc.delay > 0);
        let tone: Vec<i16> = (0..480 * 20)
            .flat_map(|i| {
                let v = ((i as f64 * 440. * std::f64::consts::TAU / 48_000.).sin() * 8000.) as i16;
                [v, v]
            })
            .collect();
        let (mut pcm, mut out) = (vec![], vec![0i16; 4096]);
        for chunk in tone.chunks(480 * 2) {
            if let Some(packet) = eld.encode(Some(chunk)).unwrap() {
                let n = decoder.decode(&packet, &mut out).unwrap();
                pcm.extend_from_slice(&out[..n * 2]);
            }
        }
        assert!(pcm.len() >= 480 * 2 * 15, "decoded {}", pcm.len());
        let mut frames = 0;
        for chunk in pcm.as_chunks::<{ LC_FRAME * 2 }>().0 {
            frames += lc.encode(Some(chunk.as_slice())).unwrap().is_some() as usize;
        }
        loop {
            match lc.encode(None).unwrap() {
                Some(f) if f.is_empty() => break,
                Some(_) => frames += 1,
                None => {}
            }
        }
        assert!(frames >= pcm.len() / (LC_FRAME * 2), "{frames} frames");
    }
}
