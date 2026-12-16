//! Fragmented MP4 (ISO BMFF) writer for HEVC video and optional AAC-LC audio.
//!
//! Writes `ftyp` + `moov` up front, then flushes self-contained `moof` + `mdat`
//! fragments every few seconds so a crash mid-recording still leaves a playable
//! file up to the last flushed fragment.

use anyhow::{Context, Result, bail, ensure};
use std::io::{Seek, SeekFrom, Write};

/// Video track timescale (90 kHz, standard MPEG clock).
pub const VIDEO_TIMESCALE: u32 = 90_000;

/// Target fragment duration in seconds; flushed on the next keyframe once
/// reached, or forced at `2 * FRAGMENT_SECONDS` during a long GOP.
pub const FRAGMENT_SECONDS: f64 = 4.0;

const MVHD_TIMESCALE: u32 = 1_000;
const VIDEO_TRACK_ID: u32 = 1;
const AUDIO_TRACK_ID: u32 = 2;
const AAC_FRAME_SAMPLES: u32 = 1024;

/// HEVC parameter sets (raw NAL units without start codes or length prefixes).
#[derive(Clone, Debug)]
pub struct VideoConfig {
    pub vps: Vec<u8>,
    pub sps: Vec<u8>,
    pub pps: Vec<u8>,
}

/// AAC-LC track parameters.
#[derive(Clone, Debug)]
pub struct AudioConfig {
    pub sample_rate: u32,
    pub channels: u16,
    pub bitrate: u32,
    /// Raw MPEG-4 AudioSpecificConfig bytes (e.g. `[0x11, 0x90]` for 48 kHz stereo).
    pub asc: Vec<u8>,
}

/// Decoded picture dimensions and `hvcC` header fields extracted from an HEVC SPS.
#[derive(Clone, Debug)]
struct ParsedSps {
    width: u32,
    height: u32,
    general_profile_space: u8,
    general_tier_flag: u8,
    general_profile_idc: u8,
    general_profile_compatibility_flags: u32,
    general_constraint_indicator_flags: [u8; 6],
    general_level_idc: u8,
    chroma_format_idc: u8,
    bit_depth_luma_minus8: u8,
    bit_depth_chroma_minus8: u8,
    max_sub_layers_minus1: u8,
    temporal_id_nesting_flag: u8,
}

/// Returns the picture's display width and height in pixels from an HEVC SPS
/// NAL unit (raw NAL without start code or length prefix), with the conformance
/// cropping window applied.
pub fn sps_size(sps: &[u8]) -> Result<(u32, u32)> {
    let parsed = parse_sps(sps)?;
    Ok((parsed.width, parsed.height))
}

/// Streaming fragmented MP4 writer.
pub struct Writer<W: Write + Seek> {
    out: W,
    offsets: PatchOffsets,
    audio_sample_rate: Option<u32>,
    /// Bytes written to `out` so far (not counting buffered sample payloads).
    written_bytes: u64,
    /// Sequence number for the next `moof` (1-based).
    sequence_number: u32,
    /// Video samples whose duration is known, awaiting the next fragment flush.
    video_samples: Vec<VideoSample>,
    /// Most recently submitted video sample; kept pending until the next sample
    /// (or `finish`) establishes its duration.
    pending_video: Option<PendingVideo>,
    /// Total duration (90 kHz ticks) covered by `video_samples`.
    buffered_video_duration: u64,
    /// Raw AAC frames awaiting the next fragment flush.
    audio_samples: Vec<Vec<u8>>,
    /// Total buffered payload bytes across `video_samples`, `pending_video`, and `audio_samples`.
    buffered_payload_bytes: u64,
    /// Base decode time (in audio sample_rate ticks) for the next flushed audio `traf`.
    audio_decode_time: u64,
    /// Total AAC frames flushed across all fragments.
    audio_frames_flushed: u64,
    /// Video media time (90 kHz ticks) before the movie's 0:00, hidden by the edit list.
    start: u64,
}

struct PatchOffsets {
    mvhd_duration: u64,
    video_tkhd_duration: u64,
    video_mdhd_duration: u64,
    audio_tkhd_duration: Option<u64>,
    audio_mdhd_duration: Option<u64>,
    mehd_duration: u64,
    /// The video edit's segment_duration, when the track has one.
    elst_duration: Option<u64>,
}

struct PendingVideo {
    data: Vec<u8>,
    time: u64,
    keyframe: bool,
}

struct VideoSample {
    data: Vec<u8>,
    time: u64,
    duration: u32,
    keyframe: bool,
}

impl<W: Write + Seek> Writer<W> {
    /// Creates a new fragmented MP4 writer and immediately writes `ftyp` and `moov`.
    pub fn new(out: W, video: &VideoConfig, audio: Option<&AudioConfig>) -> Result<Self> {
        Self::with_start(out, video, audio, 0)
    }
    /// As `new`, with the first `start` ticks of video media time before the movie's 0:00: an edit list
    /// hides them, so pictures written there are decoded but not shown (a recording's pre-roll).
    pub fn with_start(mut out: W, video: &VideoConfig, audio: Option<&AudioConfig>, start: u64) -> Result<Self> {
        ensure!(!video.vps.is_empty(), "empty VPS");
        ensure!(!video.sps.is_empty(), "empty SPS");
        ensure!(!video.pps.is_empty(), "empty PPS");
        ensure!(
            u16::try_from(video.vps.len()).is_ok()
                && u16::try_from(video.sps.len()).is_ok()
                && u16::try_from(video.pps.len()).is_ok(),
            "parameter set exceeds 65535 bytes"
        );
        let sps = parse_sps(&video.sps).context("invalid HEVC SPS")?;
        if let Some(a) = audio {
            ensure!(a.sample_rate > 0, "audio sample_rate must be > 0");
            ensure!(a.channels > 0, "audio channels must be > 0");
            ensure!(!a.asc.is_empty(), "empty audio AudioSpecificConfig");
        }

        let base_pos = out.stream_position()?;
        let mut init_buf = Vec::with_capacity(1024);
        write_ftyp(&mut init_buf);
        let offsets = write_moov(&mut init_buf, base_pos, video, &sps, audio, start)?;

        out.write_all(&init_buf)?;
        out.flush()?;

        Ok(Self {
            out,
            offsets,
            audio_sample_rate: audio.map(|a| a.sample_rate),
            written_bytes: init_buf.len() as u64,
            sequence_number: 0,
            video_samples: Vec::new(),
            pending_video: None,
            buffered_video_duration: 0,
            audio_samples: Vec::new(),
            buffered_payload_bytes: 0,
            audio_decode_time: 0,
            audio_frames_flushed: 0,
            start,
        })
    }

    /// Appends one HEVC access unit (NAL units each prefixed with a 4-byte
    /// big-endian length). `time` is in 90 kHz ticks from 0:00 and must be
    /// strictly increasing. `keyframe` marks an IRAP sync sample.
    pub fn video(&mut self, sample: &[u8], time: u64, keyframe: bool) -> Result<()> {
        ensure!(!sample.is_empty(), "empty video sample");
        ensure!(
            u32::try_from(sample.len()).is_ok(),
            "video sample exceeds 4 GiB"
        );

        if let Some(prev) = self.pending_video.take() {
            if time <= prev.time {
                self.pending_video = Some(prev);
                bail!(
                    "video timestamp must be strictly increasing (got {time}, previous {})",
                    self.pending_video.as_ref().map_or(0, |p| p.time)
                );
            }
            let delta = time - prev.time;
            let duration = match u32::try_from(delta) {
                Ok(d) => d,
                Err(_) => {
                    self.pending_video = Some(prev);
                    bail!("video sample duration {delta} overflows u32");
                }
            };
            self.video_samples.push(VideoSample {
                data: prev.data,
                time: prev.time,
                duration,
                keyframe: prev.keyframe,
            });
            self.buffered_video_duration = self.buffered_video_duration.saturating_add(delta);

            let target_ticks = (FRAGMENT_SECONDS * VIDEO_TIMESCALE as f64) as u64;
            let should_flush = (self.buffered_video_duration >= target_ticks && keyframe)
                || self.buffered_video_duration >= target_ticks.saturating_mul(2);
            if should_flush {
                self.flush_fragment()?;
            }
        }

        self.buffered_payload_bytes += sample.len() as u64;
        self.pending_video = Some(PendingVideo {
            data: sample.to_vec(),
            time,
            keyframe,
        });
        Ok(())
    }

    /// Appends one raw AAC-LC frame (no ADTS header) of 1024 samples, placed
    /// contiguously after the previous frame starting from 0.
    pub fn audio(&mut self, frame: &[u8]) -> Result<()> {
        ensure!(self.audio_sample_rate.is_some(), "audio track not enabled");
        ensure!(!frame.is_empty(), "empty audio frame");
        ensure!(
            u32::try_from(frame.len()).is_ok(),
            "audio frame exceeds 4 GiB"
        );
        self.buffered_payload_bytes += frame.len() as u64;
        self.audio_samples.push(frame.to_vec());
        Ok(())
    }

    /// Returns total bytes written to the underlying sink plus buffered sample
    /// payload bytes awaiting the next fragment flush.
    pub fn bytes(&self) -> u64 {
        self.written_bytes + self.buffered_payload_bytes
    }

    /// Flushes the final fragment (giving the last video sample a duration up
    /// to `end` in 90 kHz ticks, which must be `>= last_time + 1`), patches the
    /// container durations in place, and returns the underlying writer positioned
    /// at the end of the file.
    pub fn finish(mut self, end: u64) -> Result<W> {
        let video_dur_ticks = if let Some(last) = self.pending_video.take() {
            ensure!(
                end > last.time,
                "finish end time ({end}) must be > last video timestamp ({})",
                last.time
            );
            let delta = end - last.time;
            let duration = u32::try_from(delta).context("final video duration overflows u32")?;
            self.video_samples.push(VideoSample {
                data: last.data,
                time: last.time,
                duration,
                keyframe: last.keyframe,
            });
            end
        } else {
            0
        };

        self.flush_fragment()?;

        // The movie's video runs from the edit's start; the media keeps the pictures before it.
        let video_dur_ms = scale_duration(video_dur_ticks.saturating_sub(self.start), MVHD_TIMESCALE, VIDEO_TIMESCALE);
        let (audio_dur_samples, audio_dur_ms) = match self.audio_sample_rate {
            Some(sr) => {
                let samples = self.audio_frames_flushed * AAC_FRAME_SAMPLES as u64;
                (samples, scale_duration(samples, MVHD_TIMESCALE, sr))
            }
            None => (0, 0),
        };
        let movie_dur_ms = video_dur_ms.max(audio_dur_ms);

        patch_u64(&mut self.out, self.offsets.mvhd_duration, movie_dur_ms)?;
        patch_u64(
            &mut self.out,
            self.offsets.video_tkhd_duration,
            video_dur_ms,
        )?;
        patch_u64(
            &mut self.out,
            self.offsets.video_mdhd_duration,
            video_dur_ticks,
        )?;
        if let (Some(tkhd_off), Some(mdhd_off)) = (
            self.offsets.audio_tkhd_duration,
            self.offsets.audio_mdhd_duration,
        ) {
            patch_u64(&mut self.out, tkhd_off, audio_dur_ms)?;
            patch_u64(&mut self.out, mdhd_off, audio_dur_samples)?;
        }
        patch_u64(&mut self.out, self.offsets.mehd_duration, movie_dur_ms)?;
        if let Some(elst) = self.offsets.elst_duration {
            patch_u64(&mut self.out, elst, video_dur_ms)?;
        }

        self.out.seek(SeekFrom::End(0))?;
        self.out.flush()?;
        Ok(self.out)
    }

    fn flush_fragment(&mut self) -> Result<()> {
        if self.video_samples.is_empty() && self.audio_samples.is_empty() {
            return Ok(());
        }

        self.sequence_number = self
            .sequence_number
            .checked_add(1)
            .context("fragment sequence number overflow")?;

        let video_payload_bytes: u64 = self.video_samples.iter().map(|s| s.data.len() as u64).sum();
        let audio_payload_bytes: u64 = self.audio_samples.iter().map(|s| s.len() as u64).sum();
        let total_payload_bytes = video_payload_bytes + audio_payload_bytes;

        let mut moof = Vec::with_capacity(
            64 + self.video_samples.len() * 12 + self.audio_samples.len() * 12,
        );
        let (video_offset_pos, audio_offset_pos) = build_moof(
            &mut moof,
            self.sequence_number,
            &self.video_samples,
            &self.audio_samples,
            self.audio_decode_time,
        )?;

        let mdat_total = 8u64 + total_payload_bytes;
        let use_largesize = u32::try_from(mdat_total).is_err();
        let mdat_header_len: u64 = if use_largesize { 16 } else { 8 };
        let mdat_size = mdat_header_len + total_payload_bytes;

        let video_data_offset = i32::try_from(moof.len() as u64 + mdat_header_len)
            .context("video trun data_offset overflows i32")?;
        let audio_data_offset =
            i32::try_from(moof.len() as u64 + mdat_header_len + video_payload_bytes)
                .context("audio trun data_offset overflows i32")?;

        if let Some(pos) = video_offset_pos {
            moof[pos..pos + 4].copy_from_slice(&video_data_offset.to_be_bytes());
        }
        if let Some(pos) = audio_offset_pos {
            moof[pos..pos + 4].copy_from_slice(&audio_data_offset.to_be_bytes());
        }

        self.out.write_all(&moof)?;
        if use_largesize {
            self.out.write_all(&1u32.to_be_bytes())?;
            self.out.write_all(b"mdat")?;
            self.out.write_all(&mdat_size.to_be_bytes())?;
        } else {
            self.out.write_all(&(mdat_size as u32).to_be_bytes())?;
            self.out.write_all(b"mdat")?;
        }
        for s in &self.video_samples {
            self.out.write_all(&s.data)?;
        }
        for a in &self.audio_samples {
            self.out.write_all(a)?;
        }
        self.out.flush()?;

        self.written_bytes += moof.len() as u64 + mdat_size;
        self.buffered_payload_bytes = self
            .buffered_payload_bytes
            .saturating_sub(total_payload_bytes);

        let audio_count = self.audio_samples.len() as u64;
        self.audio_decode_time += audio_count * AAC_FRAME_SAMPLES as u64;
        self.audio_frames_flushed += audio_count;

        self.video_samples.clear();
        self.audio_samples.clear();
        self.buffered_video_duration = 0;
        Ok(())
    }
}

fn scale_duration(ticks: u64, to_scale: u32, from_scale: u32) -> u64 {
    ((ticks as u128 * to_scale as u128) / from_scale as u128) as u64
}

fn patch_u64<W: Write + Seek>(out: &mut W, offset: u64, value: u64) -> Result<()> {
    out.seek(SeekFrom::Start(offset))?;
    out.write_all(&value.to_be_bytes())?;
    Ok(())
}

// ---------------------------------------------------------------------------
// ISO BMFF box writers
// ---------------------------------------------------------------------------

fn write_box(buf: &mut Vec<u8>, kind: &[u8; 4], body: impl FnOnce(&mut Vec<u8>)) {
    let start = buf.len();
    buf.extend_from_slice(&0u32.to_be_bytes());
    buf.extend_from_slice(kind);
    body(buf);
    let size = (buf.len() - start) as u32;
    buf[start..start + 4].copy_from_slice(&size.to_be_bytes());
}

fn write_full_box(
    buf: &mut Vec<u8>,
    kind: &[u8; 4],
    version: u8,
    flags: u32,
    body: impl FnOnce(&mut Vec<u8>),
) {
    write_box(buf, kind, |b| {
        b.push(version);
        b.push(((flags >> 16) & 0xff) as u8);
        b.push(((flags >> 8) & 0xff) as u8);
        b.push((flags & 0xff) as u8);
        body(b);
    });
}

fn write_unity_matrix(buf: &mut Vec<u8>) {
    let matrix: [u32; 9] = [
        0x0001_0000,
        0,
        0,
        0,
        0x0001_0000,
        0,
        0,
        0,
        0x4000_0000,
    ];
    for m in matrix {
        buf.extend_from_slice(&m.to_be_bytes());
    }
}

fn write_ftyp(buf: &mut Vec<u8>) {
    write_box(buf, b"ftyp", |b| {
        b.extend_from_slice(b"isom");
        b.extend_from_slice(&0x0000_0200u32.to_be_bytes());
        b.extend_from_slice(b"isom");
        b.extend_from_slice(b"iso6");
        b.extend_from_slice(b"mp41");
    });
}

fn write_moov(
    buf: &mut Vec<u8>,
    base_pos: u64,
    video: &VideoConfig,
    sps: &ParsedSps,
    audio: Option<&AudioConfig>,
    start: u64,
) -> Result<PatchOffsets> {
    let mut elst_duration = None;
    let mut mvhd_duration = 0u64;
    let mut video_tkhd_duration = 0u64;
    let mut video_mdhd_duration = 0u64;
    let mut audio_tkhd_duration = None;
    let mut audio_mdhd_duration = None;
    let mut mehd_duration = 0u64;

    let width_u16 = u16::try_from(sps.width).context("video width exceeds u16")?;
    let height_u16 = u16::try_from(sps.height).context("video height exceeds u16")?;

    write_box(buf, b"moov", |b| {
        // mvhd (version 1, 64-bit times/duration)
        write_full_box(b, b"mvhd", 1, 0, |b| {
            b.extend_from_slice(&0u64.to_be_bytes()); // creation_time
            b.extend_from_slice(&0u64.to_be_bytes()); // modification_time
            b.extend_from_slice(&MVHD_TIMESCALE.to_be_bytes());
            mvhd_duration = base_pos + b.len() as u64;
            b.extend_from_slice(&0u64.to_be_bytes()); // duration (patched at finish)
            b.extend_from_slice(&0x0001_0000u32.to_be_bytes()); // rate 1.0
            b.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
            b.extend_from_slice(&[0u8; 10]); // reserved
            write_unity_matrix(b);
            b.extend_from_slice(&[0u8; 24]); // pre_defined
            let next_track_id: u32 = if audio.is_some() { 3 } else { 2 };
            b.extend_from_slice(&next_track_id.to_be_bytes());
        });

        // Video trak
        write_box(b, b"trak", |b| {
            write_full_box(b, b"tkhd", 1, 0x000003, |b| {
                b.extend_from_slice(&0u64.to_be_bytes()); // creation_time
                b.extend_from_slice(&0u64.to_be_bytes()); // modification_time
                b.extend_from_slice(&VIDEO_TRACK_ID.to_be_bytes());
                b.extend_from_slice(&0u32.to_be_bytes()); // reserved
                video_tkhd_duration = base_pos + b.len() as u64;
                b.extend_from_slice(&0u64.to_be_bytes()); // duration (patched at finish)
                b.extend_from_slice(&[0u8; 8]); // reserved
                b.extend_from_slice(&0i16.to_be_bytes()); // layer
                b.extend_from_slice(&0i16.to_be_bytes()); // alternate_group
                b.extend_from_slice(&0u16.to_be_bytes()); // volume (0 for video)
                b.extend_from_slice(&0u16.to_be_bytes()); // reserved
                write_unity_matrix(b);
                b.extend_from_slice(&((sps.width & 0xffff) << 16).to_be_bytes());
                b.extend_from_slice(&((sps.height & 0xffff) << 16).to_be_bytes());
            });

            // edts/elst: the movie starts `start` ticks into the video's media.
            if start > 0 {
                write_box(b, b"edts", |b| {
                    write_full_box(b, b"elst", 1, 0, |b| {
                        b.extend_from_slice(&1u32.to_be_bytes()); // entry_count
                        elst_duration = Some(base_pos + b.len() as u64);
                        b.extend_from_slice(&0u64.to_be_bytes()); // segment_duration (patched at finish)
                        b.extend_from_slice(&(start as i64).to_be_bytes()); // media_time
                        b.extend_from_slice(&1i16.to_be_bytes()); // media_rate_integer
                        b.extend_from_slice(&0i16.to_be_bytes()); // media_rate_fraction
                    });
                });
            }

            write_box(b, b"mdia", |b| {
                write_full_box(b, b"mdhd", 1, 0, |b| {
                    b.extend_from_slice(&0u64.to_be_bytes()); // creation_time
                    b.extend_from_slice(&0u64.to_be_bytes()); // modification_time
                    b.extend_from_slice(&VIDEO_TIMESCALE.to_be_bytes());
                    video_mdhd_duration = base_pos + b.len() as u64;
                    b.extend_from_slice(&0u64.to_be_bytes()); // duration (patched at finish)
                    b.extend_from_slice(&0x55C4u16.to_be_bytes()); // language "und"
                    b.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
                });

                write_hdlr(b, b"vide", b"VideoHandler\0");

                write_box(b, b"minf", |b| {
                    write_full_box(b, b"vmhd", 0, 1, |b| {
                        b.extend_from_slice(&0u16.to_be_bytes()); // graphicsmode
                        b.extend_from_slice(&[0u8; 6]); // opcolor
                    });
                    write_dinf(b);
                    write_box(b, b"stbl", |b| {
                        write_full_box(b, b"stsd", 0, 0, |b| {
                            b.extend_from_slice(&1u32.to_be_bytes()); // entry_count
                            write_box(b, b"hvc1", |b| {
                                b.extend_from_slice(&[0u8; 6]); // reserved
                                b.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
                                b.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
                                b.extend_from_slice(&0u16.to_be_bytes()); // reserved
                                b.extend_from_slice(&[0u8; 12]); // pre_defined
                                b.extend_from_slice(&width_u16.to_be_bytes());
                                b.extend_from_slice(&height_u16.to_be_bytes());
                                b.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // 72 dpi horiz
                                b.extend_from_slice(&0x0048_0000u32.to_be_bytes()); // 72 dpi vert
                                b.extend_from_slice(&0u32.to_be_bytes()); // reserved
                                b.extend_from_slice(&1u16.to_be_bytes()); // frame_count
                                b.extend_from_slice(&[0u8; 32]); // compressorname
                                b.extend_from_slice(&0x0018u16.to_be_bytes()); // depth
                                b.extend_from_slice(&(-1i16).to_be_bytes()); // pre_defined -1
                                write_hvcc(b, video, sps);
                            });
                        });
                        write_empty_sample_tables(b);
                    });
                });
            });
        });

        // Audio trak (optional)
        if let Some(a) = audio {
            write_box(b, b"trak", |b| {
                write_full_box(b, b"tkhd", 1, 0x000003, |b| {
                    b.extend_from_slice(&0u64.to_be_bytes());
                    b.extend_from_slice(&0u64.to_be_bytes());
                    b.extend_from_slice(&AUDIO_TRACK_ID.to_be_bytes());
                    b.extend_from_slice(&0u32.to_be_bytes());
                    audio_tkhd_duration = Some(base_pos + b.len() as u64);
                    b.extend_from_slice(&0u64.to_be_bytes());
                    b.extend_from_slice(&[0u8; 8]);
                    b.extend_from_slice(&0i16.to_be_bytes());
                    b.extend_from_slice(&0i16.to_be_bytes());
                    b.extend_from_slice(&0x0100u16.to_be_bytes()); // volume 1.0
                    b.extend_from_slice(&0u16.to_be_bytes());
                    write_unity_matrix(b);
                    b.extend_from_slice(&0u32.to_be_bytes()); // width
                    b.extend_from_slice(&0u32.to_be_bytes()); // height
                });

                write_box(b, b"mdia", |b| {
                    write_full_box(b, b"mdhd", 1, 0, |b| {
                        b.extend_from_slice(&0u64.to_be_bytes());
                        b.extend_from_slice(&0u64.to_be_bytes());
                        b.extend_from_slice(&a.sample_rate.to_be_bytes());
                        audio_mdhd_duration = Some(base_pos + b.len() as u64);
                        b.extend_from_slice(&0u64.to_be_bytes());
                        b.extend_from_slice(&0x55C4u16.to_be_bytes()); // language "und"
                        b.extend_from_slice(&0u16.to_be_bytes());
                    });

                    write_hdlr(b, b"soun", b"SoundHandler\0");

                    write_box(b, b"minf", |b| {
                        write_full_box(b, b"smhd", 0, 0, |b| {
                            b.extend_from_slice(&0i16.to_be_bytes()); // balance
                            b.extend_from_slice(&0u16.to_be_bytes()); // reserved
                        });
                        write_dinf(b);
                        write_box(b, b"stbl", |b| {
                            write_full_box(b, b"stsd", 0, 0, |b| {
                                b.extend_from_slice(&1u32.to_be_bytes());
                                write_box(b, b"mp4a", |b| {
                                    b.extend_from_slice(&[0u8; 6]); // reserved
                                    b.extend_from_slice(&1u16.to_be_bytes()); // data_reference_index
                                    b.extend_from_slice(&[0u8; 8]); // reserved
                                    b.extend_from_slice(&a.channels.to_be_bytes());
                                    b.extend_from_slice(&16u16.to_be_bytes()); // sample size
                                    b.extend_from_slice(&0u16.to_be_bytes()); // pre_defined
                                    b.extend_from_slice(&0u16.to_be_bytes()); // reserved
                                    b.extend_from_slice(&(a.sample_rate << 16).to_be_bytes());
                                    write_esds(b, a);
                                });
                            });
                            write_empty_sample_tables(b);
                        });
                    });
                });
            });
        }

        // mvex
        write_box(b, b"mvex", |b| {
            write_full_box(b, b"mehd", 1, 0, |b| {
                mehd_duration = base_pos + b.len() as u64;
                b.extend_from_slice(&0u64.to_be_bytes()); // fragment_duration (patched at finish)
            });
            write_trex(b, VIDEO_TRACK_ID, 0);
            if audio.is_some() {
                write_trex(b, AUDIO_TRACK_ID, AAC_FRAME_SAMPLES);
            }
        });
    });

    Ok(PatchOffsets {
        mvhd_duration,
        video_tkhd_duration,
        video_mdhd_duration,
        audio_tkhd_duration,
        audio_mdhd_duration,
        mehd_duration,
        elst_duration,
    })
}

fn write_hdlr(buf: &mut Vec<u8>, handler_type: &[u8; 4], name: &[u8]) {
    write_full_box(buf, b"hdlr", 0, 0, |b| {
        b.extend_from_slice(&0u32.to_be_bytes()); // pre_defined
        b.extend_from_slice(handler_type);
        b.extend_from_slice(&[0u8; 12]); // reserved
        b.extend_from_slice(name);
    });
}

fn write_dinf(buf: &mut Vec<u8>) {
    write_box(buf, b"dinf", |b| {
        write_full_box(b, b"dref", 0, 0, |b| {
            b.extend_from_slice(&1u32.to_be_bytes());
            write_full_box(b, b"url ", 0, 1, |_| {});
        });
    });
}

fn write_empty_sample_tables(buf: &mut Vec<u8>) {
    write_full_box(buf, b"stts", 0, 0, |b| {
        b.extend_from_slice(&0u32.to_be_bytes());
    });
    write_full_box(buf, b"stsc", 0, 0, |b| {
        b.extend_from_slice(&0u32.to_be_bytes());
    });
    write_full_box(buf, b"stsz", 0, 0, |b| {
        b.extend_from_slice(&0u32.to_be_bytes()); // sample_size
        b.extend_from_slice(&0u32.to_be_bytes()); // sample_count
    });
    write_full_box(buf, b"stco", 0, 0, |b| {
        b.extend_from_slice(&0u32.to_be_bytes());
    });
}

fn write_hvcc(buf: &mut Vec<u8>, video: &VideoConfig, sps: &ParsedSps) {
    write_box(buf, b"hvcC", |b| {
        b.push(1); // configurationVersion
        b.push(
            ((sps.general_profile_space & 0x03) << 6)
                | ((sps.general_tier_flag & 0x01) << 5)
                | (sps.general_profile_idc & 0x1f),
        );
        b.extend_from_slice(&sps.general_profile_compatibility_flags.to_be_bytes());
        b.extend_from_slice(&sps.general_constraint_indicator_flags);
        b.push(sps.general_level_idc);
        b.extend_from_slice(&0xF000u16.to_be_bytes()); // reserved 0b1111 + min_spatial_segmentation_idc 0
        b.push(0xFC); // reserved 0b111111 + parallelismType 0
        b.push(0xFC | (sps.chroma_format_idc & 0x03));
        b.push(0xF8 | (sps.bit_depth_luma_minus8 & 0x07));
        b.push(0xF8 | (sps.bit_depth_chroma_minus8 & 0x07));
        b.extend_from_slice(&0u16.to_be_bytes()); // avgFrameRate 0
        let num_temporal_layers = (sps.max_sub_layers_minus1 + 1) & 0x07;
        // constantFrameRate=0, numTemporalLayers, temporalIdNested, lengthSizeMinusOne=3
        b.push((num_temporal_layers << 3) | ((sps.temporal_id_nesting_flag & 0x01) << 2) | 3);
        b.push(3); // numOfArrays: VPS, SPS, PPS

        for (nal_type, nal) in [
            (32u8, video.vps.as_slice()),
            (33u8, video.sps.as_slice()),
            (34u8, video.pps.as_slice()),
        ] {
            b.push(0x80 | (nal_type & 0x3f)); // array_completeness=1
            b.extend_from_slice(&1u16.to_be_bytes()); // numNalus
            b.extend_from_slice(&(nal.len() as u16).to_be_bytes());
            b.extend_from_slice(nal);
        }
    });
}

fn write_esds(buf: &mut Vec<u8>, audio: &AudioConfig) {
    // Build inner descriptors bottom-up so lengths are exact.
    let mut dec_specific = Vec::with_capacity(2 + audio.asc.len());
    write_descriptor(&mut dec_specific, 0x05, &audio.asc);

    let mut dec_config_body = Vec::with_capacity(13 + dec_specific.len());
    dec_config_body.push(0x40); // objectTypeIndication: MPEG-4 Audio
    dec_config_body.push((0x05 << 2) | 1); // streamType=5 (Audio), upStream=0, reserved=1
    dec_config_body.extend_from_slice(&[0u8; 3]); // bufferSizeDB
    dec_config_body.extend_from_slice(&audio.bitrate.to_be_bytes()); // maxBitrate
    dec_config_body.extend_from_slice(&audio.bitrate.to_be_bytes()); // avgBitrate
    dec_config_body.extend_from_slice(&dec_specific);

    let mut dec_config = Vec::with_capacity(2 + dec_config_body.len());
    write_descriptor(&mut dec_config, 0x04, &dec_config_body);

    let mut sl_config = Vec::with_capacity(3);
    write_descriptor(&mut sl_config, 0x06, &[0x02]);

    let mut es_body = Vec::with_capacity(3 + dec_config.len() + sl_config.len());
    es_body.extend_from_slice(&(AUDIO_TRACK_ID as u16).to_be_bytes()); // ES_ID
    es_body.push(0); // flags
    es_body.extend_from_slice(&dec_config);
    es_body.extend_from_slice(&sl_config);

    write_full_box(buf, b"esds", 0, 0, |b| {
        write_descriptor(b, 0x03, &es_body);
    });
}

fn write_descriptor(buf: &mut Vec<u8>, tag: u8, payload: &[u8]) {
    buf.push(tag);
    // ISO/IEC 14496-1 expandable size (7 bits per byte, MSB=1 means more bytes follow).
    let len = payload.len();
    if len < 0x80 {
        buf.push(len as u8);
    } else if len < 0x4000 {
        buf.push(((len >> 7) as u8 & 0x7f) | 0x80);
        buf.push(len as u8 & 0x7f);
    } else {
        buf.push(((len >> 21) as u8 & 0x7f) | 0x80);
        buf.push(((len >> 14) as u8 & 0x7f) | 0x80);
        buf.push(((len >> 7) as u8 & 0x7f) | 0x80);
        buf.push(len as u8 & 0x7f);
    }
    buf.extend_from_slice(payload);
}

fn write_trex(buf: &mut Vec<u8>, track_id: u32, default_duration: u32) {
    write_full_box(buf, b"trex", 0, 0, |b| {
        b.extend_from_slice(&track_id.to_be_bytes());
        b.extend_from_slice(&1u32.to_be_bytes()); // default_sample_description_index
        b.extend_from_slice(&default_duration.to_be_bytes());
        b.extend_from_slice(&0u32.to_be_bytes()); // default_sample_size
        b.extend_from_slice(&0u32.to_be_bytes()); // default_sample_flags
    });
}

/// Builds a `moof` box into `buf` and returns the byte positions inside `buf`
/// of the video and audio `trun.data_offset` fields to patch once `moof.len()`
/// is known.
fn build_moof(
    buf: &mut Vec<u8>,
    sequence_number: u32,
    video_samples: &[VideoSample],
    audio_samples: &[Vec<u8>],
    audio_decode_time: u64,
) -> Result<(Option<usize>, Option<usize>)> {
    let mut video_offset_pos = None;
    let mut audio_offset_pos = None;

    // trun flags: data-offset (0x1) | sample-duration (0x100) | sample-size (0x200) | sample-flags (0x400)
    const TRUN_FLAGS: u32 = 0x000701;
    // tfhd flags: default-base-is-moof
    const TFHD_FLAGS: u32 = 0x020000;
    const VIDEO_SYNC_FLAGS: u32 = 0x0200_0000;
    const VIDEO_NON_SYNC_FLAGS: u32 = 0x0101_0000;
    const AUDIO_SAMPLE_FLAGS: u32 = 0x0200_0000;

    let video_count = u32::try_from(video_samples.len()).context("too many video samples")?;
    let audio_count = u32::try_from(audio_samples.len()).context("too many audio samples")?;

    write_box(buf, b"moof", |b| {
        write_full_box(b, b"mfhd", 0, 0, |b| {
            b.extend_from_slice(&sequence_number.to_be_bytes());
        });

        if !video_samples.is_empty() {
            write_box(b, b"traf", |b| {
                write_full_box(b, b"tfhd", 0, TFHD_FLAGS, |b| {
                    b.extend_from_slice(&VIDEO_TRACK_ID.to_be_bytes());
                });
                write_full_box(b, b"tfdt", 1, 0, |b| {
                    b.extend_from_slice(&video_samples[0].time.to_be_bytes());
                });
                write_full_box(b, b"trun", 0, TRUN_FLAGS, |b| {
                    b.extend_from_slice(&video_count.to_be_bytes());
                    video_offset_pos = Some(b.len());
                    b.extend_from_slice(&0i32.to_be_bytes()); // data_offset (patched)
                    for s in video_samples {
                        b.extend_from_slice(&s.duration.to_be_bytes());
                        b.extend_from_slice(&(s.data.len() as u32).to_be_bytes());
                        let flags = if s.keyframe {
                            VIDEO_SYNC_FLAGS
                        } else {
                            VIDEO_NON_SYNC_FLAGS
                        };
                        b.extend_from_slice(&flags.to_be_bytes());
                    }
                });
            });
        }

        if !audio_samples.is_empty() {
            write_box(b, b"traf", |b| {
                write_full_box(b, b"tfhd", 0, TFHD_FLAGS, |b| {
                    b.extend_from_slice(&AUDIO_TRACK_ID.to_be_bytes());
                });
                write_full_box(b, b"tfdt", 1, 0, |b| {
                    b.extend_from_slice(&audio_decode_time.to_be_bytes());
                });
                write_full_box(b, b"trun", 0, TRUN_FLAGS, |b| {
                    b.extend_from_slice(&audio_count.to_be_bytes());
                    audio_offset_pos = Some(b.len());
                    b.extend_from_slice(&0i32.to_be_bytes()); // data_offset (patched)
                    for a in audio_samples {
                        b.extend_from_slice(&AAC_FRAME_SAMPLES.to_be_bytes());
                        b.extend_from_slice(&(a.len() as u32).to_be_bytes());
                        b.extend_from_slice(&AUDIO_SAMPLE_FLAGS.to_be_bytes());
                    }
                });
            });
        }
    });

    Ok((video_offset_pos, audio_offset_pos))
}

// ---------------------------------------------------------------------------
// HEVC SPS bitstream parser (ITU-T H.265 7.3.2.2.1 & 7.3.3)
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn new(data: &'a [u8]) -> Self {
        Self { data, bit_pos: 0 }
    }

    fn read_bit(&mut self) -> Result<u8> {
        let byte_idx = self.bit_pos / 8;
        let bit_idx = 7 - (self.bit_pos % 8);
        let byte = *self.data.get(byte_idx).context("unexpected end of SPS")?;
        self.bit_pos += 1;
        Ok((byte >> bit_idx) & 1)
    }

    fn read_bits(&mut self, n: u8) -> Result<u32> {
        ensure!(n <= 32, "bit read width {n} > 32");
        let mut val = 0u32;
        for _ in 0..n {
            val = (val << 1) | self.read_bit()? as u32;
        }
        Ok(val)
    }

    fn skip_bits(&mut self, n: usize) -> Result<()> {
        let end = self
            .bit_pos
            .checked_add(n)
            .context("bit skip overflow in SPS")?;
        ensure!(end <= self.data.len() * 8, "unexpected end of SPS");
        self.bit_pos = end;
        Ok(())
    }

    /// Reads an unsigned Exp-Golomb coded integer `ue(v)`.
    fn read_ue(&mut self) -> Result<u32> {
        let mut leading_zeros = 0u8;
        while self.read_bit()? == 0 {
            leading_zeros += 1;
            ensure!(leading_zeros < 32, "Exp-Golomb code exceeds u32 in SPS");
        }
        if leading_zeros == 0 {
            return Ok(0);
        }
        let suffix = self.read_bits(leading_zeros)? as u64;
        let val = ((1u64 << leading_zeros) - 1) + suffix;
        u32::try_from(val).context("Exp-Golomb value overflows u32 in SPS")
    }
}

fn strip_emulation_prevention(payload: &[u8]) -> Vec<u8> {
    let mut rbsp = Vec::with_capacity(payload.len());
    let mut zeros = 0u32;
    for &b in payload {
        if zeros == 2 && b == 3 {
            zeros = 0;
            continue;
        }
        rbsp.push(b);
        zeros = if b == 0 { zeros + 1 } else { 0 };
    }
    rbsp
}

fn parse_sps(sps: &[u8]) -> Result<ParsedSps> {
    ensure!(sps.len() >= 2, "SPS NAL unit too short");
    ensure!(sps[0] & 0x80 == 0, "SPS forbidden_zero_bit is set");
    let nal_type = (sps[0] >> 1) & 0x3f;
    ensure!(nal_type == 33, "expected SPS NAL type 33, got {nal_type}");

    let rbsp = strip_emulation_prevention(&sps[2..]);
    let mut r = BitReader::new(&rbsp);

    let _sps_video_parameter_set_id = r.read_bits(4)?;
    let max_sub_layers_minus1 = r.read_bits(3)? as u8;
    ensure!(
        max_sub_layers_minus1 <= 6,
        "invalid sps_max_sub_layers_minus1 ({max_sub_layers_minus1})"
    );
    let temporal_id_nesting_flag = r.read_bit()?;

    // profile_tier_level(1, max_sub_layers_minus1)
    let general_profile_space = r.read_bits(2)? as u8;
    let general_tier_flag = r.read_bit()?;
    let general_profile_idc = r.read_bits(5)? as u8;
    let general_profile_compatibility_flags = r.read_bits(32)?;
    let mut general_constraint_indicator_flags = [0u8; 6];
    for b in &mut general_constraint_indicator_flags {
        *b = r.read_bits(8)? as u8;
    }
    let general_level_idc = r.read_bits(8)? as u8;

    let mut sub_layer_profile_present = [false; 7];
    let mut sub_layer_level_present = [false; 7];
    for i in 0..max_sub_layers_minus1 as usize {
        sub_layer_profile_present[i] = r.read_bit()? != 0;
        sub_layer_level_present[i] = r.read_bit()? != 0;
    }
    if max_sub_layers_minus1 > 0 {
        for _ in max_sub_layers_minus1..8 {
            r.skip_bits(2)?;
        }
    }
    for i in 0..max_sub_layers_minus1 as usize {
        if sub_layer_profile_present[i] {
            r.skip_bits(88)?;
        }
        if sub_layer_level_present[i] {
            r.skip_bits(8)?;
        }
    }

    let _sps_seq_parameter_set_id = r.read_ue()?;
    let chroma_format_idc = r.read_ue()?;
    ensure!(
        chroma_format_idc <= 3,
        "invalid chroma_format_idc ({chroma_format_idc})"
    );
    let separate_colour_plane_flag = if chroma_format_idc == 3 {
        r.read_bit()? != 0
    } else {
        false
    };

    let pic_width = r.read_ue()?;
    let pic_height = r.read_ue()?;
    ensure!(
        pic_width > 0 && pic_height > 0,
        "invalid SPS picture size {pic_width}x{pic_height}"
    );

    let (width, height) = if r.read_bit()? != 0 {
        let left = r.read_ue()?;
        let right = r.read_ue()?;
        let top = r.read_ue()?;
        let bottom = r.read_ue()?;
        let (sub_w, sub_h): (u32, u32) = match (chroma_format_idc, separate_colour_plane_flag) {
            (1, false) => (2, 2),
            (2, false) => (2, 1),
            _ => (1, 1),
        };
        let crop_x = left
            .checked_add(right)
            .and_then(|s| s.checked_mul(sub_w))
            .context("SPS horizontal conformance window overflow")?;
        let crop_y = top
            .checked_add(bottom)
            .and_then(|s| s.checked_mul(sub_h))
            .context("SPS vertical conformance window overflow")?;
        let w = pic_width
            .checked_sub(crop_x)
            .filter(|&v| v > 0)
            .context("SPS horizontal crop exceeds picture width")?;
        let h = pic_height
            .checked_sub(crop_y)
            .filter(|&v| v > 0)
            .context("SPS vertical crop exceeds picture height")?;
        (w, h)
    } else {
        (pic_width, pic_height)
    };

    let bit_depth_luma_minus8 = r.read_ue()?;
    let bit_depth_chroma_minus8 = r.read_ue()?;
    ensure!(
        bit_depth_luma_minus8 <= 7 && bit_depth_chroma_minus8 <= 7,
        "invalid SPS bit depth"
    );

    Ok(ParsedSps {
        width,
        height,
        general_profile_space,
        general_tier_flag,
        general_profile_idc,
        general_profile_compatibility_flags,
        general_constraint_indicator_flags,
        general_level_idc,
        chroma_format_idc: chroma_format_idc as u8,
        bit_depth_luma_minus8: bit_depth_luma_minus8 as u8,
        bit_depth_chroma_minus8: bit_depth_chroma_minus8 as u8,
        max_sub_layers_minus1,
        temporal_id_nesting_flag,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;
    use std::process::Command;

    // Real libx265 Main-profile yuv420p SPS NAL units (no start code):
    // 1920x1080 has coded height 1088 cropped to 1080 via conformance window.
    const SPS_1920X1080: &[u8] = &[
        0x42, 0x01, 0x01, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00,
        0x03, 0x00, 0x78, 0xa0, 0x03, 0xc0, 0x80, 0x10, 0xe5, 0x96, 0x4a, 0x92, 0x4c, 0xaf, 0x01,
        0x68, 0x08, 0x00, 0x00, 0x03, 0x00, 0x08, 0x00, 0x00, 0x03, 0x00, 0xf0, 0x40,
    ];

    const SPS_1280X720: &[u8] = &[
        0x42, 0x01, 0x01, 0x01, 0x60, 0x00, 0x00, 0x03, 0x00, 0x90, 0x00, 0x00, 0x03, 0x00, 0x00,
        0x03, 0x00, 0x5d, 0xa0, 0x02, 0x80, 0x80, 0x2d, 0x16, 0x59, 0x2a, 0x49, 0x32, 0xbc, 0x05,
        0xa0, 0x20, 0x00, 0x00, 0x03, 0x00, 0x20, 0x00, 0x00, 0x03, 0x03, 0xc1,
    ];

    #[test]
    fn sps_size_parses_1080p_cropped_and_720p() {
        assert_eq!(sps_size(SPS_1920X1080).unwrap(), (1920, 1080));
        assert_eq!(sps_size(SPS_1280X720).unwrap(), (1280, 720));

        // Malformed inputs return Err without panicking.
        assert!(sps_size(&[]).is_err());
        assert!(sps_size(&[0x42]).is_err());
        assert!(sps_size(&[0x40, 0x01, 0x00, 0x00]).is_err()); // VPS, not SPS
        assert!(sps_size(&SPS_1920X1080[..10]).is_err()); // truncated
    }

    fn parse_top_level_boxes(data: &[u8]) -> Vec<([u8; 4], &[u8])> {
        let mut boxes = Vec::new();
        let mut pos = 0;
        while pos + 8 <= data.len() {
            let size = u32::from_be_bytes(data[pos..pos + 4].try_into().unwrap()) as usize;
            let kind: [u8; 4] = data[pos + 4..pos + 8].try_into().unwrap();
            assert!(size >= 8 && pos + size <= data.len(), "invalid box size");
            boxes.push((kind, &data[pos + 8..pos + size]));
            pos += size;
        }
        assert_eq!(pos, data.len(), "trailing bytes after top-level boxes");
        boxes
    }

    fn find_child_box<'a>(parent: &'a [u8], target: &[u8; 4]) -> Option<&'a [u8]> {
        parse_top_level_boxes(parent)
            .into_iter()
            .find(|(k, _)| k == target)
            .map(|(_, body)| body)
    }

    #[test]
    fn box_structure_and_patched_durations() {
        let video = VideoConfig {
            vps: vec![0x40, 0x01, 0x0c, 0x01],
            sps: SPS_1280X720.to_vec(),
            pps: vec![0x44, 0x01, 0xc1, 0x72],
        };
        let audio = AudioConfig {
            sample_rate: 48_000,
            channels: 2,
            bitrate: 160_000,
            asc: vec![0x11, 0x90],
        };

        let mut w = Writer::new(Cursor::new(Vec::new()), &video, Some(&audio)).unwrap();
        let fake_sample = [0, 0, 0, 4, 0x26, 0x01, 0xaf, 0x00];

        // Validation checks.
        assert!(w.video(&[], 0, true).is_err());
        assert!(w.audio(&[]).is_err());

        w.video(&fake_sample, 0, true).unwrap();
        assert!(w.video(&fake_sample, 0, false).is_err()); // not increasing
        w.video(&fake_sample, 3_000, false).unwrap();
        w.video(&fake_sample, 6_000, false).unwrap();
        w.audio(&[0x21, 0x10, 0x04, 0x60]).unwrap();
        w.audio(&[0x21, 0x10, 0x04, 0x61]).unwrap();
        assert!(w.bytes() > 0);

        let cur = w.finish(9_000).unwrap(); // 0.1 s = 100 ms
        let bytes = cur.into_inner();
        let top = parse_top_level_boxes(&bytes);
        let kinds: Vec<&[u8; 4]> = top.iter().map(|(k, _)| k).collect();
        assert_eq!(kinds, vec![b"ftyp", b"moov", b"moof", b"mdat"]);

        let moov = top[1].1;
        let mvhd = find_child_box(moov, b"mvhd").expect("mvhd");
        assert_eq!(mvhd[0], 1); // version 1
        let mvhd_dur = u64::from_be_bytes(mvhd[24..32].try_into().unwrap());
        assert_eq!(mvhd_dur, 100);

        let mvex = find_child_box(moov, b"mvex").expect("mvex");
        let mehd = find_child_box(mvex, b"mehd").expect("mehd");
        assert_eq!(mehd[0], 1);
        let mehd_dur = u64::from_be_bytes(mehd[4..12].try_into().unwrap());
        assert_eq!(mehd_dur, 100);

        // Verify video and audio trak durations were patched.
        let traks: Vec<&[u8]> = parse_top_level_boxes(moov)
            .into_iter()
            .filter(|(k, _)| k == b"trak")
            .map(|(_, b)| b)
            .collect();
        assert_eq!(traks.len(), 2);

        let v_tkhd = find_child_box(traks[0], b"tkhd").unwrap();
        assert_eq!(u64::from_be_bytes(v_tkhd[28..36].try_into().unwrap()), 100);
        let v_mdhd = find_child_box(find_child_box(traks[0], b"mdia").unwrap(), b"mdhd").unwrap();
        assert_eq!(
            u64::from_be_bytes(v_mdhd[24..32].try_into().unwrap()),
            9_000
        );

        let a_mdhd = find_child_box(find_child_box(traks[1], b"mdia").unwrap(), b"mdhd").unwrap();
        assert_eq!(
            u64::from_be_bytes(a_mdhd[24..32].try_into().unwrap()),
            2 * 1024
        );
    }

    #[test]
    fn fragment_flush_on_keyframe_and_long_gop() {
        let video = VideoConfig {
            vps: vec![0x40, 0x01, 0x0c, 0x01],
            sps: SPS_1280X720.to_vec(),
            pps: vec![0x44, 0x01, 0xc1, 0x72],
        };
        let mut w = Writer::new(Cursor::new(Vec::new()), &video, None).unwrap();
        assert!(w.audio(&[1, 2, 3]).is_err()); // audio not enabled

        let fake = [0, 0, 0, 2, 0x02, 0x01];
        // 0s..=9s at 1 fps with no keyframes after t=0 -> forced flush at 8s (2 * FRAGMENT_SECONDS).
        for i in 0..10u64 {
            w.video(&fake, i * VIDEO_TIMESCALE as u64, i == 0).unwrap();
        }
        let bytes = w.finish(10 * VIDEO_TIMESCALE as u64).unwrap().into_inner();
        let top = parse_top_level_boxes(&bytes);
        let moof_count = top.iter().filter(|(k, _)| k == b"moof").count();
        let mdat_count = top.iter().filter(|(k, _)| k == b"mdat").count();
        assert_eq!(moof_count, 2);
        assert_eq!(mdat_count, 2);
    }

    // -----------------------------------------------------------------------
    // End-to-end test helpers (ffmpeg / ffprobe)
    // -----------------------------------------------------------------------

    pub(crate) fn tool_available(name: &str) -> bool {
        Command::new(name)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
    }

    fn split_annex_b(data: &[u8]) -> Vec<&[u8]> {
        let mut starts = Vec::new();
        let mut i = 0;
        while i + 3 <= data.len() {
            if i + 4 <= data.len() && data[i..i + 4] == [0, 0, 0, 1] {
                starts.push((i, i + 4));
                i += 4;
            } else if data[i..i + 3] == [0, 0, 1] {
                starts.push((i, i + 3));
                i += 3;
            } else {
                i += 1;
            }
        }
        let mut nals = Vec::new();
        for w in 0..starts.len() {
            let nal_start = starts[w].1;
            let nal_end = if w + 1 < starts.len() {
                starts[w + 1].0
            } else {
                data.len()
            };
            if nal_start < nal_end {
                nals.push(&data[nal_start..nal_end]);
            }
        }
        nals
    }

    pub(crate) struct AccessUnit {
        pub(crate) mp4_bytes: Vec<u8>,
        pub(crate) keyframe: bool,
    }

    pub(crate) fn parse_hevc_stream(annex_b: &[u8]) -> (VideoConfig, Vec<AccessUnit>) {
        let nals = split_annex_b(annex_b);
        let mut vps = Vec::new();
        let mut sps = Vec::new();
        let mut pps = Vec::new();

        let mut aus: Vec<AccessUnit> = Vec::new();
        let mut cur_nals: Vec<&[u8]> = Vec::new();
        let mut cur_has_vcl = false;

        let flush_au = |aus: &mut Vec<AccessUnit>, cur_nals: &mut Vec<&[u8]>| {
            let mut mp4_bytes = Vec::new();
            let mut keyframe = false;
            for nal in cur_nals.drain(..) {
                let ty = (nal[0] >> 1) & 0x3f;
                if (32..=34).contains(&ty) {
                    continue;
                }
                if (16..=23).contains(&ty) {
                    keyframe = true;
                }
                mp4_bytes.extend_from_slice(&(nal.len() as u32).to_be_bytes());
                mp4_bytes.extend_from_slice(nal);
            }
            if !mp4_bytes.is_empty() {
                aus.push(AccessUnit {
                    mp4_bytes,
                    keyframe,
                });
            }
        };

        for nal in nals {
            if nal.len() < 2 {
                continue;
            }
            let ty = (nal[0] >> 1) & 0x3f;
            if ty == 32 && vps.is_empty() {
                vps = nal.to_vec();
            } else if ty == 33 && sps.is_empty() {
                sps = nal.to_vec();
            } else if ty == 34 && pps.is_empty() {
                pps = nal.to_vec();
            }

            let is_vcl = ty <= 31;
            let is_au_delimiter_or_prefix = matches!(ty, 32..=35 | 39);
            if is_vcl {
                let first_slice = nal.get(2).is_some_and(|b| b & 0x80 != 0);
                if first_slice && cur_has_vcl {
                    flush_au(&mut aus, &mut cur_nals);
                }
                cur_nals.push(nal);
                cur_has_vcl = true;
            } else {
                if cur_has_vcl && is_au_delimiter_or_prefix {
                    flush_au(&mut aus, &mut cur_nals);
                    cur_has_vcl = false;
                }
                cur_nals.push(nal);
            }
        }
        if !cur_nals.is_empty() {
            flush_au(&mut aus, &mut cur_nals);
        }

        (VideoConfig { vps, sps, pps }, aus)
    }

    fn parse_adts_stream(adts: &[u8]) -> (Vec<u8>, Vec<Vec<u8>>) {
        let mut asc = Vec::new();
        let mut frames = Vec::new();
        let mut i = 0;
        while i + 7 <= adts.len() {
            assert_eq!(adts[i], 0xff);
            assert_eq!(adts[i + 1] & 0xf0, 0xf0);
            let protection_absent = (adts[i + 1] & 0x01) != 0;
            let header_len = if protection_absent { 7 } else { 9 };
            let frame_len = (((adts[i + 3] & 0x03) as usize) << 11)
                | ((adts[i + 4] as usize) << 3)
                | ((adts[i + 5] >> 5) as usize);
            assert!(frame_len > header_len && i + frame_len <= adts.len());

            if asc.is_empty() {
                let profile = ((adts[i + 2] >> 6) & 0x03) + 1; // AAC-LC = 2
                let freq_idx = (adts[i + 2] >> 2) & 0x0f;
                let chan_cfg = ((adts[i + 2] & 0x01) << 2) | ((adts[i + 3] >> 6) & 0x03);
                asc = vec![
                    (profile << 3) | (freq_idx >> 1),
                    ((freq_idx & 1) << 7) | (chan_cfg << 3),
                ];
            }

            frames.push(adts[i + header_len..i + frame_len].to_vec());
            i += frame_len;
        }
        (asc, frames)
    }

    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn e2e_ffmpeg_hevc_aac_roundtrip() {
        if !tool_available("ffmpeg") || !tool_available("ffprobe") {
            println!("skipped");
            return;
        }

        // Generate 3 s of 320x240 30 fps HEVC (libx265, fallback to hevc_videotoolbox).
        let hevc_out = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=320x240:rate=30:duration=3",
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                "libx265",
                "-x265-params",
                "keyint=30:bframes=0",
                "-bsf:v",
                "hevc_mp4toannexb",
                "-f",
                "hevc",
                "-",
            ])
            .output()
            .expect("spawn ffmpeg for hevc");

        let hevc_bytes = if hevc_out.status.success() && !hevc_out.stdout.is_empty() {
            hevc_out.stdout
        } else {
            let fallback = Command::new("ffmpeg")
                .args([
                    "-v",
                    "error",
                    "-f",
                    "lavfi",
                    "-i",
                    "testsrc=size=320x240:rate=30:duration=3",
                    "-pix_fmt",
                    "yuv420p",
                    "-c:v",
                    "hevc_videotoolbox",
                    "-bsf:v",
                    "hevc_mp4toannexb",
                    "-f",
                    "hevc",
                    "-",
                ])
                .output()
                .expect("spawn ffmpeg fallback for hevc");
            assert!(
                fallback.status.success() && !fallback.stdout.is_empty(),
                "ffmpeg HEVC encode failed: {}",
                String::from_utf8_lossy(&fallback.stderr)
            );
            fallback.stdout
        };

        // Generate 3 s of AAC-LC 48 kHz stereo ADTS.
        let aac_out = Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:sample_rate=48000:duration=3",
                "-ac",
                "2",
                "-c:a",
                "aac",
                "-b:a",
                "160k",
                "-f",
                "adts",
                "-",
            ])
            .output()
            .expect("spawn ffmpeg for aac");
        assert!(
            aac_out.status.success() && !aac_out.stdout.is_empty(),
            "ffmpeg AAC encode failed: {}",
            String::from_utf8_lossy(&aac_out.stderr)
        );

        let (video_cfg, aus) = parse_hevc_stream(&hevc_bytes);
        assert_eq!(sps_size(&video_cfg.sps).unwrap(), (320, 240));
        assert_eq!(aus.len(), 90, "expected 90 video frames for 3s @ 30fps");

        let (asc, audio_frames) = parse_adts_stream(&aac_out.stdout);
        assert_eq!(asc, vec![0x11, 0x90]);
        assert!(!audio_frames.is_empty());

        let audio_cfg = AudioConfig {
            sample_rate: 48_000,
            channels: 2,
            bitrate: 160_000,
            asc,
        };

        let tmp_dir = std::env::temp_dir().join(format!(
            "sill-viewer-mp4-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let _guard = TempDirGuard(tmp_dir.clone());
        let mp4_path = tmp_dir.join("out.mp4");

        let file = std::fs::File::create(&mp4_path).unwrap();
        let mut writer = Writer::new(file, &video_cfg, Some(&audio_cfg)).unwrap();

        // Interleave audio with video timestamps.
        let mut a_idx = 0usize;
        for (i, au) in aus.iter().enumerate() {
            let v_time = i as u64 * 3_000;
            while a_idx < audio_frames.len() {
                let a_time = a_idx as u64 * 1024 * VIDEO_TIMESCALE as u64 / 48_000;
                if a_time <= v_time {
                    writer.audio(&audio_frames[a_idx]).unwrap();
                    a_idx += 1;
                } else {
                    break;
                }
            }
            writer.video(&au.mp4_bytes, v_time, au.keyframe).unwrap();
        }
        while a_idx < audio_frames.len() {
            writer.audio(&audio_frames[a_idx]).unwrap();
            a_idx += 1;
        }
        let end = aus.len() as u64 * 3_000;
        let _file = writer.finish(end).unwrap();

        // Verify metadata with ffprobe.
        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-show_entries",
                "stream=codec_name,codec_tag_string,width,height,sample_rate,channels",
                "-show_entries",
                "format=duration",
                "-of",
                "json",
            ])
            .arg(&mp4_path)
            .output()
            .expect("spawn ffprobe");
        assert!(
            probe.status.success(),
            "ffprobe failed: {}",
            String::from_utf8_lossy(&probe.stderr)
        );
        let json = String::from_utf8(probe.stdout).unwrap();
        assert!(json.contains("\"codec_name\": \"hevc\""), "{json}");
        assert!(json.contains("\"codec_tag_string\": \"hvc1\""), "{json}");
        assert!(json.contains("\"width\": 320"), "{json}");
        assert!(json.contains("\"height\": 240"), "{json}");
        assert!(json.contains("\"codec_name\": \"aac\""), "{json}");
        assert!(json.contains("\"sample_rate\": \"48000\""), "{json}");
        assert!(json.contains("\"channels\": 2"), "{json}");

        let dur_key = "\"duration\": \"";
        let dur_start = json.find(dur_key).expect("duration in ffprobe json") + dur_key.len();
        let dur_end = json[dur_start..].find('"').unwrap() + dur_start;
        let duration: f64 = json[dur_start..dur_end].parse().unwrap();
        assert!(
            (duration - 3.0).abs() <= 0.2,
            "expected duration ~3.0s, got {duration}s"
        );

        // Verify clean decode with ffmpeg.
        let decode = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(&mp4_path)
            .args(["-f", "null", "-"])
            .output()
            .expect("spawn ffmpeg decode");
        assert!(decode.status.success());
        assert!(
            decode.stderr.is_empty(),
            "ffmpeg decode produced errors: {}",
            String::from_utf8_lossy(&decode.stderr)
        );
    }
}
