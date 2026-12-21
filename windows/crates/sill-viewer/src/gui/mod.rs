//! Native Win32 shell. TLS/decode/presentation run together off the UI thread.
// Command ids are matched in one `match`; two arms with the same id would make one dead.
#![deny(unreachable_patterns)]
mod cursor;
pub mod drive;
mod effects;
pub mod flyout;
mod gestures;
mod hook;
mod host_menus;
mod pen;
pub mod pairing;
mod password;
mod picture;
mod render;
pub mod settings;
mod shell;
pub mod source_picker;
mod still;
mod clip;
mod sync;
pub mod status;
pub mod stream_panel;
mod files;
mod record;
pub mod this_pc;
mod ui;
mod zoom;

use crate::{
    decode::{Device, HevcDecoder, Mode},
    discovery::{self, Found, Row},
    hosts::{Endpoint, HostStore, SavedHost},
    identity, input,
    interaction::{FrameRect, Keyboard},
    keymap::KeyMode,
    session::{self, Command, Event, Observer},
    video::{Decoder, Parameters, Rgba},
};
use anyhow::{Context, Result, ensure};
type LiveLink = session::Prepared;
/// How long a fresh Devices window shows placeholder tiles before it calls the list empty.
const LOOKING: Duration = Duration::from_secs(4);
fn presence_of(row: &Row, saved: &[SavedHost]) -> crate::design::Presence {
    let host = saved.iter().find(|h| Some(&h.id) == row.id.as_ref());
    crate::design::presence(
        row.nearby,
        host.is_none() && row.door == discovery::Door::PairingRequired,
        host.and_then(|h| h.last_connected),
        sill_core::wire::now(),
    )
}
use sill_core::payloads::{CursorShape, InputEvent, PointerAction, StreamSource};
use std::{
    cell::RefCell,
    fs::{File, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
        UI::{
            Controls::*, HiDpi::*, Input::Ime::*, Input::KeyboardAndMouse::*,
            Shell::SetWindowSubclass, WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

const CAPTURE_READY: u32 = WM_APP + 21;
const MENU_DONE: u32 = WM_APP + 22;
const EVENT_MESSAGE: u32 = WM_APP + 1;
pub(super) const KEY_MESSAGE: u32 = WM_APP + 2;
// Read-only driver handshake: bit 0 = frame ready, bit 1 = captured, bit 2 = exact keys.
pub(super) const INPUT_STATE_MESSAGE: u32 = WM_APP + 3;
const CONNECT: usize = 100;
const REMOVE: usize = 101;
const HOST_KEYS: usize = 102;
const HOST_SHORTCUTS: usize = 112;
const HOST_EXACT: usize = 113;
/// A saved host's Group menu (`crate::groups`): None, New Group…, and the names from GROUP_PICK on.
const GROUP_NONE: usize = 114;
const GROUP_NEW: usize = 115;
const GROUP_PICK: usize = 140;
const GROUP_PICK_LAST: usize = 199;
const LIST: usize = 103;
const MANUAL: usize = 104;
const RECONNECT: usize = 105;
const CLOSE: usize = 106;
const FULLSCREEN: usize = 107;
const CAPTURE: usize = 108;
const SOURCE_PICKER: usize = 109;
const CONNECT_WINDOW: usize = 110;
const DISCONNECT: usize = 200;
const CAD: usize = 201;
const SEND_KEYS: usize = 202;
const MAC: usize = 210;
const EXACT: usize = 211;
const FIT: usize = 220;
const ONE: usize = 221;
const STATS: usize = 222;
/// View → Pinch zooms the host (`gui::gestures`).
const PINCH_HOST: usize = 244;
/// View → Pen pressure and tilt (`gui::pen`).
const PEN_PRESSURE: usize = 245;
const NEXT_DISPLAY: usize = 225;
const STOP_RECONNECT: usize = 226;
/// The toolbar's Stream settings button: the host's settings, from here.
const STREAM_SETTINGS: usize = 250;
/// The toolbar's Aa (`crate::text_size`), and its menu's entries from Off up.
const TEXT_SIZE: usize = 252;
const TEXT_SIZE_PICK: usize = 260;
const TEXT_SIZE_PICK_LAST: usize = TEXT_SIZE_PICK + crate::text_size::SCALES.len();
/// The reconnect overlay's surface: a child window, because the lost session's
/// swapchain can keep covering the stream window's own painting.
const RECONNECT_SURFACE: usize = 227;
pub(super) const RECREATE_DEVICE: usize = 223;
const SOURCE: usize = 1000;
const SS_CENTER: u32 = 1;
const SS_OWNERDRAW: u32 = 0x0D;
const SS_RIGHT: u32 = 2;
const TILE_BASE: usize = 10000;
const DIALOG_OK: usize = 300;
const DIALOG_CANCEL: usize = 301;
const DETAILS_CLOSE: usize = 120;
const OPEN_SETTINGS: usize = 121;
/// Pane pages, by `Page::ALL` index.
const PAGE_BASE: usize = 130;

unsafe fn smsg(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_SETFONT {
        effects::defer(move || unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                SendMessageW(hwnd, msg, Some(w), Some(l));
            }
        });
        LRESULT(0)
    } else {
        unsafe { SendMessageW(hwnd, msg, Some(w), Some(l)) }
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn text(hwnd: HWND) -> String {
    unsafe {
        let mut b = vec![0; GetWindowTextLengthW(hwnd).max(0) as usize + 1];
        let n = GetWindowTextW(hwnd, &mut b);
        String::from_utf16_lossy(&b[..n as usize])
    }
}
fn set_text(hwnd: HWND, s: &str) {
    let text = wide(s);
    effects::defer(move || unsafe {
        if IsWindow(Some(hwnd)).as_bool() {
            let _ = SetWindowTextW(hwnd, PCWSTR(text.as_ptr()));
        }
    });
}
fn error(hwnd: HWND, s: &str) {
    tracing::error!("{s}");
    unsafe {
        MessageBoxW(
            Some(hwnd),
            PCWSTR(wide(s).as_ptr()),
            w!("Palmdesk Viewer"),
            MB_OK | MB_ICONERROR,
        );
    }
}

pub use crate::options::Options;
#[derive(Clone, Copy)]
struct Settings {
    size: [u32; 2],
    fit: bool,
    repaint: bool,
    dpi: f64,
    /// The window's own zoom of the picture (`zoom`): the renderer draws through it.
    zoom: crate::zoom::ViewZoom,
}
struct RefreshedHosts {
    saved: Vec<SavedHost>,
    previews: Vec<crate::preview::Loaded>,
    local: Vec<std::net::IpAddr>,
    own: Option<String>,
}
enum UiEvent {
    Found(Vec<Found>),
    Paired(u64, std::result::Result<Box<(SavedHost, LiveLink)>, String>),
    Refreshed(u64, std::result::Result<RefreshedHosts, String>),
    Stored(std::result::Result<(), String>),
    Resolved(u64, Endpoint, std::result::Result<SavedHost, String>),
    Session(u64, Event),
    Ended(u64, Box<Ended>),
    Frame(u64, [u32; 2]),
    /// A keyframe was presented while "Unlocking…" waited for one.
    Keyframe(u64),
    Stats(u64, serde_json::Value),
    /// The dial's discovery listed the host on this network.
    Nearby(u64, bool),
}
/// A session worker's last word.
struct Ended {
    reason: String,
    pairing_needed: bool,
    ending: crate::reconnect::Ending,
    /// The last frame, read back when the session ended by itself.
    last: Option<Rgba>,
}
/// The automatic reconnect of a session that dropped (crate::reconnect).
struct Reconnecting {
    clock: crate::reconnect::Clock,
    /// The clock's zero: when the session was lost.
    began: Instant,
    /// Why it was lost, as the overlay says it.
    reason: String,
    /// When the next dial is due, while waiting between dials.
    due: Option<f64>,
    last: Option<still::Still>,
}
impl Reconnecting {
    fn now(&self) -> f64 {
        self.began.elapsed().as_secs_f64()
    }
}
#[derive(Clone)]
struct Notify {
    tx: mpsc::Sender<UiEvent>,
    hwnd: usize,
}
impl Notify {
    fn send(&self, event: UiEvent) {
        if self.tx.send(event).is_ok() {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd as *mut _)),
                    EVENT_MESSAGE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}
struct Counts {
    presented: u64,
    since: Instant,
    frame: [u32; 2],
    decode_ms: Vec<f64>,
}
struct PresentDecoder {
    decoder: HevcDecoder,
    renderer: Option<render::Renderer>,
    hwnd: usize,
    parameters: Option<Parameters>,
    settings: Arc<Mutex<Settings>>,
    counts: Rc<RefCell<Counts>>,
    notify: Notify,
    generation: u64,
    /// Set by the window while "Unlocking…" waits: the next keyframe presented says so, once.
    want_keyframe: Arc<AtomicBool>,
}
impl Decoder for PresentDecoder {
    fn configure(&mut self, p: &Parameters) -> Result<()> {
        self.decoder.configure(p)?;
        self.parameters = Some(p.clone());
        Ok(())
    }
    fn decode(&mut self, b: &[u8], ts: f64) -> Result<usize> {
        let start = Instant::now();
        let keyframe = self.want_keyframe.load(Ordering::Acquire) && crate::link_status::annex_b_keyframe(b);
        let result = self.decoder.decode(b, ts);
        self.counts
            .borrow_mut()
            .decode_ms
            .push(start.elapsed().as_secs_f64() * 1000.);
        let n = match result {
            Ok(n) => n,
            Err(e) if self.decoder.device_lost() => return self.recover_device(e).map(|_| 0),
            Err(e) => return Err(e),
        };
        if n > 0
            && let Some(frame) = self.decoder.latest_frame()
        {
            let settings = *self
                .settings
                .lock()
                .map_err(|_| crate::video::FatalPresentation("render settings poisoned".into()))?;
            if let Ok(mut current) = self.settings.lock() {
                current.repaint = true;
            }
            if let Err(e) = self.present(&frame, settings) {
                drop(frame);
                return self.presentation_error(e).map(|_| 0);
            }
            if keyframe && self.want_keyframe.swap(false, Ordering::AcqRel) {
                self.notify.send(UiEvent::Keyframe(self.generation));
            }
        }
        Ok(n)
    }
    fn redraw(&mut self) -> Result<()> {
        let settings = *self
            .settings
            .lock()
            .map_err(|_| crate::video::FatalPresentation("render settings poisoned".into()))?;
        if settings.repaint
            && let Some(frame) = self.decoder.latest_frame()
            && let Err(e) = self.present(&frame, settings)
        {
            drop(frame);
            self.presentation_error(e)?;
        }
        Ok(())
    }
    fn reset(&mut self) {
        self.decoder.reset()
    }
    fn recreate_device(&mut self) -> Result<()> {
        self.recover_device(anyhow::anyhow!("explicit local device recreation check"))
    }
    fn rgba(&mut self) -> Result<Rgba> {
        self.decoder.rgba()
    }
    fn name(&self) -> &str {
        self.decoder.name()
    }
    fn adapter(&self) -> &str {
        self.decoder.adapter()
    }
}
/// A session's end keeps a picture of the host's last frame for its tile, if the
/// host is saved (only a saved host has a tile that shows one). Runs on the
/// session's own thread; a frame that came out black keeps the older picture.
fn keep_preview(directory: &Path, store: &HostStore, id: &str, decoder: &mut PresentDecoder) {
    let saved = store
        .load()
        .is_ok_and(|hosts| hosts.iter().any(|h| h.id == id));
    if !saved {
        return;
    }
    match decoder
        .rgba()
        .and_then(|frame| crate::preview::save(directory, id, &frame))
    {
        Ok(kept) => tracing::info!(kept, "session-end preview"),
        Err(e) => tracing::info!("no session-end preview: {e:#}"),
    }
}
impl PresentDecoder {
    fn presentation_error(&mut self, e: anyhow::Error) -> Result<()> {
        use windows::Win32::Graphics::Dxgi::{DXGI_ERROR_DEVICE_REMOVED, DXGI_ERROR_DEVICE_RESET};
        let lost = self.decoder.device_lost()
            || e.downcast_ref::<windows::core::Error>().is_some_and(|e| {
                matches!(
                    e.code(),
                    DXGI_ERROR_DEVICE_REMOVED | DXGI_ERROR_DEVICE_RESET
                )
            });
        if lost {
            self.recover_device(e)
        } else {
            Err(crate::video::FatalPresentation(format!("presentation failed: {e:#}")).into())
        }
    }
    fn recover_device(&mut self, cause: anyhow::Error) -> Result<()> {
        // Drop the old swapchain before creating another for this HWND.
        if let Some(renderer) = self.renderer.take() {
            renderer.retire();
        }
        let result = (|| -> Result<()> {
            let device = Device::new()?;
            self.decoder = HevcDecoder::with_device(Mode::Auto, Some(device.clone()))?;
            self.renderer = Some(render::Renderer::new(HWND(self.hwnd as *mut _), device)?);
            if let Some(p) = &self.parameters {
                self.decoder.configure(p)?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            return Err(crate::video::FatalPresentation(format!(
                "device recreation failed: {e:#}; original: {cause:#}"
            ))
            .into());
        }
        tracing::warn!("D3D11 device recreated: {cause:#}");
        // Core recovery requests a keyframe and discards dependent frames.
        anyhow::bail!("device recreated; keyframe required")
    }
    fn present(&mut self, frame: &crate::decode::DecodedFrame, settings: Settings) -> Result<()> {
        if self
            .renderer
            .as_mut()
            .context("missing renderer")?
            .present(frame, settings.size, settings.fit, settings.zoom)?
            .is_some()
        {
            if let Ok(mut current) = self.settings.lock()
                && current.size == settings.size
                && current.fit == settings.fit
                && current.zoom == settings.zoom
            {
                current.repaint = false;
            }
            let mut c = self.counts.borrow_mut();
            c.presented += 1;
            let (w, h) = frame.size();
            if c.frame != [w, h] {
                c.frame = [w, h];
                self.notify.send(UiEvent::Frame(self.generation, c.frame));
            }
        }
        Ok(())
    }
}
struct Bridge {
    notify: Notify,
    generation: u64,
    counts: Rc<RefCell<Counts>>,
    capture: Arc<AtomicBool>,
    stats: Option<File>,
}
impl Observer for Bridge {
    fn event(&mut self, event: Event) -> Result<()> {
        if let Event::Stats(stats) = event {
            let mut c = self.counts.borrow_mut();
            c.decode_ms.sort_by(f64::total_cmp);
            let percentile = |q: f64| {
                c.decode_ms
                    .get(((c.decode_ms.len().saturating_sub(1)) as f64 * q).ceil() as usize)
                    .copied()
                    .unwrap_or(0.)
            };
            let mut v = serde_json::to_value(stats)?;
            v["decode_ms_p50"] = serde_json::json!(percentile(0.5));
            v["decode_ms_p95"] = serde_json::json!(percentile(0.95));
            c.decode_ms.clear();
            v["fps_presented"] =
                serde_json::json!(c.presented as f64 / c.since.elapsed().as_secs_f64().max(0.001));
            v["capture"] = serde_json::json!(self.capture.load(Ordering::Acquire));
            c.presented = 0;
            c.since = Instant::now();
            if let Some(f) = self.stats.as_mut() {
                serde_json::to_writer(&mut *f, &v)?;
                f.write_all(b"\n")?;
                f.flush()?;
            }
            self.notify.send(UiEvent::Stats(self.generation, v));
        } else {
            self.notify.send(UiEvent::Session(self.generation, event));
        }
        Ok(())
    }
}
struct Dialog {
    hwnd: HWND,
    edit: HWND,
    status: HWND,
    address: Option<HWND>,
    connect: HWND,
    busy: bool,
    id: u64,
    address_error: HWND,
    title: HWND,
    /// New Group…: the saved host the name is for.
    naming: Option<String>,
    /// The Password dialog (`password`).
    password: bool,
}
struct App {
    hwnd: HWND,
    is_stream: bool,
    streams: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>>,
    requests: Arc<crate::instance::Inbox<Options>>,
    request_options: Option<Options>,
    toolbar: Vec<HWND>,
    toolbar_panel: HWND,
    tooltip: HWND,
    tooltip_names: Vec<Vec<u16>>,
    theme: ui::Theme,
    grid: HWND,
    tiles: Vec<HWND>,
    hover: Vec<f64>,
    scroll: i32,
    empty: HWND,
    page: crate::design::Page,
    page_anim: f64,
    details_anim: f64,
    /// Pane selection bar's top, in pixels; negative until first placed.
    bar: f64,
    pane_hover: Option<crate::design::Page>,
    settings_hover: bool,
    /// This PC and Activity: host facts, hover, copy feedback, filter chip.
    pc: Option<this_pc::Status>,
    hosting: bool,
    page_hover: Option<this_pc::Target>,
    copied: Option<(usize, Instant)>,
    chip: usize,
    chip_x: f64,
    tracking: bool,
    /// Per-tile entrance progress; starts below zero to stagger.
    appear: Vec<f64>,
    seen: std::collections::HashSet<String>,
    brand: HICON,
    details_close: HWND,
    looking_until: Instant,
    was_looking: bool,
    toolbar_seen: Instant,
    toolbar_visible: bool,
    fullscreen_restore: Option<RECT>,
    directory: PathBuf,
    options: Options,
    notify: Notify,
    rx: mpsc::Receiver<UiEvent>,
    stop: Arc<AtomicBool>,
    list: HWND,
    manual: HWND,
    status: HWND,
    children: Vec<HWND>,
    rows: Vec<Row>,
    found: Vec<Found>,
    saved: Vec<SavedHost>,
    /// Saved hosts' groups, and the Devices grid's sections in row order: (title, tile count). The
    /// rows are kept section by section; a single untitled section is the flat grid.
    groups: crate::groups::Groups,
    sections: Vec<(Option<String>, usize)>,
    /// Each saved host's last-screen picture, by id, for its tile.
    previews: std::collections::HashMap<String, picture::Preview>,
    store_busy: bool,
    store_writing: bool,
    lookup: crate::address::Lookup,
    dialog: Option<Dialog>,
    dialog_id: u64,
    refresh_id: u64,
    menu_open: bool,
    menu_exiting: bool,
    pending_catalog: Option<serde_json::Value>,
    worker: Option<std::thread::JoinHandle<()>>,
    input_epoch: Arc<AtomicU32>,
    commands: Option<tokio::sync::mpsc::UnboundedSender<Command>>,
    /// The Mac's password sheets: the banner, the toolbar's key and the Password dialog.
    password: password::State,
    generation: u64,
    settings: Arc<Mutex<Settings>>,
    capture: Arc<AtomicBool>,
    capture_on_frame: bool,
    hook: Option<hook::Hook>,
    keyboard: Keyboard,
    host: Option<SavedHost>,
    sources: Vec<(u32, String)>,
    source: String,
    menu_bar: HMENU,
    source_menu: HMENU,
    keys_menu: HMENU,
    view_menu: HMENU,
    frame: [u32; 2],
    cursor_shape: Option<CursorShape>,
    cursor_rgba: Option<image::RgbaImage>,
    cursor: Option<cursor::Cursor>,
    cursor_scale: [f64; 2],
    xy: [f64; 2],
    buttons: u8,
    resize_at: Option<Instant>,
    show_stats: bool,
    stats: serde_json::Value,
    /// A touchpad's two-finger scroll in progress, and its coast (`gui::gestures`).
    wheel: crate::gestures::Scroll,
    /// A pinch going to the host.
    pinch: crate::gestures::Pinch,
    /// View → Pinch zooms the host: off, a pinch zooms the picture here.
    pinch_on_host: bool,
    /// The host's window list `pinch`: it takes `magnify` and `rotate`.
    host_pinch: Option<u64>,
    /// View → Pen pressure and tilt: off, a pen is the mouse's, as Windows makes it.
    pen_pressure: bool,
    /// The host's window list `pencil`: it takes kind 45.
    host_pencil: Option<u64>,
    /// The pen's stroke and hover as kind 45 (`crate::pen`).
    pen: crate::pen::WindowsPen,
    /// TEST ONLY (`SILL_TEST_PEN`): when to draw the test stroke, and since when.
    pen_test: Option<(f64, bool)>,
    pen_test_since: Option<Instant>,
    ime: bool,
    ime_high: Option<u16>,
    /// Last left press forwarded to the host, in frame fractions: the IME's stand-in caret.
    ime_at: Option<[f64; 2]>,
    unicode_packet: bool,
    closing: bool,
    cancel_connect: Arc<AtomicBool>,
    reconnecting: Option<Reconnecting>,
    /// The last dial found the host on this network (Bonjour), or its address is local.
    host_nearby: bool,
    /// The host's displays while it has two or more; the Desktop streams when `desktop_active`.
    displays: Option<crate::desktop::Displays>,
    /// The host's last window list, for the source picker.
    picker_catalog: serde_json::Value,
    desktop_active: bool,
    /// Aa: the scale this window asks the host to size a streamed window at (none: Off), and
    /// whether a window streams, the only time it applies (`crate::text_size`).
    text_scale: Option<f64>,
    window_active: bool,
    /// `SILL_TEST_TEXT_SIZE` with `,menu`: when to open Aa's menu, once, for a harness photo.
    text_size_test_menu: Option<Instant>,
    /// The host's sound, its Mute, the clipboard both ways and the note under the toolbar.
    sync: sync::Sync,
    host_menus: host_menus::Menus,
    files: files::Files,
    record: record::Record,
    /// The link's line under the toolbar and a locked host's cover (`status`).
    link_status: status::Status,
    /// The window's zoom of the picture and its level's pill (`zoom`).
    zoom: zoom::Zoom,
    /// When the display indicator last changed number, for its accent flash.
    display_changed: Option<Instant>,
    /// Stream settings: the host's kind 16, this window's unanswered picks, and what the panel shows.
    ledger: crate::stream_settings::Ledger,
    ledger_since: Instant,
    settings_problem: Option<String>,
    panel_view: Option<crate::stream_settings::View>,
}
impl App {
    fn frame_path(&self) -> PathBuf {
        self.directory.join(if self.is_stream {
            format!(
                "stream-frame-m2-{}.json",
                self.host
                    .as_ref()
                    .map(|h| h.id.as_str())
                    .unwrap_or("address")
            )
        } else {
            "connect-frame-m2.json".into()
        })
    }
    fn save_frame(&self) {
        unsafe {
            if self.fullscreen_restore.is_some()
                || IsZoomed(self.hwnd).as_bool()
                || IsIconic(self.hwnd).as_bool()
            {
                return;
            }
            let mut r = RECT::default();
            if GetWindowRect(self.hwnd, &mut r).is_ok() {
                let _ = std::fs::write(
                    self.frame_path(),
                    serde_json::to_vec(&[
                        r.left,
                        r.top,
                        (r.right - r.left) * 96 / self.theme.dpi as i32,
                        (r.bottom - r.top) * 96 / self.theme.dpi as i32,
                    ])
                    .unwrap(),
                );
            }
        }
    }
    fn restore_frame(&self) {
        if let Ok(bytes) = std::fs::read(self.frame_path())
            && let Ok([x, y, w, h]) = serde_json::from_slice::<[i32; 4]>(&bytes)
        {
            unsafe {
                let mut info = MONITORINFO {
                    cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
                if GetMonitorInfoW(monitor, &mut info).as_bool() {
                    let r = info.rcWork;
                    let mut dpi = self.theme.dpi;
                    let mut y_dpi = dpi;
                    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut y_dpi);
                    let (w, h) = crate::design::restored_size(
                        [w, h],
                        [r.right - r.left, r.bottom - r.top],
                        dpi,
                        self.is_stream,
                    );
                    let hwnd = self.hwnd;
                    let x = x.clamp(r.left, (r.right - w).max(r.left));
                    let y = y.clamp(r.top, (r.bottom - h).max(r.top));
                    effects::defer(move || {
                        // Move monitors first. Apply the saved size after WM_DPICHANGED's
                        // suggested rectangle, so it cannot overwrite the restored DIP size.
                        let _ = SetWindowPos(hwnd, None, x, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER);
                        let _ = effects::position(hwnd, None, x, y, w, h, SWP_NOZORDER);
                    });
                }
            }
        }
    }
    fn store(&self) -> HostStore {
        HostStore::new(&self.directory)
    }
    /// Orders the rows section by section (`crate::groups::sections`). Only a saved host has a group.
    fn arrange(&mut self, saved: &[SavedHost]) {
        let sections = crate::groups::sections(
            &self.rows,
            |r| r.id.as_deref().filter(|id| saved.iter().any(|h| h.id == *id)),
            &self.groups,
        );
        let mut rows: Vec<Option<Row>> = std::mem::take(&mut self.rows)
            .into_iter()
            .map(Some)
            .collect();
        self.sections = sections
            .iter()
            .map(|s| (s.title.clone(), s.items.len()))
            .collect();
        self.rows = sections
            .iter()
            .flat_map(|s| s.items.iter())
            .filter_map(|&i| rows[i].take())
            .collect();
    }
    /// The Devices grid's tiles and section headers for a content `width`.
    fn grid_layout(&self, width: i32, scroll: i32) -> crate::design::GridLayout {
        let counts: Vec<usize> = self.sections.iter().map(|s| s.1).collect();
        let (counts, headed) = if counts.iter().sum::<usize>() == self.rows.len() {
            (counts, self.sections.iter().any(|s| s.0.is_some()))
        } else {
            (vec![self.rows.len()], false)
        };
        crate::design::grid_layout(&counts, headed, width, self.theme.dpi, scroll)
    }
    /// A tile's accessible name: the host, its presence and, for a grouped saved host, its group (the
    /// section headers are only painted).
    fn tile_label(&self, row: &Row) -> String {
        let presence = presence_of(row, &self.saved).label();
        let saved = row
            .id
            .as_deref()
            .filter(|id| self.saved.iter().any(|h| h.id == *id));
        match crate::groups::group_of(&self.groups, saved) {
            Some(group) => format!("{}, {}, {}", row.name, presence, group),
            None => format!("{}, {}", row.name, presence),
        }
    }
    /// The selected saved host's ID and group.
    fn selected_saved(&self) -> Option<(String, Option<String>)> {
        let id = self.selected()?.id.clone()?;
        self.saved.iter().any(|h| h.id == id).then(|| {
            let group = crate::groups::group_of(&self.groups, Some(id.as_str()));
            (id, group)
        })
    }
    fn set_group(&mut self, id: &str, group: Option<&str>) -> Result<()> {
        let store = crate::groups::GroupStore::new(&self.directory);
        let mut groups = store.load();
        crate::groups::set(&mut groups, id, group);
        store.save(&groups)?;
        self.groups = groups;
        let selected = self.selected().map(|r| (r.id.clone(), r.name.clone()));
        let saved = self.saved.clone();
        self.arrange(&saved);
        if let Some(index) = selected.and_then(|s| {
            self.rows
                .iter()
                .position(|r| (r.id.clone(), r.name.clone()) == s)
        }) {
            unsafe {
                smsg(self.list, LB_SETCURSEL, WPARAM(index), LPARAM(0));
            }
        }
        // Tiles draw their row by index: name them again in the new order.
        for (h, row) in self.tiles.iter().zip(&self.rows) {
            set_text(*h, &self.tile_label(row));
        }
        self.layout()?;
        unsafe {
            let _ = RedrawWindow(
                Some(self.grid),
                None,
                None,
                RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
        Ok(())
    }
    fn send(&self, c: Command) {
        if let Some(tx) = &self.commands {
            let _ = tx.send(c);
        }
    }
    fn events(&self, events: Vec<InputEvent>) {
        for e in events {
            self.send(Command::Input(e));
        }
    }
    fn selected_index(&self) -> Option<usize> {
        let index = unsafe { smsg(self.list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
        (index >= 0).then_some(index as usize)
    }
    fn selected(&self) -> Option<&Row> {
        let i = unsafe { smsg(self.list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
        self.rows.get(i as usize)
    }
    fn child(
        &mut self,
        class: PCWSTR,
        label: &str,
        style: WINDOW_STYLE,
        id: usize,
    ) -> Result<HWND> {
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                class,
                PCWSTR(wide(label).as_ptr()),
                WS_CHILD
                    | WS_VISIBLE
                    | if class.to_string().unwrap_or_default() == "BUTTON" {
                        WINDOW_STYLE(BS_OWNERDRAW as u32)
                    } else {
                        WINDOW_STYLE(0)
                    }
                    | style,
                0,
                0,
                1,
                1,
                Some(self.hwnd),
                Some(HMENU(id as *mut _)),
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        unsafe {
            if class.to_string().is_ok_and(|name| name == "BUTTON") {
                let _ = SetWindowSubclass(hwnd, Some(ui::single_click_button), 2, 0);
            }
            let font = self.theme.body;
            smsg(hwnd, WM_SETFONT, WPARAM(font.0 as usize), LPARAM(1));
        }
        self.children.push(hwnd);
        Ok(hwnd)
    }
    fn init(&mut self) -> Result<()> {
        self.list = self.child(
            w!("LISTBOX"),
            "",
            WINDOW_STYLE(LBS_NOTIFY as u32) | WS_VSCROLL | WS_BORDER | WS_TABSTOP,
            LIST,
        )?;
        self.manual = self.child(w!("BUTTON"), "Add device", WS_TABSTOP, MANUAL)?;
        self.child(w!("BUTTON"), "Connect", WS_TABSTOP, CONNECT)?;
        self.child(w!("BUTTON"), "Unpair…", WS_TABSTOP, REMOVE)?;
        self.child(w!("BUTTON"), "Switch keyboard mode", WS_TABSTOP, HOST_KEYS)?;
        self.status = self.child(
            w!("STATIC"),
            "Looking for devices on this network…",
            WINDOW_STYLE(0),
            0,
        )?;
        self.child(w!("STATIC"), "Devices", WINDOW_STYLE(0), 0)?;
        unsafe {
            SetTimer(Some(self.hwnd), 1, 25, None);
        }
        if self.is_stream {
            self.hook = Some(hook::Hook::install(
                self.hwnd,
                self.capture.clone(),
                self.input_epoch.clone(),
            )?);
            for child in &self.children {
                unsafe {
                    let _ = effects::show(*child, SW_HIDE);
                }
            }
            return Ok(());
        }
        for i in [0, 2, 3, 4, 6] {
            unsafe {
                let _ = effects::show(self.children[i], SW_HIDE);
            }
        }
        let surface = ui::Surface {
            parent: self.hwnd,
            theme: ui::Theme::new(ui::system_dark(), self.theme.dpi),
            always_dark: false,
            toolbar: false,
            grid: true,
            placements: vec![],
            headers: vec![],
        };
        self.grid = unsafe {
            ui::create_surface(
                surface,
                WINDOW_EX_STYLE(0),
                w!("PalmdeskSurface"),
                w!("Devices"),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                Some(self.hwnd),
                None,
                Some(GetModuleHandleW(None)?.into()),
            )?
        };
        let length = self.children.len();
        self.empty = self.child(w!("BUTTON"), "Add device", WS_TABSTOP, MANUAL)?;
        self.details_close =
            self.child(w!("BUTTON"), "Close details", WS_TABSTOP, DETAILS_CLOSE)?;
        self.children.truncate(length);
        self.brand = unsafe {
            LoadImageW(
                Some(GetModuleHandleW(None)?.into()),
                PCWSTR(1 as *const u16),
                IMAGE_ICON,
                self.theme.d(24.),
                self.theme.d(24.),
                LR_DEFAULTCOLOR,
            )
            .map(|h| HICON(h.0))
            .unwrap_or_default()
        };
        self.layout()?;
        self.store_busy(true);
        self.refresh()?;
        let notify = self.notify.clone();
        let stop = self.stop.clone();
        std::thread::spawn(move || {
            let mut previous = String::new();
            if let Err(e) = discovery::watch(&mut |found| {
                if stop.load(Ordering::Acquire) {
                    return false;
                }
                let current = format!("{found:?}");
                if current != previous {
                    previous = current;
                    notify.send(UiEvent::Found(found));
                }
                true
            }) {
                tracing::warn!("discovery: {e:#}");
            }
        });
        Ok(())
    }
    fn layout(&mut self) -> Result<()> {
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
        }
        if let Ok(mut settings) = self.settings.lock() {
            settings.size = [r.right.max(0) as u32, r.bottom.max(0) as u32];
            settings.repaint = true;
            settings.dpi = unsafe { GetDpiForWindow(self.hwnd) } as f64 / 96.;
        }
        if !self.is_stream && self.children.len() >= 7 {
            let d = |n| self.theme.d(n);
            let (left, right) = self.content(&r);
            let width = right - left;
            let devices = self.page == crate::design::Page::Devices;
            let shown = |on: bool| if on { SW_SHOW } else { SW_HIDE };
            unsafe {
                effects::move_window(self.manual, right - d(160.), d(26.), d(128.), d(36.), true)?;
                // One accent action per view: the header's when devices exist,
                // the empty state's otherwise.
                let _ = effects::show(self.manual, shown(devices && !self.rows.is_empty()));
                effects::move_window(
                    self.status,
                    left + d(32.),
                    d(64.),
                    width - d(64.),
                    d(22.),
                    true,
                )?;
                let _ = effects::show(self.status, shown(devices));
                effects::move_window(
                    self.grid,
                    left,
                    d(100.),
                    width,
                    (r.bottom - d(100.)).max(1),
                    true,
                )?;
                effects::move_window(
                    self.empty,
                    left + (width - d(132.)) / 2,
                    ((r.bottom / 2 - d(54.)).max(d(108.)) + d(108.)).min(r.bottom - d(44.)),
                    d(132.),
                    d(36.),
                    true,
                )?;
                let _ = effects::show(
                    self.empty,
                    shown(devices && self.rows.is_empty() && !self.looking()),
                );
                let _ = effects::show(self.grid, shown(devices && !self.rows.is_empty()));
                let content = if self.rows.is_empty() || !devices {
                    0
                } else {
                    self.grid_layout(width, 0).bottom
                };
                self.scroll = self.scroll.clamp(0, (content - r.bottom).max(0));
                let info = SCROLLINFO {
                    cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                    fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
                    nMin: 0,
                    nMax: (content - 1).max(0),
                    nPage: r.bottom.max(0) as u32,
                    nPos: self.scroll,
                    ..Default::default()
                };
                SetScrollInfo(self.hwnd, SB_VERT, &info, true);
                let mut actual = RECT::default();
                GetClientRect(self.hwnd, &mut actual)?;
                if actual.right != r.right {
                    return self.layout();
                }
                let grid = self.grid_layout(width, self.scroll);
                for (h, t) in self.tiles.iter().zip(&grid.tiles) {
                    effects::move_window(*h, t.x, t.y - d(100.), t.width, t.height, true)?;
                }
                let headers: Vec<_> = grid
                    .headers
                    .iter()
                    .zip(&self.sections)
                    .map(|(r, (title, count))| {
                        (
                            ui::rect(r.x, r.y - d(100.), r.width, r.height),
                            title.clone().unwrap_or_default(),
                            *count,
                        )
                    })
                    .collect();
                ui::with_surface(self.grid, |s| s.headers = headers);
                let _ = InvalidateRect(Some(self.hwnd), None, true);
            }
            self.layout_details()?;
        }
        if self.is_stream {
            self.layout_toolbar(
                self.toolbar_visible && self.commands.is_some() && self.frame != [0, 0],
            )?;
            self.layout_state()?;
        }
        unsafe {
            let _ = RedrawWindow(
                Some(self.hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
        self.resize_at = Some(Instant::now());
        Ok(())
    }
    fn looking(&self) -> bool {
        self.rows.is_empty() && Instant::now() < self.looking_until
    }
    fn refresh(&mut self) -> Result<()> {
        self.refresh_id += 1;
        let id = self.refresh_id;
        let store = self.store();
        let notify = self.notify.clone();
        let directory = self.directory.clone();
        let known: std::collections::HashMap<_, _> = self
            .previews
            .iter()
            .map(|(id, p)| (id.clone(), p.modified))
            .collect();
        std::thread::spawn(move || {
            let result = store.load().map(|saved| RefreshedHosts {
                previews: crate::preview::scan(
                    &directory,
                    &saved.iter().map(|h| h.id.as_str()).collect::<Vec<_>>(),
                    &known,
                ),
                saved,
                local: discovery::local_addresses(),
                own: identity::local_host_fingerprint(),
            });
            notify.send(UiEvent::Refreshed(id, result.map_err(|e| format!("{e:#}"))));
        });
        Ok(())
    }
    fn refreshed(
        &mut self,
        saved: Vec<SavedHost>,
        local: Vec<std::net::IpAddr>,
        own: Option<String>,
    ) -> Result<()> {
        let focused = self.tiles.contains(&unsafe { GetFocus() });
        let selected = self.selected().map(|r| (r.id.clone(), r.name.clone()));
        self.rows = discovery::merge_with_identity(
            &saved,
            &self.found,
            None,
            &local,
            self.options.dev_self,
            own.as_deref(),
        );
        let store = crate::groups::GroupStore::new(&self.directory);
        let mut groups = store.load();
        if crate::groups::prune(&mut groups, saved.iter().map(|h| h.id.as_str())) {
            let _ = store.save(&groups);
        }
        self.groups = groups;
        self.arrange(&saved);
        unsafe {
            smsg(self.list, WM_SETREDRAW, WPARAM(0), LPARAM(0));
            smsg(self.list, LB_RESETCONTENT, WPARAM(0), LPARAM(0));
        }
        for (i, r) in self.rows.iter().enumerate() {
            let mode = saved
                .iter()
                .find(|h| Some(&h.id) == r.id.as_ref())
                .map(|h| h.key_mode)
                .unwrap_or_default();
            let state = presence_of(r, &saved).label();
            let label = format!(
                "{}  ·  {:?}  ·  {}  ·  {}  ·  {}",
                r.name,
                r.os,
                r.addresses
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", "),
                state,
                mode_name(mode)
            );
            unsafe {
                smsg(
                    self.list,
                    LB_ADDSTRING,
                    WPARAM(0),
                    LPARAM(wide(&label).as_ptr() as isize),
                );
                if selected
                    .as_ref()
                    .is_some_and(|s| s == &(r.id.clone(), r.name.clone()))
                {
                    smsg(self.list, LB_SETCURSEL, WPARAM(i), LPARAM(0));
                }
            }
        }
        unsafe {
            smsg(self.list, WM_SETREDRAW, WPARAM(1), LPARAM(0));
            let _ = InvalidateRect(Some(self.list), None, true);
        }
        set_text(
            self.status,
            &match self.rows.len() {
                0 if self.looking() => "Looking for devices on this network…".into(),
                0 => String::new(),
                1 => "1 device".into(),
                n => format!("{n} devices"),
            },
        );
        self.saved = saved;
        for h in std::mem::take(&mut self.tiles) {
            unsafe {
                let _ = effects::destroy(h);
            }
        }
        self.hover = vec![0.; self.rows.len()];
        // Only devices this window has not shown before animate in, staggered 30 ms apart.
        let mut fresh = 0;
        self.appear = self
            .rows
            .iter()
            .map(|row| {
                let key = row.id.clone().unwrap_or_else(|| row.name.clone());
                if self.seen.insert(key) {
                    fresh += 1;
                    -0.15 * (fresh - 1).min(8) as f64
                } else {
                    1.
                }
            })
            .collect();
        for (i, row) in self.rows.iter().enumerate() {
            let label = self.tile_label(row);
            let tile = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("BUTTON"),
                    PCWSTR(wide(&label).as_ptr()),
                    WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                    0,
                    0,
                    1,
                    1,
                    Some(self.grid),
                    Some(HMENU((TILE_BASE + i) as *mut _)),
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?
            };
            unsafe {
                let _ = SetWindowSubclass(tile, Some(ui::single_click_button), 2, 0);
            }
            self.tiles.push(tile);
        }
        self.layout()?;
        if focused {
            let index = unsafe { smsg(self.list, LB_GETCURSEL, WPARAM(0), LPARAM(0)).0 };
            if index >= 0 {
                self.select_tile(index as usize, true)?;
            } else {
                unsafe {
                    let _ = effects::focus(Some(self.manual));
                }
            }
        }
        if let Some(host) = self.options.host.take() {
            self.request_options = Some(self.options.take_request());
            self.connect_requested(&host)?;
        }
        Ok(())
    }
    fn connect_requested(&mut self, requested: &str) -> Result<()> {
        let resolved = crate::hosts::resolve_saved(&self.saved, requested, &self.found);
        match resolved {
            Ok(h) => self.start(h),
            Err(_) => {
                let endpoint = Endpoint::parse(requested)?;
                let id = self.lookup.begin();
                self.store_busy(true);
                let saved = self.saved.clone();
                let requested = requested.to_owned();
                let notify = self.notify.clone();
                std::thread::spawn(move || {
                    let result = discovery::browse(Duration::from_secs(1))
                        .and_then(|found| crate::hosts::resolve_saved(&saved, &requested, &found));
                    notify.send(UiEvent::Resolved(
                        id,
                        endpoint,
                        result.map_err(|e| format!("{e:#}")),
                    ));
                });
                Ok(())
            }
        }
    }
    fn connect_selected(&mut self) -> Result<()> {
        let row = self
            .selected()
            .context("Select a host or enter an address")?;
        if let Some(mut h) = self
            .saved
            .iter()
            .find(|h| Some(&h.id) == row.id.as_ref())
            .cloned()
        {
            h.discovered = row.addresses.clone();
            self.start(h)
        } else {
            let endpoint = row
                .addresses
                .first()
                .context("host has no address")?
                .clone();
            let plain = row.door != discovery::Door::PairingRequired;
            self.open_add(Some(endpoint))?;
            if plain {
                self.dialog_ok()?;
            }
            Ok(())
        }
    }
    fn start(&mut self, host: SavedHost) -> Result<()> {
        self.start_live(host, None)
    }
    fn start_live(&mut self, host: SavedHost, live: Option<LiveLink>) -> Result<()> {
        self.host_menus_reset()?;
        if !self.is_stream {
            let mut options = self
                .request_options
                .take()
                .unwrap_or_else(|| self.options.clone());
            options.host = None;
            let streams = self.streams.clone();
            let worker = std::thread::spawn(move || {
                if let Err(e) = run_window(options, Some((host, live)), streams) {
                    tracing::error!("stream window: {e:#}");
                }
            });
            let mut workers = self.streams.lock().unwrap();
            workers.retain(|w| !w.is_finished());
            workers.push(worker);
            return Ok(());
        }
        ensure!(
            self.commands.is_none() && self.dialog.is_none(),
            "already connecting or a dialog is open"
        );
        tracing::info!(host = %host.id, source = ?self.options.source, "starting stream session");
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }

        while self.children.len() > 7 {
            if let Some(h) = self.children.pop() {
                unsafe {
                    let _ = effects::destroy(h);
                }
            }
        }
        self.release();
        self.cancel_connect = Arc::new(AtomicBool::new(false));
        self.generation += 1;
        let generation = self.generation;
        stream_panel::close();
        self.ledger.reset();
        self.ledger_since = Instant::now();
        self.settings_problem = None;
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        self.commands = Some(tx);
        self.host = Some(host.clone());
        self.frame = [0, 0];
        self.ime_at = None;
        self.stats = serde_json::Value::Null;
        self.cursor = None;
        self.cursor_shape = None;
        self.cursor_rgba = None;
        self.sources.clear();
        self.host_nearby = false;
        self.displays = None;
        self.desktop_active = false;
        self.display_changed = None;
        self.source = self
            .options
            .source
            .clone()
            .unwrap_or_else(|| "desktop".into());
        for c in &self.children {
            unsafe {
                let _ = effects::show(*c, SW_HIDE);
            }
        }
        self.menus()?;
        self.make_toolbar()?;
        self.child(
            w!("STATIC"),
            &format!("Connecting to {}…", host.name),
            WINDOW_STYLE(SS_CENTER as u32),
            0,
        )?;
        self.child(w!("STATIC"), "", WINDOW_STYLE(SS_CENTER), 0)?;
        if self.reconnecting.is_some() {
            self.child(w!("BUTTON"), "Disconnect", WS_TABSTOP, STOP_RECONNECT)?;
            self.reconnect_surface()?;
        } else {
            self.child(w!("BUTTON"), "Cancel", WS_TABSTOP, CLOSE)?;
            self.child(w!("STATIC"), "", WINDOW_STYLE(0), 0)?;
        }
        self.update_theme()?;
        self.layout_state()?;
        if self.options.fullscreen && self.fullscreen_restore.is_none() {
            self.fullscreen()?;
        }
        // Deferred geometry will deliver WM_SIZE with App available.
        self.layout()?;
        self.title();
        self.sync_start(&host)?;
        self.password_reset();
        self.files_start()?;
        self.status_start()?;
        self.zoom_start()?;
        let want_keyframe = self.link_status.want_keyframe.clone();
        let muted = self.sync.muted.clone();
        let notify = self.notify.clone();
        let directory = self.directory.clone();
        let settings = self.settings.clone();
        let capture = self.capture.clone();
        let stats_path = self.options.stats_file.clone();
        let source = self.source.clone();
        let text_scale = self.text_scale;
        let hwnd = self.hwnd.0 as usize;
        let cancel_connect = self.cancel_connect.clone();
        self.worker = Some(std::thread::spawn(move || {
            let mut last = None;
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                || -> Result<()> {
                    let rt = network_runtime();
                    rt.block_on(async {
                        let store = HostStore::new(&directory);
                        let id = identity::load(&directory)?;
                        let mut host = host;
                        let mut endpoints=host.endpoints();
                        if live.is_none() && let Ok(found)=tokio::task::spawn_blocking(||discovery::browse(Duration::from_secs(1))).await?
                            && let Some(row)=discovery::merge(&[host.clone()],&found,None,&[],true).into_iter().find(|r|r.id.as_deref()==Some(&host.id)) {
                                notify.send(UiEvent::Nearby(generation,row.nearby));endpoints=row.addresses;}

                        if cancel_connect.load(Ordering::Acquire){return Ok(());}
                        let (link, endpoint) = if let Some(link) = live {
                            (link, host.last_worked.clone().context("connected endpoint missing")?)
                        } else {
                            let connecting=tokio::time::timeout(Duration::from_secs(20), async {
                                let (link,endpoint) = session::connect(&id,&endpoints,host.pin()?).await?;
                                Ok::<_,anyhow::Error>((session::prepare(link).await?,endpoint))
                            });tokio::pin!(connecting);
                            loop{tokio::select!{
                                result=&mut connecting=>break result.map_err(|_| anyhow::anyhow!("The connection timed out. Check the address and try again."))??,
                                _=tokio::time::sleep(Duration::from_millis(50))=>{if cancel_connect.load(Ordering::Acquire){return Ok(());}}
                            }}
                        };
                        host.last_worked = Some(endpoint);
                        let prepared = link;
                        let device = Device::new()?;
                        let renderer = render::Renderer::new(HWND(hwnd as *mut _), device.clone())?;
                        let counts = Rc::new(RefCell::new(Counts {
                            presented: 0,
                            since: Instant::now(),
                            frame: [0, 0],
                            decode_ms: vec![],
                        }));
                        let mut decoder = PresentDecoder {
                            decoder: HevcDecoder::with_device(Mode::Auto, Some(device))?,
                            renderer: Some(renderer),
                            hwnd,
                            parameters: None,
                            settings: settings.clone(),
                            counts: counts.clone(),
                            notify: notify.clone(),
                            generation,
                            want_keyframe: want_keyframe.clone(),
                        };
                        let stats = stats_path
                            .map(|p| OpenOptions::new().create(true).append(true).open(p))
                            .transpose()?;
                        let mut bridge = Bridge {
                            notify: notify.clone(),
                            generation,
                            counts,
                            capture,
                            stats,
                        };
                        let initial = *settings.lock().map_err(|_| anyhow::anyhow!("settings poisoned"))?;
                        let viewport = crate::interaction::viewport(initial.size, initial.dpi, text_scale);
                        let options = session::Options {
                            source,
                            initial_messages: prepared.messages,
                            width: viewport.width,
                            height: viewport.height,
                            scale: viewport.scale,
                            ..Default::default()
                        };
                        let ended = session::run_interactive(
                            prepared.link,
                            &mut host,
                            Some(&store),
                            options,
                            &mut decoder,
                            session::Interactive {
                                commands: rx,
                                observer: &mut bridge,
                                sound: Some(crate::audio_out::start(muted.clone())),
                            },
                        )
                        .await;
                        keep_preview(&directory, &store, &host.id, &mut decoder);
                        // The overlay dims this frame while the session reconnects.
                        if ended.is_err() {
                            last = decoder.rgba().ok();
                        }
                        // Release the swapchain now, or DWM keeps its last frame over the
                        // window's own painting.
                        if let Some(renderer) = decoder.renderer.take() {
                            renderer.retire();
                        }
                        ended.map(|_| ())
                    })
                },
            ));
            let pairing_needed = matches!(&result, Ok(Err(e)) if e.is::<session::PairingNeeded>());
            let ending = match &result {
                Ok(r) => session::ending(r),
                Err(_) => crate::reconnect::Ending::Deliberate,
            };
            let reason = match result {
                Ok(Ok(())) => "Disconnected".into(),
                Ok(Err(e)) => format!("{e:#}"),
                Err(_) => "Session worker panicked; see viewer.log".into(),
            };
            tracing::info!("session ended: {reason}");
            notify.send(UiEvent::Ended(
                generation,
                Box::new(Ended {
                    reason,
                    pairing_needed,
                    ending,
                    last,
                }),
            ));
        }));
        Ok(())
    }
    fn fullscreen(&mut self) -> Result<()> {
        unsafe {
            if let Some(r) = self.fullscreen_restore.take() {
                effects::style(
                    self.hwnd,
                    (WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize,
                );
                effects::position(
                    self.hwnd,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_FRAMECHANGED | SWP_NOZORDER,
                )?;
                self.layout()?;
                return Ok(());
            }
            let mut previous = RECT::default();
            GetWindowRect(self.hwnd, &mut previous)?;
            self.fullscreen_restore = Some(previous);
            let monitor = MonitorFromWindow(self.hwnd, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: std::mem::size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            ensure!(
                GetMonitorInfoW(monitor, &mut info).as_bool(),
                "monitor info"
            );
            effects::style(
                self.hwnd,
                (WS_POPUP | WS_VISIBLE | WS_CLIPCHILDREN).0 as isize,
            );
            effects::position(
                self.hwnd,
                None,
                info.rcMonitor.left,
                info.rcMonitor.top,
                info.rcMonitor.right - info.rcMonitor.left,
                info.rcMonitor.bottom - info.rcMonitor.top,
                SWP_FRAMECHANGED | SWP_NOZORDER,
            )?;
            self.layout()?;
            Ok(())
        }
    }
    fn menus(&mut self) -> Result<()> {
        unsafe {
            let old = self.menu_bar;
            let bar = CreateMenu()?;
            let connection = CreatePopupMenu()?;
            append(connection, CONNECT_WINDOW, "Connect to a Device…\tCtrl+K")?;
            append(connection, DISCONNECT, "Disconnect")?;
            append(connection, CAD, "Ctrl+Alt+Del")?;
            append(connection, SEND_KEYS, "Send keys…")?;
            self.keys_menu = CreatePopupMenu()?;
            append(self.keys_menu, MAC, "Shortcuts")?;
            append(self.keys_menu, EXACT, "Exact")?;
            self.view_menu = CreatePopupMenu()?;
            append(self.view_menu, FIT, "Fit")?;
            append(self.view_menu, ONE, "1:1")?;
            append(self.view_menu, zoom::ZOOM_IN, "Zoom in\tCtrl+=")?;
            append(self.view_menu, zoom::ZOOM_OUT, "Zoom out\tCtrl+-")?;
            append(self.view_menu, zoom::ZOOM_FIT, "Zoom to fit\tCtrl+0")?;
            append(self.view_menu, STATS, "Show stats")?;
            append(self.view_menu, PINCH_HOST, "Pinch zooms the host")?;
            append(self.view_menu, PEN_PRESSURE, "Pen pressure and tilt")?;
            append(
                self.view_menu,
                CAPTURE,
                "Capture keyboard (Ctrl+left-Alt releases)",
            )?;
            append(self.view_menu, FULLSCREEN, "Full screen")?;
            self.source_menu = CreatePopupMenu()?;
            append(self.source_menu, SOURCE, "Desktop")?;
            for (m, label) in [
                (connection, "Connection"),
                (self.keys_menu, "Keys"),
                (self.view_menu, "View"),
                (self.source_menu, "Source"),
            ] {
                AppendMenuW(bar, MF_POPUP, m.0 as usize, PCWSTR(wide(label).as_ptr()))?;
            }
            effects::set_menu(self.hwnd, None)?;
            self.menu_bar = bar;
            if !old.is_invalid() {
                DestroyMenu(old)?;
            }
            self.catalog(serde_json::Value::Null)?;
            self.menu_checks();
            Ok(())
        }
    }
    fn menu_checks(&self) {
        unsafe {
            if let Some(h) = &self.host {
                let _ = CheckMenuRadioItem(
                    self.keys_menu,
                    MAC as u32,
                    EXACT as u32,
                    if h.key_mode == KeyMode::Exact {
                        EXACT
                    } else {
                        MAC
                    } as u32,
                    MF_BYCOMMAND.0,
                );
            }
            let fit = self.settings.lock().map(|s| s.fit).unwrap_or(true);
            let _ = CheckMenuRadioItem(
                self.view_menu,
                FIT as u32,
                ONE as u32,
                if fit { FIT } else { ONE } as u32,
                MF_BYCOMMAND.0,
            );
            CheckMenuItem(
                self.view_menu,
                STATS as u32,
                (MF_BYCOMMAND
                    | if self.show_stats {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    })
                .0,
            );
            CheckMenuItem(
                self.view_menu,
                PINCH_HOST as u32,
                (MF_BYCOMMAND
                    | if self.pinch_on_host {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    })
                .0,
            );
            // Only a host that takes a pinch can have one.
            let _ = EnableMenuItem(
                self.view_menu,
                PINCH_HOST as u32,
                MF_BYCOMMAND
                    | if self.host_pinch.is_some_and(|g| g >= 1) {
                        MF_ENABLED
                    } else {
                        MF_GRAYED
                    },
            );
            CheckMenuItem(
                self.view_menu,
                PEN_PRESSURE as u32,
                (MF_BYCOMMAND
                    | if self.pen_pressure {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    })
                .0,
            );
            // Only a host that takes a pen can have one.
            let _ = EnableMenuItem(
                self.view_menu,
                PEN_PRESSURE as u32,
                MF_BYCOMMAND
                    | if crate::pen::pen_mode(true, true, self.host_pencil) {
                        MF_ENABLED
                    } else {
                        MF_GRAYED
                    },
            );
            let _ = CheckMenuRadioItem(
                self.source_menu,
                FIT as u32,
                ONE as u32,
                if fit { FIT } else { ONE } as u32,
                MF_BYCOMMAND.0,
            );
            CheckMenuItem(
                self.source_menu,
                STATS as u32,
                (MF_BYCOMMAND
                    | if self.show_stats {
                        MF_CHECKED
                    } else {
                        MF_UNCHECKED
                    })
                .0,
            );
        }
    }
    fn title(&self) {
        let name = self
            .host
            .as_ref()
            .map(|h| h.name.as_str())
            .unwrap_or("Palmdesk");
        let title = if self.show_stats && self.host.is_some() {
            format!(
                "{} — {:.1} fps — {} — decode {:.2}/{:.2} ms p50/p95 — keyboard {}",
                name,
                self.stats["fps_presented"].as_f64().unwrap_or(0.),
                self.stats["decoder"].as_str().unwrap_or("connecting"),
                self.stats["decode_ms_p50"].as_f64().unwrap_or(0.),
                self.stats["decode_ms_p95"].as_f64().unwrap_or(0.),
                if self.capture.load(Ordering::Acquire) {
                    "captured"
                } else {
                    "released"
                }
            )
        } else {
            name.into()
        };
        set_text(self.hwnd, &title);
        if let Some(capture) = self.toolbar_button(CAPTURE) {
            set_text(
                capture,
                if self.capture.load(Ordering::Acquire) {
                    "Release keyboard (Ctrl+left-Alt releases)"
                } else {
                    "Capture keyboard (Ctrl+left-Alt releases)"
                },
            );
        }
        for h in &self.toolbar {
            unsafe {
                let _ = InvalidateRect(Some(*h), None, false);
            }
        }
        if let Some(rtt) = self.toolbar_button(0) {
            let ms = self.stats["rtt_ms"].as_i64().unwrap_or(-1);
            set_text(
                rtt,
                &(if ms >= 0 {
                    format!("Round-trip latency: {ms} ms")
                } else {
                    "Round-trip latency unknown".into()
                } + &self.away_tag().map(|a| format!(" · {a}")).unwrap_or_default()),
            );
        }
    }
    fn make_toolbar(&mut self) -> Result<()> {
        for h in std::mem::take(&mut self.toolbar) {
            unsafe {
                let _ = effects::destroy(h);
            }
        }
        unsafe {
            if !self.toolbar_panel.is_invalid() {
                let _ = effects::destroy(self.toolbar_panel);
            }
            if !self.tooltip.is_invalid() {
                let _ = effects::destroy(self.tooltip);
            }
        }
        let old_names = std::mem::take(&mut self.tooltip_names);
        effects::defer(move || drop(old_names));
        let surface = ui::Surface {
            parent: self.hwnd,
            theme: ui::Theme::new(true, self.theme.dpi),
            always_dark: true,
            toolbar: true,
            grid: false,
            placements: vec![],
            headers: vec![],
        };
        self.toolbar_panel = unsafe {
            ui::create_surface(
                surface,
                WS_EX_NOACTIVATE,
                w!("PalmdeskSurface"),
                w!("Stream controls"),
                WS_CHILD | WS_VISIBLE | WS_CLIPCHILDREN,
                0,
                0,
                1,
                1,
                Some(self.hwnd),
                None,
                Some(GetModuleHandleW(None)?.into()),
            )?
        };
        self.tooltip = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE,
                TOOLTIPS_CLASSW,
                None,
                WS_POPUP | WINDOW_STYLE(TTS_ALWAYSTIP),
                0,
                0,
                0,
                0,
                Some(self.hwnd),
                None,
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        };
        for (label, id) in [
            ("Source ▾", SOURCE_PICKER),
            ("The host app's menus", host_menus::HOST_MENUS),
            ("Next display (Ctrl+D)", NEXT_DISPLAY),
            ("Shortcuts", MAC),
            ("Exact", EXACT),
            ("Text size", TEXT_SIZE),
            ("Record", record::RECORD),
            ("Capture keyboard (Ctrl+left-Alt releases)", CAPTURE),
            ("Type the Mac's password (Ctrl+Shift+P)", password::PASSWORD),
            ("Stream settings", STREAM_SETTINGS),
            ("Full screen", FULLSCREEN),
            ("Sound", sync::SPEAKER),
            ("Round-trip latency", 0),
            ("Disconnect", DISCONNECT),
        ] {
            let h = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("BUTTON"),
                    PCWSTR(wide(label).as_ptr()),
                    WS_CHILD | WS_VISIBLE | WINDOW_STYLE(BS_OWNERDRAW as u32),
                    0,
                    0,
                    1,
                    1,
                    Some(self.toolbar_panel),
                    Some(HMENU(id as *mut _)),
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?
            };
            unsafe {
                let _ = SetWindowSubclass(h, Some(ui::toolbar_button), 1, self.hwnd.0 as usize);
                // The common control owns a copy of the text after TTM_ADDTOOLW.
                self.tooltip_names.push(wide(label));
                let name = self.tooltip_names.last_mut().unwrap();
                let tool = TTTOOLINFOW {
                    cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
                    uFlags: TTF_IDISHWND | TTF_SUBCLASS,
                    hwnd: self.toolbar_panel,
                    uId: h.0 as usize,
                    lpszText: windows::core::PWSTR(name.as_mut_ptr()),
                    ..Default::default()
                };
                ensure!(
                    smsg(
                        self.tooltip,
                        TTM_ADDTOOLW,
                        WPARAM(0),
                        LPARAM((&tool as *const TTTOOLINFOW) as isize),
                    )
                    .0 != 0,
                    "register toolbar tooltip"
                );
            }
            self.toolbar.push(h);
        }
        self.toolbar_seen = Instant::now();
        self.toolbar_visible = true;
        self.toolbar_visible = false;
        self.speaker_changed();
        self.text_size_changed();
        self.layout_toolbar(false)
    }

    fn stream_view(&self) -> crate::stream_settings::View {
        crate::stream_settings::View::new(
            &self.ledger,
            &self.host_name(),
            self.ledger_since.elapsed() > Duration::from_secs(4),
            self.settings_problem.as_deref(),
        )
    }
    /// The toolbar's Stream settings button: opens the panel under it, or closes it.
    fn stream_settings(&mut self) -> Result<()> {
        if stream_panel::is_open() {
            stream_panel::close();
            return Ok(());
        }
        if !stream_panel::should_open() || self.commands.is_none() {
            return Ok(());
        }
        let Some(button) = self.toolbar_button(STREAM_SETTINGS) else { return Ok(()) };
        self.release();
        let mut anchor = RECT::default();
        unsafe {
            GetWindowRect(button, &mut anchor)?;
        }
        let view = self.stream_view();
        self.panel_view = Some(view.clone());
        stream_panel::show(self.hwnd, anchor, view, self.theme.dpi)?;
        self.invalidate_toolbar_button(STREAM_SETTINGS);
        Ok(())
    }
    /// The ledger moved or time passed: the panel shows the new view, if it changed.
    fn refresh_stream_panel(&mut self) {
        if !stream_panel::is_open() {
            return;
        }
        let view = self.stream_view();
        if self.panel_view.as_ref() != Some(&view) {
            self.panel_view = Some(view.clone());
            stream_panel::update(view);
        }
    }
    /// A pick from the panel, or the panel closing.
    fn stream_pick(&mut self, field: usize, raw: i64) {
        use crate::stream_settings::{Field, Value1};
        if field == stream_panel::CLOSED {
            self.panel_view = None;
            self.invalidate_toolbar_button(STREAM_SETTINGS);
            return;
        }
        let Some(field) = Field::from_index(field) else { return };
        let value = Value1::decode(field, raw);
        if let Some(change) = self.ledger.pick(field, value, sill_core::wire::now()) {
            tracing::info!(%change, "stream setting");
            self.settings_problem = None;
            self.send(Command::ChangeSettings(change));
        }
        self.refresh_stream_panel();
    }
    /// Aa's Off, by the host's settings and what streams (`text_size::offers_off`).
    fn text_size_offers_off(&self) -> bool {
        use crate::stream_settings::{Field, Value1};
        let host = self.ledger.host.as_ref();
        let vd = self
            .ledger
            .displayed()
            .and_then(|v| match v.get(&Field::VirtualDisplay) {
                Some(Value1::Switch(on)) => Some(*on),
                _ => None,
            });
        crate::text_size::offers_off(
            host.and_then(|h| h.os.as_deref()),
            vd,
            self.window_active,
            host.and_then(|h| h.on_virtual_display),
        )
    }
    fn text_size_why(&self) -> Option<&'static str> {
        crate::text_size::unavailable(self.window_active, self.link_status.view)
    }
    /// Aa's label or availability may have changed: redraw it and update its tooltip.
    pub(super) fn text_size_changed(&self) {
        self.invalidate_toolbar_button(TEXT_SIZE);
        let Some(h) = self.toolbar_button(TEXT_SIZE) else {
            return;
        };
        let mut tip = wide(&crate::text_size::tooltip(
            self.text_scale,
            self.text_size_offers_off(),
            self.text_size_why(),
        ));
        let tool = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            hwnd: self.toolbar_panel,
            uId: h.0 as usize,
            lpszText: windows::core::PWSTR(tip.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            smsg(
                self.tooltip,
                TTM_UPDATETIPTEXTW,
                WPARAM(0),
                LPARAM((&tool as *const TTTOOLINFOW) as isize),
            );
        }
    }
    /// Aa's menu under its button: Off (where offered) and the scales, the current one
    /// ticked; while it can't apply, its scale and why, greyed.
    fn text_size_menu(&mut self) -> Result<()> {
        use crate::text_size::*;
        let Some(button) = self.toolbar_button(TEXT_SIZE) else {
            return Ok(());
        };
        let offers_off = self.text_size_offers_off();
        let at = position(self.text_scale, offers_off);
        unsafe {
            let cleanup = PopupMenu(CreatePopupMenu()?);
            let menu = cleanup.0;
            if let Some(why) = self.text_size_why() {
                for line in [format!("Text size: {}", title(at)), why.to_string()] {
                    AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(wide(&line).as_ptr()))?;
                }
            } else {
                for (i, d) in detents(offers_off).into_iter().enumerate() {
                    let flags = if d == at {
                        MF_STRING | MF_CHECKED
                    } else {
                        MF_STRING
                    };
                    // The id names the entry by its place among all six, Off first.
                    let index = if offers_off { i } else { i + 1 };
                    AppendMenuW(
                        menu,
                        flags,
                        TEXT_SIZE_PICK + index,
                        PCWSTR(wide(&title(d)).as_ptr()),
                    )?;
                }
            }
            let mut r = RECT::default();
            GetWindowRect(button, &mut r)?;
            self.release();
            self.menu_open = true;
            let hwnd = self.hwnd;
            let point = POINT {
                x: r.left,
                y: r.bottom + self.theme.d(4.),
            };
            effects::defer(move || {
                popup(hwnd, cleanup.0, Some(point));
                drop(cleanup);
            });
        }
        Ok(())
    }
    /// A pick from Aa's menu, by its place among Off and the five scales.
    fn pick_text_size(&mut self, index: usize) {
        let Some(d) = crate::text_size::detents(true).get(index).copied() else {
            return;
        };
        let scale = crate::text_size::scale_at(d);
        if scale == self.text_scale {
            return;
        }
        self.text_scale = scale;
        tracing::info!(?scale, "text size");
        self.text_size_changed();
        if let Ok(s) = self.settings.lock().map(|s| *s)
            && !s.size.contains(&0)
        {
            let dpi = unsafe { GetDpiForWindow(self.hwnd) } as f64 / 96.;
            self.send(Command::Viewport(crate::interaction::viewport(
                s.size, dpi, scale,
            )));
        }
    }
    fn toolbar_button(&self, id: usize) -> Option<HWND> {
        self.toolbar
            .iter()
            .copied()
            .find(|h| unsafe { GetDlgCtrlID(*h) } as usize == id)
    }
    fn invalidate_toolbar_button(&self, id: usize) {
        if let Some(h) = self.toolbar_button(id) {
            unsafe {
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
    }
    /// Next display: the Desktop moves to the host's next display. While a
    /// window streams, the first press brings the Desktop back instead, as the
    /// phones' Desktop button does. Nothing on a host with one display.
    fn next_display(&mut self) {
        if self.commands.is_none() || self.frame == [0, 0] || self.displays.is_none() {
            return;
        }
        if self.desktop_active {
            tracing::info!("next display");
            self.send(Command::NextDisplay);
        } else {
            let _ = self.command(SOURCE, 0);
        }
    }
    fn show_toolbar(&mut self, visible: bool) -> Result<()> {
        if visible != self.toolbar_visible {
            self.toolbar_visible = visible;
            unsafe {
                let _ = effects::show(
                    self.toolbar_panel,
                    if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
                );
            }
        }
        Ok(())
    }

    fn layout_toolbar(&self, visible: bool) -> Result<()> {
        if self.toolbar_panel.is_invalid() {
            return Ok(());
        }
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
        }
        let d = |n| self.theme.d(n);
        let shows_display = self.desktop_active && self.displays.is_some();
        let widths = [
            if self.away_tag().is_some() { 122 } else { 78 },
            self.host_menus_width(),
            if shows_display { 56 } else { 0 },
            78,
            56,
            40,
            if self.commands.is_some() { self.record_width() } else { 0 },
            28,
            if self.password_button_shows() { 28 } else { 0 },
            28,
            28,
            if self.sync.speaker() == crate::sound::Speaker::Hidden { 0 } else { 28 },
            74,
            28,
        ];
        let shown = widths.iter().filter(|w| **w > 0).count() as i32;
        let total = d(24.) + d(widths.iter().sum::<i32>() as f64) + d(14.) + d(4.) * (shown - 2);
        let mut x = d(12.);
        unsafe {
            effects::move_window(
                self.toolbar_panel,
                (r.right - total) / 2,
                d(8.),
                total,
                d(44.),
                true,
            )?;
            let region = CreateRoundRectRgn(0, 0, total + 1, d(44.) + 1, d(44.), d(44.));
            if SetWindowRgn(self.toolbar_panel, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
            for (i, (h, width)) in self.toolbar.iter().zip(widths).enumerate() {
                let _ = effects::show(
                    *h,
                    if width > 0 {
                        SW_SHOWNOACTIVATE
                    } else {
                        SW_HIDE
                    },
                );
                if width == 0 {
                    continue;
                }
                effects::move_window(*h, x, d(8.), d(width as f64), d(28.), true)?;
                x += d(width as f64 + if i == 0 { 14. } else { 4. });
            }
            let _ = effects::show(
                self.toolbar_panel,
                if visible { SW_SHOWNOACTIVATE } else { SW_HIDE },
            );
        }
        self.layout_password_banner();
        Ok(())
    }

    fn release(&mut self) {
        self.capture_on_frame = false;
        self.capture.store(false, Ordering::Release);
        self.input_epoch.fetch_add(1, Ordering::AcqRel);
        self.ime = false;
        self.ime_high = None;
        self.unicode_packet = false;
        let events = self.keyboard.release();
        self.events(events);
        self.gesture_cancel();
        self.pen_gone();
        if self.buttons & 1 != 0 {
            self.send(Command::Input(input::pointer(
                PointerAction::LeftUp,
                self.xy,
            )));
        }
        if self.buttons & 2 != 0 {
            self.send(Command::Input(input::pointer(
                PointerAction::RightUp,
                self.xy,
            )));
        }
        self.buttons = 0;
        unsafe {
            let _ = effects::release_capture(self.hwnd);
        }
        self.title();
    }
    fn recapture(&mut self) -> Result<()> {
        if self.commands.is_some()
            && self.frame != [0, 0]
            && !self.capture.load(Ordering::Acquire)
            && !self.closing
            && self.dialog.is_none()
        {
            let hwnd = self.hwnd;
            effects::defer(move || unsafe {
                let _ = SetForegroundWindow(hwnd);
                let _ = SetFocus(Some(hwnd));
                let _ = PostMessageW(Some(hwnd), CAPTURE_READY, WPARAM(0), LPARAM(0));
            });
        }
        Ok(())
    }
    fn capture_ready(&mut self) -> Result<()> {
        if self.commands.is_some()
            && self.frame != [0, 0]
            && !self.closing
            && self.dialog.is_none()
            && unsafe { GetForegroundWindow() } == self.hwnd
            && unsafe { GetFocus() } == self.hwnd
            && !self.capture.load(Ordering::Acquire)
        {
            ensure!(
                self.hook.as_ref().is_some_and(|h| h.active()),
                "keyboard hook unavailable"
            );
            self.input_epoch.fetch_add(1, Ordering::AcqRel);
            tracing::info!("input capture started");
            self.capture.store(true, Ordering::Release);
            self.title();
        }
        Ok(())
    }
    fn rect(&self) -> FrameRect {
        let s = self.settings.lock().map(|s| *s).unwrap_or(Settings {
            size: [0, 0],
            fit: true,
            repaint: true,
            dpi: 1.,
            zoom: Default::default(),
        });
        // Every point sent to the host maps through the picture as drawn, zoomed or not.
        s.zoom.rect(
            FrameRect::layout(s.size, self.frame, s.fit),
            [s.size[0] as f64, s.size[1] as f64],
        )
    }
    /// Anchor the IME's composition and candidate windows to the stand-in caret: the last
    /// left press sent to the host, else the pointer. The protocol carries no remote caret.
    fn place_ime(&self) {
        if !self.is_stream || self.commands.is_none() {
            return;
        }
        let view = self.settings.lock().map(|s| s.size).unwrap_or([0, 0]);
        let scale = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as f64 / 96.;
        let at = self.ime_at.unwrap_or(self.xy);
        let Some(a) = crate::interaction::ime_anchor(view, self.rect(), at, scale) else {
            return;
        };
        let [left, top, right, bottom] = a.exclude;
        unsafe {
            let himc = ImmGetContext(self.hwnd);
            if himc.0.is_null() {
                return;
            }
            let composition = COMPOSITIONFORM {
                dwStyle: CFS_POINT,
                ptCurrentPos: POINT { x: a.x, y: a.y },
                rcArea: RECT::default(),
            };
            let placed = ImmSetCompositionWindow(himc, &composition).as_bool();
            let mut candidates = 0;
            for index in 0..4 {
                let candidate = CANDIDATEFORM {
                    dwIndex: index,
                    dwStyle: CFS_EXCLUDE,
                    ptCurrentPos: POINT { x: left, y: bottom },
                    rcArea: RECT {
                        left,
                        top,
                        right,
                        bottom,
                    },
                };
                candidates += ImmSetCandidateWindow(himc, &candidate).as_bool() as u32;
            }
            let _ = ImmReleaseContext(self.hwnd, himc);
            tracing::debug!(x = a.x, y = a.y, exclude = ?a.exclude, ?at, ?view, scale, placed, candidates, "ime anchor");
        }
    }
    fn update_cursor(&mut self) {
        if let (Some(shape), Some(rgba)) = (&self.cursor_shape, &self.cursor_rgba) {
            if self.frame.contains(&0) {
                return;
            }
            // Cursor dimensions are host logical points, independent of encoded
            // pixel density. Match iOS/Android point-sized cursor overlays.
            let dpi = self.settings.lock().map(|s| s.dpi).unwrap_or(1.);
            let scale = [dpi, dpi];
            if scale != self.cursor_scale || self.cursor.is_none() {
                match cursor::Cursor::from_rgba(shape, rgba, scale) {
                    Ok(c) => {
                        let mut p = POINT::default();
                        unsafe {
                            if GetCursorPos(&mut p).is_ok() {
                                let _ = ScreenToClient(self.hwnd, &mut p);
                                if self.rect().fractions(p.x as f64, p.y as f64).is_some()
                                    && GetForegroundWindow() == self.hwnd
                                {
                                    SetCursor(Some(c.handle()));
                                }
                            }
                        }
                        // Select the replacement before dropping an active old cursor.
                        self.cursor = Some(c);
                        self.cursor_scale = scale;
                    }
                    Err(e) => tracing::warn!("cursor: {e:#}"),
                }
            }
        }
    }
    fn open_add(&mut self, endpoint: Option<Endpoint>) -> Result<()> {
        self.make_dialog(endpoint, true)
    }
    fn open_dialog(&mut self, endpoint: Option<Endpoint>) -> Result<()> {
        self.make_dialog(endpoint, false)
    }
    /// New Group…: the Send keys dialog's shape, asking for a group name for `host`.
    fn open_new_group(&mut self, host: String) -> Result<()> {
        // Another sheet would only take focus back and drop this: close it first.
        self.close_dialog();
        self.make_dialog(None, false)?;
        let Some(d) = self.dialog.as_mut() else {
            return Ok(());
        };
        d.naming = Some(host);
        set_text(d.hwnd, "New Group");
        set_text(d.title, "New Group");
        set_text(d.connect, "Add");
        unsafe {
            smsg(
                d.edit,
                EM_SETLIMITTEXT,
                WPARAM(crate::groups::MAX_LEN),
                LPARAM(0),
            );
            smsg(
                d.edit,
                EM_SETCUEBANNER,
                WPARAM(1),
                LPARAM(w!("Name").0 as isize),
            );
            let _ = effects::enable(d.connect, false);
            let _ = InvalidateRect(Some(d.hwnd), None, true);
        }
        Ok(())
    }
    fn make_dialog(&mut self, endpoint: Option<Endpoint>, adding: bool) -> Result<()> {
        if let Some(d) = &self.dialog {
            unsafe {
                let _ = effects::foreground(d.hwnd);
            }
            return Ok(());
        }
        self.release();
        self.dialog_id += 1;
        let dark = self.is_stream || ui::system_dark();
        let dpi = self.theme.dpi;
        let surface = ui::Surface {
            parent: self.hwnd,
            theme: ui::Theme::new(dark, dpi),
            always_dark: self.is_stream,
            toolbar: false,
            grid: false,
            placements: vec![],
            headers: vec![],
        };
        let px = |n| crate::design::px(n as f64, dpi);
        let title = if adding { "Add a device" } else { "Send keys" };
        let mut frame = ui::rect(0, 0, px(420), px(if adding { 336 } else { 188 }));
        unsafe {
            AdjustWindowRectExForDpi(
                &mut frame,
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
                false,
                WS_EX_DLGMODALFRAME,
                dpi,
            )?;
        }
        let client_width = 420 - (frame.right - frame.left - px(420)) * 96 / dpi as i32;
        // The 420-DIP frame includes native chrome; keep 24-DIP padding within its client area.
        let mut owner = RECT::default();
        unsafe {
            GetWindowRect(self.hwnd, &mut owner)?;
        }
        let hwnd = unsafe {
            ui::create_surface(
                surface,
                WS_EX_DLGMODALFRAME,
                w!("PalmdeskViewerDialog"),
                PCWSTR(wide(title).as_ptr()),
                WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_CLIPCHILDREN,
                (owner.left + owner.right - px(420)) / 2,
                (owner.top + owner.bottom - (frame.bottom - frame.top)) / 2,
                px(420),
                frame.bottom - frame.top,
                Some(self.hwnd),
                None,
                Some(GetModuleHandleW(None)?.into()),
            )?
        };
        let cleanup = ui::UnfinishedWindow(hwnd);
        ui::chrome(hwnd, dark);
        let control = |class: PCWSTR,
                       label: &str,
                       id: usize,
                       style: WINDOW_STYLE,
                       x,
                       y,
                       width,
                       height|
         -> Result<HWND> {
            let width = if width == 372 {
                client_width - 48
            } else if width == 352 {
                client_width - 68
            } else {
                width
            };
            let x = if x == 300 {
                client_width - 120
            } else if x == 292 {
                client_width - 128
            } else {
                x
            };
            let child = unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    PCWSTR(wide(label).as_ptr()),
                    WS_CHILD | WS_VISIBLE | style,
                    px(x),
                    px(y),
                    px(width),
                    px(height),
                    Some(hwnd),
                    Some(HMENU(id as *mut _)),
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?
            };
            if unsafe { class.to_string() }.is_ok_and(|name| name == "BUTTON") {
                unsafe {
                    let _ = SetWindowSubclass(child, Some(ui::single_click_button), 2, 0);
                }
            }
            ui::with_surface(hwnd, |s| {
                s.placements
                    .push((child, ui::RectPlacement(x, y, width, height)))
            });
            Ok(child)
        };
        let title_control = control(w!("STATIC"), title, 309, WINDOW_STYLE(0), 24, 20, 372, 26)?;
        let field = WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32);
        let address = if adding {
            control(
                w!("STATIC"),
                "Enter the address of a computer running Palmdesk or Sill.",
                310,
                WINDOW_STYLE(0),
                24,
                44,
                372,
                22,
            )?;
            control(
                w!("STATIC"),
                "Address",
                313,
                WINDOW_STYLE(0),
                24,
                76,
                372,
                20,
            )?;
            let h = control(
                w!("EDIT"),
                &endpoint
                    .as_ref()
                    .map(ToString::to_string)
                    .unwrap_or_default(),
                303,
                field,
                34,
                106,
                352,
                20,
            )?;
            unsafe {
                smsg(
                    h,
                    EM_SETCUEBANNER,
                    WPARAM(1),
                    LPARAM(w!("192.168.1.20 or a sill: link").0 as isize),
                );
            }
            Some(h)
        } else {
            None
        };
        let address_error = control(w!("STATIC"), "", 306, WINDOW_STYLE(0), 24, 136, 372, 30)?;
        if adding {
            control(
                w!("STATIC"),
                "Pairing code",
                314,
                WINDOW_STYLE(0),
                24,
                140,
                260,
                20,
            )?;
            control(
                w!("STATIC"),
                "Optional",
                311,
                WINDOW_STYLE(SS_RIGHT as u32),
                300,
                140,
                96,
                20,
            )?;
        }
        let edit = control(
            w!("EDIT"),
            "",
            302,
            field,
            34,
            if adding { 172 } else { 66 },
            352,
            20,
        )?;
        if adding {
            unsafe {
                smsg(edit, EM_SETLIMITTEXT, WPARAM(64), LPARAM(0));
                smsg(
                    edit,
                    EM_SETCUEBANNER,
                    WPARAM(1),
                    LPARAM(w!("123 456 789 012").0 as isize),
                );
            }
        }
        let status = control(
            w!("STATIC"),
            "",
            305,
            WINDOW_STYLE(0),
            24,
            if adding { 202 } else { 98 },
            372,
            32,
        )?;
        if adding {
            control(
                w!("STATIC"),
                "Only needed the first time. Palmdesk or Sill on the other computer shows it when you pair a new device.",
                312,
                WINDOW_STYLE(0),
                24,
                206,
                372,
                38,
            )?;
        }
        let button = WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32);
        let y = if adding { 260 } else { 138 };
        control(w!("BUTTON"), "Cancel", DIALOG_CANCEL, button, 24, y, 92, 32)?;
        let connect = control(
            w!("BUTTON"),
            if adding { "Connect" } else { "Send" },
            DIALOG_OK,
            button,
            292,
            y,
            104,
            32,
        )?;
        ui::with_surface(hwnd, |s| s.layout());
        unsafe {
            let _ = effects::show(address_error, SW_HIDE);
            let _ = effects::show(status, SW_HIDE);
        }

        unsafe {
            let _ = effects::enable(
                connect,
                !adding || address.is_some_and(|h| !text(h).trim().is_empty()),
            );
        }
        std::mem::forget(cleanup);
        self.dialog = Some(Dialog {
            hwnd,
            edit,
            status,
            address,
            connect,
            busy: false,
            id: self.dialog_id,
            address_error,
            title: title_control,
            naming: None,
            password: false,
        });
        unsafe {
            effects::defer(move || {
                let _ = ShowWindow(hwnd, SW_SHOW);
                let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
            });
            let _ = effects::enable(self.hwnd, false);
            let _ = effects::focus(Some(address.unwrap_or(edit)));
        }
        Ok(())
    }

    fn dialog_ok(&mut self) -> Result<()> {
        let Some(dialog) = &mut self.dialog else {
            return Ok(());
        };
        if dialog.busy {
            return Ok(());
        }
        if dialog.password {
            return self.password_send(true);
        }
        let value = text(dialog.edit);
        if let Some(host) = dialog.naming.clone() {
            // Only while the host is still saved: it may have been forgotten since the sheet opened.
            if !self.saved.iter().any(|h| h.id == host) {
                self.close_dialog();
                return Ok(());
            }
            if crate::groups::clean(&value).is_some() {
                self.close_dialog();
                self.set_group(&host, Some(&value))?;
            }
            return Ok(());
        }
        if let Some(address) = dialog.address {
            let action = crate::address::action(&text(address), &value);
            if let crate::address::Action::Invalid(message) = action {
                set_text(dialog.address_error, "");
                set_text(dialog.status, "");
                set_text(
                    if text(address).trim().is_empty() {
                        dialog.address_error
                    } else {
                        dialog.status
                    },
                    message,
                );
                unsafe {
                    let _ = PostMessageW(Some(dialog.hwnd), WM_APP + 20, WPARAM(0), LPARAM(0));
                }
                return Ok(());
            }
            dialog.busy = true;
            unsafe {
                let _ = effects::enable(dialog.edit, false);
                let _ = effects::enable(address, false);
            }
            set_text(dialog.address_error, "");
            set_text(dialog.status, "");
            set_text(dialog.connect, "Connecting…");
            unsafe {
                let _ = PostMessageW(Some(dialog.hwnd), WM_APP + 20, WPARAM(0), LPARAM(0));
            }
            unsafe {
                let _ = effects::enable(dialog.connect, false);
            }
            let directory = self.directory.clone();
            let notify = self.notify.clone();
            let serial = dialog.id;
            let found = self.found.clone();
            std::thread::spawn(move || {
                let result = (|| -> Result<(SavedHost, LiveLink)> {
                    let id = identity::load(&directory)?;
                    let store = HostStore::new(&directory);
                    network_runtime().block_on(async {
                        tokio::time::timeout(Duration::from_secs(20), async {
                            let mut host = match action {
                                crate::address::Action::Link(raw) => {
                                    crate::pair::by_link(&id, &raw, &store).await?
                                }
                                crate::address::Action::Pair { address, code } => {
                                    crate::pair::by_code(
                                        &id,
                                        &Endpoint::parse(&address)?,
                                        &code,
                                        &store,
                                    )
                                    .await?
                                }
                                crate::address::Action::Connect(address) => {
                                    match store.resolve_discovered(&address, &found) {
                                        Ok(host) => host,
                                        Err(_) => {
                                            // Ambiguous saved selectors must never become unpinned connections.
                                            let endpoint = Endpoint::parse(&address)?;
                                            let saved = store.load()?;
                                            ensure!(
                                                !saved.iter().any(|h| h
                                                    .name
                                                    .eq_ignore_ascii_case(&address)
                                                    || h.id.starts_with(&address)
                                                    || h.endpoints().contains(&endpoint)),
                                                "Address matches more than one saved host"
                                            );
                                            let (host, link) =
                                                crate::pair::plain(&id, &endpoint, &store).await?;
                                            return Ok((host, session::prepare(link).await?));
                                        }
                                    }
                                }
                                crate::address::Action::Invalid(_) => unreachable!(),
                            };
                            let (link, endpoint) =
                                session::connect(&id, &host.endpoints(), host.pin()?).await?;
                            host.last_worked = Some(endpoint);
                            Ok((host, session::prepare(link).await?))
                        })
                        .await
                        .map_err(|_| {
                            anyhow::anyhow!(
                                "The connection timed out. Check the address and try again."
                            )
                        })?
                    })
                })();
                notify.send(UiEvent::Paired(
                    serial,
                    result.map(Box::new).map_err(|e| format!("{e:#}")),
                ));
            });
        } else {
            let h = self.host.as_ref().context("not connected")?;
            self.events(input::chord(&value, h.os, h.key_mode)?);
            self.close_dialog();
        }
        Ok(())
    }
    fn close_dialog(&mut self) {
        if let Some(d) = self.dialog.take() {
            unsafe {
                let _ = effects::enable(self.hwnd, true);
                let _ = effects::destroy(d.hwnd);
            }
        }
    }
    fn store_busy(&mut self, busy: bool) {
        self.store_busy = busy;
        unsafe {
            let _ = effects::enable(self.manual, !busy);
        }
        for i in [2, 3, 4] {
            if let Some(hwnd) = self.children.get(i) {
                unsafe {
                    let _ = effects::enable(*hwnd, !busy);
                }
            }
        }
    }
    fn command(&mut self, id: usize, notification: usize) -> Result<()> {
        // Menu/driver commands use zero too; owner-drawn buttons must never act on BN_DOUBLECLICKED.
        if notification != BN_CLICKED as usize && !matches!(id, LIST | 302 | 303) {
            return Ok(());
        }
        if self.store_busy
            && (id >= TILE_BASE
                || matches!(
                    id,
                    CONNECT | REMOVE | HOST_KEYS | HOST_SHORTCUTS | HOST_EXACT | LIST | MANUAL
                ))
        {
            return Ok(());
        }
        match id {
            id if id >= TILE_BASE && id < TILE_BASE + self.tiles.len() => {
                let index = id - TILE_BASE;
                let again = self.selected_index() == Some(index);
                self.select_tile(index, false)?;
                if again || !self.docks_details() {
                    self.connect_selected()?;
                }
            }
            DETAILS_CLOSE => self.deselect()?,
            OPEN_SETTINGS => shell::open_settings()?,
            id if (PAGE_BASE..PAGE_BASE + crate::design::Page::ALL.len()).contains(&id) => {
                self.show_page(crate::design::Page::ALL[id - PAGE_BASE])?;
            }
            CONNECT_WINDOW => {
                let hwnd = self.hwnd;
                effects::defer(move || {
                    if !crate::instance::focus() {
                        if let Err(e) = crate::instance::launch_viewer() {
                            error(hwnd, &format!("{e:#}"));
                        }
                    }
                });
            }
            MANUAL => self.open_add(None)?,
            SOURCE_PICKER => self.toggle_picker(),
            host_menus::HOST_MENUS => self.open_host_menus()?,
            source_picker::PICKER_PICK => self.picked(),
            RECONNECT => {
                tracing::info!("Reconnect clicked");
                let result = self
                    .host
                    .clone()
                    .context("Reconnect has no saved host")
                    .and_then(|host| self.start(host));
                if let Err(e) = result {
                    let reason = format!("Reconnect failed: {e:#}");
                    tracing::error!("{reason}");
                    self.cancel_connect.store(true, Ordering::Release);
                    self.send(Command::Disconnect);
                    self.commands = None;
                    self.show_ended(&reason)?;
                }
            }
            CLOSE => unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            },
            STOP_RECONNECT => self.stop_reconnecting()?,
            NEXT_DISPLAY => self.next_display(),
            sync::SPEAKER => self.speaker_click(),
            files::SEND_FILES => self.pick_files(),
            files::GET_FILES => self.get_files(),
            files::CHIP_SURFACE => self.chip_clicked(),
            sync::MUTE_MENU => self.toggle_mute(),
            sync::SHARE_CLIPBOARD | sync::CLIPBOARD_IMAGES => self.toggle_switch(id),
            STREAM_SETTINGS => self.stream_settings()?,
            password::PASSWORD | password::BANNER_TYPE => self.open_password()?,
            password::BANNER => self.password_banner_clicked()?,
            password::SEND_NO_RETURN => self.password_send(false)?,
            password::FORGET => self.password_forget()?,
            TEXT_SIZE => self.text_size_menu()?,
            record::RECORD => self.record_click()?,
            record::RECORD_START..=record::RECORD_SHOW => self.record_command(id),
            TEXT_SIZE_PICK..=TEXT_SIZE_PICK_LAST => self.pick_text_size(id - TEXT_SIZE_PICK),
            FULLSCREEN => self.fullscreen()?,
            CAPTURE => {
                if self.capture.load(Ordering::Acquire) {
                    self.release();
                } else {
                    self.recapture()?;
                }
            }
            CONNECT => self.connect_selected()?,
            LIST if notification == LBN_DBLCLK as usize => self.connect_selected()?,
            REMOVE => {
                let (id, name) = self
                    .selected()
                    .and_then(|r| Some((r.id.clone()?, r.name.clone())))
                    .context("Select a saved host")?;
                let text =
                    format!("Unpair {name}? You will need to pair again before connecting to it.");
                let answer = unsafe {
                    MessageBoxW(
                        Some(self.hwnd),
                        PCWSTR(wide(&text).as_ptr()),
                        w!("Unpair device"),
                        MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2,
                    )
                };
                if answer != IDOK {
                    return Ok(());
                }
                self.store_busy(true);
                self.store_writing = true;
                let store = self.store();
                let notify = self.notify.clone();
                std::thread::spawn(move || {
                    notify.send(UiEvent::Stored(
                        store.remove(&id).map_err(|e| format!("{e:#}")),
                    ))
                });
            }
            GROUP_NONE | GROUP_PICK..=GROUP_PICK_LAST => {
                let (host, _) = self
                    .selected_saved()
                    .context("Pair this host to group it")?;
                let names = crate::groups::available(&self.groups);
                let group = (id != GROUP_NONE)
                    .then(|| names.get(id - GROUP_PICK).cloned())
                    .flatten();
                if id == GROUP_NONE || group.is_some() {
                    self.set_group(&host, group.as_deref())?;
                }
            }
            GROUP_NEW => {
                let (host, _) = self
                    .selected_saved()
                    .context("Pair this host to group it")?;
                self.open_new_group(host)?;
            }
            HOST_KEYS | HOST_SHORTCUTS | HOST_EXACT => {
                let host_id = self
                    .selected()
                    .and_then(|r| r.id.clone())
                    .context("Pair this host to save its key setting")?;
                let mut h = self
                    .saved
                    .iter()
                    .find(|h| h.id == host_id)
                    .cloned()
                    .context("saved host disappeared")?;
                h.key_mode =
                    if id == HOST_SHORTCUTS || (id == HOST_KEYS && h.key_mode == KeyMode::Exact) {
                        KeyMode::MacShortcuts
                    } else {
                        KeyMode::Exact
                    };
                self.store_busy(true);
                self.store_writing = true;
                let store = self.store();
                let notify = self.notify.clone();
                std::thread::spawn(move || {
                    notify.send(UiEvent::Stored(
                        store.upsert(h).map_err(|e| format!("{e:#}")),
                    ))
                });
            }
            DISCONNECT => {
                self.cancel_connect.store(true, Ordering::Release);
                self.release();
                self.send(Command::Disconnect);
            }
            CAD => self.events(input::cad()),
            SEND_KEYS => self.open_dialog(None)?,
            MAC | EXACT => {
                self.release();
                if let Some(h) = self.host.as_mut() {
                    h.key_mode = if id == MAC {
                        KeyMode::MacShortcuts
                    } else {
                        KeyMode::Exact
                    };
                    let mode = h.key_mode;
                    self.send(Command::KeyMode(mode));
                }
                self.menu_checks();
                self.title();
                if unsafe { GetForegroundWindow() } == self.hwnd
                    && unsafe { GetFocus() } == self.hwnd
                {
                    self.recapture()?;
                }
            }
            FIT | ONE => {
                if let Ok(mut s) = self.settings.lock() {
                    s.fit = id == FIT;
                    s.repaint = true;
                }
                self.zoom_reset();
                self.menu_checks();
                self.update_cursor();
                self.send(Command::Redraw);
                if self.ime {
                    self.place_ime();
                }
            }
            RECREATE_DEVICE => self.send(Command::RecreateDevice),
            zoom::ZOOM_IN | zoom::ZOOM_OUT | zoom::ZOOM_FIT => self.zoom_command(id),
            STATS => {
                self.show_stats = !self.show_stats;
                self.menu_checks();
                self.title();
            }
            PEN_PRESSURE => {
                self.pen_gone();
                self.pen_pressure = !self.pen_pressure;
                self.menu_checks();
            }
            PINCH_HOST => {
                self.gesture_cancel();
                self.pinch_on_host = !self.pinch_on_host;
                // One pinch at a time: the host's zoom starts from this viewer's whole picture.
                if self.pinch_on_host {
                    self.zoom_reset();
                }
                self.menu_checks();
            }
            302 | 303
                if notification == EN_SETFOCUS as usize
                    || notification == EN_KILLFOCUS as usize =>
            {
                if let Some(d) = &self.dialog {
                    unsafe {
                        let _ = InvalidateRect(Some(d.hwnd), None, false);
                    }
                }
            }
            302 if notification == EN_CHANGE as usize
                && self.dialog.as_ref().is_some_and(|d| d.naming.is_some()) =>
            {
                if let Some(d) = &self.dialog {
                    unsafe {
                        let _ = effects::enable(
                            d.connect,
                            crate::groups::clean(&text(d.edit)).is_some(),
                        );
                    }
                }
            }
            302 if notification == EN_CHANGE as usize => {
                if let Some(d) = &self.dialog
                    && d.address.is_some()
                {
                    if !d.busy {
                        set_text(d.status, "");
                        unsafe {
                            let _ = PostMessageW(Some(d.hwnd), WM_APP + 20, WPARAM(0), LPARAM(0));
                        }
                    }
                    let raw = text(d.edit);
                    let digits: String = raw.chars().filter(char::is_ascii_digit).collect();
                    if digits.len() <= 12
                        && raw
                            .chars()
                            .all(|c| c.is_ascii_digit() || c.is_whitespace() || c == '-')
                    {
                        let grouped = digits
                            .as_bytes()
                            .chunks(3)
                            .map(|c| std::str::from_utf8(c).unwrap())
                            .collect::<Vec<_>>()
                            .join(" ");
                        if grouped != raw {
                            set_text(d.edit, &grouped);
                            unsafe {
                                let edit = d.edit;
                                effects::defer(move || {
                                    smsg(
                                        edit,
                                        EM_SETSEL,
                                        WPARAM(grouped.len()),
                                        LPARAM(grouped.len() as isize),
                                    );
                                });
                            }
                        }
                    }
                }
            }
            303 if notification == EN_CHANGE as usize => {
                if let Some(d) = &self.dialog {
                    if !d.busy {
                        set_text(d.address_error, "");
                        unsafe {
                            let _ = PostMessageW(Some(d.hwnd), WM_APP + 20, WPARAM(0), LPARAM(0));
                        }
                    }
                    unsafe {
                        let _ = effects::enable(
                            d.connect,
                            !d.busy && d.address.is_none_or(|h| !text(h).trim().is_empty()),
                        );
                    }
                }
            }
            DIALOG_OK => self.dialog_ok()?,
            DIALOG_CANCEL => {
                self.request_options = None;
                self.close_dialog();
            }
            SOURCE => {
                self.options.source = Some("desktop".into());
                self.source = "Desktop".into();
                self.ime_at = None;
                self.send(Command::Source(StreamSource::Desktop {}));
                self.title();
            }
            id if id > SOURCE && id <= SOURCE + self.sources.len() => {
                let (id, title) = self.sources[id - SOURCE - 1].clone();
                self.options.source = Some(format!("window:{title}"));
                self.source = title;
                self.ime_at = None;
                self.send(Command::Source(StreamSource::Window { id }));
                self.title();
            }
            _ => {}
        }
        Ok(())
    }
    fn catalog(&mut self, catalog: serde_json::Value) -> Result<()> {
        // A menu rebuild (catalog Null) keeps the windows the host last listed.
        if !catalog.is_null() {
            self.sources = catalog["windows"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|w| {
                    Some((
                        u32::try_from(w["id"].as_u64()?).ok()?,
                        w["title"].as_str().unwrap_or("Untitled").to_owned(),
                    ))
                })
                .take(4000)
                .collect();
        }
        if let Some(wanted) = self.source.strip_prefix("window:")
            && let Some((_, title)) = self
                .sources
                .iter()
                .find(|(_, title)| title.to_lowercase().contains(&wanted.to_lowercase()))
        {
            self.source = title.clone();
            self.title();
        }
        // A menu rebuild (catalog Null) keeps what the host last said.
        if !catalog.is_null() {
            let pinch = catalog["pinch"].as_u64();
            if pinch != self.host_pinch {
                self.gesture_cancel();
                self.host_pinch = pinch;
                self.menu_checks();
            }
            let pencil = catalog["pencil"].as_u64();
            if pencil != self.host_pencil {
                self.pen_gone();
                self.host_pencil = pencil;
                self.menu_checks();
            }
            self.sync_catalog(&catalog);
            self.status_catalog(&catalog);
            let displays = crate::desktop::Displays::from_catalog(&catalog);
            let active = crate::desktop::desktop_active(&catalog);
            // Aa applies only while a window streams, and not in the off-console view.
            self.window_active = catalog["active"].get("window").is_some();
            self.text_size_changed();
            let moved =
                self.displays.as_ref().map(|d| d.current) != displays.as_ref().map(|d| d.current);
            if moved && self.displays.is_some() && displays.is_some() && ui::animations() {
                self.display_changed = Some(Instant::now());
            }
            if displays != self.displays || active != self.desktop_active {
                self.displays = displays;
                self.desktop_active = active;
                self.layout_toolbar(self.toolbar_visible)?;
                self.invalidate_toolbar_button(NEXT_DISPLAY);
                if let (Some(d), Some(h)) = (&self.displays, self.toolbar_button(NEXT_DISPLAY)) {
                    let mut tip = wide(&d.tooltip());
                    let tool = TTTOOLINFOW {
                        cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
                        hwnd: self.toolbar_panel,
                        uId: h.0 as usize,
                        lpszText: windows::core::PWSTR(tip.as_mut_ptr()),
                        ..Default::default()
                    };
                    unsafe {
                        smsg(
                            self.tooltip,
                            TTM_UPDATETIPTEXTW,
                            WPARAM(0),
                            LPARAM((&tool as *const TTTOOLINFOW) as isize),
                        );
                    }
                }
            }
            self.picker_catalog_changed(&catalog);
        }
        unsafe {
            while GetMenuItemCount(Some(self.source_menu)) > 1 {
                DeleteMenu(self.source_menu, 1, MF_BYPOSITION)?;
            }
            let desktop = self
                .displays
                .as_ref()
                .map(|d| d.label())
                .unwrap_or_else(|| "Desktop".into());
            let _ = ModifyMenuW(
                self.source_menu,
                SOURCE as u32,
                MF_BYCOMMAND | MF_STRING,
                SOURCE,
                PCWSTR(wide(&desktop).as_ptr()),
            );
        }
        if self.displays.is_some() {
            append(self.source_menu, NEXT_DISPLAY, "Next display\tCtrl+D")?;
            unsafe {
                let _ = EnableMenuItem(
                    self.source_menu,
                    NEXT_DISPLAY as u32,
                    MF_BYCOMMAND
                        | if self.desktop_active {
                            MF_ENABLED
                        } else {
                            MF_GRAYED
                        },
                );
                AppendMenuW(self.source_menu, MF_SEPARATOR, 0, None)?;
            }
        }
        append(self.source_menu, SOURCE_PICKER, "Choose Source…\tCtrl+O")?;
        for (i, (_, title)) in self.sources.iter().enumerate() {
            append(self.source_menu, SOURCE + i + 1, &title.replace('&', "&&"))?;
        }
        unsafe {
            AppendMenuW(self.source_menu, MF_SEPARATOR, 0, None)?;
        }
        for (id, label) in [
            (FIT, "Fit"),
            (ONE, "1:1"),
            (STATS, "Show stats"),
            (SEND_KEYS, "Send keys…"),
            (CAD, "Ctrl+Alt+Del"),
            (CONNECT_WINDOW, "Connect to a Device…\tCtrl+K"),
        ] {
            append(self.source_menu, id, label)?;
        }
        self.sync_menu_items()?;
        self.files_menu_items()?;
        self.menu_checks();
        Ok(())
    }
    fn drain(&mut self) -> Result<()> {
        while let Ok(event) = self.rx.try_recv() {
            match event {
                UiEvent::Found(found) => {
                    self.found = found;
                    if self.commands.is_none() {
                        self.refresh()?;
                    }
                }
                UiEvent::Refreshed(id, result)
                    if id == self.refresh_id && self.commands.is_none() && !self.closing =>
                {
                    match result {
                        Ok(RefreshedHosts {
                            saved,
                            previews,
                            local,
                            own,
                        }) => {
                            if !self.store_writing && !self.lookup.pending() {
                                self.store_busy(false);
                            }
                            self.take_previews(previews);
                            self.refreshed(saved, local, own)?;
                        }
                        Err(e) => {
                            if !self.store_writing && !self.lookup.pending() {
                                self.store_busy(false);
                            }
                            set_text(self.status, &e);
                        }
                    }
                }
                UiEvent::Resolved(id, endpoint, result) if self.lookup.complete(id) => {
                    self.store_busy(self.store_writing);
                    if !self.closing && self.commands.is_none() && self.dialog.is_none() {
                        match result {
                            Ok(host) => self.start(host)?,
                            Err(_) => self.open_add(Some(endpoint))?,
                        }
                    }
                }
                UiEvent::Stored(result) => {
                    self.store_writing = false;
                    if let Err(e) = result {
                        set_text(self.status, &e);
                    }
                    self.refresh()?;
                }
                UiEvent::Paired(id, result)
                    if !self.closing && self.dialog.as_ref().is_some_and(|d| d.id == id) =>
                {
                    match result {
                        Ok(ready) => {
                            let (h, link) = *ready;
                            self.close_dialog();
                            self.refresh()?;
                            self.start_live(h, Some(link))?;
                        }
                        Err(e) => {
                            if let Some(d) = &mut self.dialog {
                                d.busy = false;
                                set_text(d.connect, "Connect");
                                set_text(d.address_error, "");
                                set_text(d.status, "");
                                let needs_code =
                                    e.contains("pairing code") || e.contains("pairing secret");
                                set_text(
                                    if needs_code {
                                        d.status
                                    } else {
                                        d.address_error
                                    },
                                    &e,
                                );
                                if e.contains("pairing code the first time") {
                                    let address =
                                        d.address.map(text).unwrap_or_else(|| "device".into());
                                    let endpoint = Endpoint::parse(&address).ok();
                                    let name = self
                                        .saved
                                        .iter()
                                        .find(|h| {
                                            h.name.eq_ignore_ascii_case(&address)
                                                || endpoint
                                                    .as_ref()
                                                    .is_some_and(|e| h.endpoints().contains(e))
                                        })
                                        .map(|h| h.name.as_str())
                                        .unwrap_or(&address);
                                    set_text(d.hwnd, &format!("Pair with {name}"));
                                    set_text(d.title, &format!("Pair with {name}"));
                                    unsafe {
                                        let _ = effects::enable(d.edit, true);
                                        let _ = effects::focus(Some(d.edit));
                                    }
                                }
                                unsafe {
                                    let _ = effects::enable(d.connect, true);
                                    let _ = effects::enable(d.edit, true);
                                    if let Some(address) = d.address {
                                        let _ = effects::enable(address, true);
                                    }
                                }
                                unsafe {
                                    let _ = PostMessageW(
                                        Some(d.hwnd),
                                        WM_APP + 20,
                                        WPARAM(0),
                                        LPARAM(0),
                                    );
                                }
                            } else {
                                let hwnd = self.hwnd;
                                effects::defer(move || error(hwnd, &e));
                            }
                        }
                    }
                }
                UiEvent::Keyframe(g) if g == self.generation => self.status_keyframe(),
                UiEvent::Frame(g, size) if g == self.generation => {
                    if self.reconnecting.take().is_some() {
                        tracing::info!("reconnected");
                    }
                    if self.frame == [0, 0] {
                        self.toolbar_seen = Instant::now();
                        self.show_toolbar(true)?;
                        self.record_first_frame();
                        if crate::text_size::test_hook().is_some_and(|(_, menu)| menu) {
                            self.text_size_test_menu =
                                Some(Instant::now() + std::time::Duration::from_secs(4));
                        }
                    }
                    let resized = self.frame != size;
                    self.frame = size;
                    if resized {
                        self.zoom_reset();
                        self.layout_zoom();
                    }
                    if resized && self.ime {
                        self.place_ime();
                    }
                    for h in self.children.iter().skip(7) {
                        unsafe {
                            let _ = effects::show(*h, SW_HIDE);
                        }
                    }
                    self.update_cursor();
                    // Initial focus can arrive before the first decoded frame.
                    if self.capture_on_frame {
                        self.capture_on_frame = false;
                        if unsafe { GetForegroundWindow() } == self.hwnd
                            && unsafe { GetFocus() } == self.hwnd
                        {
                            self.recapture()?;
                        }
                    }
                }
                UiEvent::Nearby(g, nearby) if g == self.generation => self.host_nearby = nearby,
                UiEvent::Stats(g, stats) if g == self.generation => {
                    self.stats = stats;
                    self.title();
                    self.pen_test_tick();
                }
                UiEvent::Session(g, event) if g == self.generation => match event {
                    Event::Host(mut h) => {
                        if self.host.as_ref().is_some_and(|old| old.os != h.os) {
                            self.release();
                        }
                        if let Some(old) = &self.host {
                            h.key_mode = old.key_mode;
                            h.muted = old.muted;
                        }
                        self.host = Some(h);
                        self.title();
                    }
                    Event::Cursor(shape) => match cursor::Cursor::decode(&shape) {
                        Ok(rgba) => {
                            self.cursor_shape = Some(shape);
                            self.cursor_rgba = Some(rgba);
                            self.cursor_scale = [0., 0.];
                            self.update_cursor();
                        }
                        Err(e) => tracing::warn!("cursor PNG: {e:#}"),
                    },
                    Event::Catalog(catalog) => {
                        if self.menu_open || self.menu_exiting {
                            self.pending_catalog = Some(catalog);
                        } else {
                            self.catalog(catalog)?;
                        }
                    }
                    Event::Stats(_) => {}
                    event @ (Event::Sound(_) | Event::Clipboard(_) | Event::Receipt(_)) => {
                        self.sync_event(event)?
                    }
                    Event::Thumbnail(id, jpeg) => source_picker::thumbnail(id, &jpeg),
                    Event::AppIcon(bundle, png) => source_picker::app_icon(bundle, &png),
                    Event::Apps(apps) => source_picker::apps(apps),
                    Event::Settings(v) => {
                        if let Some(state) = crate::stream_settings::HostState::parse(&v) {
                            let refused = self.ledger.receive(state);
                            self.text_size_changed();
                            if let Some(field) = refused.first() {
                                self.settings_problem = Some(format!(
                                    "{} kept its {} as it was.",
                                    self.host_name(),
                                    match field {
                                        crate::stream_settings::Field::Bitrate => "quality",
                                        crate::stream_settings::Field::CaptureScale => "resolution",
                                        crate::stream_settings::Field::MaxFps => "frame rate",
                                        crate::stream_settings::Field::PrioritizeSpeed => "encoding speed",
                                        crate::stream_settings::Field::VirtualDisplay => "virtual display setting",
                                        crate::stream_settings::Field::SendAudio => "sound setting",
                                    }
                                ));
                            }
                            self.refresh_stream_panel();
                            self.status_tick();
                            self.layout_toolbar(self.toolbar_visible)?;
                        }
                    }
                    Event::Files(state) => self.files_event(state)?,
                    Event::Recording(shown) => self.record_event(shown)?,
                    Event::Recorded(outcome) => self.recorded_event(outcome),
                    Event::Menu(v) => self.host_menus_event(v)?,
                    Event::TextFocus(focus) => self.text_focus_event(focus)?,
                    Event::SystemPrompt(prompt) => self.system_prompt_event(prompt)?,
                },
                UiEvent::Ended(g, ended) if g == self.generation => {
                    stream_panel::close();
                    self.password_reset();
                    self.host_menus_reset()?;
                    let Ended {
                        reason,
                        pairing_needed,
                        ending,
                        last,
                    } = *ended;
                    let name = self
                        .host
                        .as_ref()
                        .map(|h| h.name.clone())
                        .unwrap_or_else(|| "the device".into());
                    let outcome = crate::reconnect::outcome(&ending, &name);
                    let streamed = self.frame != [0, 0];
                    let comes_back = outcome.reconnect
                        && !pairing_needed
                        && !self.closing
                        && (streamed || self.reconnecting.is_some());
                    if !comes_back {
                        self.reconnecting = None;
                    }
                    self.release();
                    source_picker::forget();
                    self.commands = None;
                    self.sync_end();
                    self.files_end();
                    self.record.shown = crate::recording::Shown::IDLE;
                    self.status_end();

                    self.layout_toolbar(false)?;
                    self.frame = [0, 0];
                    self.close_dialog();
                    self.cursor = None;
                    self.cursor_shape = None;
                    self.cursor_rgba = None;
                    self.pending_catalog = None;
                    self.menu_exiting = false;
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, true);
                    }
                    if comes_back {
                        let lost = match self.reconnecting.as_mut() {
                            Some(r) if !streamed => {
                                let now = r.now();
                                r.clock.failed(now);
                                false
                            }
                            _ => true,
                        };
                        if lost {
                            tracing::info!(reason = %outcome.line, "session lost; reconnecting");
                            self.reconnecting = Some(Reconnecting {
                                clock: crate::reconnect::Clock::new(0., outcome.remote_allowed),
                                began: Instant::now(),
                                reason: outcome.line,
                                due: None,
                                last: last.as_ref().and_then(still::Still::new),
                            });
                        }
                        self.reconnect_step()?;
                        continue;
                    }
                    self.show_ended(
                        &if matches!(
                            ending,
                            crate::reconnect::Ending::Goodbye { .. }
                                | crate::reconnect::Ending::SourceGone
                        ) || reason == "Disconnected"
                        {
                            outcome.line
                        } else {
                            reason.clone()
                        },
                    )?;
                    if pairing_needed {
                        let endpoint = self.host.as_ref().and_then(|h| {
                            h.last_worked
                                .clone()
                                .or_else(|| h.endpoints().into_iter().next())
                        });
                        self.open_add(endpoint)?;
                        if let Some(d) = &self.dialog {
                            set_text(
                                d.hwnd,
                                &format!(
                                    "Pair with {}",
                                    self.host
                                        .as_ref()
                                        .map(|h| h.name.as_str())
                                        .unwrap_or("device")
                                ),
                            );
                            set_text(d.title, &text(d.hwnd));
                            unsafe {
                                let _ =
                                    PostMessageW(Some(d.hwnd), WM_APP + 20, WPARAM(0), LPARAM(0));
                            }
                            set_text(
                                d.status,
                                "This device needs its pairing code the first time.",
                            );
                            unsafe {
                                let _ = effects::focus(Some(d.edit));
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        if !self.is_stream
            && !self.closing
            && !self.store_busy
            && !self.lookup.pending()
            && self.dialog.is_none()
            && let Some(mut options) = self.requests.pop()
        {
            let host = options.host.take();
            self.request_options = Some(self.options.incoming(options));
            if let Some(host) = host {
                if let Err(e) = self.connect_requested(&host) {
                    self.request_options = None;
                    set_text(self.status, &format!("{e:#}"));
                }
            } else {
                self.request_options = None;
                self.refresh()?;
            }
        }
        Ok(())
    }
    /// Asks the reconnect clock what to do now: dial, wait (WM_TIMER looks
    /// again when the dial is due), or give up and show the ended screen.
    fn reconnect_step(&mut self) -> Result<()> {
        let Some(r) = self.reconnecting.as_mut() else {
            return Ok(());
        };
        let nearby = self.host_nearby
            || self
                .host
                .as_ref()
                .and_then(|h| h.last_worked.as_ref())
                .is_some_and(|e| crate::reconnect::nearby(&e.host));
        let now = r.now();
        match r.clock.next(nearby, now) {
            crate::reconnect::Step::Dial => {
                r.due = None;
                tracing::info!(attempt = r.clock.failures() + 1, nearby, "reconnect dial");
                let started = self
                    .host
                    .clone()
                    .context("no host to reconnect to")
                    .and_then(|host| self.start(host));
                if let Err(e) = started {
                    tracing::warn!("reconnect dial did not start: {e:#}");
                    self.commands = None;
                    if let Some(r) = self.reconnecting.as_mut() {
                        let now = r.now();
                        r.clock.failed(now);
                    }
                    return self.reconnect_step();
                }
            }
            crate::reconnect::Step::Wait(at) => {
                r.due = Some(at);
                let ours = self
                    .children
                    .get(9)
                    .is_some_and(|h| unsafe { GetDlgCtrlID(*h) } as usize == STOP_RECONNECT);
                if !ours {
                    self.show_reconnecting()?;
                }
            }
            crate::reconnect::Step::Stop => {
                let name = self
                    .host
                    .as_ref()
                    .map(|h| h.name.clone())
                    .unwrap_or_default();
                tracing::info!("reconnect stopped");
                let reason = std::mem::take(&mut r.reason);
                self.reconnecting = None;
                self.show_ended(&crate::reconnect::stopped_line(&name, &reason))?;
            }
        }
        self.invalidate_overlay();
        Ok(())
    }
    /// The overlay's controls between dials: the same four children a dial
    /// makes, so the Disconnect button stays put from one to the next.
    fn show_reconnecting(&mut self) -> Result<()> {
        while self.children.len() > 7 {
            if let Some(h) = self.children.pop() {
                unsafe {
                    let _ = effects::destroy(h);
                }
            }
        }
        self.child(w!("STATIC"), "", WINDOW_STYLE(SS_CENTER), 0)?;
        self.child(w!("STATIC"), "", WINDOW_STYLE(SS_CENTER), 0)?;
        self.child(w!("BUTTON"), "Disconnect", WS_TABSTOP, STOP_RECONNECT)?;
        self.reconnect_surface()?;
        self.update_theme()?;
        self.layout_state()
    }
    /// The overlay's owner-drawn surface, behind every other child.
    fn reconnect_surface(&mut self) -> Result<()> {
        let h = self.child(
            w!("STATIC"),
            "",
            WINDOW_STYLE(SS_OWNERDRAW) | WS_CLIPSIBLINGS,
            RECONNECT_SURFACE,
        )?;
        unsafe {
            effects::position(
                h,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            )?;
        }
        Ok(())
    }
    /// Repaints the overlay (the stream window's own painting may be covered).
    fn invalidate_overlay(&self) {
        if let Some(h) = self.children.get(10) {
            unsafe {
                let _ = InvalidateRect(Some(*h), None, false);
            }
        }
    }
    /// The overlay's entrance, 0..1: 200 ms, eased; at once without animations.
    fn overlay_in(&self) -> f64 {
        match &self.reconnecting {
            Some(r) if ui::animations() => {
                crate::design::ease_out((r.began.elapsed().as_secs_f64() / 0.2).min(1.))
            }
            _ => 1.,
        }
    }
    /// The overlay card, centred in the client rectangle `r`.
    fn overlay_card(&self, r: &RECT) -> RECT {
        let d = |n| self.theme.d(n);
        let (w, h) = (d(380.).min(r.right - d(32.)), d(192.));
        ui::rect((r.right - w) / 2, (r.bottom - h) / 2, w, h)
    }
    /// The lost session's last frame, dimmed, under a card that says what is
    /// happening and offers Disconnect.
    fn paint_reconnecting(&self, dc: HDC, r: RECT, rc: &Reconnecting) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let enter = self.overlay_in();
        if let Some(last) = &rc.last {
            let fit = self.settings.lock().map(|s| s.fit).unwrap_or(true);
            let f = FrameRect::layout([r.right as u32, r.bottom as u32], last.size(), fit);
            last.draw(
                dc,
                ui::rect(f.x as i32, f.y as i32, f.width as i32, f.height as i32),
                0.6 * enter,
            );
        }
        let card = self.overlay_card(&r);
        let ink = |c| ui::mix(COLORREF(0), c, enter);
        ui::rounded(dc, card, d(12.), d(1.), ink(p.card), ink(p.stroke));
        let text = |c| ui::mix(p.card, c, enter);
        let x = card.left + d(20.);
        let w = card.right - card.left - d(40.);
        ui::spinner(
            dc,
            ui::rect(
                (card.left + card.right) / 2 - d(10.),
                card.top + d(20.),
                d(20.),
                d(20.),
            ),
            text(p.accent),
        );
        let name = self
            .host
            .as_ref()
            .map(|h| h.name.as_str())
            .unwrap_or("the device");
        t.text(
            dc,
            &format!("Reconnecting to {name}…"),
            ui::rect(x, card.top + d(52.), w, d(22.)),
            15.,
            600,
            text(p.text),
            DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        t.text(
            dc,
            &rc.clock.line(name, &rc.reason),
            ui::rect(x, card.top + d(78.), w, d(36.)),
            13.,
            400,
            text(p.muted),
            DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS,
        );
        let wait = rc.due.map(|due| due - rc.now()).unwrap_or(0.);
        if wait >= 2. {
            t.text(
                dc,
                &format!("Trying again in {} s", wait.ceil() as u64),
                ui::rect(x, card.top + d(114.), w, d(18.)),
                12.,
                400,
                text(p.muted),
                DT_CENTER | DT_SINGLELINE,
            );
        }
    }
    /// Disconnect on the overlay: stop reconnecting, cancel a dial under way.
    fn stop_reconnecting(&mut self) -> Result<()> {
        self.reconnecting = None;
        if self.commands.is_some() {
            // The cancelled dial ends as Deliberate, and its Ended shows the screen.
            self.cancel_connect.store(true, Ordering::Release);
            self.send(Command::Disconnect);
            return Ok(());
        }
        let name = self
            .host
            .as_ref()
            .map(|h| h.name.clone())
            .unwrap_or_default();
        self.show_ended(&format!("Disconnected from {name}."))?;
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        Ok(())
    }
    fn show_ended(&mut self, reason: &str) -> Result<()> {
        while self.children.len() > 7 {
            if let Some(h) = self.children.pop() {
                unsafe {
                    let _ = effects::destroy(h);
                }
            }
        }
        for c in &self.children {
            unsafe {
                let _ = effects::show(*c, SW_HIDE);
            }
        }
        self.child(
            w!("STATIC"),
            "Connection ended",
            WINDOW_STYLE(SS_CENTER as u32),
            0,
        )?;
        self.child(w!("STATIC"), reason, WINDOW_STYLE(SS_CENTER as u32), 0)?;
        self.child(w!("BUTTON"), "Reconnect", WS_TABSTOP, RECONNECT)?;
        self.child(w!("BUTTON"), "Close", WS_TABSTOP, CLOSE)?;
        self.update_theme()?;
        self.layout_state()
    }
    fn layout_state(&self) -> Result<()> {
        if self.children.len() < 11 {
            return Ok(());
        }
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
        }
        let d = |n| self.theme.d(n);
        if self.reconnecting.is_some() {
            let card = self.overlay_card(&r);
            unsafe {
                for i in [7, 8] {
                    let _ = effects::show(self.children[i], SW_HIDE);
                }
                effects::move_window(self.children[10], 0, 0, r.right, r.bottom, true)?;
                let _ = effects::show(self.children[10], SW_SHOW);
                effects::move_window(
                    self.children[9],
                    (card.left + card.right) / 2 - d(56.),
                    card.top + d(140.),
                    d(112.),
                    d(32.),
                    true,
                )?;
                let _ = effects::show(
                    self.children[9],
                    if self.overlay_in() >= 1. {
                        SW_SHOW
                    } else {
                        SW_HIDE
                    },
                );
            }
            return Ok(());
        }
        let x = (r.right - d(420.)) / 2;
        let y = (r.bottom - d(180.)) / 2;
        unsafe {
            effects::move_window(self.children[7], x, y + d(60.), d(420.), d(28.), true)?;
            effects::move_window(self.children[8], x, y + d(98.), d(420.), d(48.), true)?;
            let ended = self.commands.is_none();
            let _ = effects::show(self.children[8], if ended { SW_SHOW } else { SW_HIDE });
            let _ = effects::show(self.children[10], if ended { SW_SHOW } else { SW_HIDE });
            effects::move_window(
                self.children[9],
                if ended {
                    r.right / 2 - d(106.)
                } else {
                    r.right / 2 - d(46.)
                },
                y + d(154.),
                d(if ended { 104. } else { 92. }),
                d(32.),
                true,
            )?;
            effects::move_window(
                self.children[10],
                r.right / 2 + d(10.),
                y + d(154.),
                d(92.),
                d(32.),
                true,
            )?;
        }
        Ok(())
    }

    fn mouse(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Result<()> {
        if !self.is_stream {
            return self.pane_mouse(msg, l);
        }
        if self.commands.is_none() {
            return Ok(());
        }
        let mut point = POINT {
            x: l.0 as i16 as i32,
            y: (l.0 >> 16) as i16 as i32,
        };
        if matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
            unsafe {
                let _ = ScreenToClient(self.hwnd, &mut point);
            }
        }
        if self.toolbar_visible {
            let mut r = RECT::default();
            unsafe {
                GetWindowRect(self.toolbar_panel, &mut r)?;
            }
            let mut screen = point;
            unsafe {
                let _ = ClientToScreen(self.hwnd, &mut screen);
            }
            if screen.x >= r.left && screen.x < r.right && screen.y >= r.top && screen.y < r.bottom
            {
                if self.buttons == 0 {
                    return Ok(());
                }
            }
        }
        // Ctrl+wheel (a touchpad's pinch) zooms this window's view, and the wheel pans it while
        // zoomed: neither reaches the host.
        if matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) && self.zoom_wheel(msg, w, point) {
            return Ok(());
        }
        let rect = self.rect();
        let inside = rect.fractions(point.x as f64, point.y as f64);
        if msg == WM_LBUTTONDOWN && !self.capture.load(Ordering::Acquire) {
            tracing::info!(x=point.x,y=point.y,?rect,?inside,?self.frame,"capture click");
        }
        // Release drags even if the pointer is now outside the letterboxed picture.
        let up = matches!(msg, WM_LBUTTONUP | WM_RBUTTONUP);
        if inside.is_none() && !(up && self.buttons != 0) {
            return Ok(());
        }
        if matches!(
            msg,
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN
        ) && !self.capture.load(Ordering::Acquire)
        {
            self.recapture()?;
            return Ok(());
        }
        if !self.capture.load(Ordering::Acquire) {
            return Ok(());
        }
        if (msg == WM_LBUTTONUP && self.buttons & 1 == 0)
            || (msg == WM_RBUTTONUP && self.buttons & 2 == 0)
        {
            return Ok(());
        }
        self.xy = inside.unwrap_or_else(|| rect.clamped(point.x as f64, point.y as f64));
        let action = match msg {
            WM_MOUSEMOVE => Some(PointerAction::Move),
            WM_LBUTTONDOWN => {
                self.buttons |= 1;
                Some(PointerAction::LeftDown)
            }
            WM_LBUTTONUP => {
                self.buttons &= !1;
                Some(PointerAction::LeftUp)
            }
            WM_RBUTTONDOWN => {
                self.buttons |= 2;
                Some(PointerAction::RightDown)
            }
            WM_RBUTTONUP => {
                self.buttons &= !2;
                Some(PointerAction::RightUp)
            }
            _ => None,
        };
        if let Some(action) = action {
            if matches!(action, PointerAction::LeftDown | PointerAction::RightDown) {
                self.gesture_cancel();
            }
            self.send(Command::Input(input::pointer(action, self.xy)));
        }
        if msg == WM_LBUTTONDOWN {
            self.ime_at = Some(self.xy);
        }
        if matches!(msg, WM_LBUTTONDOWN | WM_RBUTTONDOWN) {
            unsafe {
                // An in-picture press belongs to this stream for the entire
                // drag. No DefWindowProc/menu activation may consume the click.
                let _ = effects::focus(Some(self.hwnd));
                effects::capture(self.hwnd);
            }
        }
        if up && self.buttons == 0 {
            unsafe {
                let _ = effects::release_capture(self.hwnd);
            }
        }
        if matches!(msg, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
            self.gesture_wheel(msg, w)?;
        }
        // Middle/X buttons have no representation in the existing host protocol.
        Ok(())
    }
    fn paint(&self, target: HDC) -> Result<()> {
        // Draw off-screen and copy once, so animation frames never flicker.
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        if self.is_stream || r.right <= 0 || r.bottom <= 0 {
            return self.paint_into(target);
        }
        unsafe {
            let dc = CreateCompatibleDC(Some(target));
            let bitmap = CreateCompatibleBitmap(target, r.right, r.bottom);
            let previous = SelectObject(dc, bitmap.into());
            let result = self.paint_into(dc);
            let _ = BitBlt(target, 0, 0, r.right, r.bottom, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            result
        }
    }
    fn paint_into(&self, dc: HDC) -> Result<()> {
        unsafe {
            let mut r = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut r);
            let t = &self.theme;
            let p = t.palette;
            let d = |n| t.d(n);
            ui::fill(dc, r, if self.is_stream { COLORREF(0) } else { p.bg });
            if !self.is_stream {
                self.paint_pane(dc, r);
                if self.page != crate::design::Page::Devices {
                    self.paint_page(dc, r);
                    return Ok(());
                }
                let (left, right) = self.content(&r);
                self.paint_details(dc, r);
                t.text(
                    dc,
                    "Devices",
                    ui::rect(left + d(32.), d(24.), right - left - d(200.), d(36.)),
                    26.,
                    700,
                    p.text,
                    DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                if self.looking() {
                    // Placeholder tiles in the grid's own geometry, so nothing jumps
                    // when the first device arrives.
                    for i in 0..3 {
                        let tile = crate::design::tile_rect(i, right - left, t.dpi, 0);
                        let tile = ui::rect(left + tile.x, tile.y, tile.width, tile.height);
                        ui::rounded(dc, tile, d(12.), d(1.), p.card, p.stroke);
                        let band = ui::rect(
                            tile.left + 1,
                            tile.top + 1,
                            tile.right - tile.left - 2,
                            d(95.),
                        );
                        ui::fill(dc, band, p.band);
                        for (y, w) in [(108., 0.55), (134., 0.35)] {
                            let width = ((tile.right - tile.left - d(24.)) as f64 * w) as i32;
                            ui::rounded(
                                dc,
                                ui::rect(tile.left + d(12.), tile.top + d(y), width, d(12.)),
                                d(4.),
                                0,
                                p.band,
                                p.band,
                            );
                        }
                    }
                } else if self.rows.is_empty() {
                    let y = (r.bottom / 2 - d(54.)).max(d(108.));
                    t.icon(
                        dc,
                        "\u{e975}",
                        ui::rect(left, y, right - left, d(54.)),
                        44.,
                        p.muted,
                    );
                    t.text(
                        dc,
                        "No devices yet",
                        ui::rect(left, y + d(66.), right - left, d(26.)),
                        17.,
                        600,
                        p.text,
                        DT_CENTER | DT_SINGLELINE,
                    );
                }
            } else if self.reconnecting.is_some() {
            } else if self.frame == [0, 0] {
                let y = (r.bottom - d(180.)) / 2;
                let icon = if self.commands.is_some() {
                    ui::glyph(crate::design::platform(
                        self.host.as_ref().and_then(|h| h.platform_hint()),
                        self.host.as_ref().map(|h| h.name.as_str()).unwrap_or(""),
                    ))
                } else {
                    "\u{f384}"
                };
                t.icon(dc, icon, ui::rect(0, y, r.right, d(48.)), 40., p.muted);
                if self.commands.is_some() {
                    ui::spinner(
                        dc,
                        ui::rect(r.right / 2 - d(8.), y + d(105.), d(16.), d(16.)),
                        p.muted,
                    );
                }
            }
        }
        Ok(())
    }
    fn draw_item(&self, draw: &DRAWITEMSTRUCT) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let id = draw.CtlID as usize;
        let dc = draw.hDC;
        let r = draw.rcItem;
        if id == RECONNECT_SURFACE {
            if let Some(rc) = &self.reconnecting {
                // Off-screen first, so the spinner's frames never flicker.
                unsafe {
                    let buffer = CreateCompatibleDC(Some(dc));
                    let bitmap = CreateCompatibleBitmap(dc, r.right, r.bottom);
                    let previous = SelectObject(buffer, bitmap.into());
                    ui::fill(buffer, r, COLORREF(0));
                    self.paint_reconnecting(buffer, r, rc);
                    let _ = BitBlt(dc, 0, 0, r.right, r.bottom, Some(buffer), 0, 0, SRCCOPY);
                    SelectObject(buffer, previous);
                    let _ = DeleteObject(bitmap.into());
                    let _ = DeleteDC(buffer);
                }
            }
            return;
        }
        if id >= TILE_BASE {
            ui::fill(dc, r, p.bg);
            let i = id - TILE_BASE;
            let Some(row) = self.rows.get(i) else {
                return;
            };
            // Entrance: fade up from the background and rise 10 px.
            let enter = crate::design::ease_out(self.appear.get(i).copied().unwrap_or(1.));
            if enter <= 0. {
                return;
            }
            let fade = |c| ui::mix(p.bg, c, enter);
            let rise = ((1. - enter) * d(10.) as f64) as i32;
            let r = RECT {
                top: r.top + rise,
                bottom: r.bottom + rise,
                ..r
            };
            let amount = self.hover.get(i).copied().unwrap_or(0.);
            let focus = draw.itemState.0 & ODS_FOCUS.0 != 0;
            let amount = if focus { 1. } else { amount };
            let chosen = self.selected_index() == Some(i);
            let hue = self.hue(row);
            let stroke = if chosen {
                p.accent
            } else {
                ui::mix(p.stroke, hue, 0.6 * amount)
            };
            ui::rounded(
                dc,
                r,
                d(12.),
                if chosen { d(2.) } else { d(1.) },
                fade(ui::mix(p.card, hue, 0.06 * amount)),
                fade(stroke),
            );
            unsafe {
                let saved = SaveDC(dc);
                let inset = if chosen { 2 } else { 1 };
                let clip = CreateRoundRectRgn(
                    r.left + inset,
                    r.top + inset,
                    r.right - inset,
                    r.bottom - inset,
                    d(24.),
                    d(24.),
                );
                SelectClipRgn(dc, Some(clip));
                let tint = if t.dark { 0.3 } else { 0.16 };
                let band = ui::rect(r.left, r.top, r.right - r.left, d(96.));
                ui::fill(dc, band, fade(ui::mix(p.card, hue, tint + 0.08 * amount)));
                if let Some(picture) = self.preview_of(row) {
                    // The host's last screen, cropped to fill the band, over a
                    // hairline in the device's colour.
                    picture.draw(
                        dc,
                        ui::rect(band.left, band.top, band.right - band.left, d(95.)),
                        enter,
                    );
                    ui::fill(
                        dc,
                        ui::rect(band.left, band.top + d(95.), band.right - band.left, d(1.)),
                        fade(ui::mix(p.stroke, hue, 0.5)),
                    );
                }
                let _ = RestoreDC(dc, saved);
                let _ = DeleteObject(clip.into());
            }
            let host = self.saved.iter().find(|h| Some(&h.id) == row.id.as_ref());
            let lift = (amount * d(3.) as f64) as i32;
            if self.preview_of(row).is_none() {
                t.icon(
                    dc,
                    ui::glyph(crate::design::platform(
                        host.and_then(|h| h.platform_hint()),
                        &row.name,
                    )),
                    ui::rect(r.left, r.top - lift, r.right - r.left, d(96.)),
                    32.,
                    fade(hue),
                );
            }
            t.text(
                dc,
                &row.name,
                ui::rect(
                    r.left + d(14.),
                    r.top + d(108.),
                    r.right - r.left - d(28.),
                    d(20.),
                ),
                14.,
                600,
                fade(p.text),
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let presence = presence_of(row, &self.saved);
            let (dot, color) = shell::presence_mark(presence, &p);
            t.text(
                dc,
                dot,
                ui::rect(r.left + d(14.), r.top + d(134.), d(10.), d(14.)),
                8.,
                400,
                fade(color),
                DT_SINGLELINE | DT_VCENTER,
            );
            t.text(
                dc,
                &presence.label(),
                ui::rect(
                    r.left + d(26.),
                    r.top + d(132.),
                    r.right - r.left - d(38.),
                    d(18.),
                ),
                12.,
                400,
                fade(if presence == crate::design::Presence::NeedsPairing {
                    p.warn
                } else {
                    p.muted
                }),
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            return;
        }
        if draw.hwndItem == self.password.banner {
            self.paint_password_banner(dc, r);
            return;
        }
        if draw.hwndItem == self.sync.surface {
            self.paint_note(dc, r);
            return;
        }
        if draw.hwndItem == self.files.surface {
            self.paint_chip(dc, r);
            return;
        }
        if self.paint_status(draw.hwndItem, dc, r) {
            return;
        }
        if self.paint_zoom(draw.hwndItem, dc, r) {
            return;
        }
        if self.toolbar.contains(&draw.hwndItem) {
            let bg = ui::rgb(0x292c32);
            ui::fill(dc, r, bg);
            let selected = match id {
                MAC => self
                    .host
                    .as_ref()
                    .is_some_and(|h| h.key_mode == KeyMode::MacShortcuts),
                EXACT => self
                    .host
                    .as_ref()
                    .is_some_and(|h| h.key_mode == KeyMode::Exact),
                CAPTURE => self.capture.load(Ordering::Acquire),
                STREAM_SETTINGS => stream_panel::is_open(),
                _ => false,
            };
            if id == MAC || id == EXACT || selected {
                ui::rounded(
                    dc,
                    r,
                    d(5.),
                    d(1.),
                    if selected {
                        ui::mix(bg, p.accent, 0.35)
                    } else {
                        ui::rgb(0x3e4148)
                    },
                    bg,
                );
            }
            match id {
                CAPTURE => t.icon(
                    dc,
                    "\u{e765}",
                    r,
                    14.,
                    if selected { p.accent } else { p.text },
                ),
                FULLSCREEN => t.icon(dc, "\u{e740}", r, 14., p.text),
                password::PASSWORD => t.icon(dc, "\u{e8d7}", r, 14., p.text),
                sync::SPEAKER => self.draw_speaker(dc, r, bg),
                record::RECORD => self.draw_record(dc, r, bg),
                TEXT_SIZE => {
                    let color = if self.text_size_why().is_some() {
                        p.muted
                    } else if self.text_scale.is_some() {
                        p.accent
                    } else {
                        p.text
                    };
                    t.text(
                        dc,
                        &crate::text_size::label(self.text_scale),
                        r,
                        12.,
                        600,
                        color,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                }
                STREAM_SETTINGS => t.icon(
                    dc,
                    "\u{e9e9}",
                    r,
                    14.,
                    if selected { p.accent } else { p.text },
                ),
                NEXT_DISPLAY => {
                    // Monitor glyph and n/N; the number flashes accent as it changes.
                    let flash = self.display_changed.map_or(0., |at| {
                        1. - crate::design::ease_out((at.elapsed().as_secs_f64() / 0.4).min(1.))
                    });
                    if flash > 0. {
                        ui::rounded(dc, r, d(5.), 0, ui::mix(bg, p.accent, 0.35 * flash), bg);
                    }
                    t.icon(
                        dc,
                        "\u{e7f4}",
                        ui::rect(d(4.), 0, d(20.), r.bottom),
                        14.,
                        p.text,
                    );
                    let badge = self
                        .displays
                        .as_ref()
                        .map(|d| d.badge())
                        .unwrap_or_default();
                    t.text(
                        dc,
                        &badge,
                        ui::rect(d(26.), 0, r.right - d(28.), r.bottom),
                        12.,
                        600,
                        ui::mix(p.text, p.accent, flash),
                        DT_VCENTER | DT_SINGLELINE,
                    );
                }
                DISCONNECT => t.icon(dc, "\u{e711}", r, 14., p.text),
                0 => {
                    use crate::design::RttColor::*;
                    let color = match crate::design::rtt_color(self.stats["rtt_ms"].as_f64()) {
                        Unknown => p.muted,
                        Green => p.ok,
                        Amber => p.warn,
                        Red => p.error,
                    };
                    // "Away" before the round trip while the host counts this connection as away.
                    let left = if self.away_tag().is_some() {
                        let tag = ui::rect(0, d(5.), d(40.), r.bottom - d(10.));
                        let wash = ui::mix(bg, p.accent, 0.22);
                        ui::rounded(dc, tag, d(4.), d(1.), wash, ui::mix(bg, p.accent, 0.6));
                        t.text(dc, "Away", tag, 10., 600, p.accent, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                        d(44.)
                    } else {
                        0
                    };
                    let r = ui::rect(left, 0, r.right - left, r.bottom);
                    t.text(
                        dc,
                        "●",
                        ui::rect(r.left, 0, d(14.), r.bottom),
                        9.,
                        400,
                        color,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    let label = self.stats["rtt_ms"]
                        .as_f64()
                        .filter(|ms| *ms >= 0.)
                        .map(|ms| format!("{ms:.0} ms"))
                        .unwrap_or_else(|| "— ms".into());
                    t.text(
                        dc,
                        &label,
                        ui::rect(r.left + d(16.), 0, r.right - r.left - d(16.), r.bottom),
                        12.,
                        400,
                        p.text,
                        DT_VCENTER | DT_SINGLELINE,
                    );
                }
                _ => t.text(
                    dc,
                    &text(draw.hwndItem),
                    r,
                    13.,
                    400,
                    if id == SOURCE_PICKER {
                        p.accent
                    } else {
                        p.text
                    },
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                ),
            }
        } else if id == DETAILS_CLOSE {
            let hot = draw.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0;
            ui::fill(dc, r, p.card);
            if hot {
                ui::rounded(
                    dc,
                    r,
                    d(6.),
                    0,
                    ui::mix(p.card, p.text, 0.1),
                    ui::mix(p.card, p.text, 0.1),
                );
            }
            t.icon(dc, "\u{e711}", r, 12., p.text);
        } else {
            // The details pane sits on the card colour; Connect leads there,
            // and Add device steps back while a device is selected.
            let details = matches!(id, CONNECT | REMOVE | HOST_KEYS);
            let chosen = self.selected_index().is_some() && self.docks_details();
            ui::fill(
                dc,
                r,
                if id == STOP_RECONNECT {
                    p.card
                } else if self.is_stream {
                    COLORREF(0)
                } else if details {
                    p.card
                } else {
                    p.bg
                },
            );
            ui::button(
                t,
                draw,
                &text(draw.hwndItem),
                id == RECONNECT
                    || id == CONNECT
                    || draw.hwndItem == self.empty
                    || (draw.hwndItem == self.manual && !chosen),
                false,
                None,
            );
        }
    }
    fn update_theme(&mut self) -> Result<()> {
        let dark = self.is_stream || ui::system_dark();
        let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96);
        let old = std::mem::replace(&mut self.theme, ui::Theme::new(dark, dpi));
        for (i, h) in self.children.iter().enumerate() {
            unsafe {
                smsg(
                    *h,
                    WM_SETFONT,
                    WPARAM(if self.is_stream && i == 7 {
                        self.theme.heading.0 as usize
                    } else {
                        self.theme.body.0 as usize
                    }),
                    LPARAM(1),
                );
            }
        }
        if !self.empty.is_invalid() {
            unsafe {
                smsg(
                    self.empty,
                    WM_SETFONT,
                    WPARAM(self.theme.body.0 as usize),
                    LPARAM(0),
                );
            }
        }
        for h in [self.grid, self.toolbar_panel] {
            if !h.is_invalid() {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_SETTINGCHANGE, WPARAM(0), LPARAM(0));
                }
            }
        }
        if let Some(dialog) = &self.dialog {
            unsafe {
                let _ = PostMessageW(Some(dialog.hwnd), WM_SETTINGCHANGE, WPARAM(0), LPARAM(0));
            }
        }
        effects::defer(move || drop(old));
        ui::chrome(self.hwnd, dark);
        self.layout()
    }
    fn select_tile(&mut self, index: usize, focus: bool) -> Result<()> {
        if index >= self.rows.len() {
            return Ok(());
        }
        unsafe {
            smsg(self.list, LB_SETCURSEL, WPARAM(index), LPARAM(0));
        }
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
        }
        let had = self.selected_index();
        let (left, right) = self.content(&r);
        let grid = self.grid_layout(right - left, self.scroll);
        let Some(&tile) = grid.tiles.get(index) else {
            return Ok(());
        };
        // The first tile of a section brings its header into view with it.
        let first = !grid.headers.is_empty()
            && self
                .sections
                .iter()
                .scan(0, |start, s| {
                    let here = *start;
                    *start += s.1;
                    Some(here)
                })
                .any(|start| start == index);
        let tile = crate::design::Rect {
            y: tile.y
                - if first {
                    self.theme.d(crate::design::SECTION_HEADER)
                } else {
                    0
                },
            height: tile.height
                + if first {
                    self.theme.d(crate::design::SECTION_HEADER)
                } else {
                    0
                },
            ..tile
        };
        if tile.y < self.theme.d(100.) {
            self.scroll -= (self.theme.d(100.) - tile.y).max(0);
        } else if tile.y + tile.height > r.bottom - self.theme.d(12.) {
            self.scroll += tile.y + tile.height - r.bottom + self.theme.d(12.);
        }
        if had.is_none() {
            // The details pane slides in on first selection.
            self.details_anim = 0.;
            unsafe {
                let _ = InvalidateRect(Some(self.manual), None, false);
            }
        }
        self.layout()?;
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            for h in [had.and_then(|i| self.tiles.get(i)), self.tiles.get(index)]
                .into_iter()
                .flatten()
            {
                let _ = InvalidateRect(Some(*h), None, false);
            }
        }
        if focus {
            unsafe {
                let _ = effects::focus(Some(self.tiles[index]));
            }
        }
        Ok(())
    }
    /// Clears the selection; the details pane closes and the grid takes the width back.
    fn deselect(&mut self) -> Result<()> {
        let Some(had) = self.selected_index() else {
            return Ok(());
        };
        unsafe {
            smsg(self.list, LB_SETCURSEL, WPARAM(usize::MAX), LPARAM(0));
            let _ = InvalidateRect(Some(self.manual), None, false);
        }
        self.layout()?;
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            if let Some(h) = self.tiles.get(had) {
                let _ = InvalidateRect(Some(*h), None, false);
            }
        }
        Ok(())
    }
    /// With room for details, one click selects and a second click connects.
    fn docks_details(&self) -> bool {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        let dips = r.right as f64 * 96. / self.theme.dpi.max(1) as f64;
        crate::design::shell(dips, true, false).details > 0.
    }
    fn dispatch(&mut self, msg: u32, w: WPARAM, l: LPARAM) -> Result<Option<LRESULT>> {
        match msg {
            WM_DRAWITEM => {
                self.draw_item(unsafe { &*(l.0 as *const DRAWITEMSTRUCT) });
                return Ok(Some(LRESULT(1)));
            }
            WM_CONTEXTMENU if !self.is_stream => {
                let target = HWND(w.0 as *mut _);
                let Some(index) = self.tiles.iter().position(|h| *h == target) else {
                    return Ok(Some(LRESULT(0)));
                };
                self.select_tile(index, false)?;
                if self.selected().is_none() {
                    return Ok(Some(LRESULT(0)));
                }
                let mut point = POINT {
                    x: l.0 as i16 as i32,
                    y: (l.0 >> 16) as i16 as i32,
                };
                unsafe {
                    if crate::design::keyboard_context(point.x, point.y) {
                        let mut r = RECT::default();
                        GetWindowRect(target, &mut r)?;
                        point = POINT {
                            x: r.left,
                            y: r.bottom,
                        };
                    }
                    let cleanup = PopupMenu(CreatePopupMenu()?);
                    let menu = cleanup.0;
                    append(menu, CONNECT, "Connect")?;
                    if let Some(host) = self
                        .selected()
                        .and_then(|r| self.saved.iter().find(|h| Some(&h.id) == r.id.as_ref()))
                    {
                        let group = crate::groups::group_of(&self.groups, Some(host.id.as_str()));
                        let names = crate::groups::available(&self.groups);
                        let sub = CreatePopupMenu()?;
                        append(sub, GROUP_NONE, "None")?;
                        for (i, name) in names
                            .iter()
                            .take(GROUP_PICK_LAST - GROUP_PICK + 1)
                            .enumerate()
                        {
                            append(sub, GROUP_PICK + i, name)?;
                        }
                        let checked = group
                            .as_ref()
                            .and_then(|g| names.iter().position(|n| n == g))
                            .map_or(GROUP_NONE, |i| GROUP_PICK + i);
                        let _ = CheckMenuRadioItem(
                            sub,
                            GROUP_NONE as u32,
                            (GROUP_PICK + names.len().min(GROUP_PICK_LAST - GROUP_PICK + 1) - 1)
                                as u32,
                            checked as u32,
                            MF_BYCOMMAND.0,
                        );
                        AppendMenuW(sub, MF_SEPARATOR, 0, None)?;
                        append(sub, GROUP_NEW, "New Group…")?;
                        let label = group.map_or("Group".to_string(), |g| format!("Group: {g}"));
                        AppendMenuW(
                            menu,
                            MF_POPUP,
                            sub.0 as usize,
                            PCWSTR(wide(&label).as_ptr()),
                        )?;
                        append(menu, REMOVE, "Forget")?;
                        append(menu, HOST_SHORTCUTS, "Shortcuts")?;
                        append(menu, HOST_EXACT, "Exact")?;
                        let _ = CheckMenuRadioItem(
                            menu,
                            HOST_SHORTCUTS as u32,
                            HOST_EXACT as u32,
                            if host.key_mode == KeyMode::Exact {
                                HOST_EXACT
                            } else {
                                HOST_SHORTCUTS
                            } as u32,
                            MF_BYCOMMAND.0,
                        );
                    }
                    self.release();
                    self.menu_open = true;
                    let hwnd = self.hwnd;
                    effects::defer(move || {
                        popup(hwnd, cleanup.0, Some(point));
                        drop(cleanup);
                    });
                }
            }
            WM_MOUSEWHEEL if !self.is_stream => {
                self.scroll -= (w.0 >> 16) as i16 as i32 * self.theme.d(48.) / 120;
                self.layout()?;
            }
            WM_VSCROLL if !self.is_stream => {
                let mut info = SCROLLINFO {
                    cbSize: std::mem::size_of::<SCROLLINFO>() as u32,
                    fMask: SIF_ALL,
                    ..Default::default()
                };
                unsafe {
                    let _ = GetScrollInfo(self.hwnd, SB_VERT, &mut info);
                }
                match w.0 as u16 as u32 {
                    0 => self.scroll -= self.theme.d(32.),
                    1 => self.scroll += self.theme.d(32.),
                    2 => self.scroll -= info.nPage as i32,
                    3 => self.scroll += info.nPage as i32,
                    4 | 5 => self.scroll = info.nTrackPos,
                    _ => {}
                }
                self.layout()?;
            }
            WM_SETTINGCHANGE => self.update_theme()?,
            // PBT_APMSUSPEND: a recording is closed before this PC sleeps.
            WM_POWERBROADCAST if w.0 == 4 => self.record_suspend(),
            INPUT_STATE_MESSAGE => {
                return Ok(Some(LRESULT(
                    (self.frame != [0, 0]) as isize
                        | ((self.capture.load(Ordering::Acquire) as isize) << 1)
                        | ((self
                            .host
                            .as_ref()
                            .is_some_and(|h| h.key_mode == KeyMode::Exact)
                            as isize)
                            << 2),
                )));
            }
            WM_KEYDOWN | WM_SYSKEYDOWN
                if !self.capture.load(Ordering::Acquire) && self.commands.is_some() =>
            {
                tracing::warn!(
                    vk = w.0,
                    "key ignored: capture released; click the stream to capture"
                );
                return Ok(None);
            }
            CAPTURE_READY => self.capture_ready()?,
            stream_panel::PICK => self.stream_pick(w.0, l.0 as i64),
            MENU_DONE => {
                if !self.host_menus_closed(l.0) {
                    return Ok(Some(LRESULT(0)));
                }
                self.menu_open = false;
                self.menu_exiting = true;
                if w.0 != 0 && !self.closing && !self.host_menu_chosen(w.0) {
                    self.command(w.0, 0)?;
                }
            }
            WM_INITMENUPOPUP if self.host_menu_opening(HMENU(w.0 as *mut _)) => {
                return Ok(Some(LRESULT(0)));
            }
            WM_COMMAND => self.command(w.0 & 0xffff, (w.0 >> 16) & 0xffff)?,
            WM_DROPFILES => self.dropped(windows::Win32::UI::Shell::HDROP(w.0 as *mut _)),
            EVENT_MESSAGE => self.drain()?,
            WM_TIMER => {
                if self.closing {
                    if self.worker.as_ref().is_none_or(|w| w.is_finished()) {
                        if let Some(worker) = self.worker.take() {
                            let _ = worker.join();
                        }
                        unsafe {
                            effects::destroy(self.hwnd)?;
                        }
                    }
                    return Ok(Some(LRESULT(0)));
                }
                self.drain()?;
                self.host_menus_tick();
                if !self.is_stream && self.was_looking != self.looking() {
                    self.was_looking = self.looking();
                    if self.rows.is_empty() {
                        set_text(self.status, "");
                    }
                    self.layout()?;
                    unsafe {
                        let _ = InvalidateRect(Some(self.hwnd), None, true);
                    }
                }
                if !self.is_stream {
                    self.shell_tick()?;
                }
                let mut point = POINT::default();
                unsafe {
                    let _ = GetCursorPos(&mut point);
                    let _ = ScreenToClient(self.hwnd, &mut point);
                }
                if self.is_stream {
                    self.gesture_tick();
                    self.sync_tick();
                    self.password_tick()?;
                    self.files_tick();
                    self.record_tick()?;
                    self.status_tick();
                    let over_toolbar = self.toolbar_visible && {
                        let mut r = RECT::default();
                        let mut screen = point;
                        unsafe {
                            let _ = GetWindowRect(self.toolbar_panel, &mut r);
                            let _ = ClientToScreen(self.hwnd, &mut screen);
                        }
                        screen.x >= r.left && screen.x < r.right && screen.y >= r.top && screen.y < r.bottom
                    };
                    self.zoom_tick(point, over_toolbar);
                    let top = self.buttons == 0
                        && self.in_front()
                        && point.y >= 0
                        && point.y < self.theme.d(100.)
                        && point.x >= 0
                        && point.x < self.settings.lock().map(|s| s.size[0]).unwrap_or(0) as i32;
                    let panel = stream_panel::is_open();
                    let test = crate::text_size::test_hook().is_some();
                    // A recording's light stays in view while it runs.
                    let recording = self.recording();
                    if top || self.menu_open || source_picker::is_open() || panel || test || recording {
                        self.toolbar_seen = Instant::now();
                    }
                    if self.text_size_test_menu.is_some_and(|at| Instant::now() >= at) {
                        self.text_size_test_menu = None;
                        self.text_size_menu()?;
                    }
                    if self.ledger.expire(sill_core::wire::now()) || panel {
                        self.refresh_stream_panel();
                    }
                    self.show_toolbar(crate::design::toolbar_visible(
                        self.commands.is_some() && self.frame != [0, 0],
                        ui::animations(),
                        top,
                        self.menu_open,
                        self.toolbar_seen.elapsed().as_millis(),
                    ))?;
                    if let Some(r) = &self.reconnecting {
                        let arrived = self.overlay_in() >= 1.
                            && self
                                .children
                                .get(9)
                                .is_some_and(|h| !unsafe { IsWindowVisible(*h) }.as_bool());
                        if arrived {
                            self.layout_state()?;
                        }
                        if r.due.is_some_and(|due| r.now() >= due) {
                            self.reconnect_step()?;
                        } else if ui::animations() || r.began.elapsed().subsec_millis() < 50 {
                            // Motion every tick; without it, once a second for the countdown.
                            self.invalidate_overlay();
                        }
                    } else if self.commands.is_some() && self.frame == [0, 0] {
                        unsafe {
                            let _ = InvalidateRect(Some(self.hwnd), None, false);
                        }
                    }
                    if self
                        .display_changed
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(400))
                    {
                        self.invalidate_toolbar_button(NEXT_DISPLAY);
                    }
                } else {
                    let mut r = RECT::default();
                    unsafe {
                        GetClientRect(self.hwnd, &mut r)?;
                    }
                    let (left, right) = self.content(&r);
                    let grid = self.grid_layout(right - left, self.scroll);
                    for (i, h) in self.tiles.iter().enumerate() {
                        let Some(&tile) = grid.tiles.get(i) else {
                            break;
                        };
                        let hot = point.x >= left + tile.x
                            && point.x < left + tile.x + tile.width
                            && point.y >= tile.y.max(self.theme.d(100.))
                            && point.y < tile.y + tile.height;
                        let goal = if hot { 1. } else { 0. };
                        let old = self.hover[i];
                        self.hover[i] = if ui::animations() {
                            old + (goal - old) * 0.4
                        } else {
                            goal
                        };
                        if (self.hover[i] - goal).abs() < 0.01 {
                            self.hover[i] = goal;
                        }
                        if old != self.hover[i] {
                            unsafe {
                                let _ = InvalidateRect(Some(*h), None, false);
                            }
                        }
                    }
                }
                if let Some(dialog) = &self.dialog
                    && dialog.busy
                {
                    unsafe {
                        let _ = InvalidateRect(Some(dialog.connect), None, false);
                    }
                }
                if !self.menu_open {
                    self.menu_exiting = false;
                    if let Some(catalog) = self.pending_catalog.take() {
                        self.catalog(catalog)?;
                    }
                }
                if self.settings.lock().map(|s| s.repaint).unwrap_or(false) {
                    self.send(Command::Redraw);
                }
                if self.capture.load(Ordering::Acquire)
                    && (self.hook.as_ref().is_none_or(|h| !h.active())
                        || unsafe { GetForegroundWindow() } != self.hwnd
                        || unsafe { GetFocus() } != self.hwnd)
                {
                    self.release();
                }
                if self
                    .resize_at
                    .is_some_and(|t| t.elapsed() >= Duration::from_millis(150))
                {
                    self.resize_at = None;
                    self.update_cursor();
                    let s = *self
                        .settings
                        .lock()
                        .map_err(|_| anyhow::anyhow!("settings poisoned"))?;
                    if !s.size.contains(&0) {
                        let dpi = unsafe { GetDpiForWindow(self.hwnd) } as f64 / 96.;
                        self.send(Command::Viewport(crate::interaction::viewport(s.size, dpi, self.text_scale)));
                    }
                }
            }
            WM_SIZE => {
                source_picker::close(false);
                self.layout()?;
                self.layout_state()?;
                self.layout_status();
                self.layout_zoom();
                if self.ime {
                    self.place_ime();
                }
            }
            WM_GETMINMAXINFO => {
                let info = unsafe { &mut *(l.0 as *mut MINMAXINFO) };
                let dpi = unsafe { GetDpiForWindow(self.hwnd) }.max(96) as i32;
                info.ptMinTrackSize = POINT {
                    x: (if self.is_stream { 700 } else { 520 }) * dpi / 96,
                    y: (if self.is_stream { 420 } else { 380 }) * dpi / 96,
                };
            }
            WM_DPICHANGED => {
                let r = unsafe { &*(l.0 as *const RECT) };
                unsafe {
                    effects::position(
                        self.hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    )?;
                }
                self.update_theme()?;
            }
            WM_SETFOCUS => {
                self.capture_on_frame = self.commands.is_some() && self.frame == [0, 0];
                self.recapture()?;
            }
            WM_ENTERMENULOOP => {
                self.menu_open = true;
                self.release();
            }
            WM_EXITMENULOOP => {
                self.menu_open = false;
                self.menu_exiting = true;
                self.host_menus_exit_loop();
            }
            WM_KILLFOCUS => self.release(),
            WM_ACTIVATE if w.0 & 0xffff == WA_INACTIVE as usize => {
                self.release();
                if self.is_stream {
                    self.sync_activated(false);
                }
            }
            WM_ACTIVATE if self.is_stream && !self.closing => {
                self.sync_activated(true);
                return Ok(None);
            }
            WM_CLIPBOARDUPDATE if self.is_stream => self.sync_clipboard_changed(),
            WM_ACTIVATE if !self.is_stream && !self.closing => {
                // Coming back from a stream window, whose end may have kept a
                // new picture for its host's tile.
                self.refresh()?;
                return Ok(None);
            }
            WM_CAPTURECHANGED if self.buttons != 0 && unsafe { GetCapture() } != self.hwnd => {
                self.release()
            }
            WM_MOUSEACTIVATE if self.commands.is_some() => {
                return Ok(Some(LRESULT(MA_ACTIVATE as isize)));
            }
            KEY_MESSAGE => {
                if self.capture.load(Ordering::Acquire)
                    && unsafe { GetForegroundWindow() } == self.hwnd
                    && !self.ime
                    && (l.0 as u64 >> 32) as u32 == self.input_epoch.load(Ordering::Acquire)
                {
                    let p = l.0 as usize;
                    let h = self.host.as_ref().context("missing host")?;
                    let (events, release) = self.keyboard.key(
                        w.0 as u16,
                        (p & 0xffff) as u16,
                        p & (1 << 16) != 0,
                        p & (1 << 17) != 0,
                        h.os,
                        h.key_mode,
                    );
                    self.events(events);
                    if release {
                        self.release();
                    }
                }
            }
            WM_SYSCOMMAND
                if self.capture.load(Ordering::Acquire) && w.0 & 0xfff0 == SC_KEYMENU as usize => {}
            WM_SYSKEYDOWN | WM_SYSKEYUP if self.capture.load(Ordering::Acquire) => {}
            WM_IME_STARTCOMPOSITION => {
                let events = self.keyboard.release();
                self.events(events);
                self.ime = true;
                self.place_ime();
                return Ok(None);
            }
            WM_IME_NOTIFY if w.0 as u32 == IMN_OPENCANDIDATE && self.is_stream => {
                self.place_ime();
                return Ok(None);
            }
            WM_IME_ENDCOMPOSITION => {
                self.ime = false;
                self.ime_high = None;
                return Ok(None);
            }
            WM_IME_CHAR => {
                if self.capture.load(Ordering::Acquire) {
                    let u = w.0 as u16;
                    if (0xd800..=0xdbff).contains(&u) {
                        self.ime_high = Some(u);
                    } else {
                        let units = if let Some(high) = self.ime_high.take() {
                            vec![high, u]
                        } else {
                            vec![u]
                        };
                        self.send(Command::Input(InputEvent::Text {
                            text: String::from_utf16(&units)?,
                        }));
                    }
                }
            }
            WM_KEYDOWN if w.0 == VK_PACKET.0 as usize => {
                self.unicode_packet = true;
                return Ok(None);
            }
            WM_CHAR if self.unicode_packet => {
                self.unicode_packet = false;
                if self.capture.load(Ordering::Acquire) {
                    let u = w.0 as u16;
                    if (0xd800..=0xdbff).contains(&u) {
                        self.ime_high = Some(u);
                    } else {
                        let units = if let Some(high) = self.ime_high.take() {
                            vec![high, u]
                        } else {
                            vec![u]
                        };
                        self.send(Command::Input(InputEvent::Text {
                            text: String::from_utf16(&units)?,
                        }));
                    }
                }
            }
            WM_CHAR | WM_SYSCHAR => {} // Ordinary translated chars would duplicate physical keys.
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP
            | WM_MBUTTONDOWN | WM_MBUTTONUP | WM_XBUTTONDOWN | WM_XBUTTONUP | WM_MOUSEWHEEL
            | WM_MOUSEHWHEEL => self.mouse(msg, w, l)?,
            WM_MOUSELEAVE => self.pane_leave(),
            WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP | WM_POINTERLEAVE
            | WM_POINTERCAPTURECHANGED => {
                if !self.pen_pointer(msg, w)? {
                    return Ok(None);
                }
            }
            WM_SETCURSOR => {
                let mut p = POINT::default();
                unsafe {
                    GetCursorPos(&mut p)?;
                    let _ = ScreenToClient(self.hwnd, &mut p);
                }
                let cursor = if l.0 as u16 as u32 == HTCLIENT
                    && self.commands.is_some()
                    && self.rect().fractions(p.x as f64, p.y as f64).is_some()
                {
                    self.cursor.as_ref().map(|c| c.handle())
                } else {
                    None
                };
                unsafe {
                    SetCursor(Some(cursor.unwrap_or(LoadCursorW(None, IDC_ARROW)?)));
                }
                return Ok(Some(LRESULT(1)));
            }
            WM_CTLCOLORSTATIC => {
                let p = self.theme.palette;
                let dc = HDC(w.0 as *mut _);
                unsafe {
                    SetTextColor(
                        dc,
                        if self.is_stream
                            && self.children.get(7).is_some_and(|h| h.0 as isize == l.0)
                        {
                            p.text
                        } else {
                            p.muted
                        },
                    );
                    SetBkColor(dc, if self.is_stream { COLORREF(0) } else { p.bg });
                    return Ok(Some(LRESULT(if self.is_stream {
                        GetStockObject(BLACK_BRUSH).0 as isize
                    } else {
                        self.theme.brush.0 as isize
                    })));
                }
            }
            WM_PAINT => {
                if self.is_stream && self.frame != [0, 0] && self.commands.is_some() {
                    unsafe {
                        let _ = ValidateRect(Some(self.hwnd), None);
                    }
                    if let Ok(mut s) = self.settings.lock() {
                        s.repaint = true;
                    }
                    self.send(Command::Redraw);
                } else {
                    self.paint(HDC(w.0 as *mut _))?;
                }
            }
            WM_ERASEBKGND => return Ok(Some(LRESULT(1))),
            WM_CLOSE => {
                if self.menu_open {
                    unsafe {
                        let _ = EndMenu();
                    }
                }
                self.requests.close();
                self.save_frame();
                if self.is_stream {
                    self.sync_close();
                }
                self.closing = true;
                self.cancel_connect.store(true, Ordering::Release);
                self.release();
                self.send(Command::Disconnect);
                self.stop.store(true, Ordering::Release);
                // Keep HWND alive until the presentation worker has exited. WM_TIMER
                // polls completion without joining a running thread on the UI thread.
                if self.worker.is_none() {
                    unsafe {
                        effects::destroy(self.hwnd)?;
                    }
                }
            }
            WM_DESTROY => {
                unsafe {
                    PostQuitMessage(0);
                }
                return Ok(Some(LRESULT(0)));
            }
            _ => return Ok(None),
        }
        Ok(Some(LRESULT(0)))
    }
}
impl Drop for App {
    fn drop(&mut self) {
        unsafe {
            if !self.menu_bar.is_invalid() {
                let _ = DestroyMenu(self.menu_bar);
            }
        }
    }
}
fn mode_name(mode: KeyMode) -> &'static str {
    match mode {
        KeyMode::MacShortcuts => "Shortcuts",
        KeyMode::Exact => "Exact",
    }
}
fn append(menu: HMENU, id: usize, label: &str) -> Result<()> {
    unsafe {
        AppendMenuW(menu, MF_STRING, id, PCWSTR(wide(label).as_ptr()))?;
    }
    Ok(())
}
struct PopupMenu(HMENU);
impl Drop for PopupMenu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}
fn popup(hwnd: HWND, menu: HMENU, point: Option<POINT>) {
    unsafe {
        if !IsWindow(Some(hwnd)).as_bool() {
            return;
        }
        let point = point.unwrap_or_else(|| {
            let mut p = POINT::default();
            let _ = GetCursorPos(&mut p);
            p
        });
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_NONOTIFY,
            point.x,
            point.y,
            Some(0),
            hwnd,
            None,
        )
        .0 as usize;
        let _ = PostMessageW(Some(hwnd), MENU_DONE, WPARAM(command), LPARAM(0));
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    }
}
struct WindowState {
    app: Box<RefCell<App>>,
    inbox: Arc<crate::instance::Inbox<Options>>,
    connect: bool,
}
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_NCCREATE {
        let create = unsafe { &*(l.0 as *const CREATESTRUCTW) };
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        // DefWindowProc stores the window title; returning early left Connect untitled.
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const WindowState;
    if msg == WM_NCDESTROY {
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        }
    }
    if !ptr.is_null() {
        let state = unsafe { &*ptr };
        if msg == WM_COPYDATA {
            if !state.connect || l.0 == 0 {
                return LRESULT(0);
            }
            let data = unsafe { &*(l.0 as *const COPYDATASTRUCT) };
            if data.dwData != 1 || data.cbData > 65536 || data.lpData.is_null() {
                return LRESULT(0);
            }
            let bytes = unsafe {
                std::slice::from_raw_parts(data.lpData as *const u8, data.cbData as usize)
            };
            return LRESULT(
                serde_json::from_slice(bytes)
                    .ok()
                    .is_some_and(|options| state.inbox.accept(options)) as isize,
            );
        }
        if msg == WM_DESTROY {
            unsafe {
                PostQuitMessage(0);
            }
            return LRESULT(0);
        }
        // BeginPaint can synchronously send WM_ERASEBKGND; EndPaint also runs after dispatch's borrow.
        let paint = (msg == WM_PAINT).then(|| ui::Paint::begin(hwnd));
        let w = paint.as_ref().map_or(w, |p| WPARAM(p.dc.0 as usize));
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // Win32 can synchronously reenter during layout/focus changes; never alias &mut App.
            if let Ok(mut app) = state.app.try_borrow_mut() {
                app.hwnd = hwnd;
                app.dispatch(msg, w, l)
            } else if msg == WM_CLOSE {
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_CLOSE, w, l);
                }
                Ok(Some(LRESULT(0)))
            } else if msg == WM_COMMAND {
                // Native controls notify synchronously, including from focus/layout.
                // Preserve the notification until App's current borrow has ended.
                unsafe {
                    if let Err(e) = PostMessageW(Some(hwnd), msg, w, l) {
                        tracing::error!("could not defer control notification: {e}");
                    }
                }
                Ok(Some(LRESULT(0)))
            } else if matches!(
                msg,
                WM_LBUTTONDOWN
                    | WM_LBUTTONUP
                    | WM_RBUTTONDOWN
                    | WM_RBUTTONUP
                    | WM_SYSKEYDOWN
                    | WM_SYSKEYUP
                    | WM_SYSCHAR
            ) {
                Ok(Some(LRESULT(0)))
            } else {
                Ok(None)
            }
        }));
        drop(paint);
        if state.app.try_borrow_mut().is_ok() {
            effects::flush();
        }
        match result {
            Ok(Ok(Some(r))) => return r,
            Ok(Err(e)) => {
                tracing::error!("Win32 message {msg}: {e:#}");
                if msg == WM_COMMAND {
                    error(hwnd, &format!("{e:#}"));
                }
                return LRESULT(0);
            }
            Err(_) => {
                tracing::error!("panic contained at Win32 message {msg}");
                return LRESULT(0);
            }
            _ => {}
        }
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}
struct WindowLifetime<'a> {
    hwnd: HWND,
    app: &'a RefCell<App>,
}
impl Drop for WindowLifetime<'_> {
    fn drop(&mut self) {
        let worker = {
            let mut a = self.app.borrow_mut();
            a.requests.close();
            a.stop.store(true, Ordering::Release);
            a.cancel_connect.store(true, Ordering::Release);
            a.release();
            a.send(Command::Disconnect);
            a.commands.take();
            a.hook.take();
            a.worker.take()
        };
        // Normal WM_CLOSE already waited asynchronously. Only exceptional exits
        // reach this with a running worker; preserve HWND lifetime through cleanup.
        if let Some(worker) = worker {
            let _ = worker.join();
        }
        unsafe {
            SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
            if IsWindow(Some(self.hwnd)).as_bool() {
                let _ = DestroyWindow(self.hwnd);
            }
        }
        effects::flush();
    }
}
pub fn run(options: Options) -> Result<()> {
    let mut instance = None;
    for _ in 0..100 {
        match crate::instance::acquire()? {
            crate::instance::Acquisition::Open(guard) => {
                instance = Some(guard);
                break;
            }
            crate::instance::Acquisition::Existing(hwnd) => {
                let bytes = serde_json::to_vec(&options)?;
                let data = COPYDATASTRUCT {
                    dwData: 1,
                    cbData: bytes.len() as u32,
                    lpData: bytes.as_ptr() as *mut _,
                };
                let mut delivered = 0;
                let sent = unsafe {
                    SendMessageTimeoutW(
                        hwnd,
                        WM_COPYDATA,
                        WPARAM(0),
                        LPARAM((&data as *const COPYDATASTRUCT) as isize),
                        SMTO_ABORTIFHUNG | SMTO_BLOCK,
                        500,
                        Some(&mut delivered),
                    )
                };
                if sent.0 != 0 && delivered == 1 {
                    crate::instance::focus_window(hwnd);
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
    let instance = instance.context("Connect is not responding. Close Connect and try again.")?;
    register_classes()?;
    let streams = Arc::new(Mutex::new(Vec::new()));
    run_window(options, None, streams.clone())?;
    drop(instance); // a closed Connect can be reopened while its streams finish
    let workers = std::mem::take(&mut *streams.lock().unwrap());
    for worker in workers {
        let _ = worker.join();
    }
    Ok(())
}
fn run_window(
    options: Options,
    initial: Option<(SavedHost, Option<LiveLink>)>,
    streams: Arc<Mutex<Vec<std::thread::JoinHandle<()>>>>,
) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let directory = identity::default_directory()?;
    let (tx, rx) = mpsc::channel();
    let inbox = Arc::new(crate::instance::Inbox::default());
    let sync = sync::Sync::new(&directory);
    let app = Box::new(RefCell::new(App {
        hwnd: HWND::default(),
        is_stream: initial.is_some(),
        streams,
        requests: inbox.clone(),
        request_options: None,
        toolbar: vec![],
        toolbar_panel: HWND::default(),
        tooltip: HWND::default(),
        tooltip_names: vec![],
        theme: ui::Theme::new(
            initial.is_some() || ui::system_dark(),
            unsafe { GetDpiForSystem() }.max(96),
        ),
        grid: HWND::default(),
        tiles: vec![],
        hover: vec![],
        scroll: 0,
        empty: HWND::default(),
        page: crate::design::Page::Devices,
        page_anim: 1.,
        details_anim: 1.,
        bar: -1.,
        pane_hover: None,
        settings_hover: false,
        pc: None,
        hosting: false,
        page_hover: None,
        copied: None,
        chip: 0,
        chip_x: 0.,
        tracking: false,
        appear: vec![],
        seen: Default::default(),
        brand: HICON::default(),
        details_close: HWND::default(),
        looking_until: Instant::now() + LOOKING,
        was_looking: true,
        toolbar_seen: Instant::now(),
        toolbar_visible: false,
        fullscreen_restore: None,
        directory,
        options,
        notify: Notify { tx, hwnd: 0 },
        rx,
        stop: Arc::new(AtomicBool::new(false)),
        list: HWND::default(),
        manual: HWND::default(),
        status: HWND::default(),
        children: vec![],
        rows: vec![],
        found: vec![],
        saved: vec![],
        groups: Default::default(),
        sections: vec![],
        previews: Default::default(),
        store_busy: false,
        store_writing: false,
        lookup: crate::address::Lookup::default(),
        dialog: None,
        dialog_id: 0,
        refresh_id: 0,
        menu_open: false,
        menu_exiting: false,
        pending_catalog: None,
        worker: None,
        input_epoch: Arc::new(AtomicU32::new(0)),
        commands: None,
        password: Default::default(),
        generation: 0,
        settings: Arc::new(Mutex::new(Settings {
            size: [1280, 720],
            fit: true,
            repaint: true,
            dpi: 1.,
            zoom: Default::default(),
        })),
        capture: Arc::new(AtomicBool::new(false)),
        capture_on_frame: false,
        hook: None,
        keyboard: Keyboard::default(),
        host: None,
        sources: vec![],
        source: String::new(),
        menu_bar: HMENU::default(),
        source_menu: HMENU::default(),
        keys_menu: HMENU::default(),
        view_menu: HMENU::default(),
        frame: [0, 0],
        cursor_shape: None,
        cursor_rgba: None,
        cursor: None,
        cursor_scale: [0., 0.],
        xy: [0.5, 0.5],
        buttons: 0,
        resize_at: None,
        show_stats: false,
        stats: serde_json::Value::Null,
        wheel: Default::default(),
        pinch: Default::default(),
        pinch_on_host: false,
        host_pinch: None,
        pen_pressure: pen::pen_test().is_some(),
        host_pencil: None,
        pen: Default::default(),
        pen_test: pen::pen_test(),
        pen_test_since: None,
        ime: false,
        ime_high: None,
        ime_at: None,
        unicode_packet: false,
        closing: false,
        cancel_connect: Arc::new(AtomicBool::new(false)),
        reconnecting: None,
        host_nearby: false,
        displays: None,
        picker_catalog: serde_json::Value::Null,
        desktop_active: false,
        text_scale: crate::text_size::test_hook().map(|(s, _)| s).unwrap_or(None),
        window_active: false,
        text_size_test_menu: None,
        sync,
        files: files::Files::new(),
        record: record::Record::new(),
        host_menus: Default::default(),
        link_status: status::Status::default(),
        zoom: zoom::Zoom::default(),
        display_changed: None,
        ledger: Default::default(),
        ledger_since: Instant::now(),
        settings_problem: None,
        panel_view: None,
    }));
    let state = Box::new(WindowState {
        app,
        inbox,
        connect: initial.is_none(),
    });
    let app = &state.app;
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            if initial.is_some() {
                w!("PalmdeskViewer")
            } else {
                w!("PalmdeskConnect")
            },
            w!("Palmdesk"),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            (if initial.is_some() { 1100 } else { 1040 }) * GetDpiForSystem() as i32 / 96,
            (if initial.is_some() { 720 } else { 660 }) * GetDpiForSystem() as i32 / 96,
            None,
            None,
            Some(instance.into()),
            Some((&*state as *const WindowState).cast()),
        )?;
        let _lifetime = WindowLifetime { hwnd, app };
        {
            let mut a = app.borrow_mut();
            a.hwnd = hwnd;
            a.notify.hwnd = hwnd.0 as usize;
            a.theme = ui::Theme::new(
                a.is_stream || ui::system_dark(),
                GetDpiForWindow(hwnd).max(96),
            );
            ui::chrome(hwnd, a.is_stream || ui::system_dark());
            a.init()?;
            if let Some((host, live)) = initial {
                a.host = Some(host.clone());
                a.restore_frame();
                drop(a);
                effects::flush();
                app.borrow_mut().update_theme()?;
                app.borrow_mut().start_live(host, live)?;
            } else {
                a.restore_frame();
                drop(a);
                effects::flush();
                app.borrow_mut().update_theme()?;
            }
        }
        effects::flush();
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = UpdateWindow(hwnd);
        let mut msg = MSG::default();
        loop {
            let result = GetMessageW(&mut msg, None, 0, 0).0;
            if result == 0 {
                break;
            }
            ensure!(result != -1, "GetMessageW failed");
            if source_picker::key(&msg) {
                continue;
            }
            let dialog = app.borrow().dialog.as_ref().map(|d| d.hwnd);
            if dialog.is_some() && msg.message == WM_KEYDOWN && matches!(msg.wParam.0, 13 | 27) {
                invoke(
                    app,
                    if msg.wParam.0 == 13 {
                        DIALOG_OK
                    } else {
                        DIALOG_CANCEL
                    },
                );
                continue;
            }
            if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
                let a = app.borrow();
                let shortcut = crate::design::local_shortcut(
                    a.capture.load(Ordering::Acquire),
                    a.is_stream,
                    msg.wParam.0 as u16,
                    GetKeyState(VK_CONTROL.0 as i32) < 0,
                    GetKeyState(VK_SHIFT.0 as i32) < 0,
                    GetKeyState(VK_MENU.0 as i32) < 0,
                );
                drop(a);
                if let Some(shortcut) = shortcut {
                    // Repeated keydown must not open duplicate dialogs/windows or close twice.
                    if msg.lParam.0 & (1 << 30) == 0 {
                        match shortcut {
                            crate::design::LocalShortcut::Connect => invoke(app, CONNECT_WINDOW),
                            crate::design::LocalShortcut::Add => invoke(app, MANUAL),
                            crate::design::LocalShortcut::Settings => invoke(app, OPEN_SETTINGS),
                            crate::design::LocalShortcut::NextDisplay => invoke(app, NEXT_DISPLAY),
                            crate::design::LocalShortcut::Mute => invoke(app, sync::MUTE_MENU),
                            crate::design::LocalShortcut::Sources => invoke(app, SOURCE_PICKER),
                            crate::design::LocalShortcut::Password => invoke(app, password::PASSWORD),
                            crate::design::LocalShortcut::ZoomIn => invoke(app, zoom::ZOOM_IN),
                            crate::design::LocalShortcut::ZoomOut => invoke(app, zoom::ZOOM_OUT),
                            crate::design::LocalShortcut::ZoomFit => invoke(app, zoom::ZOOM_FIT),
                            crate::design::LocalShortcut::Page(page) => {
                                if let Some(i) =
                                    crate::design::Page::ALL.iter().position(|p| *p == page)
                                {
                                    invoke(app, PAGE_BASE + i);
                                }
                            }
                            crate::design::LocalShortcut::Close => {
                                if dialog.is_some() {
                                    invoke(app, DIALOG_CANCEL);
                                } else {
                                    let _ =
                                        PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
                                }
                            }
                        }
                    }
                    continue;
                }
            }
            if dialog.is_some_and(|d| IsDialogMessageW(d, &msg).as_bool()) {
                continue;
            }
            if !app.borrow().is_stream && dialog.is_none() && msg.message == WM_KEYDOWN {
                let mut a = app.borrow_mut();
                let current = a.tiles.iter().position(|h| *h == msg.hwnd);
                if msg.wParam.0 == VK_TAB.0 as usize {
                    let mut order = vec![a.manual];
                    if a.rows.is_empty() {
                        order.push(a.empty);
                    } else {
                        order.extend(a.tiles.iter().copied());
                    }
                    let index = order
                        .iter()
                        .position(|h| *h == msg.hwnd)
                        .unwrap_or(order.len() - 1);
                    let next = if GetKeyState(VK_SHIFT.0 as i32) < 0 {
                        (index + order.len() - 1) % order.len()
                    } else {
                        (index + 1) % order.len()
                    };
                    let target = order[next];
                    let result = if let Some(tile) = a.tiles.iter().position(|h| *h == target) {
                        a.select_tile(tile, true)
                    } else {
                        let _ = effects::focus(Some(target));
                        Ok(())
                    };
                    drop(a);
                    effects::flush();
                    if let Err(e) = result {
                        error(hwnd, &format!("{e:#}"));
                    }
                    continue;
                }
                if let Some(index) = current {
                    let mut client = RECT::default();
                    let _ = GetClientRect(a.hwnd, &mut client);
                    let (left, right) = a.content(&client);
                    let grid = a.grid_layout(right - left, 0);
                    let step = |s| Some(crate::design::grid_step(&grid.tiles, index, s));
                    let next = match msg.wParam.0 as u16 {
                        0x25 => step(crate::design::Step::Left),
                        0x27 => step(crate::design::Step::Right),
                        0x26 => step(crate::design::Step::Up),
                        0x28 => step(crate::design::Step::Down),
                        0x24 => Some(0),
                        0x23 => Some(a.tiles.len() - 1),
                        _ => None,
                    };
                    if let Some(next) = next {
                        let result = a.select_tile(next, true);
                        drop(a);
                        effects::flush();
                        if let Err(e) = result {
                            error(hwnd, &format!("{e:#}"));
                        }
                        continue;
                    }
                    if msg.wParam.0 == VK_RETURN.0 as usize {
                        drop(a);
                        if msg.lParam.0 & (1 << 30) != 0 {
                            continue;
                        }
                        let selected = app.borrow_mut().select_tile(index, false);
                        effects::flush();
                        if selected.is_ok() {
                            invoke(app, CONNECT);
                        }
                        continue;
                    }
                    if msg.wParam.0 == VK_ESCAPE.0 as usize && a.docks_details() {
                        let result = a.deselect();
                        drop(a);
                        effects::flush();
                        if let Err(e) = result {
                            error(hwnd, &format!("{e:#}"));
                        }
                        continue;
                    }
                }
            }
            if dialog.is_none()
                && msg.message == WM_KEYDOWN
                && !app.borrow().capture.load(Ordering::Acquire)
            {
                if msg.wParam.0 == VK_RETURN.0 as usize {
                    let id = GetDlgCtrlID(msg.hwnd) as usize;
                    if matches!(id, MANUAL | RECONNECT | CLOSE) {
                        invoke(app, id);
                        continue;
                    }
                }
                if app.borrow().is_stream
                    && msg.wParam.0 == VK_TAB.0 as usize
                    && IsDialogMessageW(hwnd, &msg).as_bool()
                {
                    continue;
                }
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    app.borrow().stop.store(true, Ordering::Release);
    Ok(())
}

fn register_classes() -> Result<()> {
    unsafe {
        ensure!(
            InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: std::mem::size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_STANDARD_CLASSES,
            })
            .as_bool(),
            "initialize common controls"
        );
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            hInstance: instance.into(),
            lpszClassName: w!("PalmdeskViewer"),
            lpfnWndProc: Some(wndproc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // Icon 1 in the host executable's app.rc; the stock icon when absent.
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as *const u16))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?,
            hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
            ..Default::default()
        };
        ensure!(RegisterClassW(&class) != 0, "register viewer window");
        let dialog = WNDCLASSW {
            lpszClassName: w!("PalmdeskViewerDialog"),
            lpfnWndProc: Some(ui::surface_proc),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut _),
            ..class
        };
        ensure!(RegisterClassW(&dialog) != 0, "register pairing dialog");

        let surface = WNDCLASSW {
            lpszClassName: w!("PalmdeskSurface"),
            lpfnWndProc: Some(ui::surface_proc),
            ..class
        };
        ensure!(RegisterClassW(&surface) != 0, "register viewer surface");
        let connect = WNDCLASSW {
            lpszClassName: w!("PalmdeskConnect"),
            hbrBackground: HBRUSH((COLOR_WINDOW.0 + 1) as *mut _),
            ..class
        };
        ensure!(RegisterClassW(&connect) != 0, "register Connect window");
    }
    Ok(())
}

fn network_runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("viewer network runtime")
    })
}

fn invoke(app: &RefCell<App>, command: usize) {
    let result = app.borrow_mut().command(command, 0);
    effects::flush();
    if let Err(e) = result {
        let hwnd = app.borrow().hwnd;
        error(hwnd, &format!("{e:#}"));
    }
}
