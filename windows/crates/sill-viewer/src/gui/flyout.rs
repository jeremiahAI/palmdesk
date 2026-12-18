//! The tray's left-click flyout: hosting status, paired devices, and the three
//! things people open from the tray. It slides up and fades in above the
//! notification area and closes when it loses focus.
use super::ui::{self, Theme};
use crate::design::ease_out;
use anyhow::Result;
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

pub struct Device {
    pub name: String,
    pub connected: bool,
    /// The device says it records the stream (its row reads Recording, with a red dot).
    pub recording: bool,
}
pub struct Content {
    /// "Hosting", "Streaming" or "Not hosting".
    pub title: &'static str,
    pub status: String,
    /// "‹iPad› is recording the stream.": shown in the status card in place of the status, in red.
    pub notice: Option<String>,
    pub streaming: bool,
    pub devices: Vec<Device>,
    /// The notification icon, so the flyout sits above it.
    pub anchor: Option<RECT>,
    pub pair: Box<dyn Fn()>,
    pub open: Box<dyn Fn()>,
    pub settings: Box<dyn Fn()>,
}

const WIDTH: f64 = 384.;
const SHOWN: usize = 4;
#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Pair,
    Open,
    Settings,
}
struct Flyout {
    hwnd: HWND,
    theme: Theme,
    content: Content,
    hover: Option<Target>,
    tracking: bool,
    shown: f64,
    /// Final top edge; the window starts 12 px lower and rises to it.
    top: i32,
}
thread_local! {
    static FLYOUT: RefCell<Option<Flyout>> = const { RefCell::new(None) };
}
/// A click on the tray icon first closes the flyout (it loses focus); this
/// keeps that same click from opening it again. Each flyout has its own thread.
static CLOSED: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
fn with<T>(f: impl FnOnce(&mut Flyout) -> T) -> Option<T> {
    FLYOUT.with(|w| w.try_borrow_mut().ok().and_then(|mut w| w.as_mut().map(f)))
}
fn height(devices: usize) -> f64 {
    16. + 88.
        + 16.
        + 28.
        + devices.clamp(1, SHOWN) as f64 * 44.
        + (devices > SHOWN) as u8 as f64 * 24.
        + 16.
        + 68.
}

/// Shows the flyout and returns when it closes. Call it on its own thread.
pub fn show(content: Content) -> Result<()> {
    if CLOSED
        .lock()
        .unwrap()
        .is_some_and(|at| at.elapsed() < Duration::from_millis(300))
    {
        return Ok(());
    }
    unsafe {
        if let Ok(existing) = FindWindowW(w!("PalmdeskFlyout"), PCWSTR::null())
            && !existing.is_invalid()
        {
            let _ = SetForegroundWindow(existing);
            return Ok(());
        }
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("PalmdeskFlyout"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96);
        let theme = Theme::new(ui::system_dark(), dpi);
        let (w, h) = (theme.d(WIDTH), theme.d(height(content.devices.len())));
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let gap = theme.d(12.);
        let x = content
            .anchor
            .map_or(work.right - w - gap, |a| (a.left + a.right) / 2 - w / 2)
            .clamp(work.left + gap, work.right - w - gap);
        let top = work.bottom - h - gap;
        let animate = ui::animations();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_LAYERED,
            w!("PalmdeskFlyout"),
            w!("Palmdesk"),
            WS_POPUP,
            x,
            if animate { top + theme.d(12.) } else { top },
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let _ =
            SetLayeredWindowAttributes(hwnd, COLORREF(0), if animate { 0 } else { 255 }, LWA_ALPHA);
        ui::chrome(hwnd, theme.dark);
        super::effects::flush();
        FLYOUT.with(|f| {
            *f.borrow_mut() = Some(Flyout {
                hwnd,
                theme,
                content,
                hover: None,
                tracking: false,
                shown: if animate { 0. } else { 1. },
                top,
            })
        });
        SetTimer(Some(hwnd), 1, 16, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        FLYOUT.with(|f| f.borrow_mut().take());
        *CLOSED.lock().unwrap() = Some(Instant::now());
    }
    Ok(())
}

impl Flyout {
    fn d(&self, n: f64) -> i32 {
        self.theme.d(n)
    }
    fn size(&self) -> (i32, i32) {
        (self.d(WIDTH), self.d(height(self.content.devices.len())))
    }
    fn targets(&self) -> [(RECT, Target); 3] {
        let d = |n| self.d(n);
        let (w, h) = self.size();
        let y = h - d(52.);
        [
            (ui::rect(d(16.), y, d(150.), d(36.)), Target::Pair),
            (ui::rect(d(174.), y, d(142.), d(36.)), Target::Open),
            (
                ui::rect(w - d(16.) - d(44.), y, d(44.), d(36.)),
                Target::Settings,
            ),
        ]
    }
    fn hit(&self, x: i32, y: i32) -> Option<Target> {
        self.targets()
            .into_iter()
            .find(|(r, _)| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
            .map(|(_, t)| t)
    }
    fn run(&mut self, target: Target) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
        match target {
            Target::Pair => (self.content.pair)(),
            Target::Open => (self.content.open)(),
            Target::Settings => (self.content.settings)(),
        }
    }
    fn tick(&mut self) {
        if self.shown >= 1. {
            return;
        }
        self.shown = (self.shown + 16. / 200.).min(1.);
        let e = ease_out(self.shown);
        unsafe {
            let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), (e * 255.) as u8, LWA_ALPHA);
            let mut r = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut r);
            let y = self.top + ((1. - e) * self.d(12.) as f64) as i32;
            let _ = SetWindowPos(
                self.hwnd,
                None,
                r.left,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
    fn paint(&self, dc: HDC) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| self.d(n);
        let (w, h) = self.size();
        ui::fill(dc, ui::rect(0, 0, w, h), p.bg);
        // Status card, tinted by state.
        let c = &self.content;
        let tone = if c.title == "Not hosting" {
            p.error
        } else if c.streaming {
            p.accent
        } else {
            p.ok
        };
        let card = ui::rect(d(16.), d(16.), w - d(32.), d(88.));
        let band = ui::mix(p.card, tone, if t.dark { 0.14 } else { 0.08 });
        ui::rounded(dc, card, d(10.), d(1.), band, ui::mix(p.stroke, tone, 0.35));
        let tile = ui::rect(card.left + d(16.), card.top + d(20.), d(48.), d(48.));
        let wash = ui::mix(p.card, tone, if t.dark { 0.3 } else { 0.18 });
        ui::rounded(dc, tile, d(12.), 0, wash, wash);
        t.icon(
            dc,
            if c.streaming { "\u{e714}" } else { "\u{e977}" },
            tile,
            22.,
            tone,
        );
        t.text(
            dc,
            c.title,
            ui::rect(
                tile.right + d(14.),
                card.top + d(22.),
                card.right - tile.right - d(30.),
                d(24.),
            ),
            16.,
            700,
            p.text,
            DT_SINGLELINE,
        );
        let line = ui::rect(
            tile.right + d(14.),
            card.top + d(48.),
            card.right - tile.right - d(30.),
            d(20.),
        );
        if let Some(notice) = &c.notice {
            // A device recording the stream goes first, as in the Mac host's menu: a red dot, then its words.
            let dot = ui::rect(line.left, line.top + d(6.), d(8.), d(8.));
            ui::rounded(dc, dot, d(8.), 0, p.error, p.error);
            let words = ui::rect(
                dot.right + d(8.),
                line.top,
                line.right - dot.right - d(8.),
                line.bottom - line.top,
            );
            t.text(
                dc,
                notice,
                words,
                12.,
                600,
                p.error,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        } else {
            t.text(
                dc,
                &c.status,
                line,
                12.,
                400,
                p.muted,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
        // Paired devices, connected ones first with a green dot.
        let mut y = card.bottom + d(16.);
        t.text(
            dc,
            "Paired devices",
            ui::rect(d(20.), y, w - d(40.), d(20.)),
            12.,
            600,
            p.muted,
            DT_SINGLELINE,
        );
        y += d(28.);
        let mut devices: Vec<&Device> = c.devices.iter().collect();
        devices.sort_by_key(|d| !d.connected);
        if devices.is_empty() {
            t.text(
                dc,
                "No device can connect yet",
                ui::rect(d(20.), y, w - d(40.), d(44.)),
                13.,
                400,
                p.muted,
                DT_SINGLELINE | DT_VCENTER,
            );
        }
        for (i, device) in devices.iter().take(SHOWN).enumerate() {
            let row = ui::rect(d(16.), y + i as i32 * d(44.), w - d(32.), d(40.));
            let hue = p.hue(i);
            let mark = ui::rect(row.left + d(4.), row.top + d(6.), d(28.), d(28.));
            let wash = ui::mix(p.bg, hue, if t.dark { 0.26 } else { 0.16 });
            ui::rounded(dc, mark, d(8.), 0, wash, wash);
            t.icon(dc, "\u{e7f8}", mark, 13., hue);
            t.text(
                dc,
                &device.name,
                ui::rect(
                    mark.right + d(12.),
                    row.top,
                    row.right - mark.right - d(120.),
                    row.bottom - row.top,
                ),
                14.,
                500,
                p.text,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
            let (label, color) = if device.recording {
                ("Recording", p.error)
            } else if device.connected {
                ("Connected", p.ok)
            } else {
                ("Paired", p.muted)
            };
            let dot = ui::rect(row.right - d(96.), row.top + d(16.), d(8.), d(8.));
            if device.connected || device.recording {
                ui::rounded(dc, dot, d(8.), 0, color, color);
            } else {
                ui::rounded(dc, dot, d(8.), d(1.), p.bg, color);
            }
            t.text(
                dc,
                label,
                ui::rect(dot.right + d(8.), row.top, d(80.), row.bottom - row.top),
                12.,
                400,
                color,
                DT_SINGLELINE | DT_VCENTER,
            );
        }
        if devices.len() > SHOWN {
            let more = y + SHOWN as i32 * d(44.);
            t.text(
                dc,
                &format!("+{} more in Settings", devices.len() - SHOWN),
                ui::rect(d(20.), more, w - d(40.), d(20.)),
                12.,
                400,
                p.muted,
                DT_SINGLELINE,
            );
        }
        // Footer: Pair (the one accent action), Open Sill, Settings.
        let footer = h - d(68.);
        ui::fill(
            dc,
            ui::rect(0, footer, w, h - footer),
            ui::mix(p.bg, p.card, 0.6),
        );
        ui::fill(dc, ui::rect(0, footer, w, d(1.)), p.stroke);
        let ink = if t.dark {
            ui::rgb(0x16181c)
        } else {
            ui::rgb(0xffffff)
        };
        for (r, target) in self.targets() {
            let hot = self.hover == Some(target);
            let (fill, stroke, color) = match target {
                Target::Pair => {
                    let f = if hot {
                        ui::mix(p.accent, p.text, 0.12)
                    } else {
                        p.accent
                    };
                    (f, f, ink)
                }
                _ => (
                    if hot {
                        ui::mix(p.card, p.text, 0.08)
                    } else {
                        p.card
                    },
                    p.stroke,
                    p.text,
                ),
            };
            ui::rounded(dc, r, d(6.), d(1.), fill, stroke);
            let (glyph, label) = match target {
                Target::Pair => ("\u{e71b}", "Pair a device…"),
                Target::Open => ("\u{e8a7}", "Open Palmdesk"),
                Target::Settings => ("\u{e713}", ""),
            };
            if label.is_empty() {
                t.icon(dc, glyph, r, 15., color);
            } else {
                t.icon(
                    dc,
                    glyph,
                    ui::rect(r.left + d(10.), r.top, d(20.), r.bottom - r.top),
                    13.,
                    color,
                );
                t.text(
                    dc,
                    label,
                    ui::rect(
                        r.left + d(34.),
                        r.top,
                        r.right - r.left - d(38.),
                        r.bottom - r.top,
                    ),
                    13.,
                    600,
                    color,
                    DT_SINGLELINE | DT_VCENTER,
                );
            }
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let point = || (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => unsafe {
            let paint = ui::Paint::begin(hwnd);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let memory = CreateCompatibleDC(Some(paint.dc));
            let bitmap = CreateCompatibleBitmap(paint.dc, r.right.max(1), r.bottom.max(1));
            let previous = SelectObject(memory, bitmap.into());
            if with(|f| f.paint(memory)).is_some() {
                let _ = BitBlt(
                    paint.dc,
                    0,
                    0,
                    r.right,
                    r.bottom,
                    Some(memory),
                    0,
                    0,
                    SRCCOPY,
                );
            }
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            return LRESULT(0);
        },
        WM_ACTIVATE if (w.0 & 0xffff) as u32 == WA_INACTIVE => unsafe {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        },
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|f| {
                let hover = f.hit(x, y);
                if hover != f.hover {
                    f.hover = hover;
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                if !f.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    f.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|f| {
                f.tracking = false;
                if f.hover.take().is_some() {
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            let target = with(|f| f.hit(x, y)).flatten();
            if let Some(target) = target {
                with(|f| f.run(target));
            }
            return LRESULT(0);
        }
        WM_KEYDOWN => match VIRTUAL_KEY(w.0 as u16) {
            VK_ESCAPE => unsafe {
                let _ = DestroyWindow(hwnd);
                return LRESULT(0);
            },
            VK_RETURN => {
                with(|f| f.run(Target::Open));
                return LRESULT(0);
            }
            _ => {}
        },
        WM_TIMER => {
            with(|f| f.tick());
            return LRESULT(0);
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}
