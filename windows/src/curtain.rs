//! The cover over this PC's screens while a device uses it, and the privacy rules' clock (`privacy`).
//!
//! The cover is a separate process (`sill-windows curtain --parent <pid>`): one black window per display, topmost,
//! click-through, and excluded from every capture (WDA_EXCLUDEFROMCAPTURE), so devices still see the desktop. It
//! drops by itself, whatever the host does: when the host closes its pipe or exits (its pipe breaks with it), when
//! the host's process ends, or when the host has not beaten for `QUIET` (a hung host). A Windows that cannot exclude
//! a window from capture never shows it, since the stream would go black.
//!
//! The cover watches this PC's own keyboard and mouse through raw input (a device's input is injected and carries no
//! device), tells the host about a key or click, and shows what to do for a few seconds.
use crate::{
    privacy::{self, Action, Hint, Local, Policy, Words},
    session::Host,
};
use anyhow::{Context, Result, bail};
use std::{
    cell::RefCell,
    io::{BufRead, Write},
    process::{Child, ChildStdin, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU64, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Threading::*},
        UI::{HiDpi::*, Input::*, WindowsAndMessaging::*},
    },
    core::{BOOL, w},
};

/// The cover drops when the host has been quiet this long.
pub const QUIET: Duration = Duration::from_secs(3);
const BEAT: Duration = Duration::from_millis(200);
/// How long the words stay after a key, click or movement here.
const HINT_FOR: Duration = Duration::from_secs(8);
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Ready,
    Failed(String),
    /// The cover is up but can't see this PC's keyboard and mouse.
    NoInput(String),
    Local(Local),
}

/// The host's handle on a running cover. Dropping it lifts the cover.
pub struct Curtain {
    child: Child,
    stdin: Option<ChildStdin>,
    events: mpsc::Receiver<Event>,
}
impl Curtain {
    pub fn raise(hint: Hint) -> Result<Self> {
        let exe = std::env::current_exe().context("own path")?;
        let mut child = Command::new(exe)
            .args(["curtain", "--parent", &std::process::id().to_string(), "--hint", hint.word()])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .context("start the cover")?;
        let stdout = child.stdout.take().context("cover output")?;
        let (tx, events) = mpsc::channel();
        std::thread::Builder::new().name("curtain-events".into()).spawn(move || {
            for line in std::io::BufReader::new(stdout).lines() {
                let Ok(line) = line else { break };
                let event = match line.split_once(' ').map_or((line.as_str(), ""), |(a, b)| (a, b)) {
                    ("ready", _) => Event::Ready,
                    ("failed", why) => Event::Failed(why.to_string()),
                    ("noinput", why) => Event::NoInput(why.to_string()),
                    ("key", _) => Event::Local(Local::Key),
                    ("click", _) => Event::Local(Local::Click),
                    ("move", _) => Event::Local(Local::Move),
                    _ => continue,
                };
                if tx.send(event).is_err() {
                    break;
                }
            }
        })?;
        let stdin = child.stdin.take();
        Ok(Self { child, stdin, events })
    }
    /// Keeps the cover up and says what its words are; false once the cover is gone.
    pub fn beat(&mut self, hint: Hint) -> bool {
        let alive = matches!(self.child.try_wait(), Ok(None));
        alive
            && self
                .stdin
                .as_mut()
                .is_some_and(|s| writeln!(s, "beat {}", hint.word()).and_then(|_| s.flush()).is_ok())
    }
    pub fn poll(&self) -> Vec<Event> {
        self.events.try_iter().collect()
    }
    pub fn pid(&self) -> u32 {
        self.child.id()
    }
}
impl Drop for Curtain {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = writeln!(stdin, "lift");
            let _ = stdin.flush();
        }
        let until = Instant::now() + Duration::from_millis(800);
        while Instant::now() < until {
            if !matches!(self.child.try_wait(), Ok(None)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
use std::os::windows::process::CommandExt;

/// The privacy rules' clock: sessions, the console's reading and the cover's keys in, the cover and locks out.
pub fn start(host: Arc<Host>) -> std::thread::JoinHandle<()> {
    std::thread::Builder::new()
        .name("privacy".into())
        .spawn(move || run(host))
        .expect("privacy thread")
}
fn run(host: Arc<Host>) {
    let mut policy = Policy::new(host.privacy_config());
    tracing::info!("{}", Words::start_line(policy.config()));
    let mut revision = u64::MAX;
    let mut reading = None;
    let mut curtain: Option<Curtain> = None;
    let mut retry_at: Option<Instant> = None;
    let mut sessions = 0;
    while !host.shutdown.load(Ordering::Acquire) {
        let now = Instant::now();
        let mut actions = policy.configure(host.privacy_config());
        {
            let mut presence = host.presence.lock().unwrap();
            if presence.revision != revision {
                revision = presence.revision;
                let away = presence.away();
                let departure = presence.take_departure();
                drop(presence);
                if away.len() > sessions {
                    wake_display();
                }
                sessions = away.len();
                actions.extend(policy.sessions(now, &away, departure));
            }
        }
        let now_reading = host.lock_snapshot().reading;
        if reading != Some(now_reading) {
            reading = Some(now_reading);
            let remote = {
                let mut presence = host.presence.lock().unwrap();
                if let Some(at) = host.secure.last_input() {
                    presence.secure_input(at);
                }
                presence.secure_input_since(now, privacy::REMOTE_UNLOCK)
            };
            actions.extend(policy.reading(now_reading, remote));
        }
        let mut gone = false;
        if let Some(c) = &curtain {
            for event in c.poll() {
                match event {
                    Event::Ready => {
                        tracing::info!(pid = c.pid(), "Privacy: this PC\u{2019}s screen is dark; devices still see its desktop.");
                    }
                    Event::Failed(why) => {
                        tracing::warn!("Privacy: Palmdesk couldn\u{2019}t darken this PC\u{2019}s screen: {why}");
                        host.set_curtain_note(Some(why));
                        gone = true;
                    }
                    Event::NoInput(why) => {
                        tracing::warn!("Privacy: the cover is up, but it can\u{2019}t see keys and clicks on this PC: {why}");
                        host.set_curtain_note(Some(format!("Keys and clicks on this PC go unseen: {why}")));
                    }
                    Event::Local(local) => actions.extend(policy.local(now, local)),
                }
            }
        }
        actions.extend(policy.tick(now));
        for action in actions {
            match action {
                Action::Say(line) => tracing::info!("{line}"),
                Action::Lock { sleep } => lock(sleep),
            }
        }
        let dark = policy.dark(now);
        if gone {
            curtain = None;
            retry_at = Some(now + Duration::from_secs(60));
        }
        match (curtain.as_mut(), dark) {
            (None, true) if retry_at.is_none_or(|t| now >= t) => match Curtain::raise(policy.hint()) {
                Ok(c) => {
                    host.set_curtain_note(None);
                    curtain = Some(c);
                }
                Err(e) => {
                    tracing::warn!("Privacy: the cover didn\u{2019}t start: {e:#}");
                    retry_at = Some(now + Duration::from_secs(10));
                }
            },
            (Some(c), true) => {
                if !c.beat(policy.hint()) {
                    tracing::warn!("Privacy: the cover ended by itself; starting it again in 10 s.");
                    curtain = None;
                    retry_at = Some(now + Duration::from_secs(10));
                }
            }
            (Some(_), false) => {
                curtain = None;
                tracing::info!("Privacy: this PC\u{2019}s screen is lit again.");
            }
            _ => {}
        }
        std::thread::sleep(BEAT);
    }
    drop(curtain);
}
fn lock(sleep: bool) {
    std::thread::spawn(move || unsafe {
        if let Err(e) = windows::Win32::System::Shutdown::LockWorkStation() {
            tracing::warn!("Privacy: Palmdesk couldn\u{2019}t lock this PC: {e}");
            return;
        }
        if sleep {
            // After the lock screen is up.
            std::thread::sleep(Duration::from_millis(1500));
            let _ = PostMessageW(Some(HWND_BROADCAST), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2));
        }
    });
}
/// A device connected: displays a lock put to sleep come back on.
fn wake_display() {
    use windows::Win32::System::Power::*;
    unsafe {
        SetThreadExecutionState(ES_DISPLAY_REQUIRED);
    }
}

// The cover itself, in its own process.

static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
static LAST_BEAT: AtomicU64 = AtomicU64::new(0);
static HINT: AtomicU8 = AtomicU8::new(0);
static LIFT: AtomicBool = AtomicBool::new(false);
static FIRST: AtomicIsize = AtomicIsize::new(0);
const WM_WAKE: u32 = WM_APP + 1;

fn millis() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}
fn hint_code(word: &str) -> u8 {
    match word {
        "shortcut" => 1,
        "back" => 2,
        "locking" => 3,
        _ => 0,
    }
}
/// The words on the cover: a title and what to do.
pub fn words(hint: u8) -> (&'static str, &'static str) {
    match hint {
        1 => (
            "This PC is in use from another device",
            "Keys and clicks here still reach its apps, unseen. To use it here, press Windows-L, then unlock it.",
        ),
        2 => ("A device was using this PC", "Press a key or click to see the screen."),
        3 => ("A device was using this PC", "It locks in a moment."),
        _ => (
            "This PC is in use from another device",
            "A key or click locks it. Unlock it here to use it, and its screen stays lit until every device has left.",
        ),
    }
}

struct Cover {
    windows: Vec<HWND>,
    hint_until: Option<Instant>,
    shown_hint: u8,
    last_move: Option<Instant>,
    parent: HANDLE,
}
thread_local! {
    static COVER: RefCell<Option<Cover>> = const { RefCell::new(None) };
}

fn say(line: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

/// `sill-windows curtain --parent <pid> [--hint <word>]`.
pub fn helper(args: &[String]) -> Result<()> {
    let value = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
    let parent: u32 = value("--parent").context("--parent")?.parse()?;
    HINT.store(hint_code(&value("--hint").unwrap_or_default()), Ordering::Release);
    LAST_BEAT.store(millis(), Ordering::Release);
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let parent = OpenProcess(PROCESS_SYNCHRONIZE, false, parent).context("the host")?;
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("PalmdeskCurtain"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        });
        let windows = match cover_displays() {
            Ok(windows) => windows,
            Err(e) => {
                say(&format!("failed {e:#}"));
                return Ok(());
            }
        };
        let first = windows[0];
        FIRST.store(first.0 as isize, Ordering::Release);
        let devices = [
            RAWINPUTDEVICE { usUsagePage: 1, usUsage: 6, dwFlags: RIDEV_INPUTSINK, hwndTarget: first },
            RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: first },
        ];
        if let Err(e) = RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32) {
            // The cover still covers; only keys here go unnoticed.
            say(&format!("noinput {e}"));
        }
        COVER.with(|c| {
            *c.borrow_mut() = Some(Cover { windows, hint_until: None, shown_hint: 255, last_move: None, parent })
        });
        SetTimer(Some(first), 1, 250, None);
        std::thread::Builder::new().name("curtain-beats".into()).spawn(|| {
            for line in std::io::stdin().lock().lines() {
                let Ok(line) = line else { break };
                if line == "lift" {
                    break;
                }
                if let Some(word) = line.strip_prefix("beat") {
                    LAST_BEAT.store(millis(), Ordering::Release);
                    HINT.store(hint_code(word.trim()), Ordering::Release);
                }
            }
            // The host lifted it, closed its pipe, or is gone.
            LIFT.store(true, Ordering::Release);
            let first = FIRST.load(Ordering::Acquire);
            let _ = PostMessageW(Some(HWND(first as *mut _)), WM_WAKE, WPARAM(0), LPARAM(0));
        })?;
        say("ready");
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        let _ = CloseHandle(parent);
    }
    Ok(())
}

/// The displays' rectangles, in physical pixels.
fn displays() -> Vec<RECT> {
    unsafe extern "system" fn each(monitor: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        unsafe {
            let list = &mut *(data.0 as *mut Vec<RECT>);
            let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(monitor, &mut info).as_bool() {
                list.push(info.rcMonitor);
            }
        }
        TRUE
    }
    let mut list: Vec<RECT> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut list as *mut _ as isize));
    }
    list
}

/// One black window per display, excluded from capture before it shows. Fails rather than show a window a capture
/// would see.
fn cover_displays() -> Result<Vec<HWND>> {
    let rects = displays();
    if rects.is_empty() {
        bail!("this PC reports no display");
    }
    let mut made = vec![];
    let result = (|| unsafe {
        for r in &rects {
            let hwnd = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT,
                w!("PalmdeskCurtain"),
                w!("Palmstation"),
                WS_POPUP,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                None,
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?;
            made.push(hwnd);
            SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA)?;
            SetWindowDisplayAffinity(hwnd, WDA_EXCLUDEFROMCAPTURE)
                .context("this version of Windows can\u{2019}t keep a window out of the stream")?;
            let mut affinity = 0;
            GetWindowDisplayAffinity(hwnd, &mut affinity)?;
            if affinity != WDA_EXCLUDEFROMCAPTURE.0 {
                bail!("Windows didn\u{2019}t keep the cover out of the stream");
            }
        }
        for hwnd in &made {
            let _ = ShowWindow(*hwnd, SW_SHOWNOACTIVATE);
            let _ = SetWindowPos(*hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        Ok(())
    })();
    if let Err(e) = result {
        for hwnd in made {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        return Err(e);
    }
    Ok(made)
}

impl Cover {
    fn lift(&mut self) {
        for hwnd in self.windows.drain(..) {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
        unsafe { PostQuitMessage(0) };
    }
    fn check(&mut self) {
        let quiet = millis().saturating_sub(LAST_BEAT.load(Ordering::Acquire)) > QUIET.as_millis() as u64;
        let parent_gone = unsafe { WaitForSingleObject(self.parent, 0) } == WAIT_OBJECT_0;
        if LIFT.load(Ordering::Acquire) || quiet || parent_gone {
            self.lift();
            return;
        }
        for hwnd in &self.windows {
            unsafe {
                let _ = SetWindowPos(*hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
        let shown = if self.hint_until.is_some_and(|t| Instant::now() < t) { HINT.load(Ordering::Acquire) } else { 255 };
        if shown != self.shown_hint {
            self.shown_hint = shown;
            self.invalidate();
        }
    }
    fn invalidate(&self) {
        for hwnd in &self.windows {
            unsafe {
                let _ = InvalidateRect(Some(*hwnd), None, true);
            }
        }
    }
    /// Displays came or went: a new set first, then the old one goes, so nothing shows between.
    fn relayout(&mut self) {
        let Ok(fresh) = cover_displays() else { return };
        let old = std::mem::replace(&mut self.windows, fresh);
        let first = self.windows[0];
        FIRST.store(first.0 as isize, Ordering::Release);
        unsafe {
            let devices = [
                RAWINPUTDEVICE { usUsagePage: 1, usUsage: 6, dwFlags: RIDEV_INPUTSINK, hwndTarget: first },
                RAWINPUTDEVICE { usUsagePage: 1, usUsage: 2, dwFlags: RIDEV_INPUTSINK, hwndTarget: first },
            ];
            let _ = RegisterRawInputDevices(&devices, size_of::<RAWINPUTDEVICE>() as u32);
            SetTimer(Some(first), 1, 250, None);
            for hwnd in old {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
    fn touched(&mut self, local: Local) {
        let now = Instant::now();
        if local == Local::Move {
            if self.last_move.is_some_and(|t| now.duration_since(t) < Duration::from_secs(1)) {
                return;
            }
            self.last_move = Some(now);
        }
        say(match local {
            Local::Key => "key",
            Local::Click => "click",
            Local::Move => "move",
        });
        self.hint_until = Some(now + HINT_FOR);
        self.check();
    }
}

/// A raw input report from this PC's own keyboard or mouse; `None` for a device's (injected) input.
fn physical(l: LPARAM) -> Option<Local> {
    unsafe {
        let mut input = RAWINPUT::default();
        let mut size = size_of::<RAWINPUT>() as u32;
        let read = GetRawInputData(
            HRAWINPUT(l.0 as *mut _),
            RID_INPUT,
            Some((&mut input as *mut RAWINPUT).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        );
        if read == u32::MAX || input.header.hDevice.is_invalid() {
            return None;
        }
        match input.header.dwType {
            1 => (u32::from(input.data.keyboard.Flags) & RI_KEY_BREAK == 0).then_some(Local::Key),
            0 => {
                let mouse = input.data.mouse;
                let buttons = mouse.Anonymous.Anonymous.usButtonFlags;
                if buttons & 0x0155 != 0 {
                    Some(Local::Click)
                } else if mouse.lLastX != 0 || mouse.lLastY != 0 {
                    Some(Local::Move)
                } else {
                    None
                }
            }
            _ => None,
        }
    }
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut ps = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut ps);
        let mut r = RECT::default();
        let _ = GetClientRect(hwnd, &mut r);
        FillRect(dc, &r, HBRUSH(GetStockObject(BLACK_BRUSH).0));
        let shown = COVER.with(|c| c.try_borrow().ok().and_then(|c| c.as_ref().map(|c| c.shown_hint)).unwrap_or(255));
        if shown != 255 {
            let scale = GetDpiForWindow(hwnd).max(96) as i32;
            let px = |pt: i32| -(pt * scale / 72);
            let (title, line) = words(shown);
            SetBkMode(dc, TRANSPARENT);
            let mid = (r.top + r.bottom) / 2;
            for (text, size, weight, color, top) in
                [(title, 20, 600, 0x00b0b0b0u32, mid - 60 * scale / 96), (line, 13, 400, 0x00808080, mid)]
            {
                let font = CreateFontW(
                    px(size),
                    0,
                    0,
                    0,
                    weight,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    0,
                    w!("Segoe UI"),
                );
                let old = SelectObject(dc, font.into());
                SetTextColor(dc, COLORREF(color));
                let mut wide: Vec<u16> = text.encode_utf16().collect();
                let margin = (r.right - r.left) / 6;
                let mut place = RECT { left: r.left + margin, top, right: r.right - margin, bottom: top + 120 * scale / 96 };
                DrawTextW(dc, &mut wide, &mut place, DT_CENTER | DT_WORDBREAK);
                SelectObject(dc, old);
                let _ = DeleteObject(font.into());
            }
        }
        let _ = EndPaint(hwnd, &ps);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_PAINT => {
            paint(hwnd);
            return LRESULT(0);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_INPUT => {
            if let Some(local) = physical(l) {
                COVER.with(|c| {
                    if let Ok(mut c) = c.try_borrow_mut()
                        && let Some(c) = c.as_mut()
                    {
                        c.touched(local);
                    }
                });
            }
        }
        WM_TIMER | WM_WAKE => {
            COVER.with(|c| {
                if let Ok(mut c) = c.try_borrow_mut()
                    && let Some(c) = c.as_mut()
                {
                    c.check();
                }
            });
            return LRESULT(0);
        }
        // Sent to every top-level window: the first cover lays them all out once.
        WM_DISPLAYCHANGE if hwnd.0 as isize == FIRST.load(Ordering::Acquire) => {
            COVER.with(|c| {
                if let Ok(mut c) = c.try_borrow_mut()
                    && let Some(c) = c.as_mut()
                {
                    c.relayout();
                }
            });
        }
        // Never closed by anyone but the host or the failsafe.
        WM_CLOSE => return LRESULT(0),
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_hint_has_words() {
        for word in ["locks", "shortcut", "back", "locking"] {
            let (title, line) = words(hint_code(word));
            assert!(!title.is_empty() && !line.is_empty());
        }
        assert_eq!(hint_code(Hint::Shortcut.word()), 1);
    }
}
