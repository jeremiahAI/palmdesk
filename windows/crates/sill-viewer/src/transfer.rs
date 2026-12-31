//! Files to and from the host in the stream window: Send Files (the picker or a drop on the stream) and Get
//! Files (the host shows its own Open dialog and offers what was chosen back).
//!
//! The wire and the ledgers are `sill_core::files`, the host's own (the Mac's StreamProtocol `Files.swift`
//! and `FilePolicy.swift`, byte for byte), so this module only reads and writes: it offers this PC's files,
//! sends their parts within the host's acknowledgement window, and keeps what the host sends in Downloads,
//! staged until whole and checked, moved under a free name, never over another file. Its words are the Mac
//! viewer's (`ViewerFiles.swift`, `FilesCopy+Device.swift`), with "PC" where the Mac says "Mac". Each step
//! gives back the messages to send (`take`), and `state` says what the menu and the chip show.
use sha2::{Digest, Sha256};
use sill_core::files::{self, Finish, Phase, Reason, RecvAction, SendAction, Transfer};
use sill_core::wire::Message;
use std::{
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

/// This device's word for itself in the host's reasons ("Sill couldn't read … on this PC").
const DEVICE: &str = "PC";
/// What `done` tells the host, which its Activity shows ("Saved in Downloads on ‹PC›").
pub const PLACE: &str = "Downloads";
/// How long a pick's answer may take beyond the Open dialog's own time: the crossing, the reading of sizes.
const PICK_SLACK: f64 = 30.;
/// How long a transfer's end stays on the chip.
pub const RESULT_LIFETIME: f64 = 6.;
const PARTIAL_PREFIX: &str = ".sill-viewer-";
const PARTIAL_SUFFIX: &str = ".partial";

// MARK: What the menu shows

/// Whether Send Files (or Get Files) shows, and why it is disabled (FilePolicy.Offering).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Offering {
    Hidden,
    Older,
    Off,
    NotPaired,
    Busy,
    Yes,
}
impl Offering {
    pub fn shown(self) -> bool {
        self != Self::Hidden
    }
    pub fn enabled(self) -> bool {
        self == Self::Yes
    }
}

/// What the host's last window list and kind 16 said about files.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HostFiles {
    /// The window list's `files`: none from a host before files, 0 off, 1 takes, 2 also gives.
    pub level: Option<u32>,
    /// The window list carries `hostVersion`: a host without `files` is then an older one.
    pub versioned: bool,
    pub locked: bool,
    /// Kind 16's `sessionPaired`; none before one came.
    pub paired: Option<bool>,
}
impl HostFiles {
    /// Send Files to ‹host›… (FilePolicy.deviceOffers).
    pub fn offers(&self, sending: bool) -> Offering {
        if self.locked {
            return Offering::Hidden;
        }
        let Some(level) = self.level else {
            return if self.versioned {
                Offering::Older
            } else {
                Offering::Hidden
            };
        };
        if level < files::TAKES {
            return Offering::Off;
        }
        if self.paired != Some(true) {
            return Offering::NotPaired;
        }
        if sending {
            Offering::Busy
        } else {
            Offering::Yes
        }
    }
    /// Get Files from ‹host›… (FilePolicy.deviceGets): hidden unless the host gives files.
    pub fn gets(&self, receiving: bool) -> Offering {
        if self.locked || self.level.is_none_or(|l| l < files::GIVES) {
            return Offering::Hidden;
        }
        if self.paired != Some(true) {
            return Offering::NotPaired;
        }
        if receiving {
            Offering::Busy
        } else {
            Offering::Yes
        }
    }
}

/// Why Send Files is disabled, in the words a drop on the stream shows; none while it may.
pub fn unavailable(offering: Offering, host: &str) -> Option<String> {
    match offering {
        Offering::Yes => None,
        Offering::Hidden | Offering::Off => Some(format!(
            "{host} doesn\u{2019}t take files now. Turn on Share files with devices in Palmstation\u{2019}s Settings there."
        )),
        Offering::Older => Some(format!("To send files, update Palmstation on {host}.")),
        Offering::NotPaired => Some(format!(
            "Files go only between paired devices. Pair this {DEVICE} with {host} to send files."
        )),
        Offering::Busy => Some(reason_line(Reason::Busy.wire(), host, None, None)),
    }
}

// MARK: The chip

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Cancel,
    Decline,
    Save,
    ShowInFolder,
}
impl Button {
    pub fn label(self) -> &'static str {
        match self {
            Self::Cancel => "Cancel",
            Self::Decline => "Decline",
            Self::Save => "Save",
            Self::ShowInFolder => "Show in folder",
        }
    }
}

/// The chip under the toolbar that follows a transfer either way.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    /// Which transfer it is about: a new one replaces the chip rather than animating into it.
    pub id: u64,
    pub title: String,
    pub detail: Option<String>,
    /// The bar's share while bytes move.
    pub fraction: Option<f64>,
    /// Waiting for the host (its answer, its Open dialog).
    pub waiting: bool,
    /// The warning triangle.
    pub warns: bool,
    /// Over and kept (the check).
    pub done: bool,
    pub buttons: Vec<Button>,
    /// What Show in folder selects.
    pub kept: Vec<PathBuf>,
}
impl Chip {
    /// Still running: it stays until it ends, where an end goes after `RESULT_LIFETIME`.
    pub fn running(&self) -> bool {
        self.buttons.contains(&Button::Cancel) || self.buttons.contains(&Button::Save)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct State {
    pub send: Offering,
    pub get: Offering,
    pub chip: Option<Chip>,
}

/// "“a.pdf”", or "3 files".
pub fn what(names: &[String]) -> String {
    if names.len() == 1 {
        format!("\u{201c}{}\u{201d}", names[0])
    } else {
        files::count(names.len())
    }
}
/// "42%", rounded down: 100% only once the host has every byte.
pub fn percent(fraction: f64) -> String {
    let f = if fraction.is_finite() {
        fraction.clamp(0., 1.)
    } else {
        0.
    };
    format!("{}%", (f * 100.).floor() as u32)
}
/// A name or a place from the host, as one line: no control characters, at most `limit` characters.
fn label(s: &str, limit: usize) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(limit)
        .collect::<String>()
        .trim()
        .to_string()
}
/// The reasons both ends share, in the device's words (FilesCopy.reasonLine).
pub fn reason_line(reason: &str, host: &str, name: Option<&str>, message: Option<&str>) -> String {
    let quoted = |n: &str| format!("\u{201c}{n}\u{201d}");
    match Reason::parse(reason) {
        Some(Reason::Off) => format!("{host} doesn\u{2019}t take files now."),
        Some(Reason::NotPaired) => "Files go only between paired devices.".into(),
        Some(Reason::Locked) => format!("{host} is locked. Unlock it to send files."),
        Some(Reason::Busy) => {
            format!("Another transfer with {host} is still going. Try again when it\u{2019}s done.")
        }
        Some(Reason::TooMany) => format!(
            "That\u{2019}s more than {} files. Send fewer at a time.",
            files::MAX_FILES
        ),
        Some(Reason::TooBig) => format!(
            "That\u{2019}s more than {} GB. Send less at a time.",
            files::MAX_BYTES / 1_000_000_000
        ),
        Some(Reason::NoRoom) => {
            format!("There isn\u{2019}t enough room on {host} for these files.")
        }
        Some(Reason::Rate) => "Too many at once. Try again in a moment.".into(),
        Some(Reason::Declined) => format!("{DEVICE} declined the files."),
        Some(Reason::NoAnswer) => format!("Nobody answered on {DEVICE}."),
        Some(Reason::Stalled) => "The transfer stopped moving. Send it again.".into(),
        Some(Reason::Damaged) => format!(
            "{} didn\u{2019}t arrive whole. Send it again.",
            name.map_or("The file".into(), quoted)
        ),
        Some(Reason::Lost) => format!("The connection to {host} ended. Send it again."),
        Some(Reason::CantSave) => format!(
            "{host} couldn\u{2019}t save {}.",
            name.map_or("the files".into(), quoted)
        ),
        Some(Reason::CantRead) => format!(
            "Palmstation couldn\u{2019}t read {} on this {DEVICE}.",
            name.map_or("the file".into(), quoted)
        ),
        Some(Reason::NothingChosen) => format!("No files were chosen on {host}."),
        Some(Reason::Background) => {
            "Sending stopped when Palmstation left the screen. Send it again.".into()
        }
        Some(Reason::Cancelled) => "The transfer was stopped.".into(),
        None => {
            let own = label(message.unwrap_or(""), 200);
            if own.is_empty() {
                format!("{host} couldn\u{2019}t take the files.")
            } else {
                own
            }
        }
    }
}
/// The reason a transfer of this PC's files that never went on the wire: a folder.
const FOLDER: &str = "folder";
fn sent_stopped(
    reason: &str,
    by_peer: bool,
    name: Option<&str>,
    message: Option<&str>,
    host: &str,
) -> String {
    if reason == FOLDER {
        let what = name.map_or("That".into(), |n| format!("\u{201c}{n}\u{201d}"));
        return format!("{what} is a folder. Palmstation sends files, not folders.");
    }
    if reason == Reason::Cancelled.wire() {
        return if by_peer {
            format!("{host} stopped the transfer.")
        } else {
            "Sending stopped.".into()
        };
    }
    reason_line(reason, host, name, message)
}
fn received_stopped(
    reason: &str,
    by_peer: bool,
    names: &[String],
    message: Option<&str>,
    host: &str,
) -> String {
    let file = if names.is_empty() {
        "the files".to_string()
    } else {
        what(names)
    };
    match Reason::parse(reason) {
        Some(Reason::Cancelled) => {
            if by_peer {
                format!("{host} stopped the transfer.")
            } else {
                "Receiving stopped.".into()
            }
        }
        Some(Reason::NoRoom) if !by_peer => {
            format!("There isn\u{2019}t enough room on this {DEVICE} for {file}.")
        }
        Some(Reason::CantSave) if !by_peer => {
            format!("Palmstation couldn\u{2019}t save {file} on this {DEVICE}.")
        }
        Some(Reason::Lost) => format!("The connection to {host} ended before {file} came."),
        Some(Reason::Stalled) => format!("The transfer from {host} stopped moving."),
        Some(Reason::Damaged) => format!("{file} didn\u{2019}t arrive whole."),
        Some(Reason::Locked) => format!("{host} locked, so the transfer stopped."),
        Some(Reason::Off) => format!("{host} doesn\u{2019}t share files now."),
        _ => reason_line(reason, host, None, message),
    }
}

// MARK: Where files go

/// Downloads, or a test's own folder (`SILL_TEST_DOWNLOADS`: a headless run never writes into the person's).
pub fn downloads() -> PathBuf {
    if let Some(dir) = std::env::var_os("SILL_TEST_DOWNLOADS").filter(|d| !d.is_empty()) {
        return dir.into();
    }
    #[cfg(windows)]
    if let Some(p) = known_downloads() {
        return p;
    }
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Downloads")
}
#[cfg(windows)]
fn known_downloads() -> Option<PathBuf> {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Downloads, KF_FLAG_DEFAULT, SHGetKnownFolderPath};
    unsafe {
        let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
        let path = p.to_string().ok().map(PathBuf::from);
        CoTaskMemFree(Some(p.0 as _));
        path
    }
}

/// A file on its way in: `.sill-viewer-<transfer>-<file>.partial` in Downloads, hashed as written.
struct Staging {
    path: PathBuf,
    file: File,
    hash: Sha256,
    written: u64,
}
fn open_staging(folder: &Path, transfer: u32, file: u32) -> std::io::Result<Staging> {
    std::fs::create_dir_all(folder)?;
    sweep_partials(folder);
    let path = folder.join(format!(
        "{PARTIAL_PREFIX}{transfer:08x}-{file:08x}{PARTIAL_SUFFIX}"
    ));
    let _ = std::fs::remove_file(&path);
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    Ok(Staging {
        path,
        file,
        hash: Sha256::new(),
        written: 0,
    })
}
/// A partial no transfer has written to for this long is a crashed or killed viewer's: a live one writes
/// at least every `STALL_LIMIT` or stops `stalled`, in this window or another.
const PARTIAL_STALE: std::time::Duration = std::time::Duration::from_secs(600);
/// Leftover partials in Downloads go, only stale ones, so another stream's live transfer keeps its file.
fn sweep_partials(folder: &Path) {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(PARTIAL_PREFIX) || !name.ends_with(PARTIAL_SUFFIX) {
            continue;
        }
        let stale = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > PARTIAL_STALE);
        if stale {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}
/// Checks a whole file and moves it into place under a free name, never over another file.
fn keep(s: Staging, size: u64, sha256: &str, name: &str, folder: &Path) -> Finish {
    keep_with(s, size, sha256, name, folder, |a, b| std::fs::hard_link(a, b))
}
fn keep_with(
    s: Staging,
    size: u64,
    sha256: &str,
    name: &str,
    folder: &Path,
    link: fn(&Path, &Path) -> std::io::Result<()>,
) -> Finish {
    let Staging {
        path,
        mut file,
        hash,
        written,
    } = s;
    let whole =
        file.flush().is_ok() && written == size && file.metadata().is_ok_and(|m| m.len() == size);
    if !whole || files::sha256_text(&hash.finalize()) != sha256 {
        drop(file);
        let _ = std::fs::remove_file(&path);
        return Finish::Damaged;
    }
    let _ = file.sync_all();
    drop(file);
    mark_from_another_computer(&path);
    for _ in 0..8 {
        let Some(free) = files::names::unique(name, |n| folder.join(n).exists()) else {
            break;
        };
        match place(&path, &folder.join(&free), link) {
            Ok(()) => {
                let _ = std::fs::remove_file(&path);
                return Finish::Kept(free);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                tracing::warn!("files: could not move a received file into place: {e}");
                break;
            }
        }
    }
    let _ = std::fs::remove_file(&path);
    Finish::Failed(Reason::CantSave)
}
/// Puts the staged file at `to`, failing `AlreadyExists` where the name is taken, so nothing is ever replaced:
/// a hard link, or where the volume has none (FAT32, exFAT, some shares) a move that never replaces.
fn place(
    from: &Path,
    to: &Path,
    link: fn(&Path, &Path) -> std::io::Result<()>,
) -> std::io::Result<()> {
    match link(from, to) {
        Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => {
            tracing::info!("files: no hard link here ({e}), moving instead");
            move_without_replacing(from, to)
        }
        result => result,
    }
}
#[cfg(windows)]
fn move_without_replacing(from: &Path, to: &Path) -> std::io::Result<()> {
    use windows::Win32::Storage::FileSystem::{MOVE_FILE_FLAGS, MoveFileExW};
    let from = windows::core::HSTRING::from(from.as_os_str());
    let to = windows::core::HSTRING::from(to.as_os_str());
    // Without MOVEFILE_REPLACE_EXISTING the move fails where `to` exists.
    unsafe { MoveFileExW(&from, &to, MOVE_FILE_FLAGS(0)) }
        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0 & 0xffff))
}
#[cfg(not(windows))]
fn move_without_replacing(from: &Path, to: &Path) -> std::io::Result<()> {
    if to.exists() {
        return Err(std::io::ErrorKind::AlreadyExists.into());
    }
    std::fs::rename(from, to)
}
/// The Mark of the Web, so Windows treats a file from a host as it treats a download.
fn mark_from_another_computer(path: &Path) {
    #[cfg(windows)]
    {
        let mut stream = path.as_os_str().to_owned();
        stream.push(":Zone.Identifier");
        let _ = std::fs::write(stream, b"[ZoneTransfer]\r\nZoneId=3\r\n");
    }
    #[cfg(not(windows))]
    let _ = path;
}

// MARK: The transfers

struct Out {
    tx: files::Sender,
    paths: Vec<(u32, PathBuf)>,
    names: Vec<String>,
    reading: Option<(u32, File)>,
    hash: Sha256,
    serial: u64,
}
struct In {
    rx: files::Receiver,
    names: Vec<String>,
    staging: Option<Staging>,
    serial: u64,
}
struct Pick {
    transfer: u32,
    at: f64,
    serial: u64,
}

/// One session's transfers: at most one each way, and this device's pick.
pub struct Transfers {
    folder: PathBuf,
    host: String,
    files: HostFiles,
    out: Option<Out>,
    inn: Option<In>,
    pick: Option<Pick>,
    /// The chip of the transfer that ended last, until another starts.
    ended: Option<Chip>,
    serial: u64,
    next_transfer: u32,
    outbox: Vec<Message>,
}
impl Transfers {
    pub fn new(folder: PathBuf) -> Self {
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.subsec_nanos() ^ d.as_secs() as u32);
        Self {
            folder,
            host: "the host".into(),
            files: HostFiles::default(),
            out: None,
            inn: None,
            pick: None,
            ended: None,
            serial: 0,
            next_transfer: seed.max(1),
            outbox: vec![],
        }
    }
    pub fn host_name(&mut self, name: &str) {
        let name = label(name, 120);
        if !name.is_empty() {
            self.host = name;
        }
    }
    /// The window list's `files`, `hostVersion` and `locked`.
    pub fn catalog(&mut self, catalog: &serde_json::Value) {
        self.files.level = catalog["files"]
            .as_u64()
            .map(|l| l.min(u32::MAX as u64) as u32);
        self.files.versioned = catalog["hostVersion"].is_string();
        self.files.locked = catalog["locked"].as_bool().unwrap_or(false);
    }
    /// Kind 16's `sessionPaired`.
    pub fn settings(&mut self, settings: &serde_json::Value) {
        if let Some(p) = settings["sessionPaired"].as_bool() {
            self.files.paired = Some(p);
        }
    }
    /// What goes to the host now, in order.
    pub fn take(&mut self) -> Vec<Message> {
        std::mem::take(&mut self.outbox)
    }
    pub fn busy(&self) -> bool {
        self.out.is_some() || self.inn.is_some() || self.pick.is_some()
    }
    fn transfer_id(&mut self) -> u32 {
        self.next_transfer = self.next_transfer.wrapping_add(1).max(1);
        self.next_transfer
    }
    fn push(&mut self, t: &Transfer) {
        if let Some(p) = t.payload() {
            self.outbox.push(Message::new(files::FILE_TRANSFER, p));
        }
    }

    // MARK: This PC's files

    /// Send Files: the picker's or a drop's paths. Folders and unreadable files stop it before anything goes.
    pub fn send(&mut self, paths: Vec<PathBuf>, now: f64) {
        if !self.files.offers(self.out.is_some()).enabled() || paths.is_empty() {
            return;
        }
        self.serial += 1;
        let serial = self.serial;
        let name_of = |p: &Path| {
            files::names::clean(
                &p.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        };
        let names: Vec<String> = paths.iter().map(|p| name_of(p)).collect();
        let mut sizes = vec![];
        for p in &paths {
            match std::fs::metadata(p) {
                Ok(m) if m.is_dir() => return self.refused_here(FOLDER, Some(name_of(p)), serial),
                Ok(m) if m.is_file() && File::open(p).is_ok() => sizes.push(m.len()),
                _ => return self.refused_here(Reason::CantRead.wire(), Some(name_of(p)), serial),
            }
        }
        let total = sizes.iter().fold(0u64, |a, s| a.saturating_add(*s));
        if paths.len() > files::MAX_FILES {
            return self.refused_here(Reason::TooMany.wire(), None, serial);
        }
        if total > files::MAX_BYTES {
            return self.refused_here(Reason::TooBig.wire(), None, serial);
        }
        let transfer = self.transfer_id();
        let list: Vec<files::File> = names
            .iter()
            .zip(&sizes)
            .enumerate()
            .map(|(k, (name, size))| files::File {
                id: k as u32 + 1,
                name: name.clone(),
                size: *size,
                kind: None,
            })
            .collect();
        let offer = Transfer::offer(transfer, list.clone(), false);
        if offer.payload().is_none() {
            return self.refused_here(Reason::TooMany.wire(), None, serial);
        }
        tracing::info!(
            "files: offering {} ({}) to the host",
            files::count(list.len()),
            files::size(total)
        );
        self.ended = None;
        self.push(&offer);
        self.out = Some(Out {
            tx: files::Sender::new(transfer, list.iter().map(|f| (f.id, f.size)).collect(), now),
            paths: list.iter().map(|f| f.id).zip(paths).collect(),
            names,
            reading: None,
            hash: Sha256::new(),
            serial,
        });
    }
    fn refused_here(&mut self, reason: &str, name: Option<String>, serial: u64) {
        tracing::info!("files: nothing sent ({reason})");
        self.ended = Some(Chip {
            id: serial,
            title: sent_stopped(reason, false, name.as_deref(), None, &self.host),
            detail: None,
            fraction: None,
            waiting: false,
            warns: true,
            done: false,
            buttons: vec![],
            kept: vec![],
        });
    }
    /// Parts within the window, and each file's end.
    fn pump(&mut self) {
        loop {
            let Some(o) = self.out.as_mut() else { return };
            let Some(action) = o.tx.next(files::SEND_WINDOW, files::CHUNK_BYTES) else {
                return;
            };
            match action {
                SendAction::Part(file, offset, count) => {
                    let Some(bytes) = read_part(o, file, offset, count) else {
                        let actions = o.tx.stop(Reason::CantRead, true);
                        return self.sent(actions, None, None);
                    };
                    let total = o.tx.files.iter().find(|f| f.0 == file).map_or(0, |f| f.1);
                    self.outbox.push(Message::new(
                        files::FILE_CHUNK,
                        files::chunk::pack(file, total, offset, &bytes),
                    ));
                }
                SendAction::End(file) => {
                    let digest = std::mem::take(&mut o.hash).finalize();
                    o.reading = None;
                    let t = Transfer::end(o.tx.transfer, file, files::sha256_text(&digest));
                    self.push(&t);
                }
                _ => return,
            }
        }
    }
    fn sent(&mut self, actions: Vec<SendAction>, place: Option<String>, message: Option<String>) {
        for a in actions {
            match a {
                SendAction::Send(t) => self.push(&t),
                SendAction::Part(..) | SendAction::End(_) => {}
                SendAction::Completed => {
                    let Some(o) = self.out.take() else { return };
                    tracing::info!(
                        "files: sent {} ({})",
                        files::count(o.names.len()),
                        files::size(o.tx.total_bytes())
                    );
                    let place = label(place.as_deref().unwrap_or(""), 120);
                    let place = if place.is_empty() {
                        "Downloads".to_string()
                    } else {
                        place
                    };
                    let n = o.names.len();
                    self.ended = Some(Chip {
                        id: o.serial,
                        title: if n == 1 {
                            format!("Saved in {place} on {}.", self.host)
                        } else {
                            format!("Saved {n} files in {place} on {}.", self.host)
                        },
                        detail: None,
                        fraction: None,
                        waiting: false,
                        warns: false,
                        done: true,
                        buttons: vec![],
                        kept: vec![],
                    });
                }
                SendAction::Stopped(reason, by_peer) => {
                    let Some(o) = self.out.take() else { return };
                    tracing::info!("files: sending stopped ({reason})");
                    let own_cancel = reason == Reason::Cancelled.wire() && !by_peer;
                    self.ended = Some(Chip {
                        id: o.serial,
                        title: sent_stopped(&reason, by_peer, None, message.as_deref(), &self.host),
                        detail: None,
                        fraction: None,
                        waiting: false,
                        warns: !own_cancel,
                        done: false,
                        buttons: vec![],
                        kept: vec![],
                    });
                }
            }
        }
    }

    // MARK: The host's files

    /// Get Files: the host shows its Open dialog and offers what was chosen.
    pub fn get(&mut self, now: f64) {
        if !self
            .files
            .gets(self.inn.is_some() || self.pick.is_some())
            .enabled()
        {
            return;
        }
        let transfer = self.transfer_id();
        self.serial += 1;
        self.ended = None;
        self.pick = Some(Pick {
            transfer,
            at: now,
            serial: self.serial,
        });
        tracing::info!("files: asking the host for files");
        self.push(&Transfer::pick(transfer));
    }
    fn end_pick(&mut self, reason: &str, by_peer: bool, tell_peer: bool, message: Option<&str>) {
        let Some(p) = self.pick.take() else { return };
        if tell_peer && let Some(r) = Reason::parse(reason) {
            self.push(&Transfer::cancel(p.transfer, r));
        }
        let own_cancel = reason == Reason::Cancelled.wire() && !by_peer;
        self.ended = Some(Chip {
            id: p.serial,
            title: received_stopped(reason, by_peer, &[], message, &self.host),
            detail: None,
            fraction: None,
            waiting: false,
            warns: !own_cancel,
            done: false,
            buttons: vec![],
            kept: vec![],
        });
    }
    fn offered(&mut self, t: &Transfer, now: f64) {
        let Some(o) = files::offer(t) else { return };
        if self.inn.is_some() {
            return self.push(&Transfer::refused(o.transfer, Reason::Busy));
        }
        if o.files.len() > files::MAX_FILES {
            return self.push(&Transfer::refused(o.transfer, Reason::TooMany));
        }
        if o.total > files::MAX_BYTES {
            return self.push(&Transfer::refused(o.transfer, Reason::TooBig));
        }
        let asked = t.asked == Some(true)
            && self.pick.as_ref().is_some_and(|p| {
                p.transfer == o.transfer && now - p.at <= files::PANEL_LIMIT + PICK_SLACK
            });
        let serial = if asked {
            self.pick.take().map_or(0, |p| p.serial)
        } else {
            self.serial += 1;
            self.serial
        };
        self.ended = None;
        let rx = files::Receiver::new(&o, PLACE.into(), now);
        let names = rx.files.iter().map(|f| f.name.clone()).collect();
        tracing::info!(
            "files: the host offers {} ({}){}",
            files::count(o.files.len()),
            files::size(o.total),
            if asked { ", asked for" } else { "" }
        );
        self.inn = Some(In {
            rx,
            names,
            staging: None,
            serial,
        });
        if asked {
            self.accept(now);
        }
    }
    /// Save: the host's unasked offer, taken.
    pub fn accept(&mut self, now: f64) {
        let Some(i) = self.inn.as_mut() else { return };
        let actions = i.rx.accept(now);
        self.received(actions, &[], now);
    }
    pub fn decline(&mut self) {
        let Some(i) = self.inn.as_mut() else { return };
        if i.rx.phase != Phase::Asking {
            return;
        }
        // An offer not yet answered is answered no, as the Mac's device does (its Receiver's `decline`).
        let refusal = Transfer::refused(i.rx.transfer, Reason::Declined);
        let actions = i.rx.stop(Reason::Declined, false);
        self.push(&refusal);
        self.received(actions, &[], 0.);
    }
    fn received(&mut self, actions: Vec<RecvAction>, bytes: &[u8], now: f64) {
        for a in actions {
            let Some(i) = self.inn.as_mut() else { return };
            match a {
                RecvAction::Send(t) => self.push(&t),
                RecvAction::Open(id) => match open_staging(&self.folder, i.rx.transfer, id) {
                    Ok(s) => i.staging = Some(s),
                    Err(e) => return self.write_failed(e, now),
                },
                RecvAction::Write(_) => {
                    let Some(s) = i.staging.as_mut() else {
                        let actions = i.rx.stop(Reason::CantSave, true);
                        return self.received(actions, &[], now);
                    };
                    if let Err(e) = s.file.write_all(bytes) {
                        return self.write_failed(e, now);
                    }
                    s.hash.update(bytes);
                    s.written += bytes.len() as u64;
                }
                RecvAction::Finish(id, sha) => {
                    let (name, size) =
                        i.rx.files
                            .iter()
                            .find(|f| f.id == id)
                            .map(|f| (f.name.clone(), f.size))
                            .unwrap_or_default();
                    let result = match i.staging.take() {
                        Some(s) => keep(s, size, &sha, &name, &self.folder),
                        None => Finish::Failed(Reason::CantSave),
                    };
                    let next = i.rx.finished(id, result, now);
                    self.received(next, &[], now);
                }
                RecvAction::DeletePartials => {
                    if let Some(s) = i.staging.take() {
                        drop(s.file);
                        let _ = std::fs::remove_file(&s.path);
                    }
                }
                RecvAction::Completed(kept) => {
                    let Some(i) = self.inn.take() else { return };
                    tracing::info!(
                        "files: kept {} ({})",
                        files::count(kept.len()),
                        files::size(i.rx.total_bytes())
                    );
                    self.ended = Some(Chip {
                        id: i.serial,
                        title: if kept.len() == 1 {
                            format!(
                                "\u{201c}{}\u{201d} from {} is in Downloads.",
                                kept[0], self.host
                            )
                        } else {
                            format!("{} files from {} are in Downloads.", kept.len(), self.host)
                        },
                        detail: None,
                        fraction: None,
                        waiting: false,
                        warns: false,
                        done: true,
                        buttons: vec![Button::ShowInFolder],
                        kept: kept.iter().map(|n| self.folder.join(n)).collect(),
                    });
                }
                RecvAction::Stopped(reason, by_peer) => {
                    let Some(i) = self.inn.take() else { return };
                    tracing::info!("files: receiving stopped ({reason})");
                    // This PC's own Decline, or a question nobody here answered: nothing to show.
                    let quiet = !by_peer
                        && (reason == Reason::Declined.wire() || reason == Reason::NoAnswer.wire());
                    let own_cancel = reason == Reason::Cancelled.wire() && !by_peer;
                    self.ended = (!quiet).then(|| Chip {
                        id: i.serial,
                        title: received_stopped(&reason, by_peer, &i.names, None, &self.host),
                        detail: None,
                        fraction: None,
                        waiting: false,
                        warns: !own_cancel,
                        done: false,
                        buttons: vec![],
                        kept: vec![],
                    });
                }
            }
        }
    }
    fn write_failed(&mut self, e: std::io::Error, now: f64) {
        tracing::warn!("files: could not write a received file: {e}");
        let reason = if e.kind() == std::io::ErrorKind::StorageFull {
            Reason::NoRoom
        } else {
            Reason::CantSave
        };
        if let Some(i) = self.inn.as_mut() {
            let actions = i.rx.stop(reason, true);
            self.received(actions, &[], now);
        }
    }

    // MARK: From the host, the person and the clock

    /// Kinds 34 and 49.
    pub fn message(&mut self, m: &Message, now: f64) {
        match m.kind {
            files::FILE_CHUNK => {
                let Some(i) = self.inn.as_mut() else { return };
                let part = files::chunk::unpack(&m.payload);
                let actions = match &part {
                    Some(p) => i.rx.part(p.id, p.total, p.offset, p.bytes.len(), now),
                    None => i.rx.stop(Reason::Damaged, true),
                };
                self.received(actions, part.map_or(&[][..], |p| p.bytes), now);
            }
            files::FILE_TRANSFER => {
                let Some(t) = Transfer::parse(&m.payload) else {
                    return;
                };
                self.transfer(&t, now);
            }
            _ => {}
        }
    }
    fn transfer(&mut self, t: &Transfer, now: f64) {
        let mine = |id: Option<u32>, transfer: u32| id == Some(transfer);
        match t.known_op() {
            Some(files::Op::Answer) => {
                if let Some(o) = self
                    .out
                    .as_mut()
                    .filter(|o| mine(t.transfer, o.tx.transfer))
                {
                    let actions = o.tx.answered(t, now);
                    self.sent(actions, None, t.message.clone());
                    self.pump();
                }
            }
            Some(files::Op::Ack) => {
                if let Some(o) = self
                    .out
                    .as_mut()
                    .filter(|o| mine(t.transfer, o.tx.transfer))
                {
                    let actions = o.tx.acked(t.file, t.offset, now);
                    self.sent(actions, None, None);
                    self.pump();
                }
            }
            Some(files::Op::Done) => {
                if let Some(o) = self
                    .out
                    .as_mut()
                    .filter(|o| mine(t.transfer, o.tx.transfer))
                {
                    let actions = o.tx.done(t);
                    self.sent(actions, t.place.clone(), None);
                }
            }
            Some(files::Op::Cancel) => {
                if let Some(o) = self
                    .out
                    .as_mut()
                    .filter(|o| mine(t.transfer, o.tx.transfer))
                {
                    let actions = o.tx.peer_cancelled(t.reason.as_deref());
                    self.sent(actions, None, t.message.clone());
                } else if let Some(i) = self
                    .inn
                    .as_mut()
                    .filter(|i| mine(t.transfer, i.rx.transfer))
                {
                    let actions = i.rx.peer_cancelled(t.reason.as_deref());
                    self.received(actions, &[], now);
                } else if self
                    .pick
                    .as_ref()
                    .is_some_and(|p| mine(t.transfer, p.transfer))
                {
                    let reason = t
                        .reason
                        .clone()
                        .unwrap_or_else(|| Reason::NothingChosen.wire().into());
                    self.end_pick(&reason, true, false, t.message.as_deref());
                }
            }
            Some(files::Op::Offer) => self.offered(t, now),
            Some(files::Op::End) => {
                if let Some(i) = self
                    .inn
                    .as_mut()
                    .filter(|i| mine(t.transfer, i.rx.transfer))
                {
                    let actions = i.rx.end(t.file, t.sha256.as_deref(), now);
                    self.received(actions, &[], now);
                }
            }
            Some(files::Op::Pick) | None => {}
        }
    }
    /// The chip's Cancel: only the transfer the chip shows (sending first, then receiving, then a pick that
    /// waits), so a transfer the other way keeps going.
    pub fn cancel(&mut self, now: f64) {
        if let Some(o) = self.out.as_mut() {
            let actions = o.tx.stop(Reason::Cancelled, true);
            self.sent(actions, None, None);
        } else if let Some(i) = self.inn.as_mut() {
            let actions = i.rx.stop(Reason::Cancelled, true);
            self.received(actions, &[], now);
        } else if self.pick.is_some() {
            self.end_pick(Reason::Cancelled.wire(), false, true, None);
        }
    }
    /// Every tick: answers that never came, transfers that stopped moving.
    pub fn tick(&mut self, now: f64) {
        if let Some(o) = self.out.as_mut() {
            let actions = o.tx.tick(now);
            self.sent(actions, None, None);
        }
        if let Some(i) = self.inn.as_mut() {
            let actions = i.rx.tick(now);
            self.received(actions, &[], now);
        }
        if self
            .pick
            .as_ref()
            .is_some_and(|p| now - p.at > files::PANEL_LIMIT + PICK_SLACK)
        {
            self.end_pick(Reason::NoAnswer.wire(), false, true, None);
        }
    }
    /// The session ended: everything stops `lost`, a partial file goes, what was kept stays.
    pub fn lost(&mut self) {
        if let Some(o) = self.out.as_mut() {
            let actions = o.tx.stop(Reason::Lost, false);
            self.sent(actions, None, None);
        }
        if let Some(i) = self.inn.as_mut() {
            let actions = i.rx.stop(Reason::Lost, false);
            self.received(actions, &[], 0.);
        }
        if self.pick.is_some() {
            self.end_pick(Reason::Lost.wire(), false, false, None);
        }
        self.outbox.clear();
    }

    // MARK: What shows

    pub fn state(&self) -> State {
        State {
            send: self.files.offers(self.out.is_some()),
            get: self.files.gets(self.inn.is_some() || self.pick.is_some()),
            chip: self.chip(),
        }
    }
    fn chip(&self) -> Option<Chip> {
        let host = &self.host;
        if let Some(o) = &self.out {
            let moving = matches!(o.tx.phase, Phase::Receiving | Phase::Finishing);
            let total = o.tx.total_bytes();
            let fraction = if total == 0 {
                1.
            } else {
                o.tx.acked_total as f64 / total as f64
            };
            return Some(Chip {
                id: o.serial,
                title: format!("Sending {} to {host}", what(&o.names)),
                detail: Some(if moving {
                    percent(fraction)
                } else {
                    format!("Waiting for {host}\u{2026}")
                }),
                fraction: moving.then_some(fraction),
                waiting: !moving,
                warns: false,
                done: false,
                buttons: vec![Button::Cancel],
                kept: vec![],
            });
        }
        if let Some(i) = &self.inn {
            let asking = i.rx.phase == Phase::Asking;
            let total = i.rx.total_bytes();
            let written =
                i.rx.files
                    .iter()
                    .fold(0u64, |a, f| a.saturating_add(f.written));
            let fraction = if total == 0 {
                1.
            } else {
                written as f64 / total as f64
            };
            return Some(Chip {
                id: i.serial,
                title: if asking {
                    format!(
                        "{host} wants to send you {} ({}).",
                        what(&i.names),
                        files::size(total)
                    )
                } else {
                    format!("Receiving {} from {host}", what(&i.names))
                },
                detail: Some(if asking {
                    "It goes to Downloads.".into()
                } else {
                    percent(fraction)
                }),
                fraction: (!asking).then_some(fraction),
                waiting: false,
                warns: false,
                done: false,
                buttons: if asking {
                    vec![Button::Decline, Button::Save]
                } else {
                    vec![Button::Cancel]
                },
                kept: vec![],
            });
        }
        if let Some(p) = &self.pick {
            return Some(Chip {
                id: p.serial,
                title: format!("Choose files on {host}"),
                detail: Some(format!("Waiting for {host}\u{2026}")),
                fraction: None,
                waiting: true,
                warns: false,
                done: false,
                buttons: vec![Button::Cancel],
                kept: vec![],
            });
        }
        self.ended.clone()
    }
}
impl Drop for Transfers {
    fn drop(&mut self) {
        self.lost();
    }
}

fn read_part(o: &mut Out, file: u32, offset: u64, count: usize) -> Option<Vec<u8>> {
    if o.reading.as_ref().is_none_or(|(id, _)| *id != file) {
        let path = &o.paths.iter().find(|(id, _)| *id == file)?.1;
        o.reading = Some((file, File::open(path).ok()?));
        o.hash = Sha256::new();
    }
    let (_, f) = o.reading.as_mut()?;
    f.seek(SeekFrom::Start(offset)).ok()?;
    let mut bytes = vec![0; count];
    f.read_exact(&mut bytes).ok()?;
    o.hash.update(&bytes);
    Some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paired(level: u32) -> HostFiles {
        HostFiles {
            level: Some(level),
            versioned: true,
            locked: false,
            paired: Some(true),
        }
    }
    fn host(t: &mut Transfers, level: u32) {
        t.catalog(&serde_json::json!({"files": level, "hostVersion": "1.0"}));
        t.settings(&serde_json::json!({"sessionPaired": true}));
        t.host_name("Studio Mac");
    }
    fn parse(m: &Message) -> Transfer {
        assert_eq!(m.kind, files::FILE_TRANSFER);
        Transfer::parse(&m.payload).unwrap()
    }
    fn msg(t: &Transfer) -> Message {
        Message::new(files::FILE_TRANSFER, t.payload().unwrap())
    }

    #[test]
    fn the_menu_follows_the_host() {
        assert_eq!(HostFiles::default().offers(false), Offering::Hidden);
        assert_eq!(
            HostFiles {
                versioned: true,
                ..Default::default()
            }
            .offers(false),
            Offering::Older
        );
        assert_eq!(paired(0).offers(false), Offering::Off);
        assert_eq!(
            HostFiles {
                paired: Some(false),
                ..paired(1)
            }
            .offers(false),
            Offering::NotPaired
        );
        assert_eq!(
            HostFiles {
                paired: None,
                ..paired(1)
            }
            .offers(false),
            Offering::NotPaired
        );
        assert_eq!(paired(1).offers(false), Offering::Yes);
        assert_eq!(paired(1).offers(true), Offering::Busy);
        assert_eq!(
            HostFiles {
                locked: true,
                ..paired(2)
            }
            .offers(false),
            Offering::Hidden
        );
        assert_eq!(paired(1).gets(false), Offering::Hidden);
        assert_eq!(paired(2).gets(false), Offering::Yes);
        assert_eq!(paired(2).gets(true), Offering::Busy);
        assert_eq!(
            HostFiles {
                paired: Some(false),
                ..paired(2)
            }
            .gets(false),
            Offering::NotPaired
        );
    }

    #[test]
    fn words() {
        assert_eq!(percent(0.429), "42%");
        assert_eq!(percent(0.999), "99%");
        assert_eq!(percent(f64::NAN), "0%");
        assert_eq!(what(&["a.pdf".into()]), "\u{201c}a.pdf\u{201d}");
        assert_eq!(what(&["a".into(), "b".into()]), "2 files");
        assert_eq!(
            reason_line("busy", "Mac", None, None),
            "Another transfer with Mac is still going. Try again when it\u{2019}s done."
        );
        assert_eq!(
            reason_line("somethingNew", "Mac", None, Some("Disk\nfull")),
            "Disk full"
        );
        assert_eq!(
            reason_line("somethingNew", "Mac", None, None),
            "Mac couldn\u{2019}t take the files."
        );
        assert_eq!(
            sent_stopped("cancelled", false, None, None, "Mac"),
            "Sending stopped."
        );
        assert_eq!(
            sent_stopped("cancelled", true, None, None, "Mac"),
            "Mac stopped the transfer."
        );
        assert_eq!(
            received_stopped("lost", false, &["a".into()], None, "Mac"),
            "The connection to Mac ended before \u{201c}a\u{201d} came."
        );
    }

    /// Two files out, a byte at a time through the window, as the host acknowledges them.
    #[test]
    fn sends_files_through_the_window() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("note.txt");
        let b = dir.path().join("big.bin");
        std::fs::write(&a, b"hello").unwrap();
        let big: Vec<u8> = (0..300_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&b, &big).unwrap();
        let mut t = Transfers::new(dir.path().join("dl"));
        assert!(!t.state().send.enabled());
        host(&mut t, 1);
        assert!(t.state().send.enabled());
        t.send(vec![a.clone(), b.clone()], 0.);
        let out = t.take();
        let offer = parse(&out[0]);
        assert_eq!(offer.op, "offer");
        assert_eq!(offer.asked, None);
        let list = offer.files.clone().unwrap();
        assert_eq!(
            list.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
            ["note.txt", "big.bin"]
        );
        let chip = t.state().chip.unwrap();
        assert_eq!(chip.title, "Sending 2 files to Studio Mac");
        assert_eq!(
            chip.detail.as_deref(),
            Some("Waiting for Studio Mac\u{2026}")
        );
        assert!(chip.waiting && chip.running());
        assert_eq!(t.state().send, Offering::Busy);

        // The host's side: its own Receiver takes what this end sends.
        let o = files::offer(&offer).unwrap();
        let mut rx = files::Receiver::new(&o, "Downloads".into(), 0.);
        let mut got: Vec<Vec<u8>> = vec![vec![], vec![]];
        let mut wire: Vec<Message> = rx
            .accept(0.)
            .into_iter()
            .filter_map(|a| {
                if let RecvAction::Send(t) = a {
                    Some(msg(&t))
                } else {
                    None
                }
            })
            .collect();
        let mut rounds = 0;
        while !t.state().chip.unwrap().done {
            rounds += 1;
            assert!(rounds < 100);
            for m in wire.drain(..) {
                t.message(&m, 1.);
            }
            for m in t.take() {
                if m.kind == files::FILE_CHUNK {
                    let p = files::chunk::unpack(&m.payload).unwrap();
                    let k = list.iter().position(|f| f.id == p.id).unwrap();
                    got[k].extend_from_slice(p.bytes);
                    for a in rx.part(p.id, p.total, p.offset, p.bytes.len(), 1.) {
                        if let RecvAction::Send(t) = a {
                            wire.push(msg(&t));
                        }
                    }
                } else {
                    let tr = parse(&m);
                    assert_eq!(tr.op, "end");
                    let k = list.iter().position(|f| Some(f.id) == tr.file).unwrap();
                    let want = files::sha256_text(&Sha256::digest(&got[k]));
                    assert_eq!(tr.sha256.as_deref(), Some(want.as_str()));
                    let mut acts = rx.end(tr.file, tr.sha256.as_deref(), 1.);
                    while let Some(RecvAction::Finish(id, _)) = acts.first().cloned() {
                        acts = rx.finished(id, Finish::Kept(list[k].name.clone()), 1.);
                    }
                    for a in acts {
                        if let RecvAction::Send(t) = a {
                            wire.push(msg(&t));
                        }
                    }
                }
            }
            if let Some(c) = t.state().chip.filter(|c| c.fraction.is_some()) {
                assert!(c.detail.unwrap().ends_with('%'));
            }
        }
        assert_eq!(got[0], b"hello");
        assert_eq!(got[1], big);
        let chip = t.state().chip.unwrap();
        assert_eq!(chip.title, "Saved 2 files in Downloads on Studio Mac.");
        assert!(!chip.running() && !chip.warns);
        assert_eq!(t.state().send, Offering::Yes);
    }

    #[test]
    fn a_folder_or_a_refusal_stops_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = Transfers::new(dir.path().join("dl"));
        host(&mut t, 1);
        t.send(vec![dir.path().to_path_buf()], 0.);
        assert!(t.take().is_empty());
        let chip = t.state().chip.unwrap();
        assert!(
            chip.title
                .ends_with("is a folder. Palmstation sends files, not folders."),
            "{}",
            chip.title
        );
        assert!(chip.warns);

        let a = dir.path().join("a.txt");
        std::fs::write(&a, b"x").unwrap();
        t.send(vec![a], 0.);
        let offer = parse(&t.take()[0]);
        t.message(
            &msg(&Transfer::refused(offer.transfer.unwrap(), Reason::NoRoom)),
            1.,
        );
        let chip = t.state().chip.unwrap();
        assert_eq!(
            chip.title,
            "There isn\u{2019}t enough room on Studio Mac for these files."
        );
        assert!(chip.warns && !chip.running());

        t.send(vec![dir.path().join("a.txt")], 2.);
        t.take();
        t.cancel(3.);
        let cancel = parse(&t.take()[0]);
        assert_eq!(
            (cancel.op.as_str(), cancel.reason.as_deref()),
            ("cancel", Some("cancelled"))
        );
        let chip = t.state().chip.unwrap();
        assert_eq!(chip.title, "Sending stopped.");
        assert!(!chip.warns);
    }

    /// The chip's Cancel stops only what the chip shows: sending, while a file from the host keeps coming.
    #[test]
    fn cancel_stops_only_the_transfer_the_chip_shows() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.txt");
        std::fs::write(&a, b"x").unwrap();
        let mut t = Transfers::new(dir.path().join("dl"));
        host(&mut t, 2);
        t.send(vec![a], 0.);
        let sending = parse(&t.take()[0]).transfer.unwrap();
        let file = files::File {
            id: 1,
            name: "b.txt".into(),
            size: 3,
            kind: None,
        };
        t.message(
            &msg(&Transfer::offer(sending ^ 0x5a5a, vec![file], false)),
            1.,
        );
        t.accept(1.);
        t.take();
        assert!(t.state().chip.unwrap().title.starts_with("Sending"));

        t.cancel(2.);
        let sent: Vec<Transfer> = t.take().iter().map(parse).collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(
            (sent[0].op.as_str(), sent[0].transfer),
            ("cancel", Some(sending))
        );
        let chip = t.state().chip.unwrap();
        assert!(chip.title.starts_with("Receiving"), "{}", chip.title);
        assert_eq!(t.state().get, Offering::Busy);
    }

    /// Where the volume has no hard links (FAT32, exFAT), the file still goes into place, never over another.
    #[test]
    fn keeps_a_file_where_hard_links_fail() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.txt"), b"older").unwrap();
        let mut s = open_staging(dir.path(), 9, 1).unwrap();
        s.file.write_all(b"new").unwrap();
        s.hash.update(b"new");
        s.written = 3;
        let staged = s.path.clone();
        let sha = files::sha256_text(&Sha256::digest(b"new"));
        let finish = keep_with(s, 3, &sha, "a.txt", dir.path(), |_, _| {
            Err(std::io::ErrorKind::Unsupported.into())
        });
        let Finish::Kept(name) = finish else {
            panic!("{finish:?}")
        };
        assert_ne!(name, "a.txt");
        assert_eq!(std::fs::read(dir.path().join(&name)).unwrap(), b"new");
        assert_eq!(std::fs::read(dir.path().join("a.txt")).unwrap(), b"older");
        assert!(!staged.exists());
    }

    /// A crashed viewer's partial goes when the next file opens; another stream's live one stays.
    #[test]
    fn stale_partials_are_swept() {
        let dir = tempfile::tempdir().unwrap();
        let stale = dir.path().join(".sill-viewer-00000001-00000001.partial");
        let live = dir.path().join(".sill-viewer-00000002-00000001.partial");
        let other = dir.path().join("keep.partial");
        for p in [&stale, &live, &other] {
            std::fs::write(p, b"x").unwrap();
        }
        let hour_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        for p in [&stale, &other] {
            File::options()
                .write(true)
                .open(p)
                .unwrap()
                .set_modified(hour_ago)
                .unwrap();
        }
        let s = open_staging(dir.path(), 3, 1).unwrap();
        assert!(!stale.exists());
        assert!(live.exists() && other.exists() && s.path.exists());
    }

    /// Get Files: the pick, the host's asked offer taken at once, the file checked and kept in Downloads.
    #[test]
    fn gets_files_into_downloads_under_a_free_name() {
        let dir = tempfile::tempdir().unwrap();
        let dl = dir.path().join("dl");
        std::fs::create_dir_all(&dl).unwrap();
        std::fs::write(dl.join("a.pdf"), b"older").unwrap();
        let mut t = Transfers::new(dl.clone());
        host(&mut t, 1);
        assert_eq!(t.state().get, Offering::Hidden);
        host(&mut t, 2);
        t.get(0.);
        let pick = parse(&t.take()[0]);
        assert_eq!(pick.op, "pick");
        let chip = t.state().chip.unwrap();
        assert_eq!(chip.title, "Choose files on Studio Mac");
        assert_eq!(t.state().get, Offering::Busy);

        let body = b"%PDF-1.4 a small test file".to_vec();
        let transfer = pick.transfer.unwrap();
        let file = files::File {
            id: 7,
            name: "a.pdf".into(),
            size: body.len() as u64,
            kind: None,
        };
        t.message(&msg(&Transfer::offer(transfer, vec![file], true)), 1.);
        let answer = parse(&t.take()[0]);
        assert_eq!((answer.op.as_str(), answer.accept), ("answer", Some(true)));
        assert!(t.state().chip.unwrap().title.starts_with("Receiving"));
        t.message(
            &Message::new(
                files::FILE_CHUNK,
                files::chunk::pack(7, body.len() as u64, 0, &body),
            ),
            1.,
        );
        let ack = parse(&t.take()[0]);
        assert_eq!(
            (ack.op.as_str(), ack.offset),
            ("ack", Some(body.len() as u64))
        );
        let sha = files::sha256_text(&Sha256::digest(&body));
        t.message(&msg(&Transfer::end(transfer, 7, sha)), 2.);
        let done = parse(&t.take()[0]);
        assert_eq!(done.op, "done");
        assert_eq!(done.kept.as_deref(), Some(&["a 2.pdf".to_string()][..]));
        assert_eq!(done.place.as_deref(), Some("Downloads"));
        assert_eq!(std::fs::read(dl.join("a 2.pdf")).unwrap(), body);
        assert_eq!(std::fs::read(dl.join("a.pdf")).unwrap(), b"older");
        let chip = t.state().chip.unwrap();
        assert_eq!(
            chip.title,
            "\u{201c}a 2.pdf\u{201d} from Studio Mac is in Downloads."
        );
        assert_eq!(chip.buttons, [Button::ShowInFolder]);
        assert_eq!(chip.kept, [dl.join("a 2.pdf")]);
        assert!(
            std::fs::read_dir(&dl)
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().ends_with(".partial"))
        );
    }

    #[test]
    fn a_damaged_file_is_never_kept_and_an_unasked_offer_is_asked_about() {
        let dir = tempfile::tempdir().unwrap();
        let dl = dir.path().join("dl");
        let mut t = Transfers::new(dl.clone());
        host(&mut t, 2);
        let file = files::File {
            id: 1,
            name: "b.txt".into(),
            size: 3,
            kind: None,
        };
        t.message(&msg(&Transfer::offer(40, vec![file.clone()], true)), 0.);
        assert!(
            t.take().is_empty(),
            "an offer this PC never picked is asked about"
        );
        let chip = t.state().chip.unwrap();
        assert_eq!(
            chip.title,
            "Studio Mac wants to send you \u{201c}b.txt\u{201d} (3 bytes)."
        );
        assert_eq!(chip.buttons, [Button::Decline, Button::Save]);
        t.decline();
        let no = parse(&t.take()[0]);
        assert_eq!(
            (no.accept, no.reason.as_deref()),
            (Some(false), Some("declined"))
        );
        assert!(
            t.state().chip.is_none(),
            "this PC's own Decline shows nothing"
        );

        t.message(&msg(&Transfer::offer(41, vec![file], false)), 1.);
        t.accept(1.);
        t.take();
        t.message(
            &Message::new(files::FILE_CHUNK, files::chunk::pack(1, 3, 0, b"abc")),
            1.,
        );
        t.take();
        let wrong = files::sha256_text(&Sha256::digest(b"xyz"));
        t.message(&msg(&Transfer::end(41, 1, wrong)), 2.);
        let cancel = parse(&t.take()[0]);
        assert_eq!(cancel.reason.as_deref(), Some("damaged"));
        assert_eq!(
            t.state().chip.unwrap().title,
            "\u{201c}b.txt\u{201d} didn\u{2019}t arrive whole."
        );
        assert!(!dl.join("b.txt").exists());
        assert!(std::fs::read_dir(&dl).unwrap().next().is_none());
    }

    #[test]
    fn the_host_choosing_nothing_and_a_lost_session() {
        let dir = tempfile::tempdir().unwrap();
        let mut t = Transfers::new(dir.path().to_path_buf());
        host(&mut t, 2);
        t.get(0.);
        let pick = parse(&t.take()[0]);
        t.message(
            &msg(&Transfer::cancel(
                pick.transfer.unwrap(),
                Reason::NothingChosen,
            )),
            1.,
        );
        assert_eq!(
            t.state().chip.unwrap().title,
            "No files were chosen on Studio Mac."
        );
        t.get(10.);
        t.take();
        t.tick(10. + files::PANEL_LIMIT + PICK_SLACK + 1.);
        assert_eq!(parse(&t.take()[0]).reason.as_deref(), Some("noAnswer"));
        t.get(500.);
        t.take();
        t.lost();
        assert!(t.take().is_empty());
        assert_eq!(
            t.state().chip.unwrap().title,
            "The connection to Studio Mac ended before the files came."
        );
    }
}
