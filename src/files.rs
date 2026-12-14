//! Files between a device and this PC: the wire shapes and the rules, with no I/O.
//!
//! The Mac host's protocol (StreamProtocol `Files.swift` and `FilePolicy.swift`), byte for byte: kind 34
//! carries a file's bytes, kind 49 everything else (offer, answer, ack, end, done, cancel, pick). A device
//! offers only to a host whose window list says `files` 1 or more, and asks for files (Get Files) only at 2.
//! `file_hub` does the reading, writing and sending; this module decides.
use crate::lock_policy::Reading;
use base64::Engine;
use serde::{Deserialize, Serialize};

pub const FILE_CHUNK: u8 = 34;
pub const FILE_TRANSFER: u8 = 49;

/// `WindowList.files`: 0 Share files with devices off, 1 takes files, 2 also gives them (Get Files).
pub const TAKES: u32 = 1;
pub const GIVES: u32 = 2;
/// The most files one transfer carries.
pub const MAX_FILES: usize = 500;
/// The most bytes one transfer carries (100 GB).
pub const MAX_BYTES: u64 = 100_000_000_000;
/// What a transfer leaves free on the destination volume (2 GB).
pub const KEEP_FREE: u64 = 2_000_000_000;
/// Offers (and picks) a second from one connection; more are refused `rate`.
pub const OFFER_RATE: usize = 2;
/// Incoming transfers running at once, from every device.
pub const HOST_TRANSFERS: usize = 4;
/// Seconds a sender waits for its offer's answer.
pub const ANSWER_WAIT: f64 = 60.;
/// Seconds a transfer may go without progress before it stops `stalled`.
pub const STALL_LIMIT: f64 = 30.;
/// Seconds the Open dialog waits for a pick.
pub const PANEL_LIMIT: f64 = 180.;
/// Seconds after a device's pick closed before it may ask again.
pub const PICK_SPACING: f64 = 5.;
/// The largest part a receiver takes (kind 34); a larger one ends the transfer `damaged`.
pub const CHUNK_MAX: usize = 512 * 1024;
/// The most a sender puts in one part.
pub const CHUNK_BYTES: usize = 64 * 1024;
/// The window of unacknowledged bytes this PC keeps to a device: file parts share the control lane with
/// the picture's housekeeping, so it stays small (the Mac's `shared`).
pub const SEND_WINDOW: usize = 128 * 1024;
/// The most a kind 49's JSON may be.
pub const MAX_PAYLOAD: usize = 512 * 1024;

// MARK: Kind 34

/// A part of one file: id (u32 BE), name (u16 BE length + UTF-8, sent empty), whole size and this part's
/// offset (u64 BE each), then the bytes.
pub mod chunk {
    pub fn pack(id: u32, total: u64, offset: u64, bytes: &[u8]) -> Vec<u8> {
        let mut d = Vec::with_capacity(22 + bytes.len());
        d.extend_from_slice(&id.to_be_bytes());
        d.extend_from_slice(&0u16.to_be_bytes());
        d.extend_from_slice(&total.to_be_bytes());
        d.extend_from_slice(&offset.to_be_bytes());
        d.extend_from_slice(bytes);
        d
    }
    pub struct Part<'a> {
        pub id: u32,
        pub total: u64,
        pub offset: u64,
        pub bytes: &'a [u8],
    }
    /// A name is skipped (the offer named the file); `None` when the header is short or the name not UTF-8.
    pub fn unpack(d: &[u8]) -> Option<Part<'_>> {
        let id = u32::from_be_bytes(d.get(0..4)?.try_into().ok()?);
        let n = usize::from(u16::from_be_bytes(d.get(4..6)?.try_into().ok()?));
        std::str::from_utf8(d.get(6..6 + n)?).ok()?;
        let total = u64::from_be_bytes(d.get(6 + n..14 + n)?.try_into().ok()?);
        let offset = u64::from_be_bytes(d.get(14 + n..22 + n)?.try_into().ok()?);
        Some(Part {
            id,
            total,
            offset,
            bytes: &d[22 + n..],
        })
    }
}

// MARK: Kind 49

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Op {
    Offer,
    Answer,
    Ack,
    End,
    Done,
    Cancel,
    Pick,
}
impl Op {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "offer" => Self::Offer,
            "answer" => Self::Answer,
            "ack" => Self::Ack,
            "end" => Self::End,
            "done" => Self::Done,
            "cancel" => Self::Cancel,
            "pick" => Self::Pick,
            _ => return None,
        })
    }
}

/// Why a transfer is refused or stopped; on the wire its camelCase name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    Off,
    NotPaired,
    Locked,
    Busy,
    TooMany,
    TooBig,
    NoRoom,
    Rate,
    Declined,
    NoAnswer,
    Stalled,
    Damaged,
    Lost,
    CantSave,
    CantRead,
    NothingChosen,
    Background,
    Cancelled,
}
impl Reason {
    pub const ALL: [Reason; 18] = [
        Self::Off,
        Self::NotPaired,
        Self::Locked,
        Self::Busy,
        Self::TooMany,
        Self::TooBig,
        Self::NoRoom,
        Self::Rate,
        Self::Declined,
        Self::NoAnswer,
        Self::Stalled,
        Self::Damaged,
        Self::Lost,
        Self::CantSave,
        Self::CantRead,
        Self::NothingChosen,
        Self::Background,
        Self::Cancelled,
    ];
    pub fn wire(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::NotPaired => "notPaired",
            Self::Locked => "locked",
            Self::Busy => "busy",
            Self::TooMany => "tooMany",
            Self::TooBig => "tooBig",
            Self::NoRoom => "noRoom",
            Self::Rate => "rate",
            Self::Declined => "declined",
            Self::NoAnswer => "noAnswer",
            Self::Stalled => "stalled",
            Self::Damaged => "damaged",
            Self::Lost => "lost",
            Self::CantSave => "cantSave",
            Self::CantRead => "cantRead",
            Self::NothingChosen => "nothingChosen",
            Self::Background => "background",
            Self::Cancelled => "cancelled",
        }
    }
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|r| r.wire() == s)
    }
    /// The reason in this PC's own words (Activity and the log); never a file's name.
    pub fn words(s: &str) -> &'static str {
        match Self::parse(s) {
            Some(Self::Off) => "Share files with devices is off",
            Some(Self::NotPaired) => "not paired",
            Some(Self::Locked) => "the PC was locked",
            Some(Self::Busy) => "another transfer was running",
            Some(Self::TooMany) => "too many files",
            Some(Self::TooBig) => "too large",
            Some(Self::NoRoom) => "not enough room",
            Some(Self::Rate) => "too many offers",
            Some(Self::Declined) => "declined",
            Some(Self::NoAnswer) => "no answer",
            Some(Self::Stalled) => "it stopped moving",
            Some(Self::Damaged) => "a file didn't arrive whole",
            Some(Self::Lost) => "the connection ended",
            Some(Self::CantSave) => "couldn't save",
            Some(Self::CantRead) => "couldn't read a file",
            Some(Self::NothingChosen) => "nothing chosen",
            Some(Self::Background) => "Sill left the screen on the device",
            Some(Self::Cancelled) => "stopped",
            None => "a reason this build doesn't know",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct File {
    pub id: u32,
    pub name: String,
    pub size: u64,
    #[serde(rename = "type", default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

/// One JSON shape for every kind 49; `op` says which, every other field is optional.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Transfer {
    pub op: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Vec<File>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop: Option<Point>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accept: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dropped_into: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop_refused: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}
impl Transfer {
    fn op(op: &str, transfer: u32) -> Self {
        Self {
            op: op.into(),
            transfer: Some(transfer),
            ..Default::default()
        }
    }
    pub fn known_op(&self) -> Option<Op> {
        Op::parse(&self.op)
    }
    pub fn offer(transfer: u32, files: Vec<File>, asked: bool) -> Self {
        Self {
            files: Some(files),
            asked: asked.then_some(true),
            ..Self::op("offer", transfer)
        }
    }
    pub fn accepted(transfer: u32) -> Self {
        Self {
            accept: Some(true),
            ..Self::op("answer", transfer)
        }
    }
    pub fn refused(transfer: u32, reason: Reason) -> Self {
        Self {
            accept: Some(false),
            reason: Some(reason.wire().into()),
            ..Self::op("answer", transfer)
        }
    }
    pub fn ack(transfer: u32, file: u32, offset: u64) -> Self {
        Self {
            file: Some(file),
            offset: Some(offset),
            ..Self::op("ack", transfer)
        }
    }
    pub fn end(transfer: u32, file: u32, sha256: String) -> Self {
        Self {
            file: Some(file),
            sha256: Some(sha256),
            ..Self::op("end", transfer)
        }
    }
    pub fn done(transfer: u32, kept: Vec<String>, place: String) -> Self {
        Self {
            kept: Some(kept),
            place: Some(place),
            ..Self::op("done", transfer)
        }
    }
    pub fn cancel(transfer: u32, reason: Reason) -> Self {
        Self {
            reason: Some(reason.wire().into()),
            ..Self::op("cancel", transfer)
        }
    }
    pub fn pick(transfer: u32) -> Self {
        Self::op("pick", transfer)
    }
    /// Its JSON, or `None` past `MAX_PAYLOAD` (never sent).
    pub fn payload(&self) -> Option<Vec<u8>> {
        serde_json::to_vec(self)
            .ok()
            .filter(|d| d.len() <= MAX_PAYLOAD)
    }
    pub fn parse(payload: &[u8]) -> Option<Self> {
        if payload.len() > MAX_PAYLOAD {
            return None;
        }
        serde_json::from_slice(payload).ok()
    }
    /// The one kind 49 that passes a lock: a refusal or a cancel, so a device hears at once why its own
    /// transfer stopped. Never an offer, an ack or a result.
    pub fn passes_locked(&self) -> bool {
        match self.known_op() {
            Some(Op::Cancel) => true,
            Some(Op::Answer) => self.accept != Some(true),
            _ => false,
        }
    }
}

pub fn sha256_text(digest: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
}
fn sha256_valid(s: &str) -> bool {
    base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(s)
        .is_ok_and(|d| d.len() == 32)
}

// MARK: The rules

/// Files are refused when the lock reading at arrival or now protects the PC (locked, off console, or
/// the secure desktop), the same rule as the clipboard. Only a cancel goes through.
pub fn lock_refuses(arrived: Reading, now: Reading) -> bool {
    arrived.max(now).protected()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    pub transfer: u32,
    pub files: Vec<File>,
    /// Saturating, so a hostile size never wraps.
    pub total: u64,
}
/// An offer as a receiver takes it: `None` with no transfer, no files, or one id twice.
pub fn offer(t: &Transfer) -> Option<Offer> {
    if t.known_op() != Some(Op::Offer) {
        return None;
    }
    let transfer = t.transfer?;
    let files = t.files.clone().filter(|f| !f.is_empty())?;
    let ids: std::collections::HashSet<_> = files.iter().map(|f| f.id).collect();
    if ids.len() != files.len() {
        return None;
    }
    let total = files.iter().fold(0u64, |a, f| a.saturating_add(f.size));
    Some(Offer {
        transfer,
        files,
        total,
    })
}

/// This PC's answer to a device's offer, first failing wins; `None` accepts. `free` is read only when
/// everything else passed; `None` from it refuses nothing.
#[allow(clippy::too_many_arguments)]
pub fn answer(
    o: &Offer,
    share: bool,
    paired: bool,
    locked: bool,
    rate_admits: bool,
    running_from_device: usize,
    running_here: usize,
    free: impl FnOnce() -> Option<u64>,
) -> Option<Reason> {
    if !share {
        return Some(Reason::Off);
    }
    if !paired {
        return Some(Reason::NotPaired);
    }
    if locked {
        return Some(Reason::Locked);
    }
    if !rate_admits {
        return Some(Reason::Rate);
    }
    if running_from_device > 0 || running_here >= HOST_TRANSFERS {
        return Some(Reason::Busy);
    }
    if o.files.len() > MAX_FILES {
        return Some(Reason::TooMany);
    }
    if o.total > MAX_BYTES {
        return Some(Reason::TooBig);
    }
    if let Some(free) = free()
        && free < o.total.saturating_add(KEEP_FREE)
    {
        return Some(Reason::NoRoom);
    }
    None
}

/// The rate of one connection's offers: whether this one is within `OFFER_RATE` a second, and the arrival
/// times to keep.
pub fn admits(arrivals: &[f64], now: f64) -> (bool, Vec<f64>) {
    let mut recent: Vec<f64> = arrivals.iter().copied().filter(|t| now - t < 1.).collect();
    if recent.len() >= OFFER_RATE {
        return (false, recent);
    }
    recent.push(now);
    (true, recent)
}

/// Whether this PC may offer files to a device, `None` when it may.
pub fn host_offers(
    takes_files: bool,
    paired: bool,
    locked: bool,
    share: bool,
    sending: bool,
) -> Option<Reason> {
    if !share || !takes_files {
        return Some(Reason::Off);
    }
    if !paired {
        return Some(Reason::NotPaired);
    }
    if locked {
        return Some(Reason::Locked);
    }
    sending.then_some(Reason::Busy)
}

/// Whether this PC shows its Open dialog for a device's pick, `None` when it does.
#[allow(clippy::too_many_arguments)]
pub fn takes_pick(
    takes_files: bool,
    paired: bool,
    locked: bool,
    share: bool,
    sending: bool,
    panel_up: bool,
    last_closed: Option<f64>,
    now: f64,
) -> Option<Reason> {
    if let Some(why) = host_offers(takes_files, paired, locked, share, sending) {
        return Some(why);
    }
    if panel_up {
        return Some(Reason::Busy);
    }
    if last_closed.is_some_and(|c| now - c < PICK_SPACING) {
        return Some(Reason::Rate);
    }
    None
}

// MARK: Names

pub mod names {
    use unicode_general_category::{GeneralCategory as G, get_general_category};
    /// The most UTF-8 bytes a cleaned name keeps.
    pub const MAX_BYTES: usize = 200;
    /// An extension kept whole when a name is cut is at most this many bytes.
    pub const MAX_EXTENSION_BYTES: usize = 16;
    pub const FALLBACK: &str = "File";
    pub const UNIQUE_TRIES: u32 = 9_999;

    /// A name from the other end as one safe path component on Windows: separators, drive colons and the
    /// characters Windows forbids become `-`; control, format (bidi, zero-width) and separator characters go;
    /// spaces trimmed at both ends and dots at the end; never empty, never starting with a dot (so `..` is
    /// never a name); never a reserved device name (`CON`, `NUL`, `COM1`…, with or without an extension);
    /// at most `MAX_BYTES`, its extension kept whole. Idempotent.
    pub fn clean(name: &str) -> String {
        let mut out = String::with_capacity(name.len());
        for c in name.chars() {
            if matches!(
                c,
                '\0' | '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*'
            ) {
                out.push('-');
                continue;
            }
            match get_general_category(c) {
                G::Control | G::Format | G::LineSeparator | G::ParagraphSeparator => {}
                _ => out.push(c),
            }
        }
        let mut out = trimmed(&out);
        if out.starts_with('.') {
            out = format!("{FALLBACK}{out}");
        }
        if out.is_empty() {
            out = FALLBACK.into();
        }
        let out = unreserved(cut(&out));
        if out.is_empty() { FALLBACK.into() } else { out }
    }
    fn trimmed(s: &str) -> String {
        s.trim_start_matches(char::is_whitespace)
            .trim_end_matches(|c: char| c.is_whitespace() || c == '.')
            .to_string()
    }
    /// Windows opens a device, not a file, for these stems, whatever follows the first dot.
    pub fn reserved(name: &str) -> bool {
        let stem = name
            .split('.')
            .next()
            .unwrap_or("")
            .trim_end()
            .to_ascii_uppercase();
        if matches!(
            stem.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$" | "CLOCK$"
        ) {
            return true;
        }
        let mut c = stem.chars();
        let head: String = c.by_ref().take(3).collect();
        let rest: String = c.collect();
        matches!(head.as_str(), "COM" | "LPT")
            && rest.chars().count() == 1
            && rest
                .chars()
                .all(|d| d.is_ascii_digit() || matches!(d, '\u{b9}' | '\u{b2}' | '\u{b3}'))
    }
    fn unreserved(name: String) -> String {
        if !reserved(&name) {
            return name;
        }
        match name.find('.') {
            Some(dot) => format!("{}_{}", &name[..dot], &name[dot..]),
            None => format!("{name}_"),
        }
    }
    /// `name`'s extension: after its last dot, when that dot is not its first character and the extension
    /// is 1 to `MAX_EXTENSION_BYTES` bytes.
    pub fn split(name: &str) -> (&str, Option<&str>) {
        match name.rfind('.') {
            Some(dot)
                if dot > 0
                    && dot < name.len() - 1
                    && name.len() - dot - 1 <= MAX_EXTENSION_BYTES =>
            {
                (&name[..dot], Some(&name[dot + 1..]))
            }
            _ => (name, None),
        }
    }
    fn cut(name: &str) -> String {
        if name.len() <= MAX_BYTES {
            return name.into();
        }
        let (base, ext) = split(name);
        let budget = ext.map_or(MAX_BYTES, |e| MAX_BYTES - e.len() - 1);
        let mut kept = String::new();
        for c in base.chars() {
            if kept.len() + c.len_utf8() > budget {
                break;
            }
            kept.push(c);
        }
        if kept.is_empty() && ext.is_some() {
            kept = FALLBACK.into();
        }
        trimmed(&match ext {
            Some(e) => format!("{kept}.{e}"),
            None => kept,
        })
    }
    /// `name`, or "name 2.ext", "name 3.ext"… whichever `taken` says is free. `None` after `UNIQUE_TRIES`.
    pub fn unique(name: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
        if !taken(name) {
            return Some(name.into());
        }
        let (base, ext) = split(name);
        (2..=UNIQUE_TRIES + 1)
            .map(|n| match ext {
                Some(e) => format!("{base} {n}.{e}"),
                None => format!("{name} {n}"),
            })
            .find(|c| !taken(c))
    }
}

// MARK: The ledger at the receiver

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Asking,
    Receiving,
    Finishing,
    Done,
    Cancelled(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u32,
    /// `names::clean` of the offer's name.
    pub name: String,
    pub size: u64,
    pub written: u64,
    pub kept: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RecvAction {
    Send(Transfer),
    /// Make this file's staging file, new and empty.
    Open(u32),
    /// Write the part's bytes at the end of the staging file.
    Write(u32),
    /// Whole: check size and SHA-256, move it into place under a free name, report with `finished`.
    Finish(u32, String),
    /// Delete this transfer's staging file; what was kept stays.
    DeletePartials,
    Completed(Vec<String>),
    Stopped(String, bool),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Finish {
    Kept(String),
    Damaged,
    Failed(Reason),
}

/// One transfer as its receiver keeps it. Parts come in order, file after file; anything else ends it
/// `damaged`. Nothing is written before it is accepted or after it ends.
#[derive(Clone, Debug, PartialEq)]
pub struct Receiver {
    pub transfer: u32,
    pub place: String,
    pub files: Vec<Entry>,
    pub phase: Phase,
    pub current: usize,
    pub last_progress: f64,
}
impl Receiver {
    pub fn new(o: &Offer, place: String, now: f64) -> Self {
        Self {
            transfer: o.transfer,
            place,
            files: o
                .files
                .iter()
                .map(|f| Entry {
                    id: f.id,
                    name: names::clean(&f.name),
                    size: f.size,
                    written: 0,
                    kept: None,
                })
                .collect(),
            phase: Phase::Asking,
            current: 0,
            last_progress: now,
        }
    }
    pub fn is_over(&self) -> bool {
        matches!(self.phase, Phase::Done | Phase::Cancelled(_))
    }
    pub fn takes_parts(&self) -> bool {
        self.phase == Phase::Receiving
    }
    pub fn kept_names(&self) -> Vec<String> {
        self.files.iter().filter_map(|f| f.kept.clone()).collect()
    }
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().fold(0, |a, f| a.saturating_add(f.size))
    }
    pub fn accept(&mut self, now: f64) -> Vec<RecvAction> {
        if self.phase != Phase::Asking {
            return vec![];
        }
        self.phase = Phase::Receiving;
        self.last_progress = now;
        vec![
            RecvAction::Send(Transfer::accepted(self.transfer)),
            RecvAction::Open(self.files[0].id),
        ]
    }
    pub fn part(
        &mut self,
        id: u32,
        total: u64,
        offset: u64,
        count: usize,
        now: f64,
    ) -> Vec<RecvAction> {
        if self.phase != Phase::Receiving {
            return vec![];
        }
        let f = &self.files[self.current];
        if id != f.id
            || total != f.size
            || offset != f.written
            || count == 0
            || count > CHUNK_MAX
            || count as u64 > f.size - f.written
        {
            return self.stop(Reason::Damaged, true);
        }
        self.files[self.current].written += count as u64;
        self.last_progress = now;
        vec![
            RecvAction::Write(id),
            RecvAction::Send(Transfer::ack(self.transfer, id, offset + count as u64)),
        ]
    }
    pub fn end(&mut self, file: Option<u32>, sha256: Option<&str>, now: f64) -> Vec<RecvAction> {
        if self.phase != Phase::Receiving {
            return vec![];
        }
        let f = &self.files[self.current];
        match sha256 {
            Some(sha) if file == Some(f.id) && f.written == f.size && sha256_valid(sha) => {
                self.last_progress = now;
                self.phase = Phase::Finishing;
                vec![RecvAction::Finish(f.id, sha.into())]
            }
            _ => self.stop(Reason::Damaged, true),
        }
    }
    pub fn finished(&mut self, file: u32, result: Finish, now: f64) -> Vec<RecvAction> {
        if self.phase != Phase::Finishing || self.files[self.current].id != file {
            return vec![];
        }
        self.phase = Phase::Receiving;
        match result {
            Finish::Damaged => self.stop(Reason::Damaged, true),
            Finish::Failed(r) => self.stop(r, true),
            Finish::Kept(name) => {
                self.files[self.current].kept = Some(name);
                self.current += 1;
                self.last_progress = now;
                if self.current < self.files.len() {
                    return vec![RecvAction::Open(self.files[self.current].id)];
                }
                self.phase = Phase::Done;
                let names = self.kept_names();
                vec![
                    RecvAction::Send(Transfer::done(
                        self.transfer,
                        names.clone(),
                        self.place.clone(),
                    )),
                    RecvAction::Completed(names),
                ]
            }
        }
    }
    pub fn peer_cancelled(&mut self, reason: Option<&str>) -> Vec<RecvAction> {
        if self.is_over() {
            return vec![];
        }
        let why = reason.unwrap_or(Reason::Lost.wire()).to_string();
        self.phase = Phase::Cancelled(why.clone());
        vec![RecvAction::DeletePartials, RecvAction::Stopped(why, true)]
    }
    pub fn stop(&mut self, reason: Reason, tell_peer: bool) -> Vec<RecvAction> {
        if self.is_over() {
            return vec![];
        }
        self.phase = Phase::Cancelled(reason.wire().into());
        let mut out = vec![RecvAction::DeletePartials];
        if tell_peer {
            out.push(RecvAction::Send(Transfer::cancel(self.transfer, reason)));
        }
        out.push(RecvAction::Stopped(reason.wire().into(), false));
        out
    }
    pub fn tick(&mut self, now: f64) -> Vec<RecvAction> {
        match self.phase {
            Phase::Asking if now - self.last_progress >= ANSWER_WAIT => {
                self.stop(Reason::NoAnswer, true)
            }
            Phase::Receiving | Phase::Finishing if now - self.last_progress >= STALL_LIMIT => {
                self.stop(Reason::Stalled, true)
            }
            _ => vec![],
        }
    }
}

// MARK: The ledger at the sender

#[derive(Clone, Debug, PartialEq)]
pub enum SendAction {
    Send(Transfer),
    /// Read these bytes of this file and send them as one kind 34.
    Part(u32, u64, usize),
    /// All of this file went: send its `end` with the SHA-256 of what was read.
    End(u32),
    Completed,
    Stopped(String, bool),
}

/// One transfer as its sender keeps it: what went, what the receiver acknowledged, and what may go next
/// within the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Sender {
    pub transfer: u32,
    pub files: Vec<(u32, u64)>,
    pub phase: Phase,
    pub current: usize,
    pub sent_in_file: u64,
    pub sent_total: u64,
    pub acked_total: u64,
    pub offered_at: f64,
    pub last_progress: f64,
    starts: Vec<u64>,
}
impl Sender {
    pub fn new(transfer: u32, files: Vec<(u32, u64)>, now: f64) -> Self {
        let mut at = 0u64;
        let starts = files
            .iter()
            .map(|(_, size)| {
                let s = at;
                at = at.saturating_add(*size);
                s
            })
            .collect();
        Self {
            transfer,
            files,
            phase: Phase::Asking,
            current: 0,
            sent_in_file: 0,
            sent_total: 0,
            acked_total: 0,
            offered_at: now,
            last_progress: now,
            starts,
        }
    }
    pub fn is_over(&self) -> bool {
        matches!(self.phase, Phase::Done | Phase::Cancelled(_))
    }
    pub fn total_bytes(&self) -> u64 {
        self.files.iter().fold(0, |a, f| a.saturating_add(f.1))
    }
    pub fn in_flight(&self) -> u64 {
        self.sent_total - self.acked_total
    }
    pub fn answered(&mut self, t: &Transfer, now: f64) -> Vec<SendAction> {
        if self.phase != Phase::Asking {
            return vec![];
        }
        if t.accept == Some(true) {
            self.phase = if self.files.is_empty() {
                Phase::Finishing
            } else {
                Phase::Receiving
            };
            self.last_progress = now;
            return vec![];
        }
        let why = t
            .reason
            .clone()
            .unwrap_or_else(|| Reason::Declined.wire().into());
        self.phase = Phase::Cancelled(why.clone());
        vec![SendAction::Stopped(why, true)]
    }
    /// The next part within `window`, or the end of a file all of whose bytes went.
    pub fn next(&mut self, window: usize, chunk: usize) -> Option<SendAction> {
        if self.phase != Phase::Receiving || self.current >= self.files.len() {
            return None;
        }
        let (id, size) = self.files[self.current];
        if self.sent_in_file < size {
            let count = (chunk.max(1) as u64).min(size - self.sent_in_file) as usize;
            if self.in_flight() != 0 && self.in_flight() + count as u64 > window as u64 {
                return None;
            }
            let part = SendAction::Part(id, self.sent_in_file, count);
            self.sent_in_file += count as u64;
            self.sent_total += count as u64;
            return Some(part);
        }
        self.current += 1;
        self.sent_in_file = 0;
        if self.current == self.files.len() {
            self.phase = Phase::Finishing;
        }
        Some(SendAction::End(id))
    }
    pub fn acked(&mut self, file: Option<u32>, offset: Option<u64>, now: f64) -> Vec<SendAction> {
        if !matches!(self.phase, Phase::Receiving | Phase::Finishing) {
            return vec![];
        }
        let (Some(file), Some(offset)) = (file, offset) else {
            return self.stop(Reason::Damaged, true);
        };
        let Some(k) = self
            .files
            .iter()
            .position(|f| f.0 == file)
            .filter(|k| offset <= self.files[*k].1)
        else {
            return self.stop(Reason::Damaged, true);
        };
        let at = self.starts[k] + offset;
        if at < self.acked_total || at > self.sent_total {
            return self.stop(Reason::Damaged, true);
        }
        self.acked_total = at;
        self.last_progress = now;
        vec![]
    }
    pub fn done(&mut self, t: &Transfer) -> Vec<SendAction> {
        if self.is_over() {
            return vec![];
        }
        if self.phase != Phase::Finishing
            || self.acked_total != self.sent_total
            || self.sent_total != self.total_bytes()
            || t.kept.as_ref().map(Vec::len) != Some(self.files.len())
        {
            return self.stop(Reason::Damaged, true);
        }
        self.phase = Phase::Done;
        vec![SendAction::Completed]
    }
    pub fn peer_cancelled(&mut self, reason: Option<&str>) -> Vec<SendAction> {
        if self.is_over() {
            return vec![];
        }
        let why = reason.unwrap_or(Reason::Lost.wire()).to_string();
        self.phase = Phase::Cancelled(why.clone());
        vec![SendAction::Stopped(why, true)]
    }
    pub fn stop(&mut self, reason: Reason, tell_peer: bool) -> Vec<SendAction> {
        if self.is_over() {
            return vec![];
        }
        self.phase = Phase::Cancelled(reason.wire().into());
        let mut out = vec![];
        if tell_peer {
            out.push(SendAction::Send(Transfer::cancel(self.transfer, reason)));
        }
        out.push(SendAction::Stopped(reason.wire().into(), false));
        out
    }
    pub fn tick(&mut self, now: f64) -> Vec<SendAction> {
        match self.phase {
            Phase::Asking if now - self.offered_at >= ANSWER_WAIT => {
                self.stop(Reason::NoAnswer, true)
            }
            Phase::Receiving | Phase::Finishing if now - self.last_progress >= STALL_LIMIT => {
                self.stop(Reason::Stalled, true)
            }
            _ => vec![],
        }
    }
}

// MARK: Words

/// "12.3 MB", "512 KB", "1 byte": decimal, as Explorer's details and the Mac count.
pub fn size(bytes: u64) -> String {
    if bytes == 1 {
        return "1 byte".into();
    }
    if bytes < 1_000 {
        return format!("{bytes} bytes");
    }
    let b = bytes as f64;
    for (scale, unit) in [(1e12, "TB"), (1e9, "GB"), (1e6, "MB"), (1e3, "KB")] {
        if b >= scale {
            let v = b / scale;
            return if v < 10. {
                format!("{v:.1} {unit}")
            } else {
                format!("{} {unit}", v.round() as u64)
            };
        }
    }
    format!("{bytes} bytes")
}
pub fn count(n: usize) -> String {
    if n == 1 {
        "1 file".into()
    } else {
        format!("{n} files")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(id: u32, name: &str, size: u64) -> File {
        File {
            id,
            name: name.into(),
            size,
            kind: None,
        }
    }
    fn sha(byte: u8) -> String {
        sha256_text(&[byte; 32])
    }

    #[test]
    fn chunk_framing_matches_the_mac_layout() {
        let d = chunk::pack(7, 10, 4, b"abc");
        assert_eq!(&d[..4], &7u32.to_be_bytes());
        assert_eq!(&d[4..6], &[0, 0]);
        assert_eq!(&d[6..14], &10u64.to_be_bytes());
        assert_eq!(&d[14..22], &4u64.to_be_bytes());
        assert_eq!(&d[22..], b"abc");
        let p = chunk::unpack(&d).unwrap();
        assert_eq!((p.id, p.total, p.offset, p.bytes), (7, 10, 4, &b"abc"[..]));
        // A name, when one is given, is skipped.
        let mut named = d[..4].to_vec();
        named.extend_from_slice(&2u16.to_be_bytes());
        named.extend_from_slice(b"hi");
        named.extend_from_slice(&d[6..]);
        let p = chunk::unpack(&named).unwrap();
        assert_eq!((p.total, p.offset, p.bytes), (10, 4, &b"abc"[..]));
        assert!(chunk::unpack(&d[..21]).is_none());
        assert!(chunk::unpack(&[0, 0, 0, 1, 0xff, 0xff]).is_none());
    }

    #[test]
    fn transfer_json_round_trips_with_the_mac_field_names() {
        let t = Transfer::offer(
            9,
            vec![File {
                id: 1,
                name: "a.png".into(),
                size: 3,
                kind: Some("public.png".into()),
            }],
            true,
        );
        let v: serde_json::Value = serde_json::from_slice(&t.payload().unwrap()).unwrap();
        assert_eq!(
            v,
            serde_json::json!({"op":"offer","transfer":9,"asked":true,"files":[{"id":1,"name":"a.png","size":3,"type":"public.png"}]})
        );
        let parsed = Transfer::parse(br#"{"op":"done","transfer":9,"kept":["a.png"],"place":"Downloads \u203a Sill","droppedInto":"x","future":1}"#).unwrap();
        assert_eq!(parsed.known_op(), Some(Op::Done));
        assert_eq!(parsed.dropped_into.as_deref(), Some("x"));
        assert_eq!(
            Transfer::parse(br#"{"op":"someday"}"#).unwrap().known_op(),
            None
        );
        assert!(Transfer::parse(&vec![b' '; MAX_PAYLOAD + 1]).is_none());
        assert!(Transfer::refused(1, Reason::Locked).passes_locked());
        assert!(Transfer::cancel(1, Reason::Locked).passes_locked());
        assert!(!Transfer::accepted(1).passes_locked());
        assert!(!Transfer::ack(1, 1, 1).passes_locked());
        assert!(!Transfer::offer(1, vec![file(1, "a", 1)], false).passes_locked());
        for r in Reason::ALL {
            assert_eq!(Reason::parse(r.wire()), Some(r));
        }
    }

    #[test]
    fn offers_need_files_and_distinct_ids_and_never_wrap() {
        assert!(offer(&Transfer::offer(1, vec![], false)).is_none());
        assert!(
            offer(&Transfer::offer(
                1,
                vec![file(1, "a", 1), file(1, "b", 1)],
                false
            ))
            .is_none()
        );
        let o = offer(&Transfer::offer(
            1,
            vec![file(1, "a", u64::MAX), file(2, "b", 5)],
            false,
        ))
        .unwrap();
        assert_eq!(o.total, u64::MAX);
        assert_eq!(
            answer(&o, true, true, false, true, 0, 0, || None),
            Some(Reason::TooBig)
        );
    }

    #[test]
    fn answers_follow_the_mac_order_and_limits() {
        let one = offer(&Transfer::offer(1, vec![file(1, "a", 10)], false)).unwrap();
        let ok = |share, paired, locked, rate, mine, all| {
            answer(&one, share, paired, locked, rate, mine, all, || {
                Some(u64::MAX)
            })
        };
        assert_eq!(ok(false, false, true, false, 1, 9), Some(Reason::Off));
        assert_eq!(ok(true, false, true, true, 0, 0), Some(Reason::NotPaired));
        assert_eq!(ok(true, true, true, true, 0, 0), Some(Reason::Locked));
        assert_eq!(ok(true, true, false, false, 0, 0), Some(Reason::Rate));
        assert_eq!(ok(true, true, false, true, 1, 1), Some(Reason::Busy));
        assert_eq!(
            ok(true, true, false, true, 0, HOST_TRANSFERS),
            Some(Reason::Busy)
        );
        assert_eq!(ok(true, true, false, true, 0, 0), None);
        let many = offer(&Transfer::offer(
            1,
            (0..=MAX_FILES as u32).map(|i| file(i, "a", 1)).collect(),
            false,
        ))
        .unwrap();
        assert_eq!(
            answer(&many, true, true, false, true, 0, 0, || None),
            Some(Reason::TooMany)
        );
        assert_eq!(
            answer(&one, true, true, false, true, 0, 0, || Some(KEEP_FREE + 9)),
            Some(Reason::NoRoom)
        );
        assert_eq!(
            answer(&one, true, true, false, true, 0, 0, || Some(KEEP_FREE + 10)),
            None
        );
        let (taken, kept) = admits(&[], 5.);
        assert!(taken);
        let (taken, kept) = admits(&kept, 5.1);
        assert!(taken);
        let (taken, kept) = admits(&kept, 5.2);
        assert!(!taken);
        assert!(admits(&kept, 6.15).0);
    }

    #[test]
    fn the_lock_refuses_files_at_arrival_or_now() {
        assert!(!lock_refuses(Reading::Unlocked, Reading::Unlocked));
        assert!(lock_refuses(Reading::ScreenLocked, Reading::Unlocked));
        assert!(lock_refuses(Reading::Unlocked, Reading::OffConsole));
        assert!(lock_refuses(Reading::Unlocked, Reading::SecureDesktop));
    }

    #[test]
    fn picks_and_host_offers_follow_the_switch_pairing_lock_and_spacing() {
        assert_eq!(
            host_offers(false, true, false, true, false),
            Some(Reason::Off)
        );
        assert_eq!(
            host_offers(true, true, false, false, false),
            Some(Reason::Off)
        );
        assert_eq!(
            host_offers(true, false, false, true, false),
            Some(Reason::NotPaired)
        );
        assert_eq!(
            host_offers(true, true, true, true, false),
            Some(Reason::Locked)
        );
        assert_eq!(
            host_offers(true, true, false, true, true),
            Some(Reason::Busy)
        );
        assert_eq!(
            takes_pick(true, true, false, true, false, true, None, 0.),
            Some(Reason::Busy)
        );
        assert_eq!(
            takes_pick(true, true, false, true, false, false, Some(10.), 12.),
            Some(Reason::Rate)
        );
        assert_eq!(
            takes_pick(true, true, false, true, false, false, Some(10.), 15.),
            None
        );
    }

    #[test]
    fn names_are_one_safe_windows_component() {
        use names::clean;
        assert_eq!(clean("../../etc/passwd"), "File..-..-etc-passwd");
        assert_eq!(clean(".."), "File");
        assert_eq!(clean("."), "File");
        assert_eq!(
            clean("C:\\Windows\\System32\\evil.dll"),
            "C--Windows-System32-evil.dll"
        );
        assert_eq!(clean("\\\\server\\share\\x"), "--server-share-x");
        assert_eq!(clean("/abs/path.txt"), "-abs-path.txt");
        assert_eq!(clean("a<b>c\"d|e?f*g.txt"), "a-b-c-d-e-f-g.txt");
        assert_eq!(clean("report.pdf. . "), "report.pdf");
        assert_eq!(clean("  spaced  "), "spaced");
        assert_eq!(clean(""), "File");
        assert_eq!(clean("\u{202e}gnp.exe"), "gnp.exe");
        assert_eq!(clean("a\u{200b}b\nc\u{2028}d.txt"), "abcd.txt");
        assert_eq!(clean(".bashrc"), "File.bashrc");
        assert_eq!(clean("photo.jpg"), "photo.jpg");
        for reserved in [
            "CON",
            "con.txt",
            "Nul",
            "aux.tar.gz",
            "COM1",
            "lpt9.log",
            "COM\u{b9}.txt",
            "CONIN$",
            "PRN .txt",
        ] {
            let c = clean(reserved);
            assert!(!names::reserved(&c), "{reserved} -> {c}");
            assert_eq!(clean(&c), c);
        }
        assert_eq!(clean("CON.txt"), "CON_.txt");
        assert_eq!(clean("nul"), "nul_");
        assert!(!names::reserved("CONSOLE.txt"));
        assert!(!names::reserved("COM10"));
        assert!(!names::reserved("COMA"));
    }

    #[test]
    fn long_names_keep_their_extension_and_clean_is_idempotent() {
        let long = format!("{}.jpeg", "é".repeat(300));
        let c = names::clean(&long);
        assert!(c.len() <= names::MAX_BYTES);
        assert!(c.ends_with(".jpeg"));
        assert_eq!(names::clean(&c), c);
        let no_ext = "x".repeat(400);
        assert_eq!(names::clean(&no_ext).len(), names::MAX_BYTES);
        let huge_ext = format!("a.{}", "b".repeat(300));
        assert_eq!(names::clean(&huge_ext).len(), names::MAX_BYTES);
    }

    #[test]
    fn collisions_get_numbers_and_stay_apart() {
        let taken = std::collections::HashSet::from([
            "a.pdf".to_string(),
            "a 2.pdf".to_string(),
            "notes".to_string(),
        ]);
        let is = |n: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(n));
        assert_eq!(names::unique("b.pdf", is).as_deref(), Some("b.pdf"));
        assert_eq!(names::unique("A.PDF", is).as_deref(), Some("A 3.PDF"));
        assert_eq!(names::unique("notes", is).as_deref(), Some("notes 2"));
        assert_eq!(names::unique("x", |_| true), None);
    }

    fn receiving(sizes: &[u64]) -> Receiver {
        let files = sizes
            .iter()
            .enumerate()
            .map(|(i, s)| file(i as u32 + 1, "f.bin", *s))
            .collect();
        let o = offer(&Transfer::offer(5, files, false)).unwrap();
        let mut r = Receiver::new(&o, "Downloads \u{203a} Sill".into(), 0.);
        assert_eq!(
            r.accept(0.),
            vec![RecvAction::Send(Transfer::accepted(5)), RecvAction::Open(1)]
        );
        r
    }

    #[test]
    fn a_receiver_takes_parts_in_order_and_finishes_every_file() {
        let mut r = receiving(&[5, 0]);
        assert_eq!(
            r.part(1, 5, 0, 3, 1.),
            vec![
                RecvAction::Write(1),
                RecvAction::Send(Transfer::ack(5, 1, 3))
            ]
        );
        assert_eq!(
            r.part(1, 5, 3, 2, 1.),
            vec![
                RecvAction::Write(1),
                RecvAction::Send(Transfer::ack(5, 1, 5))
            ]
        );
        assert_eq!(
            r.end(Some(1), Some(&sha(1)), 2.),
            vec![RecvAction::Finish(1, sha(1))]
        );
        // Nothing is taken while the file is being checked and moved.
        assert!(r.part(2, 0, 0, 1, 2.).is_empty());
        assert_eq!(
            r.finished(1, Finish::Kept("f.bin".into()), 2.),
            vec![RecvAction::Open(2)]
        );
        assert_eq!(
            r.end(Some(2), Some(&sha(2)), 3.),
            vec![RecvAction::Finish(2, sha(2))]
        );
        let out = r.finished(2, Finish::Kept("f 2.bin".into()), 3.);
        assert_eq!(
            out[0],
            RecvAction::Send(Transfer::done(
                5,
                vec!["f.bin".into(), "f 2.bin".into()],
                "Downloads \u{203a} Sill".into()
            ))
        );
        assert!(r.is_over());
    }

    #[test]
    fn a_receiver_ends_damaged_on_any_out_of_order_or_oversized_part() {
        for (id, total, offset, count) in [
            (2, 5, 0, 1),
            (1, 6, 0, 1),
            (1, 5, 1, 1),
            (1, 5, 0, 0),
            (1, 5, 0, 6),
            (1, 5, 0, CHUNK_MAX + 1),
        ] {
            let mut r = receiving(&[5]);
            let out = r.part(id, total, offset, count, 1.);
            assert_eq!(
                out[0],
                RecvAction::DeletePartials,
                "{id} {total} {offset} {count}"
            );
            assert_eq!(
                out[1],
                RecvAction::Send(Transfer::cancel(5, Reason::Damaged))
            );
        }
        let mut r = receiving(&[5]);
        r.part(1, 5, 0, 4, 1.);
        assert_eq!(
            r.end(Some(1), Some(&sha(1)), 1.)[0],
            RecvAction::DeletePartials
        );
        let mut r = receiving(&[1]);
        r.part(1, 1, 0, 1, 1.);
        assert_eq!(
            r.end(Some(1), Some("short"), 1.)[0],
            RecvAction::DeletePartials
        );
    }

    #[test]
    fn cancel_mid_transfer_deletes_the_partial_and_keeps_what_was_kept() {
        let mut r = receiving(&[1, 9]);
        r.part(1, 1, 0, 1, 1.);
        r.end(Some(1), Some(&sha(1)), 1.);
        r.finished(1, Finish::Kept("one".into()), 1.);
        r.part(2, 9, 0, 4, 1.);
        assert_eq!(
            r.peer_cancelled(Some("cancelled")),
            vec![
                RecvAction::DeletePartials,
                RecvAction::Stopped("cancelled".into(), true)
            ]
        );
        assert_eq!(r.kept_names(), vec!["one".to_string()]);
        assert!(r.part(2, 9, 4, 1, 2.).is_empty());
        assert!(r.stop(Reason::Locked, true).is_empty());
        let mut r = receiving(&[9]);
        assert_eq!(
            r.stop(Reason::Locked, true),
            vec![
                RecvAction::DeletePartials,
                RecvAction::Send(Transfer::cancel(5, Reason::Locked)),
                RecvAction::Stopped("locked".into(), false)
            ]
        );
        let mut r = receiving(&[9]);
        assert!(r.tick(STALL_LIMIT - 0.1).is_empty());
        assert_eq!(
            r.tick(STALL_LIMIT)[1],
            RecvAction::Send(Transfer::cancel(5, Reason::Stalled))
        );
    }

    #[test]
    fn a_sender_keeps_within_its_window_and_checks_acks() {
        let mut s = Sender::new(3, vec![(1, 10), (2, 0)], 0.);
        assert!(s.next(4, 4).is_none());
        s.answered(&Transfer::accepted(3), 0.);
        assert_eq!(s.next(4, 4), Some(SendAction::Part(1, 0, 4)));
        assert_eq!(s.next(4, 4), None);
        assert!(s.acked(Some(1), Some(4), 1.).is_empty());
        assert_eq!(s.next(4, 4), Some(SendAction::Part(1, 4, 4)));
        s.acked(Some(1), Some(8), 1.);
        assert_eq!(s.next(4, 4), Some(SendAction::Part(1, 8, 2)));
        // A file's end is not held by the window; the next file's first part would be.
        assert_eq!(s.next(4, 4), Some(SendAction::End(1)));
        assert_eq!(s.next(4, 4), Some(SendAction::End(2)));
        s.acked(Some(1), Some(10), 1.);
        assert_eq!(s.next(4, 4), None);
        assert_eq!(
            s.done(&Transfer::done(3, vec!["a".into(), "b".into()], "x".into())),
            vec![SendAction::Completed]
        );
        let mut s = Sender::new(3, vec![(1, 10)], 0.);
        s.answered(&Transfer::accepted(3), 0.);
        s.next(64, 4);
        assert_eq!(
            s.acked(Some(1), Some(5), 1.)[0],
            SendAction::Send(Transfer::cancel(3, Reason::Damaged))
        );
        let mut s = Sender::new(3, vec![(1, 10)], 0.);
        assert_eq!(
            s.answered(&Transfer::refused(3, Reason::Off), 0.),
            vec![SendAction::Stopped("off".into(), true)]
        );
        let mut s = Sender::new(3, vec![(1, 10)], 0.);
        assert_eq!(
            s.tick(ANSWER_WAIT)[0],
            SendAction::Send(Transfer::cancel(3, Reason::NoAnswer))
        );
    }

    #[test]
    fn sizes_read_as_the_mac_writes_them() {
        assert_eq!(size(1), "1 byte");
        assert_eq!(size(999), "999 bytes");
        assert_eq!(size(12_300_000), "12 MB");
        assert_eq!(size(2_000_000), "2.0 MB");
        assert_eq!(count(1), "1 file");
        assert_eq!(count(3), "3 files");
    }
}
