//! The host's sound on this PC: kind 43 in, FDK AAC-ELD decoding and a WASAPI shared-mode
//! output, all on one COM thread of its own. Muted, it decodes nothing and holds no device.
use crate::sound::{self, Audio, Format};
use anyhow::{Result, ensure};
use fdk_aac_sys::*;
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, RecvTimeoutError, SyncSender},
    },
    time::{Duration, Instant},
};
use windows::Win32::{Media::Audio::*, System::Com::*};

const RATE: usize = 48_000;
const CHANNELS: usize = 2;
/// Sound starts once this much is waiting, and starts again so after running dry.
const START_FRAMES: usize = RATE * 40 / 1000;
/// More than this waiting (a stall, then a burst) is cut back to `TRIM_FRAMES`.
const MAX_FRAMES: usize = RATE * 150 / 1000;
const TRIM_FRAMES: usize = RATE * 60 / 1000;
/// What the device itself is kept filled to.
const DEVICE_FRAMES: u32 = (RATE * 50 / 1000) as u32;
/// The device is let go after this long with nothing to play.
const IDLE: Duration = Duration::from_secs(2);

/// Decoded sound waiting for the device: interleaved stereo f32.
#[derive(Default)]
pub struct Jitter {
    samples: VecDeque<f32>,
    playing: bool,
}
impl Jitter {
    pub fn frames(&self) -> usize {
        self.samples.len() / CHANNELS
    }
    pub fn push(&mut self, pcm: &[i16]) {
        self.samples.extend(pcm.iter().map(|s| *s as f32 / 32768.));
        if self.frames() > MAX_FRAMES {
            let cut = (self.frames() - TRIM_FRAMES) * CHANNELS;
            self.samples.drain(..cut);
        }
        if self.frames() >= START_FRAMES {
            self.playing = true;
        }
    }
    /// Up to `frames` frames for the device; nothing while it fills up again.
    pub fn take(&mut self, frames: usize, out: &mut [f32]) -> usize {
        if !self.playing {
            return 0;
        }
        let n = frames.min(self.frames()).min(out.len() / CHANNELS);
        for (o, s) in out.iter_mut().zip(self.samples.drain(..n * CHANNELS)) {
            *o = s;
        }
        if self.samples.is_empty() {
            self.playing = false;
        }
        n
    }
    pub fn clear(&mut self) {
        self.samples.clear();
        self.playing = false;
    }
}

struct Decoder(HANDLE_AACDECODER);
impl Drop for Decoder {
    fn drop(&mut self) {
        unsafe { aacDecoder_Close(self.0) }
    }
}
impl Decoder {
    fn new(cookie: &[u8]) -> Result<Self> {
        let decoder = Self(unsafe { aacDecoder_Open(TRANSPORT_TYPE_TT_MP4_RAW, 1) });
        ensure!(!decoder.0.is_null(), "FDK returned a null decoder");
        let mut asc = cookie.to_vec();
        let mut ptr = asc.as_mut_ptr();
        let len = asc.len() as u32;
        let status = unsafe { aacDecoder_ConfigRaw(decoder.0, &mut ptr, &len) };
        ensure!(status == 0, "AAC-ELD cookie refused: {status:#x}");
        Ok(decoder)
    }
    /// One packet to interleaved stereo; the frames it gave.
    fn decode(&mut self, packet: &[u8], out: &mut [i16]) -> Result<usize> {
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

/// The host's sound as it arrives: the epoch's format and its decoder.
#[derive(Default)]
pub struct Stream {
    format: Option<Format>,
    decoder: Option<Decoder>,
    /// Decoded frames still to drop at a segment's start: the codec's own.
    priming: usize,
    pcm: Vec<i16>,
    /// Frames decoded since the last summary line.
    decoded: usize,
}
impl Stream {
    /// Takes one kind 43; decoded sound goes to `jitter`.
    pub fn receive(&mut self, payload: &[u8], jitter: &mut Jitter) {
        match sound::parse(payload) {
            Some(Audio::Format(f)) => {
                if self.format.as_ref() != Some(&f) {
                    self.decoder = None;
                    self.format = f.playable().then_some(f);
                    match &self.format {
                        Some(f) => tracing::info!(
                            "audio: {} at {} Hz, {} ch, epoch {}",
                            f.codec, f.sample_rate, f.channels, f.epoch
                        ),
                        None => tracing::info!("audio: the host's format is not one this viewer plays"),
                    }
                }
            }
            Some(Audio::Packets(p)) => {
                let Some(format) = &self.format else { return };
                if p.epoch != format.epoch {
                    return;
                }
                if p.segment_start || self.decoder.is_none() {
                    self.decoder = match Decoder::new(sound::audio_specific_config(&format.cookie)) {
                        Ok(d) => Some(d),
                        Err(e) => {
                            tracing::warn!("audio: {e:#}");
                            self.format = None;
                            return;
                        }
                    };
                    // A fresh decoder's first output is its own delay, at a segment's start or
                    // after an unmute alike.
                    self.priming = format.priming;
                }
                self.pcm.resize(format.frames_per_packet * CHANNELS * 2, 0);
                let decoder = self.decoder.as_mut().expect("decoder");
                for packet in &p.packets {
                    match decoder.decode(packet, &mut self.pcm) {
                        Ok(frames) => {
                            let skip = self.priming.min(frames);
                            self.priming -= skip;
                            self.decoded += frames - skip;
                            jitter.push(&self.pcm[skip * CHANNELS..frames * CHANNELS]);
                        }
                        Err(e) => tracing::debug!("audio: {e:#}"),
                    }
                }
            }
            None => {}
        }
    }
    /// Muted, nothing is decoded: the next packet starts a fresh decoder.
    pub fn skip(&mut self) {
        self.decoder = None;
        self.priming = 0;
    }
}

struct Output {
    client: IAudioClient,
    render: IAudioRenderClient,
    size: u32,
}
impl Drop for Output {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
        }
    }
}
impl Output {
    fn open() -> Result<Self> {
        unsafe {
            let devices: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let client: IAudioClient = device.Activate::<IAudioClient>(CLSCTX_ALL, None)?;
            let format = WAVEFORMATEX {
                wFormatTag: 3,
                nChannels: CHANNELS as u16,
                nSamplesPerSec: RATE as u32,
                nAvgBytesPerSec: (RATE * CHANNELS * 4) as u32,
                nBlockAlign: (CHANNELS * 4) as u16,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            // The mixer converts 48 kHz stereo float to whatever the device runs at.
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                1_000_000,
                0,
                &format,
                None,
            )?;
            let size = client.GetBufferSize()?;
            let render = client.GetService::<IAudioRenderClient>()?;
            client.Start()?;
            Ok(Self { client, render, size })
        }
    }
    fn feed(&mut self, jitter: &mut Jitter, scratch: &mut Vec<f32>) -> Result<()> {
        unsafe {
            let padding = self.client.GetCurrentPadding()?;
            let room = (self.size - padding).min(DEVICE_FRAMES.saturating_sub(padding));
            scratch.resize(room as usize * CHANNELS, 0.);
            let n = jitter.take(room as usize, scratch);
            if n == 0 {
                return Ok(());
            }
            let buffer = self.render.GetBuffer(n as u32)?;
            std::ptr::copy_nonoverlapping(scratch.as_ptr(), buffer as *mut f32, n * CHANNELS);
            self.render.ReleaseBuffer(n as u32, 0)?;
        }
        Ok(())
    }
}

/// The sound's thread for one session. It ends when the session's last sender goes.
pub fn start(muted: Arc<AtomicBool>) -> SyncSender<Vec<u8>> {
    let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(256);
    let spawned = std::thread::Builder::new()
        .name("sill-sound".into())
        .spawn(move || {
            if let Err(e) = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok() {
                tracing::warn!("audio: COM: {e}");
                return;
            }
            let mut stream = Stream::default();
            let mut jitter = Jitter::default();
            let mut output: Option<Output> = None;
            let mut scratch = vec![];
            let mut retry = Instant::now();
            let mut last_sound = Instant::now();
            let mut summary = Instant::now();
            loop {
                if summary.elapsed() >= Duration::from_secs(10) {
                    summary = Instant::now();
                    let decoded = std::mem::take(&mut stream.decoded);
                    if decoded > 0 {
                        tracing::info!(
                            "audio: decoded {} ms in 10 s, {} ms buffered, output {}",
                            decoded * 1000 / RATE,
                            jitter.frames() * 1000 / RATE,
                            if output.is_some() { "open" } else { "closed" }
                        );
                    }
                }
                let first = match rx.recv_timeout(Duration::from_millis(5)) {
                    Ok(p) => Some(p),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                };
                let quiet = muted.load(Ordering::Acquire);
                for payload in first.into_iter().chain(rx.try_iter()) {
                    if quiet && payload.first() == Some(&2) {
                        stream.skip();
                    } else {
                        stream.receive(&payload, &mut jitter);
                    }
                }
                if quiet {
                    if output.take().is_some() {
                        tracing::info!("audio: muted; output released");
                    }
                    jitter.clear();
                    continue;
                }
                if jitter.frames() > 0 {
                    last_sound = Instant::now();
                }
                if output.is_none() && jitter.frames() >= START_FRAMES && Instant::now() >= retry {
                    match Output::open() {
                        Ok(o) => {
                            tracing::info!("audio: output open, {} frames", o.size);
                            output = Some(o);
                        }
                        Err(e) => {
                            tracing::warn!("audio: output: {e:#}");
                            retry = Instant::now() + Duration::from_secs(1);
                            jitter.clear();
                        }
                    }
                }
                if let Some(o) = output.as_mut() {
                    if let Err(e) = o.feed(&mut jitter, &mut scratch) {
                        // A device unplugged or changed: the next sound opens the new default.
                        tracing::info!("audio: output lost: {e:#}");
                        output = None;
                        retry = Instant::now() + Duration::from_millis(500);
                    } else if last_sound.elapsed() > IDLE {
                        output = None;
                    }
                }
            }
            drop(output);
            unsafe { CoUninitialize() };
        });
    if let Err(e) = spawned {
        tracing::warn!("audio: thread: {e}");
    }
    tx
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn jitter_waits_trims_and_refills() {
        let mut j = Jitter::default();
        let mut out = vec![0.; 4096];
        j.push(&vec![1; (START_FRAMES - 1) * 2]);
        assert_eq!(j.take(100, &mut out), 0, "waits until 40 ms are in");
        j.push(&[16384, -16384]);
        assert_eq!(j.take(1, &mut out), 1);
        assert_eq!(&out[..2], &[1. / 32768.; 2]);
        while j.take(1000, &mut out) > 0 {}
        assert_eq!(j.frames(), 0);
        j.push(&[1, 1]);
        assert_eq!(j.take(1, &mut out), 0, "fills up again after running dry");
        j.clear();
        j.push(&vec![0; (MAX_FRAMES + 10) * 2]);
        assert_eq!(j.frames(), TRIM_FRAMES);
    }
    #[test]
    fn takes_a_mac_hosts_cookie() {
        // AudioConverter's ES descriptor on macOS around the same config.
        let apple = [
            0x03, 0x80, 0x80, 0x80, 0x24, 0x00, 0x00, 0x00, 0x04, 0x80, 0x80, 0x80, 0x16, 0x40,
            0x14, 0x00, 0x18, 0x00, 0x00, 0x01, 0xf4, 0x00, 0x00, 0x01, 0xf4, 0x00, 0x05, 0x80,
            0x80, 0x80, 0x04, 0xf8, 0xe6, 0x50, 0x00, 0x06, 0x80, 0x80, 0x80, 0x01, 0x02,
        ];
        assert_eq!(sound::audio_specific_config(&apple), &[0xf8, 0xe6, 0x50, 0]);
        assert!(Decoder::new(&apple).is_err());
        assert!(Decoder::new(sound::audio_specific_config(&apple)).is_ok());
    }
    #[test]
    fn decodes_the_hosts_eld_and_drops_priming() {
        // A 480-frame ELD stream as the Windows host's FDK encoder makes it, cookie and all.
        let cookie = [0xf8u8, 0xe6, 0x50, 0];
        let mut format = vec![1];
        format.extend(
            serde_json::to_vec(&serde_json::json!({"codec":"aac-eld","sampleRate":48000,"channels":2,
                "framesPerPacket":480,"primingFrames":240,"epoch":3,"cookie":"+OZQAA=="}))
            .unwrap(),
        );
        let mut stream = Stream::default();
        let mut j = Jitter::default();
        stream.receive(&format, &mut j);
        assert_eq!(stream.format.as_ref().map(|f| f.cookie.as_slice()), Some(&cookie[..]));
        // A silent ELD access unit from FDK is a few bytes; any packet the decoder refuses is
        // skipped, never a panic. A wrong epoch is dropped unread.
        let packet = |epoch: u16, flags: u8| {
            let mut p = vec![2];
            p.extend(epoch.to_be_bytes());
            p.extend(0u32.to_be_bytes());
            p.extend([flags, 1, 0, 3, 0, 0, 0]);
            p
        };
        stream.receive(&packet(9, 1), &mut j);
        assert!(stream.decoder.is_none());
        stream.receive(&packet(3, 1), &mut j);
        assert!(stream.decoder.is_some());
        stream.skip();
        assert!(stream.decoder.is_none());
    }
}
