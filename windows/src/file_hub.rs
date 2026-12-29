//! Files between devices and this PC, both ways, on a thread of its own (the Mac's FileHub).
//!
//! Sessions hand it kinds 34 and 49 with the lock reading at their arrival (`deliver`). Each offer is
//! answered by `files::answer`; each accepted transfer is kept in its ledger (`files::Receiver`) and written
//! to a staging file in the chosen folder, hashed as it goes, checked, marked as from another computer and
//! moved under a free name, never over another file. A device's pick (Get Files) shows the Open dialog
//! (`Env::pick`); the chosen files are offered back, read in parts within the device's acknowledgement
//! window (`files::Sender`). Every transfer stops at a lock, the switch going off, the device leaving or
//! being unpaired; a partial file is deleted then, what was kept stays. Each transfer leaves one Activity
//! entry and log line, with counts and sizes, never a name.
use crate::files::{self, Finish, Reason, RecvAction, SendAction, Transfer};
use crate::lock_policy::Reading;
use crate::wire::Message;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// What the host tells the hub, at start and at each change of the setting.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// Share files with devices.
    pub share: bool,
    /// Where files from devices are kept, and where the Open dialog for Get Files starts.
    pub folder: PathBuf,
    /// That place in a device's words ("Downloads › Sill").
    pub place: String,
}

/// What the hub needs of the host: the lock, pairing, the disk, the Open dialog and the Activity page.
pub trait Env: Send + 'static {
    fn reading(&self) -> Reading;
    fn paired(&self, session: usize) -> bool;
    fn free_space(&self, _folder: &Path) -> Option<u64> {
        None
    }
    /// Show the Open dialog for a device's pick; answer with `hub.picked`, from any thread.
    fn pick(&self, hub: Hub, session: usize, transfer: u32, device: &str, folder: &Path);
    /// The pick's time ran out, or the PC locked: close its dialog, if it is still up.
    fn close_pick(&self, _transfer: u32) {}
    fn activity(&self, entry: crate::activity::Entry);
}

pub type Output = tokio::sync::mpsc::Sender<Message>;

enum Event {
    Config(Config),
    Join {
        session: usize,
        name: String,
        takes_files: bool,
        output: Output,
    },
    Leave(usize),
    Message {
        session: usize,
        msg: Message,
        arrived: Reading,
    },
    Picked {
        session: usize,
        transfer: u32,
        paths: Option<Vec<PathBuf>>,
    },
    Quit(mpsc::SyncSender<()>),
}

/// The most bytes of devices' messages waiting for the hub; `deliver` waits above it.
const QUEUED_BYTES: usize = 4 * 1024 * 1024;

/// A handle to the hub's thread; cheap to clone. Sending to it never blocks: only `deliver` waits, and
/// only on the bytes it holds.
#[derive(Clone)]
pub struct Hub {
    tx: mpsc::Sender<Event>,
    queued: std::sync::Arc<std::sync::atomic::AtomicUsize>,
}
impl Hub {
    pub fn start(env: impl Env, config: Config) -> (Self, std::thread::JoinHandle<()>) {
        let (tx, rx) = mpsc::channel();
        let hub = Self {
            tx,
            queued: Default::default(),
        };
        let state = State::new(Box::new(env), config, hub.clone());
        let thread = std::thread::Builder::new()
            .name("sill-files".into())
            .spawn(move || state.run(rx))
            .expect("spawn the files thread");
        (hub, thread)
    }
    pub fn config(&self, config: Config) {
        let _ = self.tx.send(Event::Config(config));
    }
    /// A session's hello came: its name, and whether it takes files from this PC.
    pub fn join(&self, session: usize, name: String, takes_files: bool, output: Output) {
        let _ = self.tx.send(Event::Join {
            session,
            name,
            takes_files,
            output,
        });
    }
    pub fn leave(&self, session: usize) {
        let _ = self.tx.send(Event::Leave(session));
    }
    /// Kind 34 or 49 from a session. Waits (without blocking the runtime) while the hub holds more than
    /// `QUEUED_BYTES` of devices' messages, so a device's bytes never pile up in memory.
    pub async fn deliver(&self, session: usize, msg: Message, arrived: Reading) {
        use std::sync::atomic::Ordering;
        while self.queued.load(Ordering::Acquire) > QUEUED_BYTES {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        self.queued.fetch_add(msg.payload.len(), Ordering::AcqRel);
        let len = msg.payload.len();
        if self
            .tx
            .send(Event::Message {
                session,
                msg,
                arrived,
            })
            .is_err()
        {
            self.queued.fetch_sub(len, Ordering::AcqRel);
        }
    }
    /// The Open dialog closed: the files chosen, or `None`.
    pub fn picked(&self, session: usize, transfer: u32, paths: Option<Vec<PathBuf>>) {
        let _ = self.tx.send(Event::Picked {
            session,
            transfer,
            paths,
        });
    }
    /// Every transfer stops and every partial goes; waits a second at most.
    pub fn quit(&self) {
        let (done, wait) = mpsc::sync_channel(1);
        if self.tx.send(Event::Quit(done)).is_ok() {
            let _ = wait.recv_timeout(Duration::from_secs(1));
        }
    }
}

// MARK: The store

/// A file on its way in: `.sill-<transfer>-<file>.partial` in the destination, hashed as written.
struct Staging {
    path: PathBuf,
    file: std::fs::File,
    hash: Sha256,
    written: u64,
}
const PARTIAL_PREFIX: &str = ".sill-";
const PARTIAL_SUFFIX: &str = ".partial";

fn open_staging(folder: &Path, transfer: u32, file: u32) -> std::io::Result<Staging> {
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

/// Partial files a crash or a quit left behind in `folder`.
fn clean_leftovers(folder: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            n.starts_with(PARTIAL_PREFIX) && n.ends_with(PARTIAL_SUFFIX)
        })
        .filter(|e| std::fs::remove_file(e.path()).is_ok())
        .count()
}

/// Checks a whole file and moves it into place under a free name, never over another file.
fn keep(s: Staging, size: u64, sha256: &str, name: &str, folder: &Path) -> Finish {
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
        match move_new(&path, &folder.join(&free)) {
            Ok(()) => return Finish::Kept(free),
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

/// The Mark of the Web, so Windows treats a file from a device as it treats a download.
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

/// A rename that fails with `AlreadyExists` instead of replacing.
fn move_new(from: &Path, to: &Path) -> std::io::Result<()> {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
        use windows::core::HSTRING;
        unsafe {
            MoveFileExW(
                &HSTRING::from(verbatim(from).as_path()),
                &HSTRING::from(verbatim(to).as_path()),
                MOVEFILE_WRITE_THROUGH,
            )
        }
        .map_err(|e| {
            let code = (e.code().0 & 0xffff) as i32;
            if code == 80 || code == 183 {
                std::io::Error::from(std::io::ErrorKind::AlreadyExists)
            } else {
                std::io::Error::from_raw_os_error(code)
            }
        })
    }
    #[cfg(not(windows))]
    {
        std::fs::hard_link(from, to)?;
        std::fs::remove_file(from)
    }
}

/// `path` with the `\\?\` prefix, so the Win32 calls made here take paths past `MAX_PATH`, as `std::fs` does.
#[cfg_attr(not(windows), allow(dead_code))]
fn verbatim(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    let text = path.to_string_lossy();
    let (prefix, rest) = if text.starts_with(r"\\?\") {
        return path;
    } else if let Some(share) = text.strip_prefix(r"\\") {
        (r"\\?\UNC\", std::ffi::OsString::from(share))
    } else {
        (r"\\?\", path.clone().into_os_string())
    };
    let mut out = std::ffi::OsString::from(prefix);
    out.push(rest);
    PathBuf::from(out)
}

pub fn free_space(folder: &Path) -> Option<u64> {
    #[cfg(windows)]
    {
        use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
        use windows::core::HSTRING;
        let mut free = 0u64;
        unsafe { GetDiskFreeSpaceExW(&HSTRING::from(folder), Some(&mut free), None, None) }.ok()?;
        Some(free)
    }
    #[cfg(not(windows))]
    {
        let _ = folder;
        None
    }
}

/// A folder the person may choose: it can be made, it is a real folder (not a link), and Sill can write in it.
pub fn check_folder(folder: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(folder)
        .map_err(|e| anyhow::anyhow!("Palmstation can't make that folder ({e})"))?;
    let meta = std::fs::symlink_metadata(folder)?;
    anyhow::ensure!(
        meta.is_dir() && !meta.file_type().is_symlink(),
        "Choose a folder, not a shortcut or link"
    );
    let probe = folder.join(format!("{PARTIAL_PREFIX}probe{PARTIAL_SUFFIX}"));
    std::fs::write(&probe, b"")
        .map_err(|_| anyhow::anyhow!("Palmstation can't save files in that folder"))?;
    let _ = std::fs::remove_file(probe);
    Ok(())
}

/// `Downloads\Sill`.
pub fn default_folder() -> PathBuf {
    #[cfg(windows)]
    if let Some(downloads) = known_downloads() {
        return downloads.join("Palmdesk");
    }
    std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("Downloads")
        .join("Palmdesk")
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

/// A folder in a device's words: "Downloads › Sill" for the default, else the folder's own name.
pub fn place(folder: &Path) -> String {
    if folder == default_folder() {
        return "Downloads \u{203a} Palmdesk".into();
    }
    folder
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| folder.display().to_string())
}

// MARK: The thread

struct Peer {
    name: String,
    takes_files: bool,
    output: Output,
    /// What waits for room in the session's control lane, in order.
    queue: VecDeque<Message>,
    arrivals: Vec<f64>,
    pick_closed: Option<f64>,
}

struct Incoming {
    rx: files::Receiver,
    folder: PathBuf,
    staging: Option<Staging>,
    started: f64,
}

struct Outgoing {
    tx: files::Sender,
    paths: Vec<PathBuf>,
    reading: Option<(usize, std::fs::File, u64)>,
    hash: Sha256,
    started: f64,
}

struct Pick {
    session: usize,
    transfer: u32,
    at: f64,
}

struct State {
    env: Box<dyn Env>,
    me: Hub,
    config: Config,
    epoch: Instant,
    peers: HashMap<usize, Peer>,
    incoming: HashMap<usize, Incoming>,
    outgoing: HashMap<usize, Outgoing>,
    pick: Option<Pick>,
    cleaned: HashSet<PathBuf>,
}

impl State {
    fn new(env: Box<dyn Env>, config: Config, me: Hub) -> Self {
        Self {
            env,
            me,
            config,
            epoch: Instant::now(),
            peers: HashMap::new(),
            incoming: HashMap::new(),
            outgoing: HashMap::new(),
            pick: None,
            cleaned: HashSet::new(),
        }
    }
    fn now(&self) -> f64 {
        self.epoch.elapsed().as_secs_f64()
    }
    fn run(mut self, rx: mpsc::Receiver<Event>) {
        let mut last_tick = Instant::now();
        loop {
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok(Event::Quit(done)) => {
                    self.stop_all(Reason::Lost, true);
                    self.flush_all();
                    if self.cleaned.contains(&self.config.folder) {
                        clean_leftovers(&self.config.folder);
                    }
                    let _ = done.send(());
                    return;
                }
                Ok(event) => self.handle(event),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
            if self.running() && files::lock_refuses(Reading::Unlocked, self.env.reading()) {
                self.stop_all(Reason::Locked, true);
            }
            if last_tick.elapsed() >= Duration::from_secs(1) {
                last_tick = Instant::now();
                self.tick();
            }
            self.flush_all();
            let sessions: Vec<usize> = self.outgoing.keys().copied().collect();
            for s in sessions {
                self.pump(s);
            }
        }
    }
    fn running(&self) -> bool {
        !self.incoming.is_empty() || !self.outgoing.is_empty() || self.pick.is_some()
    }
    fn name(&self, session: usize) -> String {
        self.peers
            .get(&session)
            .map_or_else(|| "a device".into(), |p| p.name.clone())
    }

    // MARK: Sending to a session

    fn send(&mut self, session: usize, t: &Transfer) {
        if let Some(payload) = t.payload() {
            self.push(session, Message::new(files::FILE_TRANSFER, payload));
        }
    }
    fn push(&mut self, session: usize, msg: Message) {
        if let Some(p) = self.peers.get_mut(&session) {
            p.queue.push_back(msg);
            flush(p);
        }
    }
    fn flush_all(&mut self) {
        for p in self.peers.values_mut() {
            flush(p);
        }
    }

    fn handle(&mut self, event: Event) {
        match event {
            Event::Config(c) => {
                let off = !c.share;
                self.config = c;
                if off {
                    self.stop_all(Reason::Off, true);
                }
            }
            Event::Join {
                session,
                name,
                takes_files,
                output,
            } => {
                self.peers.insert(
                    session,
                    Peer {
                        name,
                        takes_files,
                        output,
                        queue: VecDeque::new(),
                        arrivals: vec![],
                        pick_closed: None,
                    },
                );
            }
            Event::Leave(session) => {
                self.stop(session, Reason::Lost, false);
                if self.pick.as_ref().is_some_and(|p| p.session == session) {
                    self.close_pick(Reason::Lost, false);
                }
                self.peers.remove(&session);
            }
            Event::Message {
                session,
                msg,
                arrived,
            } => {
                self.me
                    .queued
                    .fetch_sub(msg.payload.len(), std::sync::atomic::Ordering::AcqRel);
                self.message(session, msg, arrived)
            }
            Event::Picked {
                session,
                transfer,
                paths,
            } => {
                if !self
                    .pick
                    .as_ref()
                    .is_some_and(|p| p.session == session && p.transfer == transfer)
                {
                    return;
                }
                self.pick = None;
                let now = self.now();
                if let Some(p) = self.peers.get_mut(&session) {
                    p.pick_closed = Some(now);
                }
                match paths.filter(|p| !p.is_empty()) {
                    Some(paths) => self.offer_to(session, paths, transfer),
                    None => self.send(session, &Transfer::cancel(transfer, Reason::NothingChosen)),
                }
            }
            Event::Quit(_) => {}
        }
    }

    fn message(&mut self, session: usize, msg: Message, arrived: Reading) {
        let now = self.now();
        let refused = files::lock_refuses(arrived, self.env.reading());
        if msg.kind == files::FILE_CHUNK {
            let Some(part) = files::chunk::unpack(&msg.payload) else {
                return;
            };
            let Some(i) = self
                .incoming
                .get_mut(&session)
                .filter(|i| i.rx.takes_parts())
            else {
                return;
            };
            if refused {
                return self.stop(session, Reason::Locked, true);
            }
            let actions =
                i.rx.part(part.id, part.total, part.offset, part.bytes.len(), now);
            return self.receive(session, actions, part.bytes);
        }
        let Some(t) = Transfer::parse(&msg.payload) else {
            return;
        };
        match t.known_op() {
            Some(files::Op::Offer) => self.offer_from(session, &t, refused, now),
            Some(files::Op::End) => {
                let Some(i) = self
                    .incoming
                    .get_mut(&session)
                    .filter(|i| Some(i.rx.transfer) == t.transfer)
                else {
                    return;
                };
                if refused {
                    return self.stop(session, Reason::Locked, true);
                }
                let actions = i.rx.end(t.file, t.sha256.as_deref(), now);
                self.receive(session, actions, &[]);
            }
            Some(files::Op::Cancel) => {
                if let Some(i) = self
                    .incoming
                    .get_mut(&session)
                    .filter(|i| Some(i.rx.transfer) == t.transfer)
                {
                    let actions = i.rx.peer_cancelled(t.reason.as_deref());
                    self.receive(session, actions, &[]);
                } else if let Some(o) = self
                    .outgoing
                    .get_mut(&session)
                    .filter(|o| Some(o.tx.transfer) == t.transfer)
                {
                    let actions = o.tx.peer_cancelled(t.reason.as_deref());
                    self.sent(session, actions);
                } else if self
                    .pick
                    .as_ref()
                    .is_some_and(|p| p.session == session && Some(p.transfer) == t.transfer)
                {
                    self.close_pick(Reason::Cancelled, false);
                }
            }
            Some(files::Op::Answer | files::Op::Ack | files::Op::Done) => {
                let Some(o) = self
                    .outgoing
                    .get_mut(&session)
                    .filter(|o| Some(o.tx.transfer) == t.transfer)
                else {
                    return;
                };
                if refused {
                    return self.stop(session, Reason::Locked, true);
                }
                let actions = match t.known_op() {
                    Some(files::Op::Answer) => o.tx.answered(&t, now),
                    Some(files::Op::Ack) => o.tx.acked(t.file, t.offset, now),
                    _ => o.tx.done(&t),
                };
                self.sent(session, actions);
                self.pump(session);
            }
            Some(files::Op::Pick) => self.pick_from(session, &t, refused, now),
            None => {}
        }
    }

    // MARK: From a device

    fn offer_from(&mut self, session: usize, t: &Transfer, locked: bool, now: f64) {
        let Some(transfer) = t.transfer else { return };
        let Some(peer) = self.peers.get_mut(&session) else {
            return;
        };
        let (rate, kept) = files::admits(&peer.arrivals, now);
        peer.arrivals = kept;
        let device = peer.name.clone();
        let Some(o) = files::offer(t) else {
            return self.refuse(session, transfer, Reason::Damaged, &device);
        };
        let folder = self.config.folder.clone();
        let why = files::answer(
            &o,
            self.config.share,
            self.env.paired(session),
            locked,
            rate,
            usize::from(self.incoming.contains_key(&session)),
            self.incoming.len(),
            || self.env.free_space(&folder),
        );
        if let Some(why) = why {
            return self.refuse(session, transfer, why, &device);
        }
        if let Err(e) = std::fs::create_dir_all(&folder) {
            tracing::warn!("files: could not make the folder for files from devices ({e})");
            return self.refuse(session, transfer, Reason::CantSave, &device);
        }
        if self.cleaned.insert(folder.clone()) {
            let gone = clean_leftovers(&folder);
            if gone > 0 {
                tracing::info!("files: deleted {gone} partial file(s) an earlier transfer left");
            }
        }
        tracing::info!(
            "files: {device} offers {} ({})",
            files::count(o.files.len()),
            files::size(o.total)
        );
        let rx = files::Receiver::new(&o, self.config.place.clone(), now);
        self.incoming.insert(
            session,
            Incoming {
                rx,
                folder,
                staging: None,
                started: now,
            },
        );
        let actions = self.incoming.get_mut(&session).unwrap().rx.accept(now);
        self.receive(session, actions, &[]);
    }

    fn refuse(&mut self, session: usize, transfer: u32, why: Reason, device: &str) {
        self.send(session, &Transfer::refused(transfer, why));
        tracing::info!(
            "files: refused an offer from {device} ({})",
            Reason::words(why.wire())
        );
        if why != Reason::Rate {
            self.env.activity(crate::activity::Entry::files(
                false,
                false,
                format!("Didn't take files from {device}"),
                capitalized(Reason::words(why.wire())),
            ));
        }
    }

    /// The receiver's actions, in order. A write or finish that fails stops the transfer with its reason.
    fn receive(&mut self, session: usize, actions: Vec<RecvAction>, bytes: &[u8]) {
        for a in actions {
            let Some(i) = self.incoming.get_mut(&session) else {
                return;
            };
            match a {
                RecvAction::Send(t) => self.send(session, &t),
                RecvAction::Open(file) => match open_staging(&i.folder, i.rx.transfer, file) {
                    Ok(s) => i.staging = Some(s),
                    Err(e) => return self.write_failed(session, e),
                },
                RecvAction::Write(_) => {
                    let Some(s) = i.staging.as_mut() else {
                        return self
                            .write_failed(session, std::io::Error::other("no staging file"));
                    };
                    if let Err(e) = s.file.write_all(bytes) {
                        return self.write_failed(session, e);
                    }
                    s.hash.update(bytes);
                    s.written += bytes.len() as u64;
                }
                RecvAction::Finish(file, sha) => {
                    let Some(s) = i.staging.take() else {
                        return self
                            .write_failed(session, std::io::Error::other("no staging file"));
                    };
                    let Some(entry) = i.rx.files.iter().find(|f| f.id == file) else {
                        return;
                    };
                    let result = keep(s, entry.size, &sha, &entry.name, &i.folder);
                    let now = self.now();
                    let next = self
                        .incoming
                        .get_mut(&session)
                        .unwrap()
                        .rx
                        .finished(file, result, now);
                    return self.receive(session, next, &[]);
                }
                RecvAction::DeletePartials => {
                    if let Some(s) = i.staging.take() {
                        drop(s.file);
                        let _ = std::fs::remove_file(&s.path);
                    }
                }
                RecvAction::Completed(names) => {
                    let i = self.incoming.remove(&session).unwrap();
                    let device = self.name(session);
                    let (n, bytes) = (names.len(), i.rx.total_bytes());
                    tracing::info!(
                        "files: saved {} ({}) from {device} in {:.1} s",
                        files::count(n),
                        files::size(bytes),
                        self.now() - i.started
                    );
                    self.env.activity(crate::activity::Entry::files(
                        false,
                        true,
                        format!("Received {} from {device}", files::count(n)),
                        format!("{} \u{b7} saved in {}", files::size(bytes), i.rx.place),
                    ));
                }
                RecvAction::Stopped(reason, by_peer) => {
                    let i = self.incoming.remove(&session).unwrap();
                    if let Some(s) = i.staging {
                        drop(s.file);
                        let _ = std::fs::remove_file(&s.path);
                    }
                    let device = self.name(session);
                    self.stopped(&device, &reason, by_peer, false, i.rx.kept_names().len());
                }
            }
        }
    }

    fn write_failed(&mut self, session: usize, e: std::io::Error) {
        let reason = if is_disk_full(&e) {
            Reason::NoRoom
        } else {
            Reason::CantSave
        };
        tracing::warn!(
            "files: could not save a file from {} ({e})",
            self.name(session)
        );
        if let Some(i) = self.incoming.get_mut(&session) {
            let actions = i.rx.stop(reason, true);
            self.receive(session, actions, &[]);
        }
    }

    fn stopped(&mut self, device: &str, reason: &str, by_peer: bool, to_device: bool, kept: usize) {
        let words = Reason::words(reason);
        tracing::info!(
            "files: the transfer {} {device} stopped ({words}{})",
            if to_device { "to" } else { "from" },
            if by_peer { ", by the device" } else { "" }
        );
        let title = if to_device {
            format!("Sending to {device} stopped")
        } else {
            format!("Files from {device} stopped")
        };
        let mut detail = capitalized(words);
        if kept > 0 {
            detail.push_str(&format!(" \u{b7} {} kept", files::count(kept)));
        }
        let ok = reason == Reason::Cancelled.wire()
            || reason == Reason::Declined.wire()
            || reason == Reason::NothingChosen.wire();
        self.env
            .activity(crate::activity::Entry::files(to_device, ok, title, detail));
    }

    /// Both directions of one session stop.
    fn stop(&mut self, session: usize, reason: Reason, tell_peer: bool) {
        if let Some(i) = self.incoming.get_mut(&session) {
            let actions = i.rx.stop(reason, tell_peer);
            self.receive(session, actions, &[]);
        }
        if let Some(o) = self.outgoing.get_mut(&session) {
            let actions = o.tx.stop(reason, tell_peer);
            self.sent(session, actions);
        }
    }
    fn stop_all(&mut self, reason: Reason, tell_peer: bool) {
        let sessions: HashSet<usize> = self
            .incoming
            .keys()
            .chain(self.outgoing.keys())
            .copied()
            .collect();
        for s in sessions {
            self.stop(s, reason, tell_peer);
        }
        if self.pick.is_some() {
            self.close_pick(reason, tell_peer);
        }
    }

    // MARK: To a device

    fn pick_from(&mut self, session: usize, t: &Transfer, locked: bool, now: f64) {
        let Some(transfer) = t.transfer else { return };
        let Some(peer) = self.peers.get_mut(&session) else {
            return;
        };
        let (rate, kept) = files::admits(&peer.arrivals, now);
        peer.arrivals = kept;
        let (takes, closed, device) = (peer.takes_files, peer.pick_closed, peer.name.clone());
        let mut why = files::takes_pick(
            takes,
            self.env.paired(session),
            locked,
            self.config.share,
            self.outgoing.contains_key(&session),
            self.pick.is_some(),
            closed,
            now,
        );
        if why.is_none() && !rate {
            why = Some(Reason::Rate);
        }
        if let Some(why) = why {
            tracing::info!(
                "files: {device}'s request for files refused ({})",
                Reason::words(why.wire())
            );
            return self.send(session, &Transfer::cancel(transfer, why));
        }
        tracing::info!("files: {device} asked for files from this PC");
        self.pick = Some(Pick {
            session,
            transfer,
            at: now,
        });
        let folder = self.config.folder.clone();
        let _ = std::fs::create_dir_all(&folder);
        self.env
            .pick(self.me.clone(), session, transfer, &device, &folder);
    }

    fn close_pick(&mut self, reason: Reason, tell_peer: bool) {
        let Some(p) = self.pick.take() else { return };
        let now = self.now();
        if let Some(peer) = self.peers.get_mut(&p.session) {
            peer.pick_closed = Some(now);
        }
        if tell_peer {
            self.send(p.session, &Transfer::cancel(p.transfer, reason));
        }
        self.env.close_pick(p.transfer);
    }

    /// This PC's files to a device, answering its pick: regular files only, within the limits.
    fn offer_to(&mut self, session: usize, paths: Vec<PathBuf>, transfer: u32) {
        let now = self.now();
        let device = self.name(session);
        let takes = self.peers.get(&session).is_some_and(|p| p.takes_files);
        let locked = files::lock_refuses(Reading::Unlocked, self.env.reading());
        let refuse = |s: &mut Self, why: Reason| {
            tracing::info!(
                "files: nothing offered to {device} ({})",
                Reason::words(why.wire())
            );
            s.send(session, &Transfer::cancel(transfer, why));
        };
        if let Some(why) = files::host_offers(
            takes,
            self.env.paired(session),
            locked,
            self.config.share,
            self.outgoing.contains_key(&session),
        ) {
            return refuse(self, why);
        }
        let mut sizes = vec![];
        for p in &paths {
            match std::fs::metadata(p) {
                Ok(m) if m.is_file() && std::fs::File::open(p).is_ok() => sizes.push(m.len()),
                _ => return refuse(self, Reason::CantRead),
            }
        }
        let total = sizes.iter().fold(0u64, |a, s| a.saturating_add(*s));
        if sizes.len() > files::MAX_FILES {
            return refuse(self, Reason::TooMany);
        }
        if total > files::MAX_BYTES {
            return refuse(self, Reason::TooBig);
        }
        let mut ids = HashSet::new();
        while ids.len() < sizes.len() {
            ids.insert(rand::random::<u32>().max(1));
        }
        let list: Vec<files::File> = paths
            .iter()
            .zip(ids.into_iter().zip(sizes))
            .map(|(p, (id, size))| files::File {
                id,
                name: files::names::clean(
                    &p.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default(),
                ),
                size,
                kind: None,
            })
            .collect();
        let offer = Transfer::offer(transfer, list.clone(), true);
        if offer.payload().is_none() {
            return refuse(self, Reason::TooMany);
        }
        tracing::info!(
            "files: offering {} ({}) to {device}",
            files::count(list.len()),
            files::size(total)
        );
        let tx = files::Sender::new(transfer, list.iter().map(|f| (f.id, f.size)).collect(), now);
        self.outgoing.insert(
            session,
            Outgoing {
                tx,
                paths,
                reading: None,
                hash: Sha256::new(),
                started: now,
            },
        );
        self.send(session, &offer);
    }

    /// Whatever may go now: parts within the window while the session's lane has room, and file ends.
    fn pump(&mut self, session: usize) {
        loop {
            if self.peers.get(&session).is_none_or(|p| !p.queue.is_empty()) {
                return;
            }
            let Some(o) = self.outgoing.get_mut(&session) else {
                return;
            };
            let Some(action) = o.tx.next(files::SEND_WINDOW, files::CHUNK_BYTES) else {
                return;
            };
            match action {
                SendAction::Part(file, offset, count) => {
                    let Some(bytes) = read_part(o, file, offset, count) else {
                        let actions = o.tx.stop(Reason::CantRead, true);
                        return self.sent(session, actions);
                    };
                    let total = o.tx.files.iter().find(|f| f.0 == file).map_or(0, |f| f.1);
                    self.push(
                        session,
                        Message::new(
                            files::FILE_CHUNK,
                            files::chunk::pack(file, total, offset, &bytes),
                        ),
                    );
                }
                SendAction::End(file) => {
                    let digest = std::mem::take(&mut o.hash).finalize();
                    o.reading = None;
                    let t = Transfer::end(o.tx.transfer, file, files::sha256_text(&digest));
                    self.send(session, &t);
                }
                _ => return,
            }
        }
    }

    fn sent(&mut self, session: usize, actions: Vec<SendAction>) {
        for a in actions {
            match a {
                SendAction::Send(t) => self.send(session, &t),
                SendAction::Part(..) | SendAction::End(_) => {}
                SendAction::Completed => {
                    let Some(o) = self.outgoing.remove(&session) else {
                        return;
                    };
                    let device = self.name(session);
                    let (n, bytes) = (o.tx.files.len(), o.tx.total_bytes());
                    tracing::info!(
                        "files: sent {} ({}) to {device} in {:.1} s",
                        files::count(n),
                        files::size(bytes),
                        self.now() - o.started
                    );
                    self.env.activity(crate::activity::Entry::files(
                        true,
                        true,
                        format!("Sent {} to {device}", files::count(n)),
                        format!("{} \u{b7} from this PC", files::size(bytes)),
                    ));
                }
                SendAction::Stopped(reason, by_peer) => {
                    if self.outgoing.remove(&session).is_none() {
                        return;
                    }
                    let device = self.name(session);
                    self.stopped(&device, &reason, by_peer, true, 0);
                }
            }
        }
    }

    // MARK: The clock

    fn tick(&mut self) {
        let now = self.now();
        let sessions: HashSet<usize> = self
            .incoming
            .keys()
            .chain(self.outgoing.keys())
            .copied()
            .collect();
        for s in sessions {
            if !self.env.paired(s) {
                self.stop(s, Reason::NotPaired, true);
                continue;
            }
            if let Some(i) = self.incoming.get_mut(&s) {
                let actions = i.rx.tick(now);
                self.receive(s, actions, &[]);
            }
            if let Some(o) = self.outgoing.get_mut(&s) {
                let actions = o.tx.tick(now);
                self.sent(s, actions);
            }
        }
        if self
            .pick
            .as_ref()
            .is_some_and(|p| now - p.at >= files::PANEL_LIMIT)
        {
            self.close_pick(Reason::NothingChosen, true);
        }
    }
}

fn flush(p: &mut Peer) {
    while let Some(m) = p.queue.pop_front() {
        match p.output.try_send(m) {
            Ok(()) => {}
            Err(tokio::sync::mpsc::error::TrySendError::Full(m)) => {
                p.queue.push_front(m);
                return;
            }
            Err(tokio::sync::mpsc::error::TrySendError::Closed(_)) => {
                p.queue.clear();
                return;
            }
        }
    }
}

/// `count` bytes of `file` from `offset`, read in order and hashed; `None` when they can't be read whole.
fn read_part(o: &mut Outgoing, file: u32, offset: u64, count: usize) -> Option<Vec<u8>> {
    let index = o.tx.files.iter().position(|f| f.0 == file)?;
    if o.reading.as_ref().is_none_or(|r| r.0 != index) {
        o.reading = Some((index, std::fs::File::open(&o.paths[index]).ok()?, 0));
        o.hash = Sha256::new();
    }
    let (_, handle, at) = o.reading.as_mut()?;
    if *at != offset {
        handle.seek(SeekFrom::Start(offset)).ok()?;
    }
    let mut bytes = vec![0; count];
    handle.read_exact(&mut bytes).ok()?;
    *at = offset + count as u64;
    o.hash.update(&bytes);
    Some(bytes)
}

fn is_disk_full(e: &std::io::Error) -> bool {
    e.kind() == std::io::ErrorKind::StorageFull || matches!(e.raw_os_error(), Some(39 | 112))
}

fn capitalized(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().chain(c).collect())
        .unwrap_or_default()
}

// MARK: The Open dialog

/// Shows the Open dialog in the host's desktop session for a device's Get Files, starting in `folder`.
/// `None` when it is cancelled or closed.
#[cfg(windows)]
pub fn open_dialog(title: &str, folder: &Path) -> Option<Vec<PathBuf>> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    use windows::core::HSTRING;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog
            .SetOptions(options | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)
            .ok()?;
        let _ = dialog.SetTitle(&HSTRING::from(title));
        let _ = dialog.SetOkButtonLabel(&HSTRING::from("Send"));
        if let Ok(item) =
            SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(folder), None)
        {
            let _ = dialog.SetFolder(&item);
        }
        dialog.Show(None).ok()?;
        let results = dialog.GetResults().ok()?;
        let mut out = vec![];
        for i in 0..results.GetCount().ok()? {
            let item = results.GetItemAt(i).ok()?;
            let name = item.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
            let path = name.to_string().ok();
            CoTaskMemFree(Some(name.0 as _));
            out.push(PathBuf::from(path?));
        }
        Some(out)
    }
}

/// Closes an Open dialog left up after its pick ended (timeout, lock, the device left): only this
/// process's own window with that title, never another app's.
#[cfg(windows)]
pub fn close_dialog(title: &str) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        FindWindowExW, GetWindowThreadProcessId, PostMessageW, WM_CLOSE,
    };
    use windows::core::HSTRING;
    let title = HSTRING::from(title);
    let me = std::process::id();
    let mut after = None;
    unsafe {
        while let Ok(hwnd) = FindWindowExW(None, after, None, &title) {
            if hwnd.is_invalid() {
                return;
            }
            let mut pid = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut pid));
            if pid == me {
                let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                return;
            }
            after = Some(hwnd);
        }
    }
}

// MARK: The host

impl Config {
    /// The hub's view of Settings › General.
    pub fn from_settings(settings: &crate::launch::AppSettings) -> Self {
        let folder = settings.files_folder.clone().unwrap_or_else(default_folder);
        Self {
            share: settings.share_files,
            place: place(&folder),
            folder,
        }
    }
}

/// The host as the hub sees it.
struct HostEnv {
    host: std::sync::Weak<crate::session::Host>,
    directory: PathBuf,
    /// Each open pick's dialog title, so a pick that ends can close its dialog.
    titles: std::sync::Arc<std::sync::Mutex<HashMap<u32, String>>>,
}
impl Env for HostEnv {
    fn reading(&self) -> Reading {
        // A host that has gone reads as off the console: nothing goes through.
        self.host
            .upgrade()
            .map_or(Reading::OffConsole, |h| h.lock_snapshot().reading)
    }
    fn paired(&self, session: usize) -> bool {
        self.host
            .upgrade()
            .is_some_and(|h| h.session_paired(session))
    }
    fn free_space(&self, folder: &Path) -> Option<u64> {
        free_space(folder)
    }
    fn pick(&self, hub: Hub, session: usize, transfer: u32, device: &str, folder: &Path) {
        let title = format!("Send files to {device} \u{2014} Palmstation");
        self.titles.lock().unwrap().insert(transfer, title.clone());
        let (folder, titles) = (folder.to_path_buf(), self.titles.clone());
        std::thread::spawn(move || {
            #[cfg(windows)]
            let paths = open_dialog(&title, &folder);
            #[cfg(not(windows))]
            let paths: Option<Vec<PathBuf>> = {
                let _ = (&title, &folder);
                None
            };
            titles.lock().unwrap().remove(&transfer);
            hub.picked(session, transfer, paths);
        });
    }
    fn close_pick(&self, transfer: u32) {
        let title = self.titles.lock().unwrap().remove(&transfer);
        #[cfg(windows)]
        if let Some(title) = title {
            close_dialog(&title);
        }
        #[cfg(not(windows))]
        let _ = title;
    }
    fn activity(&self, entry: crate::activity::Entry) {
        if let Err(e) = crate::activity::record(&self.directory, &entry) {
            tracing::warn!("activity: {e:#}");
        }
    }
}

/// Starts the hub for a host, from the saved settings.
pub fn start_for(host: &std::sync::Arc<crate::session::Host>) -> std::thread::JoinHandle<()> {
    let directory = host.identity.lock().unwrap().directory.clone();
    let settings = crate::launch::AppSettings::load(&directory);
    let env = HostEnv {
        host: std::sync::Arc::downgrade(host),
        directory,
        titles: Default::default(),
    };
    let config = Config::from_settings(&settings);
    host.files_share
        .store(config.share, std::sync::atomic::Ordering::Release);
    let (hub, worker) = Hub::start(env, config);
    let _ = host.files.set(hub);
    host.catalog.send_modify(|_| {});
    worker
}

/// A change in Settings › General: the hub follows it and devices hear of it in the next list.
pub fn apply(host: &crate::session::Host, settings: &crate::launch::AppSettings) {
    let config = Config::from_settings(settings);
    host.files_share
        .store(config.share, std::sync::atomic::Ordering::Release);
    if let Some(hub) = host.files.get() {
        hub.config(config);
    }
    host.catalog.send_modify(|_| {});
}

#[cfg(test)]
mod tests {
    #[cfg(windows)]
    #[test]
    fn moves_use_verbatim_paths_past_max_path() {
        assert_eq!(
            super::verbatim(Path::new(r"C:\a\b.txt")),
            PathBuf::from(r"\\?\C:\a\b.txt")
        );
        assert_eq!(
            super::verbatim(Path::new(r"\\server\share\b.txt")),
            PathBuf::from(r"\\?\UNC\server\share\b.txt")
        );
        assert_eq!(
            super::verbatim(Path::new(r"\\?\C:\a")),
            PathBuf::from(r"\\?\C:\a")
        );
        let dir = tempfile::tempdir().unwrap();
        let deep = (0..8).fold(dir.path().to_path_buf(), |p, _| p.join("x".repeat(40)));
        std::fs::create_dir_all(&deep).unwrap();
        let from = deep.join("from.partial");
        std::fs::write(&from, b"abc").unwrap();
        let to = deep.join("y".repeat(150));
        assert!(to.as_os_str().len() > 260);
        move_new(&from, &to).unwrap();
        assert_eq!(std::fs::read(&to).unwrap(), b"abc");
    }
    use super::*;
    use std::sync::{Arc, Mutex};

    #[derive(Clone, Default)]
    struct Fake {
        reading: Arc<Mutex<Option<Reading>>>,
        unpaired: Arc<Mutex<bool>>,
        pick: Arc<Mutex<Option<Vec<PathBuf>>>>,
        log: Arc<Mutex<Vec<crate::activity::Entry>>>,
    }
    impl Env for Fake {
        fn reading(&self) -> Reading {
            self.reading.lock().unwrap().unwrap_or(Reading::Unlocked)
        }
        fn paired(&self, _: usize) -> bool {
            !*self.unpaired.lock().unwrap()
        }
        fn pick(&self, hub: Hub, session: usize, transfer: u32, _: &str, _: &Path) {
            hub.picked(session, transfer, self.pick.lock().unwrap().clone());
        }
        fn activity(&self, entry: crate::activity::Entry) {
            self.log.lock().unwrap().push(entry);
        }
    }

    struct Rig {
        hub: Hub,
        env: Fake,
        out: tokio::sync::mpsc::Receiver<Message>,
        dir: tempfile::TempDir,
    }
    fn rig() -> Rig {
        let dir = tempfile::tempdir().unwrap();
        let env = Fake::default();
        let (hub, _) = Hub::start(
            env.clone(),
            Config {
                share: true,
                folder: dir.path().join("in"),
                place: "Downloads \u{203a} Palmdesk".into(),
            },
        );
        let (tx, out) = tokio::sync::mpsc::channel(64);
        hub.join(1, "iPhone".into(), true, tx);
        Rig { hub, env, out, dir }
    }
    impl Rig {
        async fn send(&self, t: Transfer) {
            self.hub
                .deliver(
                    1,
                    Message::new(files::FILE_TRANSFER, t.payload().unwrap()),
                    Reading::Unlocked,
                )
                .await;
        }
        async fn part(&self, id: u32, total: u64, offset: u64, bytes: &[u8]) {
            self.hub
                .deliver(
                    1,
                    Message::new(
                        files::FILE_CHUNK,
                        files::chunk::pack(id, total, offset, bytes),
                    ),
                    Reading::Unlocked,
                )
                .await;
        }
        async fn next(&mut self) -> Message {
            tokio::time::timeout(Duration::from_secs(5), self.out.recv())
                .await
                .expect("a message from the hub")
                .unwrap()
        }
        async fn next_transfer(&mut self) -> Transfer {
            let m = self.next().await;
            assert_eq!(m.kind, files::FILE_TRANSFER);
            Transfer::parse(&m.payload).unwrap()
        }
        fn kept(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.dir.path().join("in"))
                .map(|d| {
                    d.flatten()
                        .map(|e| e.file_name().to_string_lossy().into_owned())
                        .collect()
                })
                .unwrap_or_default();
            names.sort();
            names
        }
    }
    fn digest(bytes: &[u8]) -> String {
        files::sha256_text(&Sha256::digest(bytes))
    }
    fn file(id: u32, name: &str, size: u64) -> files::File {
        files::File {
            id,
            name: name.into(),
            size,
            kind: None,
        }
    }

    #[tokio::test]
    async fn parts_wait_on_the_bytes_the_hub_holds_and_the_count_drains() {
        use std::sync::atomic::Ordering;
        let r = rig();
        // Over the budget, deliver waits until the hub has taken the bytes it holds.
        r.hub.queued.fetch_add(QUEUED_BYTES + 1, Ordering::AcqRel);
        let waiting =
            tokio::time::timeout(Duration::from_millis(100), r.part(1, 3, 0, b"abc")).await;
        assert!(waiting.is_err(), "deliver went on over the budget");
        r.hub.queued.fetch_sub(QUEUED_BYTES + 1, Ordering::AcqRel);
        for _ in 0..50 {
            r.part(1, 3, 0, &[0; files::CHUNK_BYTES]).await;
        }
        for _ in 0..200 {
            if r.hub.queued.load(Ordering::Acquire) == 0 {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!(
            "{} bytes still counted",
            r.hub.queued.load(Ordering::Acquire)
        );
    }

    #[tokio::test]
    async fn a_device_sends_two_files_with_the_same_name_and_both_are_kept_apart() {
        let mut r = rig();
        std::fs::create_dir_all(r.dir.path().join("in")).unwrap();
        std::fs::write(r.dir.path().join("in").join("photo.jpg"), b"already here").unwrap();
        r.send(Transfer::offer(
            7,
            vec![file(1, "photo.jpg", 5), file(2, "../photo.jpg", 3)],
            false,
        ))
        .await;
        assert_eq!(r.next_transfer().await, Transfer::accepted(7));
        r.part(1, 5, 0, b"hel").await;
        assert_eq!(r.next_transfer().await, Transfer::ack(7, 1, 3));
        r.part(1, 5, 3, b"lo").await;
        assert_eq!(r.next_transfer().await, Transfer::ack(7, 1, 5));
        r.send(Transfer::end(7, 1, digest(b"hello"))).await;
        r.part(2, 3, 0, b"abc").await;
        assert_eq!(r.next_transfer().await, Transfer::ack(7, 2, 3));
        r.send(Transfer::end(7, 2, digest(b"abc"))).await;
        let done = r.next_transfer().await;
        assert_eq!(
            done.kept,
            Some(vec![
                "photo 2.jpg".to_string(),
                "File..-photo.jpg".to_string()
            ])
        );
        assert_eq!(done.place.as_deref(), Some("Downloads \u{203a} Palmdesk"));
        assert_eq!(
            r.kept(),
            vec!["File..-photo.jpg", "photo 2.jpg", "photo.jpg"]
        );
        assert_eq!(
            std::fs::read(r.dir.path().join("in").join("photo.jpg")).unwrap(),
            b"already here"
        );
        assert_eq!(
            std::fs::read(r.dir.path().join("in").join("photo 2.jpg")).unwrap(),
            b"hello"
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
        let log = r.env.log.lock().unwrap().clone();
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].title, "Received 2 files from iPhone");
        assert!(!log[0].detail.contains("photo"));
    }

    #[tokio::test]
    async fn a_wrong_hash_keeps_nothing() {
        let mut r = rig();
        r.send(Transfer::offer(7, vec![file(1, "a.txt", 2)], false))
            .await;
        r.next_transfer().await;
        r.part(1, 2, 0, b"hi").await;
        r.next_transfer().await;
        r.send(Transfer::end(7, 1, digest(b"no"))).await;
        assert_eq!(
            r.next_transfer().await,
            Transfer::cancel(7, Reason::Damaged)
        );
        assert!(r.kept().is_empty());
    }

    #[tokio::test]
    async fn cancel_mid_transfer_deletes_the_partial_and_keeps_finished_files() {
        let mut r = rig();
        r.send(Transfer::offer(
            7,
            vec![file(1, "a.txt", 1), file(2, "b.txt", 10)],
            false,
        ))
        .await;
        r.next_transfer().await;
        r.part(1, 1, 0, b"a").await;
        r.next_transfer().await;
        r.send(Transfer::end(7, 1, digest(b"a"))).await;
        r.part(2, 10, 0, b"half!").await;
        r.next_transfer().await;
        assert_eq!(r.kept().len(), 2, "a.txt and b's staging file");
        r.send(Transfer {
            reason: Some("cancelled".into()),
            ..Transfer::cancel(7, Reason::Cancelled)
        })
        .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(r.kept(), vec!["a.txt"]);
        let log = r.env.log.lock().unwrap().clone();
        assert_eq!(log[0].detail, "Stopped \u{b7} 1 file kept");
    }

    #[tokio::test]
    async fn the_lock_refuses_offers_and_stops_a_running_transfer() {
        let mut r = rig();
        r.hub
            .deliver(
                1,
                Message::new(
                    files::FILE_TRANSFER,
                    Transfer::offer(1, vec![file(1, "a", 1)], false)
                        .payload()
                        .unwrap(),
                ),
                Reading::ScreenLocked,
            )
            .await;
        assert_eq!(
            r.next_transfer().await,
            Transfer::refused(1, Reason::Locked)
        );
        r.send(Transfer::offer(2, vec![file(1, "a", 4)], false))
            .await;
        assert_eq!(r.next_transfer().await, Transfer::accepted(2));
        r.part(1, 4, 0, b"ab").await;
        r.next_transfer().await;
        *r.env.reading.lock().unwrap() = Some(Reading::ScreenLocked);
        assert_eq!(r.next_transfer().await, Transfer::cancel(2, Reason::Locked));
        assert!(r.kept().is_empty());
    }

    #[tokio::test]
    async fn the_switch_off_refuses_and_a_second_offer_while_one_runs_is_busy() {
        let mut r = rig();
        r.send(Transfer::offer(1, vec![file(1, "a", 4)], false))
            .await;
        r.next_transfer().await;
        r.send(Transfer::offer(2, vec![file(1, "a", 4)], false))
            .await;
        assert_eq!(r.next_transfer().await, Transfer::refused(2, Reason::Busy));
        r.hub.config(Config {
            share: false,
            folder: r.dir.path().join("in"),
            place: "x".into(),
        });
        assert_eq!(r.next_transfer().await, Transfer::cancel(1, Reason::Off));
        tokio::time::sleep(Duration::from_millis(1100)).await;
        r.send(Transfer::offer(3, vec![file(1, "a", 4)], false))
            .await;
        assert_eq!(r.next_transfer().await, Transfer::refused(3, Reason::Off));
    }

    #[tokio::test]
    async fn get_files_offers_the_picked_files_and_streams_them_within_the_window() {
        let mut r = rig();
        let src = r.dir.path().join("out.bin");
        let body: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&src, &body).unwrap();
        *r.env.pick.lock().unwrap() = Some(vec![src]);
        r.send(Transfer::pick(42)).await;
        let offer = r.next_transfer().await;
        assert_eq!(
            (offer.known_op(), offer.transfer, offer.asked),
            (Some(files::Op::Offer), Some(42), Some(true))
        );
        let f = offer.files.unwrap()[0].clone();
        assert_eq!((f.name.as_str(), f.size), ("out.bin", 200_000));
        r.send(Transfer::accepted(42)).await;
        let mut got = vec![];
        let mut unacked = 0;
        loop {
            let m = r.next().await;
            if m.kind == files::FILE_TRANSFER {
                let end = Transfer::parse(&m.payload).unwrap();
                assert_eq!(end.sha256, Some(digest(&body)));
                break;
            }
            assert_eq!(m.kind, files::FILE_CHUNK);
            let p = files::chunk::unpack(&m.payload).unwrap();
            assert_eq!(p.offset as usize, got.len());
            got.extend_from_slice(p.bytes);
            unacked += p.bytes.len();
            assert!(unacked <= files::SEND_WINDOW, "past the window");
            if unacked >= files::SEND_WINDOW || got.len() == body.len() {
                r.send(Transfer::ack(42, f.id, got.len() as u64)).await;
                unacked = 0;
            }
        }
        assert_eq!(got, body);
        r.send(Transfer::done(42, vec!["out.bin".into()], "Files".into()))
            .await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(r.env.log.lock().unwrap()[0].title, "Sent 1 file to iPhone");
    }

    #[tokio::test]
    async fn a_pick_with_nothing_chosen_says_so_and_a_device_that_takes_no_files_is_refused() {
        let mut r = rig();
        r.send(Transfer::pick(5)).await;
        assert_eq!(
            r.next_transfer().await,
            Transfer::cancel(5, Reason::NothingChosen)
        );
        let (tx, mut out) = tokio::sync::mpsc::channel(8);
        r.hub.join(2, "Old iPad".into(), false, tx);
        r.hub
            .deliver(
                2,
                Message::new(files::FILE_TRANSFER, Transfer::pick(6).payload().unwrap()),
                Reading::Unlocked,
            )
            .await;
        let m = tokio::time::timeout(Duration::from_secs(5), out.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            Transfer::parse(&m.payload).unwrap(),
            Transfer::cancel(6, Reason::Off)
        );
    }

    #[test]
    fn leftovers_go_and_folders_are_checked() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(".sill-00000001-00000002.partial"), b"x").unwrap();
        std::fs::write(dir.path().join("keep.txt"), b"x").unwrap();
        assert_eq!(clean_leftovers(dir.path()), 1);
        assert!(dir.path().join("keep.txt").exists());
        assert!(check_folder(&dir.path().join("new")).is_ok());
        std::fs::write(dir.path().join("plain"), b"x").unwrap();
        assert!(check_folder(&dir.path().join("plain")).is_err());
    }
}
