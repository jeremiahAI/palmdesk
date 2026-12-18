//! Recording the stream to a movie, as the phones and the Mac viewer do (#284 in the Mac repo,
//! docs/recording-plan.md): a 3-2-1 count with a keyframe asked for at "1", the light, the host's
//! HEVC kept as it came (no re-encode) in a fragmented MP4 (`mp4`), the host's sound decoded by the
//! recording's own decoder (whatever Mute says) and written as AAC-LC, a new part at new parameter
//! sets, the phones' space rule and their words. The host is told through `ClientStats.recording`
//! from the light until the movie is closed.
//!
//! Simpler than the phones in two places, both said where they are: the timeline takes the host's
//! stamps as they come (no clock-step repair), and the sound is placed without fades.
use crate::mp4;
use crate::sound::{self, Audio};
use crate::video::Parameters;
use anyhow::{Context, Result, bail};
use std::{
    collections::VecDeque,
    fs::File,
    io::BufWriter,
    path::{Path, PathBuf},
    time::Instant,
};

pub const COUNT_FROM: u32 = 3;
/// Asks for the start, the one at "1" counted, and how long one waits for its keyframe.
pub const START_ASKS: u32 = 3;
pub const ASK_WAIT: f64 = 4.;
/// "Starting…" gives up this long after the light.
pub const START_GIVE_UP: f64 = 10.;
/// The frames kept from Start until the light: the newest keyframe and what follows it.
pub const PREROLL_LIMIT: usize = 32 << 20;
pub const START_FLOOR: u64 = 1_500_000_000;
pub const WARN_FLOOR: u64 = 3_000_000_000;
pub const STOP_FLOOR: u64 = 1_000_000_000;
pub const WARN_MINUTES: f64 = 5.;
pub const SPACE_EVERY: f64 = 5.;
pub const RATE_WINDOW: f64 = 10.;
pub const MOST_MINUTES: u32 = 999;
/// The sound follows the picture: silence up to this far behind each picture written, so a host
/// that sends no sound (Send Audio off mid-recording) leaves no hole.
const SOUND_LAG: f64 = 0.5;
/// A packet that follows the last one is placed by its stamp instead when they disagree by more.
const DRIFT_LIMIT: f64 = 0.05;
const FLOOR_WINDOW: f64 = 10.;

/// Where the movies go, in the note's words.
pub const PLACE: &str = "Videos \u{203a} Palmdesk Recordings";
const DEVICE: &str = "PC";

/// Videos\Sill Recordings, or a test's own folder (`SILL_TEST_RECORDINGS`).
pub fn folder() -> PathBuf {
    if let Some(dir) = std::env::var_os("SILL_TEST_RECORDINGS").filter(|d| !d.is_empty()) {
        return dir.into();
    }
    #[cfg(windows)]
    if let Some(p) = known_videos() {
        return p.join("Palmdesk Recordings");
    }
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Videos")
        .join("Palmdesk Recordings")
}
#[cfg(windows)]
fn known_videos() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Videos, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None).ok()?;
        let path = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0 as _));
        path
    }
}

/// The bytes free for this user on the volume `path` is on (its nearest folder that exists);
/// `SILL_TEST_RECORDING_SPACE` in a test. None when it can't be read: the space rule then waits.
pub fn free_space(path: &Path) -> Option<u64> {
    if let Some(v) = std::env::var("SILL_TEST_RECORDING_SPACE").ok().and_then(|v| v.parse().ok()) {
        return Some(v);
    }
    let existing = path.ancestors().find(|p| p.exists())?;
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        use windows::core::PCWSTR;
        let wide: Vec<u16> = existing.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
        let mut free = 0u64;
        unsafe { GetDiskFreeSpaceExW(PCWSTR(wide.as_ptr()), Some(&mut free), None, None).ok()? };
        Some(free)
    }
    #[cfg(not(windows))]
    {
        let _ = existing;
        None
    }
}

// MARK: The light and the words

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Counting(u32),
    Starting,
    Recording,
}

/// What the toolbar shows of a recording, sent at each change and once a second.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub phase: Phase,
    /// The movie's time; None before its first picture ("Starting…").
    pub seconds: Option<f64>,
    pub bytes: u64,
    pub minutes_left: Option<u32>,
}
impl Shown {
    pub const IDLE: Shown = Shown { phase: Phase::Idle, seconds: None, bytes: 0, minutes_left: None };
    /// "0:42 · 126 MB", "· 4 min left" while low, or "Starting…".
    pub fn light(&self) -> String {
        light(self.seconds, self.bytes, self.minutes_left)
    }
    /// `ClientStats.recording`: from the light until the movie is closed.
    pub fn reports(&self) -> bool {
        matches!(self.phase, Phase::Starting | Phase::Recording)
    }
}

/// "0:42", "12:05", "1:02:03".
pub fn time(seconds: f64) -> String {
    let s = if seconds.is_finite() { seconds.max(0.) as u64 } else { 0 };
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
/// "126 MB" below 1,000 MB, "1.4 GB" above, rounded down so it only grows.
pub fn size(bytes: u64) -> String {
    let mb = bytes / 1_000_000;
    if mb < 1000 {
        return format!("{mb} MB");
    }
    let tenths = bytes / 100_000_000;
    format!("{}.{} GB", tenths / 10, tenths % 10)
}
pub fn light(seconds: Option<f64>, bytes: u64, minutes_left: Option<u32>) -> String {
    let Some(seconds) = seconds else {
        return "Starting\u{2026}".into();
    };
    let mut s = format!("{} \u{b7} {}", time(seconds), size(bytes));
    if let Some(m) = minutes_left {
        s += &format!(" \u{b7} {m} min left");
    }
    s
}
pub const NO_SPACE: &str = "There isn\u{2019}t enough space on this PC to record. Free up some space first.";

/// What ended a recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ending {
    Stop,
    Cancel,
    SessionEnded,
    /// This PC went to sleep.
    Sleep,
    Space,
    WriterFailed(String),
    GaveUp,
}
/// The note after a recording: `movies` kept, the host's name.
pub fn note(ending: &Ending, movies: usize, host: &str) -> Option<String> {
    let host = if host.is_empty() { "the host" } else { host };
    Some(match ending {
        Ending::Cancel => return None,
        Ending::GaveUp => format!("Couldn\u{2019}t start recording: {host} didn\u{2019}t send a full picture."),
        Ending::WriterFailed(why) if movies > 0 => {
            format!("Recording stopped: {why}. What was recorded is in {PLACE}.")
        }
        Ending::WriterFailed(why) => format!("Couldn\u{2019}t save the recording: {why}."),
        _ if movies == 0 => "Nothing was recorded.".into(),
        Ending::Space => format!(
            "Recording stopped: this {DEVICE} is almost out of space. What was recorded is in {PLACE}."
        ),
        Ending::Sleep => format!("Your recording was saved when this {DEVICE} went to sleep. It\u{2019}s in {PLACE}."),
        Ending::SessionEnded => format!("Your recording was saved when the session ended. It\u{2019}s in {PLACE}."),
        _ if movies == 1 => format!("Saved to {PLACE}."),
        _ => format!("Saved {movies} movies to {PLACE}, one for each picture size."),
    })
}
/// The writer's error in words: out of space, or its own message without a final period.
pub fn writer_reason(e: &anyhow::Error) -> String {
    for cause in e.chain() {
        if let Some(io) = cause.downcast_ref::<std::io::Error>()
            && (io.kind() == std::io::ErrorKind::StorageFull || io.raw_os_error() == Some(112))
        {
            return format!("this {DEVICE} ran out of space");
        }
    }
    let s = format!("{e}");
    let s = s.trim().trim_end_matches('.');
    if s.is_empty() {
        return "the movie couldn\u{2019}t be written".into();
    }
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

// MARK: Space

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Fine,
    Low(u32),
    Stop,
}
/// The phones' rule: stop under 1 GB; warn under 3 GB or 5 minutes at the recent rate.
pub fn space(free: u64, bytes_per_second: f64) -> Space {
    if free < STOP_FLOOR {
        return Space::Stop;
    }
    let room = (free - STOP_FLOOR) as f64;
    let minutes = if bytes_per_second > 0. { room / bytes_per_second / 60. } else { f64::INFINITY };
    if free >= WARN_FLOOR && minutes >= WARN_MINUTES {
        return Space::Fine;
    }
    let shown = if minutes.is_finite() { minutes as u32 } else { MOST_MINUTES };
    Space::Low(shown.clamp(1, MOST_MINUTES))
}
/// Bytes per second over the samples (time, total bytes) of the last `RATE_WINDOW` before `now`.
pub fn rate(samples: &VecDeque<(f64, u64)>, now: f64) -> f64 {
    let mut recent = samples.iter().filter(|(t, _)| *t > now - RATE_WINDOW && *t <= now);
    let (Some(first), Some(last)) = (recent.next(), recent.next_back()) else {
        return 0.;
    };
    if last.0 - first.0 < 1. {
        return 0.;
    }
    (last.1.saturating_sub(first.1)) as f64 / (last.0 - first.0)
}

// MARK: Names

/// A moment on this PC's clock, for the movie's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Civil {
    pub year: u32,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}
impl Civil {
    /// Now in local time (UTC off Windows, where only tests run).
    pub fn now() -> Self {
        #[cfg(windows)]
        {
            let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
            Self {
                year: t.wYear as u32,
                month: t.wMonth as u32,
                day: t.wDay as u32,
                hour: t.wHour as u32,
                minute: t.wMinute as u32,
                second: t.wSecond as u32,
            }
        }
        #[cfg(not(windows))]
        {
            let secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            Self::from_unix(secs)
        }
    }
    pub fn from_unix(secs: u64) -> Self {
        // Howard Hinnant's days-to-civil.
        let days = (secs / 86_400) as i64;
        let rem = secs % 86_400;
        let z = days + 719_468;
        let era = z.div_euclid(146_097);
        let doe = z - era * 146_097;
        let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
        let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
        let year = (yoe + era * 400 + (month <= 2) as i64) as u32;
        Self {
            year,
            month,
            day,
            hour: (rem / 3600) as u32,
            minute: (rem / 60 % 60) as u32,
            second: (rem % 60) as u32,
        }
    }
}
/// "Sill 2026-12-14 at 23.04.05.mp4", its later parts " (2)" and on; a name `taken` gets the next number.
pub fn file_name(start: Civil, part: u32, taken: impl Fn(&str) -> bool) -> String {
    let stem = format!(
        "Palmdesk {}-{:02}-{:02} at {:02}.{:02}.{:02}",
        start.year, start.month, start.day, start.hour, start.minute, start.second
    );
    let mut n = part.max(1);
    loop {
        let name = if n == 1 { format!("{stem}.mp4") } else { format!("{stem} ({n}).mp4") };
        if !taken(&name) {
            return name;
        }
        n += 1;
    }
}

// MARK: The sound's codecs

/// Decodes the host's sound packets into interleaved stereo; the frames given.
pub trait Decode {
    fn decode(&mut self, packet: &[u8], out: &mut [i16]) -> Result<usize>;
}
/// AAC-LC frames from interleaved stereo; `None` drains (an empty frame once done).
pub trait Encode {
    fn asc(&self) -> Vec<u8>;
    fn delay(&self) -> usize;
    fn encode(&mut self, pcm: Option<&[i16]>) -> Result<Option<Vec<u8>>>;
}
pub struct Codecs {
    pub decoder: fn(&[u8]) -> Result<Box<dyn Decode>>,
    pub encoder: fn() -> Result<Box<dyn Encode>>,
}
#[cfg(any(windows, test))]
mod fdk {
    use super::*;
    impl Decode for crate::aac::Decoder {
        fn decode(&mut self, packet: &[u8], out: &mut [i16]) -> Result<usize> {
            crate::aac::Decoder::decode(self, packet, out)
        }
    }
    impl Encode for crate::aac::Encoder {
        fn asc(&self) -> Vec<u8> {
            self.asc.clone()
        }
        fn delay(&self) -> usize {
            self.delay
        }
        fn encode(&mut self, pcm: Option<&[i16]>) -> Result<Option<Vec<u8>>> {
            crate::aac::Encoder::encode(self, pcm)
        }
    }
    pub fn codecs() -> Codecs {
        Codecs {
            decoder: |asc| Ok(Box::new(crate::aac::Decoder::new(asc)?)),
            encoder: || Ok(Box::new(crate::aac::Encoder::lc()?)),
        }
    }
}
/// FDK on Windows (and in tests); nothing elsewhere, where the movie then has no sound.
pub fn codecs() -> Option<Codecs> {
    #[cfg(any(windows, test))]
    return Some(fdk::codecs());
    #[cfg(not(any(windows, test)))]
    None
}

// MARK: The timeline

/// Host stamps to movie time. The floor O is the least arrival − stamp of the last 10 s of
/// pictures; the anchor is the movie's 0:00 on the host's clock (the light's moment, A − O, or
/// the first keyframe's stamp); T = S − anchor, each picture after the last one written.
#[derive(Default)]
struct Clock {
    seen: VecDeque<(f64, f64)>,
    floor: Option<f64>,
    anchor: Option<f64>,
    /// The part's first picture when it lies before the anchor (the pre-roll): the video's media 0.
    media: Option<f64>,
    last: Option<f64>,
}
impl Clock {
    /// Seconds of video media before the movie's 0:00.
    fn before(&self) -> f64 {
        match (self.anchor, self.media) {
            (Some(a), Some(m)) => (a - m).max(0.),
            _ => 0.,
        }
    }
    fn observe(&mut self, stamp: f64, arrival: f64) {
        self.seen.push_back((arrival, arrival - stamp));
        while self.seen.front().is_some_and(|(a, _)| *a < arrival - FLOOR_WINDOW) && self.seen.len() > 1 {
            self.seen.pop_front();
        }
        self.floor = self.seen.iter().map(|(_, d)| *d).reduce(f64::min);
    }
    /// The host's time now, by the floor.
    fn host_now(&self, arrival: f64) -> Option<f64> {
        self.floor.map(|o| arrival - o)
    }
    /// A picture's media time in 90 kHz ticks, after the last one (the pre-roll's before 0:00).
    fn place(&mut self, stamp: f64) -> u64 {
        let t = (stamp - self.media.or(self.anchor).unwrap_or(stamp)).max(0.);
        let ticks = (t * mp4::VIDEO_TIMESCALE as f64).round() as u64;
        let ticks = match self.last {
            Some(l) if ticks <= l as u64 => l as u64 + 1,
            _ => ticks,
        };
        self.last = Some(ticks as f64);
        ticks
    }
    /// The movie's time now (the light), never before its last picture.
    fn now(&self, arrival: f64) -> Option<f64> {
        let t = self.host_now(arrival)? - self.anchor?;
        let last = self.last.map_or(0., |l| l / mp4::VIDEO_TIMESCALE as f64 - self.before());
        Some(t.max(last))
    }
}

// MARK: The sound track

/// The movie's sound: packets decoded, placed by stamp (or right after the last), silence between,
/// cut where they would overlap, encoded to AAC-LC in 1024-sample frames.
struct Track {
    codecs: Codecs,
    format: Option<sound::Format>,
    decoder: Option<Box<dyn Decode>>,
    priming: usize,
    encoder: Box<dyn Encode>,
    /// Frames (per channel) of the encoder's delay still to drop, so the track keeps its sync.
    skip: usize,
    /// The track's end, in frames from 0:00.
    end: u64,
    pending: Vec<i16>,
    last: Option<(u16, u32)>,
    pcm: Vec<i16>,
    frames_out: u64,
}
impl Track {
    fn new(codecs: Codecs) -> Result<Self> {
        let encoder = (codecs.encoder)()?;
        Ok(Self {
            skip: encoder.delay(),
            codecs,
            format: None,
            decoder: None,
            priming: 0,
            encoder,
            end: 0,
            pending: vec![],
            last: None,
            pcm: vec![],
            frames_out: 0,
        })
    }
    fn asc(&self) -> Vec<u8> {
        self.encoder.asc()
    }
    /// Silence up to `frame`.
    fn silence_to(&mut self, frame: u64, w: &mut Mp4) -> Result<()> {
        if frame > self.end {
            let n = (frame - self.end) as usize;
            self.push(&vec![0; n * 2], w)?;
        }
        Ok(())
    }
    fn push(&mut self, pcm: &[i16], w: &mut Mp4) -> Result<()> {
        self.end += (pcm.len() / 2) as u64;
        let drop = self.skip.min(pcm.len() / 2);
        self.skip -= drop;
        self.pending.extend_from_slice(&pcm[drop * 2..]);
        let frame = crate::recording::LC * 2;
        while self.pending.len() >= frame {
            let chunk: Vec<i16> = self.pending.drain(..frame).collect();
            if let Some(f) = self.encoder.encode(Some(&chunk))? {
                w.audio(&f)?;
                self.frames_out += 1;
            }
        }
        Ok(())
    }
    /// One kind 43 whose header stamp, in movie seconds, is `at`.
    fn receive(&mut self, payload: &[u8], at: f64, w: &mut Mp4) -> Result<()> {
        match sound::parse(payload) {
            Some(Audio::Format(f)) => {
                if self.format.as_ref() != Some(&f) {
                    self.decoder = None;
                    self.format = f.playable().then_some(f);
                }
            }
            Some(Audio::Packets(p)) => {
                let Some(format) = self.format.clone() else { return Ok(()) };
                if p.epoch != format.epoch {
                    return Ok(());
                }
                let follows = self.last == Some((p.epoch, p.seq.wrapping_sub(1))) && self.decoder.is_some();
                if self.last.is_some_and(|(e, s)| e == p.epoch && s >= p.seq) && !p.segment_start {
                    return Ok(()); // a packet seen already
                }
                let mut discard_first = false;
                if p.segment_start || !follows {
                    self.decoder = Some((self.codecs.decoder)(sound::audio_specific_config(&format.cookie))?);
                    if p.segment_start {
                        self.priming = format.priming;
                    } else {
                        // The first packet after a join decodes to noise: it is decoded and dropped.
                        discard_first = true;
                        self.priming = 0;
                    }
                }
                self.last = Some((p.epoch, p.seq.wrapping_add(p.packets.len().saturating_sub(1) as u32)));
                let place = (at * aac_rate()).round() as i64 + self.priming as i64;
                let by_stamp = !follows || (place - self.end as i64).abs() as f64 > DRIFT_LIMIT * aac_rate();
                let mut at_frame = if by_stamp { place } else { self.end as i64 };
                self.pcm.resize(format.frames_per_packet * 4, 0);
                let decoder = self.decoder.as_mut().expect("decoder");
                let mut decoded = vec![];
                for (i, packet) in p.packets.iter().enumerate() {
                    let Ok(n) = decoder.decode(packet, &mut self.pcm) else { continue };
                    let skip = self.priming.min(n);
                    self.priming -= skip;
                    if discard_first && i == 0 {
                        at_frame += n as i64;
                        continue;
                    }
                    decoded.extend_from_slice(&self.pcm[skip * 2..n * 2]);
                }
                // Before 0:00, and what would overlap the track's end, is cut.
                let cut = (self.end as i64 - at_frame).max(0) as usize;
                if cut * 2 >= decoded.len() {
                    return Ok(());
                }
                self.silence_to(at_frame.max(0) as u64, w)?;
                self.push(&decoded[cut * 2..], w)?;
            }
            None => {}
        }
        Ok(())
    }
    fn finish(&mut self, end: f64, w: &mut Mp4) -> Result<()> {
        self.silence_to((end * aac_rate()).round() as u64, w)?;
        if !self.pending.is_empty() {
            let mut last = std::mem::take(&mut self.pending);
            last.resize(LC * 2, 0);
            if let Some(f) = self.encoder.encode(Some(&last))? {
                w.audio(&f)?;
            }
        }
        // Drained in a few calls; bounded, whatever the encoder does.
        for _ in 0..16 {
            match self.encoder.encode(None)? {
                Some(f) if f.is_empty() => break,
                Some(f) => w.audio(&f)?,
                None => {}
            }
        }
        Ok(())
    }
}
const LC: usize = 1024;
fn aac_rate() -> f64 {
    48_000.
}

// MARK: The recorder

type Mp4 = mp4::Writer<BufWriter<File>>;

struct Part {
    writer: Mp4,
    path: PathBuf,
    track: Option<Track>,
}

/// The frames kept from Start until the light.
#[derive(Default)]
struct Preroll {
    frames: Vec<Frame>,
    bytes: usize,
    whole: bool,
}
#[derive(Clone)]
struct Frame {
    sample: Vec<u8>,
    stamp: f64,
}
impl Preroll {
    fn take(&mut self, frame: Frame, keyframe: bool) {
        if keyframe {
            self.frames.clear();
            self.bytes = 0;
            self.whole = true;
        } else if !self.whole {
            return;
        }
        if self.bytes + frame.sample.len() > PREROLL_LIMIT {
            *self = Self::default();
            return;
        }
        self.bytes += frame.sample.len();
        self.frames.push(frame);
    }
}

/// What a recording left: the note under the toolbar and the movies it saved.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Outcome {
    pub note: Option<String>,
    pub movies: Vec<PathBuf>,
}

/// One recording, from Start to its end. The session feeds it everything and asks it each tick.
pub struct Recorder {
    folder: PathBuf,
    host: String,
    sound: bool,
    clock0: Instant,
    /// A test's own clock, in place of `clock0`.
    test_now: Option<f64>,
    /// The movie time of the parts closed, so the light counts the whole recording.
    done_seconds: f64,
    phase: Phase,
    light_at: f64,
    asks: u32,
    last_ask: Option<f64>,
    sets: Option<Parameters>,
    preroll: Preroll,
    timeline: Clock,
    part: Option<Part>,
    parts: u32,
    name_at: Option<Civil>,
    movies: Vec<PathBuf>,
    saved_bytes: u64,
    /// Waiting for a keyframe: the chain broke, or a new part begins.
    whole: bool,
    pending_sound: VecDeque<(f64, Vec<u8>)>,
    space_at: f64,
    samples: VecDeque<(f64, u64)>,
    minutes_left: Option<u32>,
    ended: Option<Ending>,
}

/// What the session does after feeding the recorder.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Asks {
    pub keyframe: bool,
}

impl Recorder {
    /// Start: the count begins, unless there's too little space. `sets`: the stream's parameter
    /// sets now, if it has any.
    pub fn start(host: &str, sound: bool, sets: Option<Parameters>) -> std::result::Result<Self, String> {
        Self::start_in(folder(), host, sound, sets)
    }
    pub fn start_in(
        folder: PathBuf,
        host: &str,
        sound: bool,
        sets: Option<Parameters>,
    ) -> std::result::Result<Self, String> {
        if free_space(&folder).is_some_and(|f| f < START_FLOOR) {
            return Err(NO_SPACE.into());
        }
        Ok(Self {
            folder,
            host: host.into(),
            sound,
            clock0: Instant::now(),
            test_now: None,
            done_seconds: 0.,
            phase: Phase::Counting(COUNT_FROM),
            light_at: 0.,
            asks: 0,
            last_ask: None,
            sets,
            preroll: Preroll::default(),
            timeline: Clock::default(),
            part: None,
            parts: 0,
            name_at: None,
            movies: vec![],
            saved_bytes: 0,
            whole: false,
            pending_sound: VecDeque::new(),
            space_at: 0.,
            samples: VecDeque::new(),
            minutes_left: None,
            ended: None,
        })
    }
    fn now(&self) -> f64 {
        self.test_now.unwrap_or_else(|| self.clock0.elapsed().as_secs_f64())
    }
    /// Tests run the recorder's clock on.
    #[cfg(test)]
    fn advance(&mut self, seconds: f64) {
        self.test_now = Some(self.test_now.unwrap_or(0.) + seconds);
    }
    pub fn records_sound(&self) -> bool {
        self.sound
    }
    pub fn shown(&self) -> Shown {
        let now = self.now();
        let seconds = match self.phase {
            Phase::Recording => Some(self.done_seconds + self.timeline.now(now).unwrap_or(0.)),
            _ => None,
        };
        Shown {
            phase: self.phase,
            seconds,
            bytes: self.bytes(),
            minutes_left: self.minutes_left,
        }
    }
    fn bytes(&self) -> u64 {
        self.saved_bytes + self.part.as_ref().map_or(0, |p| p.writer.bytes())
    }
    /// An ending the recorder came to itself (space, the writer, the give-up), for `finish`.
    pub fn ended(&self) -> Option<&Ending> {
        self.ended.as_ref()
    }

    /// New parameter sets: a recording part ends with them; the next starts at their keyframe.
    pub fn parameters(&mut self, sets: &Parameters) {
        if self.sets.as_ref() == Some(sets) {
            return;
        }
        self.sets = Some(sets.clone());
        self.preroll = Preroll::default();
        if self.part.is_some() {
            self.close_part();
            self.whole = false;
        }
    }

    /// One frame as the wire gave it (`length`-byte NAL prefixes), its host stamp and keyframe flag.
    pub fn frame(&mut self, payload: &[u8], stamp: f64, keyframe: bool) -> Asks {
        let arrival = self.now();
        if self.ended.is_some() {
            return Asks::default();
        }
        let Some(sets) = self.sets.clone() else { return Asks::default() };
        let Ok(sample) = mp4_sample(payload, sets.length) else {
            return self.lost();
        };
        self.timeline.observe(stamp, arrival);
        let frame = Frame { sample, stamp };
        match self.phase {
            Phase::Idle => Asks::default(),
            Phase::Counting(_) => {
                self.preroll.take(frame, keyframe);
                Asks::default()
            }
            Phase::Starting => {
                if !keyframe {
                    return Asks::default();
                }
                self.timeline.anchor = Some(stamp);
                self.phase = Phase::Recording;
                self.write(frame, true)
            }
            Phase::Recording => {
                if !self.whole && !keyframe {
                    return Asks::default();
                }
                self.write(frame, keyframe)
            }
        }
    }
    /// Frames the session lost before this one: the chain breaks, as for a frame not kept.
    pub fn gap(&mut self) -> Asks {
        self.lost()
    }
    /// A frame that couldn't be kept: the chain breaks, and one keyframe is asked for.
    fn lost(&mut self) -> Asks {
        let was = self.whole;
        self.whole = false;
        Asks { keyframe: was && self.phase == Phase::Recording }
    }
    fn write(&mut self, frame: Frame, keyframe: bool) -> Asks {
        if let Err(e) = self.write_frame(frame, keyframe) {
            self.fail(e);
        }
        Asks::default()
    }
    fn write_frame(&mut self, frame: Frame, keyframe: bool) -> Result<()> {
        if self.part.is_none() {
            if !keyframe {
                return Ok(());
            }
            self.open_part()?;
        }
        // A part's 0:00: the light's moment for the first, its own first keyframe for the next.
        if self.timeline.anchor.is_none() {
            self.timeline.anchor = Some(frame.stamp);
        }
        let ticks = self.timeline.place(frame.stamp);
        let part = self.part.as_mut().expect("part");
        part.writer.video(&frame.sample, ticks, keyframe)?;
        self.whole = true;
        // The sound follows the picture, and what waited for the part goes in now.
        let seconds = ticks as f64 / mp4::VIDEO_TIMESCALE as f64 - self.timeline.before();
        let anchor = self.timeline.anchor.unwrap_or(frame.stamp);
        while let Some((stamp, payload)) = self.pending_sound.pop_front() {
            if let Some(track) = part.track.as_mut() {
                track.receive(&payload, stamp - anchor, &mut part.writer)?;
            }
        }
        if let Some(track) = part.track.as_mut() {
            let behind = ((seconds - SOUND_LAG).max(0.) * aac_rate()) as u64;
            track.silence_to(behind, &mut part.writer)?;
        }
        Ok(())
    }
    fn open_part(&mut self) -> Result<()> {
        let sets = self.sets.clone().context("no parameter sets")?;
        let nal = |ty: u8| sets.sets.iter().find(|n| (n[0] >> 1) & 63 == ty).cloned().unwrap_or_default();
        let video = mp4::VideoConfig { vps: nal(32), sps: nal(33), pps: nal(34) };
        let track = match (self.sound, codecs()) {
            (true, Some(c)) => Some(Track::new(c)?),
            _ => None,
        };
        let audio = track.as_ref().map(|t| mp4::AudioConfig {
            sample_rate: 48_000,
            channels: 2,
            bitrate: crate::recording::SOUND_BITRATE,
            asc: t.asc(),
        });
        std::fs::create_dir_all(&self.folder).with_context(|| format!("couldn\u{2019}t make {}", self.folder.display()))?;
        self.parts += 1;
        let at = *self.name_at.get_or_insert_with(Civil::now);
        let folder = self.folder.clone();
        let name = file_name(at, self.parts, |n| folder.join(n).exists());
        let path = self.folder.join(name);
        let file = File::create_new(&path).with_context(|| format!("couldn\u{2019}t create {}", path.display()))?;
        let start = (self.timeline.before() * mp4::VIDEO_TIMESCALE as f64).round() as u64;
        let writer = mp4::Writer::with_start(BufWriter::with_capacity(1 << 20, file), &video, audio.as_ref(), start)?;
        tracing::info!(path = %path.display(), sound = audio.is_some(), "recording: a part begins");
        self.part = Some(Part { writer, path, track });
        Ok(())
    }
    /// The part's movie closed at the timeline's now; kept in `movies` even when closing failed.
    fn close_part(&mut self) {
        let Some(mut part) = self.part.take() else { return };
        let now = self.now();
        let before = self.timeline.before();
        let end_seconds = self.timeline.now(now).unwrap_or(0.) + before;
        let last = self.timeline.last.unwrap_or(0.) as u64;
        // `end` in the video's media ticks; the movie's own time is `before` less.
        let end = ((end_seconds * mp4::VIDEO_TIMESCALE as f64) as u64).max(last + 1);
        let movie_end = (end as f64 / mp4::VIDEO_TIMESCALE as f64 - before).max(0.);
        let result = (|| -> Result<()> {
            if let Some(track) = part.track.as_mut() {
                track.finish(movie_end, &mut part.writer)?;
            }
            self.saved_bytes += part.writer.bytes();
            let mut file = part.writer.finish(end)?;
            use std::io::Write;
            file.flush()?;
            file.into_inner().map_err(|e| e.into_error())?.sync_all()?;
            Ok(())
        })();
        tracing::info!(path = %part.path.display(), ok = result.is_ok(), "recording: a part closed");
        self.done_seconds += movie_end;
        self.movies.push(part.path);
        self.timeline.last = None;
        self.timeline.anchor = None;
        self.timeline.media = None;
        if let Err(e) = result {
            self.ended.get_or_insert(Ending::WriterFailed(writer_reason(&e)));
        }
    }
    fn fail(&mut self, e: anyhow::Error) {
        tracing::warn!("recording: {e:#}");
        if self.ended.is_none() {
            self.ended = Some(Ending::WriterFailed(writer_reason(&e)));
        }
    }

    /// One kind 43, with its header stamp.
    pub fn audio(&mut self, payload: &[u8], stamp: f64) {
        if !self.sound || self.ended.is_some() {
            return;
        }
        // Formats are kept whatever the phase; packets only once the movie runs.
        let is_format = payload.first() == Some(&1);
        match (&mut self.part, self.timeline.anchor) {
            (Some(part), Some(anchor)) if part.track.is_some() => {
                let track = part.track.as_mut().expect("track");
                if let Err(e) = track.receive(payload, stamp - anchor, &mut part.writer) {
                    self.fail(e);
                }
            }
            _ => {
                if is_format {
                    self.pending_sound.retain(|(_, p)| p.first() != Some(&1));
                    self.pending_sound.push_front((stamp, payload.to_vec()));
                } else if self.phase == Phase::Recording || self.phase == Phase::Starting {
                    self.pending_sound.push_back((stamp, payload.to_vec()));
                    // The oldest packet goes, never the format at the front.
                    while self.pending_sound.len() > 512 {
                        let format_first = self.pending_sound.front().is_some_and(|(_, p)| p.first() == Some(&1));
                        self.pending_sound.remove(usize::from(format_first));
                    }
                }
            }
        }
    }

    /// Each quarter second: the count, the light, "Starting…"'s asks and give-up, the space.
    pub fn tick(&mut self) -> Asks {
        let now = self.now();
        let mut asks = Asks::default();
        match self.phase {
            Phase::Counting(_) => {
                let elapsed = now as u32;
                if elapsed < COUNT_FROM {
                    let n = COUNT_FROM - elapsed;
                    if n == 1 && self.asks == 0 {
                        self.asks = 1;
                        self.last_ask = Some(now);
                        asks.keyframe = true;
                    }
                    self.phase = Phase::Counting(n);
                } else {
                    self.light(now);
                }
            }
            Phase::Starting => {
                let end = self.light_at + START_GIVE_UP;
                if now >= end {
                    self.ended.get_or_insert(Ending::GaveUp);
                } else if self.asks < START_ASKS && self.last_ask.is_none_or(|l| now >= l + ASK_WAIT) {
                    self.asks += 1;
                    self.last_ask = Some(now);
                    asks.keyframe = true;
                }
            }
            Phase::Recording => self.check_space(now),
            Phase::Idle => {}
        }
        asks
    }
    /// The count ends: from the kept keyframe if there is one, else "Starting…".
    fn light(&mut self, now: f64) {
        self.light_at = now;
        let anchor = self.timeline.host_now(now);
        match (self.preroll.whole && !self.preroll.frames.is_empty(), anchor) {
            (true, Some(anchor)) => {
                self.timeline.anchor = Some(anchor);
                self.phase = Phase::Recording;
                let frames = std::mem::take(&mut self.preroll.frames);
                // The kept pictures lie before 0:00, at their own spacing, hidden by the movie's edit.
                self.timeline.media = frames.first().map(|f| f.stamp).filter(|&m| m < anchor);
                self.preroll = Preroll::default();
                for (i, f) in frames.into_iter().enumerate() {
                    self.write(f, i == 0);
                }
            }
            _ => self.phase = Phase::Starting,
        }
        self.space_at = now;
    }
    fn check_space(&mut self, now: f64) {
        if now < self.space_at + SPACE_EVERY {
            return;
        }
        self.space_at = now;
        self.samples.push_back((now, self.bytes()));
        while self.samples.len() > 8 {
            self.samples.pop_front();
        }
        let Some(free) = free_space(&self.folder) else { return };
        match space(free, rate(&self.samples, now)) {
            Space::Fine => self.minutes_left = None,
            Space::Low(m) => self.minutes_left = Some(m),
            Space::Stop => {
                self.ended.get_or_insert(Ending::Space);
            }
        }
    }

    /// The end, for whatever reason (its own `ended` first): every part closed, the note.
    pub fn finish(mut self, ending: Ending) -> Outcome {
        let ending = self.ended.clone().unwrap_or(ending);
        if ending == Ending::Cancel && self.part.is_none() {
            return Outcome::default();
        }
        self.close_part();
        let ending = match (&ending, self.ended.clone()) {
            (Ending::WriterFailed(_), _) | (_, None) => ending,
            (_, Some(failed)) => failed,
        };
        let movies = std::mem::take(&mut self.movies);
        Outcome { note: note(&ending, movies.len(), &self.host), movies }
    }
}

pub const SOUND_BITRATE: u32 = 160_000;

/// What the toolbar (or a headless run) asks of the session's recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Control {
    Start { sound: bool },
    End(Ending),
}
/// A headless run's recording: Start `at` seconds after connecting, Stop `seconds` after the light.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Headless {
    pub at: f64,
    pub seconds: f64,
    pub sound: bool,
}


/// A wire frame's NAL units with 4-byte prefixes, the parameter sets left out (they're in hvcC).
pub fn mp4_sample(payload: &[u8], length: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(payload.len() + 16);
    let mut rest = payload;
    while !rest.is_empty() {
        let prefix = rest.get(..length).context("truncated NAL prefix")?;
        let n = prefix.iter().fold(0usize, |n, b| (n << 8) | *b as usize);
        rest = &rest[length..];
        let nal = rest.get(..n).context("truncated frame NAL")?;
        if n == 0 {
            bail!("empty frame NAL");
        }
        rest = &rest[n..];
        if (32..=34).contains(&((nal[0] >> 1) & 63)) {
            continue;
        }
        out.extend((n as u32).to_be_bytes());
        out.extend(nal);
    }
    if out.is_empty() {
        bail!("no picture in the frame");
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::process::Command;

    #[test]
    fn the_light_and_the_notes_are_the_phones() {
        assert_eq!(light(Some(42.7), 126_400_000, None), "0:42 \u{b7} 126 MB");
        assert_eq!(light(Some(3723.), 1_490_000_000, Some(4)), "1:02:03 \u{b7} 1.4 GB \u{b7} 4 min left");
        assert_eq!(light(None, 0, None), "Starting\u{2026}");
        assert_eq!(note(&Ending::Stop, 1, "Studio").unwrap(), "Saved to Videos \u{203a} Palmdesk Recordings.");
        assert_eq!(
            note(&Ending::Stop, 2, "Studio").unwrap(),
            "Saved 2 movies to Videos \u{203a} Palmdesk Recordings, one for each picture size."
        );
        assert_eq!(
            note(&Ending::Sleep, 1, "Studio").unwrap(),
            "Your recording was saved when this PC went to sleep. It\u{2019}s in Videos \u{203a} Palmdesk Recordings."
        );
        assert_eq!(note(&Ending::Stop, 0, "Studio").unwrap(), "Nothing was recorded.");
        assert_eq!(note(&Ending::Cancel, 0, "Studio"), None);
        assert_eq!(
            note(&Ending::GaveUp, 0, "Studio").unwrap(),
            "Couldn\u{2019}t start recording: Studio didn\u{2019}t send a full picture."
        );
        let full = anyhow::Error::from(std::io::Error::from_raw_os_error(112)).context("write");
        #[cfg(windows)]
        assert_eq!(writer_reason(&full), "this PC ran out of space");
        let _ = full;
        assert_eq!(writer_reason(&anyhow::anyhow!("Access is denied.")), "access is denied");
    }

    #[test]
    fn space_names_and_dates() {
        assert_eq!(space(999_999_999, 1e6), Space::Stop);
        assert_eq!(space(10_000_000_000, 1e6), Space::Fine);
        assert_eq!(space(2_000_000_000, 0.), Space::Low(MOST_MINUTES));
        assert_eq!(space(1_240_000_000, 1e6), Space::Low(4));
        let mut samples = VecDeque::new();
        samples.extend([(0., 0), (5., 5_000_000), (10., 10_000_000)]);
        assert_eq!(rate(&samples, 10.), 1e6);
        let at = Civil::from_unix(1_797_289_445); // 2026-12-14 23:04:05 UTC
        assert_eq!((at.year, at.month, at.day, at.hour, at.minute, at.second), (2026, 12, 14, 23, 4, 5));
        assert_eq!(file_name(at, 1, |_| false), "Palmdesk 2026-12-14 at 23.04.05.mp4");
        assert_eq!(file_name(at, 2, |n| n.ends_with("(2).mp4")), "Palmdesk 2026-12-14 at 23.04.05 (3).mp4");
    }

    fn hevc(size: &str) -> Option<(Parameters, Vec<crate::mp4::tests::AccessUnit>)> {
        let encoders: &[&[&str]] = &[&["-c:v", "libx265", "-x265-params", "keyint=30:bframes=0:log-level=none"], &["-c:v", "hevc_videotoolbox", "-g", "30", "-bf", "0"]];
        for enc in encoders {
            let out = Command::new("ffmpeg")
                .args(["-v", "error", "-f", "lavfi", "-i", &format!("testsrc=size={size}:rate=30:duration=7"), "-pix_fmt", "yuv420p"])
                .args(*enc)
                .args(["-bsf:v", "hevc_mp4toannexb", "-f", "hevc", "-"])
                .output()
                .ok()?;
            if out.status.success() && !out.stdout.is_empty() {
                let (config, units) = crate::mp4::tests::parse_hevc_stream(&out.stdout);
                let sets = Parameters { length: 4, sets: vec![config.vps, config.sps, config.pps] };
                return Some((sets, units));
            }
        }
        None
    }

    /// A Windows host's kind 43s: its format, then 10 ms ELD packets of a tone.
    fn host_sound(seconds: f64) -> (Vec<u8>, Vec<Vec<u8>>) {
        let mut eld = crate::aac::Encoder::new(39, 128_000, Some(480)).unwrap();
        let format = serde_json::json!({"codec":"aac-eld","sampleRate":48000,"channels":2,"framesPerPacket":480,
            "primingFrames":eld.delay,"epoch":1,"cookie":STANDARD.encode(&eld.asc)});
        let mut f = vec![1];
        f.extend(serde_json::to_vec(&format).unwrap());
        let mut packets = vec![];
        let tone: Vec<i16> = (0..(seconds * 48_000.) as usize)
            .flat_map(|i| {
                let v = ((i as f64 * 440. * std::f64::consts::TAU / 48_000.).sin() * 8000.) as i16;
                [v, v]
            })
            .collect();
        let mut seq = 0u32;
        for chunk in tone.as_chunks::<960>().0 {
            if let Some(p) = eld.encode(Some(chunk.as_slice())).unwrap() {
                let mut m = vec![2, 0, 1];
                m.extend(seq.to_be_bytes());
                m.extend([(seq == 0) as u8, 1]);
                m.extend((p.len() as u16).to_be_bytes());
                m.extend(p);
                packets.push(m);
                seq += 1;
            }
        }
        (f, packets)
    }

    fn probe(path: &Path) -> serde_json::Value {
        let out = Command::new("ffprobe")
            .args(["-v", "error", "-show_entries", "stream=codec_name,codec_tag_string,width,height,sample_rate,channels,duration,start_time",
                "-show_entries", "format=duration", "-of", "json"])
            .arg(path)
            .output()
            .unwrap();
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// The count, the keyframe ask at "1", the light from the kept keyframe, the host's sound
    /// placed by its stamps, a new part at new parameter sets, and two playable movies.
    #[test]
    fn a_recording_from_start_to_its_movies() {
        if !crate::mp4::tests::tool_available("ffmpeg") || !crate::mp4::tests::tool_available("ffprobe") {
            eprintln!("skipped: no ffmpeg");
            return;
        }
        let (Some((small, a)), Some((large, b))) = (hevc("320x240"), hevc("480x360")) else {
            eprintln!("skipped: no HEVC encoder");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::start_in(dir.path().into(), "Studio", true, Some(small.clone())).unwrap();
        let (format, packets) = host_sound(7.);
        rec.audio(&format, 1000.);
        let mut asks = vec![];
        let mut packets = packets.into_iter().enumerate().peekable();
        let mut sets = small;
        let mut units = a.iter().chain(b.iter()).enumerate();
        let mut shown = vec![];
        // 12 s at 100 Hz: a picture every 1/30 s, a sound packet every 10 ms, a tick every 250 ms.
        let mut frame_at = 0.;
        for step in 0..1200 {
            let t = step as f64 / 100.;
            rec.advance(0.01);
            if step % 25 == 0 {
                if rec.tick().keyframe {
                    asks.push(t);
                }
                shown.push(rec.shown());
            }
            while t >= frame_at {
                let Some((i, unit)) = units.next() else { break };
                if i == a.len() {
                    sets = large.clone();
                    rec.parameters(&sets);
                }
                rec.frame(&unit.mp4_bytes, 1000. + frame_at, unit.keyframe);
                frame_at += 1. / 30.;
            }
            if let Some((i, _)) = packets.peek() && (*i as f64) * 0.01 <= t {
                let (i, p) = packets.next().unwrap();
                rec.audio(&p, 1000. + i as f64 * 0.01);
            }
            assert!(rec.ended().is_none(), "{:?}", rec.ended());
        }
        let last = rec.shown();
        let outcome = rec.finish(Ending::Stop);
        assert_eq!(asks, vec![2.0]);
        assert!(shown.iter().any(|s| s.phase == Phase::Counting(3)));
        assert!(shown.iter().any(|s| s.phase == Phase::Counting(1)));
        assert_eq!(last.phase, Phase::Recording);
        assert!(last.seconds.unwrap() > 8.5, "{last:?}");
        assert_eq!(outcome.note.as_deref(), Some("Saved 2 movies to Videos \u{203a} Palmdesk Recordings, one for each picture size."));
        assert_eq!(outcome.movies.len(), 2);
        assert!(outcome.movies[1].file_name().unwrap().to_string_lossy().ends_with(" (2).mp4"));
        for (movie, (w, h), seconds) in [(&outcome.movies[0], (320, 240), 4.0), (&outcome.movies[1], (480, 360), 5.0)] {
            let v = probe(movie);
            let streams = v["streams"].as_array().unwrap();
            let video = streams.iter().find(|s| s["codec_name"] == "hevc").unwrap();
            assert_eq!((video["width"].as_u64(), video["height"].as_u64()), (Some(w), Some(h)));
            assert_eq!(video["codec_tag_string"], "hvc1");
            let audio = streams.iter().find(|s| s["codec_name"] == "aac").unwrap();
            assert_eq!((audio["sample_rate"].as_str(), audio["channels"].as_u64()), (Some("48000"), Some(2)));
            // Each track ends at the movie's end; the video's pre-roll starts before 0:00.
            let num = |s: &serde_json::Value, k: &str| s[k].as_str().and_then(|t| t.parse::<f64>().ok()).unwrap_or(0.);
            for s in streams {
                let end = num(s, "start_time") + num(s, "duration");
                assert!((end - seconds).abs() < 0.5, "{}: {} ends at {end}", movie.display(), s["codec_name"]);
                assert!(num(s, "start_time") <= 0., "{}: {} starts late", movie.display(), s["codec_name"]);
            }
            // Every picture keeps its own time, the pre-roll's included (before 0:00, behind the edit).
            let packets = Command::new("ffprobe")
                .args(["-v", "error", "-select_streams", "v", "-show_entries", "packet=pts_time", "-of", "csv=p=0"])
                .arg(movie)
                .output()
                .unwrap();
            let times: Vec<f64> = String::from_utf8_lossy(&packets.stdout).lines().filter_map(|l| l.trim().parse().ok()).collect();
            assert!(times.len() > 60, "{} packets", times.len());
            let closest = times.windows(2).map(|w| w[1] - w[0]).fold(f64::INFINITY, f64::min);
            assert!(closest > 0.01, "{}: pictures {closest} s apart", movie.display());
            let decode = Command::new("ffmpeg").args(["-v", "error", "-i"]).arg(movie).args(["-f", "null", "-"]).output().unwrap();
            assert!(decode.stderr.is_empty(), "{}", String::from_utf8_lossy(&decode.stderr));
        }
        let _ = sets;
    }

    #[test]
    fn a_count_cancelled_leaves_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::start_in(dir.path().into(), "Studio", false, None).unwrap();
        rec.advance(1.);
        rec.tick();
        assert_eq!(rec.shown().phase, Phase::Counting(2));
        assert_eq!(rec.finish(Ending::Cancel), Outcome::default());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_gap_waits_for_a_keyframe() {
        let Some((sets, units)) = hevc("320x240") else {
            eprintln!("skipped: no HEVC encoder");
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::start_in(dir.path().into(), "Studio", false, Some(sets)).unwrap();
        let mut units = units.iter();
        let mut at = 1000.;
        while rec.shown().phase != Phase::Recording {
            rec.advance(1. / 30.);
            rec.tick();
            let u = units.next().expect("a unit");
            rec.frame(&u.mp4_bytes, at, u.keyframe);
            at += 1. / 30.;
        }
        let deltas: Vec<_> = units.by_ref().take_while(|u| !u.keyframe).collect();
        assert!(deltas.len() > 2, "the clip needs a run of P-frames");
        assert!(rec.gap().keyframe, "a gap mid-recording asks for a keyframe");
        let before = rec.bytes();
        for u in &deltas {
            rec.advance(1. / 30.);
            assert!(!rec.frame(&u.mp4_bytes, at, false).keyframe);
            at += 1. / 30.;
        }
        assert_eq!(rec.bytes(), before, "no P-frame goes in across the gap");
        assert!(!rec.gap().keyframe, "a chain already broken asks once");
        let outcome = rec.finish(Ending::Stop);
        assert_eq!(outcome.movies.len(), 1);
    }
    #[test]
    fn starting_gives_up_without_a_keyframe() {
        let dir = tempfile::tempdir().unwrap();
        let mut rec = Recorder::start_in(dir.path().into(), "Studio", false, None).unwrap();
        let mut asks = 0;
        for _ in 0..60 {
            rec.advance(0.25);
            asks += rec.tick().keyframe as usize;
        }
        assert_eq!(rec.shown().light(), "Starting\u{2026}");
        assert_eq!(asks, START_ASKS as usize);
        assert_eq!(rec.ended(), Some(&Ending::GaveUp));
        let outcome = rec.finish(Ending::Stop);
        assert!(outcome.note.unwrap().starts_with("Couldn\u{2019}t start recording"));
    }
}
