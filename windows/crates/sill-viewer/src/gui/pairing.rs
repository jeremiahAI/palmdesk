//! "Pair a device": a QR code a phone scans, with the code and address to type
//! underneath and the time left, in one small window the host's tray opens. It
//! runs its own message loop on the caller's thread.
use super::ui::{self, Theme};
use crate::design::{countdown, ease_out, group_code};
use crate::qr::Qr;
use anyhow::Result;
use std::cell::RefCell;
use std::time::{Duration, Instant};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{
            DataExchange::*,
            LibraryLoader::GetModuleHandleW,
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        },
        UI::{
            Controls::*,
            HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, w},
};

/// One open pairing window, as the host reports it.
pub struct Pairing {
    /// Twelve digits, ungrouped.
    pub code: String,
    pub address: String,
    pub link: String,
    pub expires: Instant,
}

const COPY_CODE: usize = 1;
const COPY_ADDRESS: usize = 2;
const COPY_LINK: usize = 3;
const PRIMARY: usize = 4;
const WIDTH: f64 = 460.;
const HEIGHT: f64 = 620.;
/// The white plate the QR sits on, in DIP: about 260 at 100% once the modules
/// round down to whole pixels, which a phone reads from arm's length.
const PLATE: (f64, f64, f64) = (94., 108., 272.);
/// The rows under the QR, for typing the code on a Mac.
const CODE_ROW: f64 = 439.;
const ADDRESS_ROW: f64 = 489.;

enum State {
    Open(Pairing),
    Expired(Pairing),
    Paired(String),
    Failed(String),
}

struct Dialog {
    hwnd: HWND,
    theme: Theme,
    state: State,
    /// Cross-fade progress after a state change.
    shown: f64,
    copied: Option<(usize, Instant)>,
    /// The open code's QR, made once per code.
    qr: Option<Qr>,
    /// The countdown second last painted, so the window repaints once a second.
    painted: u64,
    buttons: Vec<HWND>,
    open: Box<dyn Fn() -> Result<Pairing>>,
    poll: Box<dyn Fn() -> Option<String>>,
}

thread_local! {
    static DIALOG: RefCell<Option<Dialog>> = const { RefCell::new(None) };
}

/// Shows the dialog and returns when it closes. If one is already open, that
/// one comes forward instead, so its code stays the live one.
///
/// `open` starts a pairing window on the host; `poll` returns a device's name
/// once one pairs.
pub fn show(
    open: impl Fn() -> Result<Pairing> + 'static,
    poll: impl Fn() -> Option<String> + 'static,
) -> Result<()> {
    unsafe {
        if let Ok(existing) = FindWindowW(w!("PalmdeskPairing"), PCWSTR::null())
            && !existing.is_invalid()
        {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
            return Ok(());
        }
        let instance = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("PalmdeskPairing"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as *const u16))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?,
            ..Default::default()
        };
        RegisterClassW(&class);
        let state = match open() {
            Ok(p) => State::Open(p),
            Err(e) => State::Failed(format!("{e:#}")),
        };
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let system = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96);
        let (dpi, w, h) = fit(system, work.bottom - work.top);
        let theme = Theme::new(ui::system_dark(), dpi);
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("PalmdeskPairing"),
            w!("Pair a device"),
            STYLE,
            work.left + (work.right - work.left - w) / 2,
            (work.top + (work.bottom - work.top - h) / 2).max(work.top),
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        ui::chrome(hwnd, theme.dark);
        super::effects::flush();
        let mut buttons = vec![];
        for (id, label) in [
            (COPY_CODE, "Copy code"),
            (COPY_ADDRESS, "Copy address"),
            (COPY_LINK, "Copy link"),
            (PRIMARY, "Done"),
        ] {
            let label = super::wide(label);
            buttons.push(CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("BUTTON"),
                PCWSTR(label.as_ptr()),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                0,
                0,
                1,
                1,
                Some(hwnd),
                Some(HMENU(id as *mut _)),
                Some(instance.into()),
                None,
            )?);
        }
        DIALOG.with(|d| {
            *d.borrow_mut() = Some(Dialog {
                hwnd,
                theme,
                state,
                shown: 1.,
                copied: None,
                qr: None,
                painted: 0,
                buttons,
                open: Box::new(open),
                poll: Box::new(poll),
            })
        });
        with(|d| {
            d.qr = qr_text(&d.state).and_then(Qr::new);
            d.layout()
        });
        SetTimer(Some(hwnd), 1, 25, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(buttons_of(PRIMARY)));
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.message == WM_KEYDOWN {
                let ctrl = GetKeyState(VK_CONTROL.0 as i32) < 0;
                let command = match VIRTUAL_KEY(msg.wParam.0 as u16) {
                    VK_ESCAPE => Some(0),
                    VK_RETURN => Some(PRIMARY),
                    VK_C if ctrl => Some(COPY_CODE),
                    _ => None,
                };
                match command {
                    Some(0) => {
                        let _ = DestroyWindow(hwnd);
                        continue;
                    }
                    Some(id) => {
                        with(|d| d.command(id));
                        continue;
                    }
                    None => {}
                }
            }
            if IsDialogMessageW(hwnd, &msg).as_bool() {
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        DIALOG.with(|d| d.borrow_mut().take());
    }
    Ok(())
}

fn with(f: impl FnOnce(&mut Dialog)) {
    DIALOG.with(|d| {
        if let Ok(mut d) = d.try_borrow_mut()
            && let Some(d) = d.as_mut()
        {
            f(d)
        }
    });
}

fn buttons_of(id: usize) -> HWND {
    let mut h = HWND::default();
    with(|d| h = d.buttons[id - 1]);
    h
}

/// What a copy button puts on the clipboard: only while the code is live.
fn clip(state: &State, id: usize) -> Option<String> {
    match (state, id) {
        (State::Open(p), COPY_CODE) => Some(p.code.clone()),
        (State::Open(p), COPY_ADDRESS) => Some(p.address.clone()),
        (State::Open(p), COPY_LINK) => Some(p.link.clone()),
        _ => None,
    }
}

/// What the QR encodes: the very link "Copy link" copies.
fn qr_text(state: &State) -> Option<&str> {
    match state {
        State::Open(p) => Some(&p.link),
        _ => None,
    }
}

impl Dialog {
    fn layout(&mut self) {
        let d = |n| self.theme.d(n);
        let (w, h) = (d(WIDTH), d(HEIGHT));
        let open = matches!(self.state, State::Open(_));
        let shown = |on: bool| if on { SW_SHOW } else { SW_HIDE };
        let place = |h_: HWND, x, y, cx, cy, on: bool| unsafe {
            let _ = MoveWindow(h_, x, y, cx, cy, true);
            let _ = ShowWindow(h_, shown(on));
        };
        place(
            self.buttons[0],
            w - d(80.),
            d(CODE_ROW + 5.),
            d(40.),
            d(40.),
            open,
        );
        place(
            self.buttons[1],
            w - d(80.),
            d(ADDRESS_ROW + 5.),
            d(40.),
            d(40.),
            open,
        );
        place(self.buttons[2], d(28.), h - d(64.), d(124.), d(36.), open);
        place(
            self.buttons[3],
            w - d(28.) - d(124.),
            h - d(64.),
            d(124.),
            d(36.),
            true,
        );
        let label = match self.state {
            State::Open(_) => "Close",
            State::Paired(_) => "Done",
            State::Expired(_) => "New code",
            State::Failed(_) => "Try again",
        };
        unsafe {
            let label = super::wide(label);
            let _ = SetWindowTextW(self.buttons[3], PCWSTR(label.as_ptr()));
            let _ = InvalidateRect(Some(self.hwnd), None, false);
            let _ = InvalidateRect(Some(self.buttons[3]), None, false);
        }
    }
    fn set(&mut self, state: State) {
        self.state = state;
        // A new code gets a new QR; an expired one keeps its place, empty.
        if let Some(text) = qr_text(&self.state) {
            self.qr = Qr::new(text);
        }
        self.shown = if ui::animations() { 0. } else { 1. };
        self.layout();
    }
    fn command(&mut self, id: usize) {
        if let Some(text) = clip(&self.state, id) {
            if copy(self.hwnd, &text).is_ok() {
                self.copied = Some((id, Instant::now()));
                for h in &self.buttons {
                    unsafe {
                        let _ = InvalidateRect(Some(*h), None, false);
                    }
                }
            }
            return;
        }
        if id != PRIMARY {
            return;
        }
        match self.state {
            State::Open(_) | State::Paired(_) => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
            State::Expired(_) | State::Failed(_) => {
                let next = match (self.open)() {
                    Ok(p) => State::Open(p),
                    Err(e) => State::Failed(format!("{e:#}")),
                };
                self.set(next);
            }
        }
    }
    fn tick(&mut self) {
        let mut dirty = self.shown < 1.;
        if self.shown < 1. {
            self.shown = (self.shown + 0.125).min(1.);
        }
        if let State::Open(p) = &self.state {
            let left = remaining(p);
            if left != self.painted {
                self.painted = left;
                dirty = true;
            }
            if let Some(name) = (self.poll)() {
                self.set(State::Paired(name));
            } else if Instant::now() >= p.expires {
                let State::Open(p) =
                    std::mem::replace(&mut self.state, State::Failed(String::new()))
                else {
                    unreachable!()
                };
                self.set(State::Expired(p));
            }
        }
        if self
            .copied
            .is_some_and(|(_, at)| at.elapsed() > Duration::from_millis(1500))
        {
            self.copied = None;
            for h in &self.buttons {
                unsafe {
                    let _ = InvalidateRect(Some(*h), None, false);
                }
            }
        }
        if dirty {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
    }
    fn paint(&self, dc: HDC) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let (w, h) = (d(WIDTH), d(HEIGHT));
        ui::fill(dc, ui::rect(0, 0, w, h), p.bg);
        // Header: the link glyph on an accent tile, then the title.
        let tile = ui::rect(d(28.), d(28.), d(44.), d(44.));
        let tint = ui::mix(p.bg, p.accent, 0.18);
        ui::rounded(dc, tile, d(10.), 0, tint, tint);
        t.icon(dc, "\u{e71b}", tile, 20., p.accent);
        t.text(
            dc,
            "Pair a device",
            ui::rect(d(86.), d(26.), w - d(114.), d(28.)),
            20.,
            700,
            p.text,
            DT_SINGLELINE | DT_VCENTER,
        );
        t.text(
            dc,
            match self.state {
                State::Open(_) => "Scan it in Palmdesk on your phone, or type the code",
                State::Expired(_) => "This code expired",
                State::Paired(_) => "Pairing finished",
                State::Failed(_) => "Pairing couldn\u{2019}t start",
            },
            ui::rect(d(86.), d(54.), w - d(114.), d(20.)),
            13.,
            400,
            p.muted,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
        );
        let reveal = ease_out(self.shown);
        let fade = |c| ui::mix(p.card, c, reveal);
        let rise = ((1. - reveal) * d(8.) as f64) as i32;
        let card = ui::rect(d(28.), d(92.), w - d(56.), d(448.));
        ui::rounded(dc, card, d(12.), d(1.), p.card, p.stroke);
        let plate = ui::rect(d(PLATE.0), d(PLATE.1), d(PLATE.2), d(PLATE.2));
        // Paired and Failed centre on the plate, so the eye stays where it was.
        let centre = (plate.top + plate.bottom) / 2;
        let inner = |y: i32, height: i32| {
            ui::rect(
                card.left + d(24.),
                y,
                card.right - card.left - d(48.),
                height,
            )
        };
        match &self.state {
            State::Open(pairing) | State::Expired(pairing) => {
                let live = matches!(self.state, State::Open(_));
                self.paint_qr(dc, plate, live, reveal);
                let left = pairing.expires.saturating_duration_since(Instant::now());
                let (time, short) = countdown(remaining(pairing));
                let tone = if short { p.warn } else { p.ok };
                let line = plate.bottom + d(12.);
                if live {
                    // Split at a fixed point, so the ticking digits never move the label.
                    let split = d(PLATE.0 + 142.);
                    t.text(
                        dc,
                        "Expires in",
                        ui::rect(plate.left, line, split - plate.left, d(18.)),
                        12.,
                        400,
                        p.muted,
                        DT_SINGLELINE | DT_VCENTER | DT_RIGHT,
                    );
                    t.text(
                        dc,
                        &time,
                        ui::rect(split + d(6.), line, d(80.), d(18.)),
                        12.,
                        600,
                        if short { p.warn } else { p.text },
                        DT_SINGLELINE | DT_VCENTER,
                    );
                } else {
                    t.text(
                        dc,
                        "Code expired",
                        ui::rect(plate.left, line, plate.right - plate.left, d(18.)),
                        12.,
                        400,
                        fade(p.muted),
                        DT_SINGLELINE | DT_VCENTER | DT_CENTER,
                    );
                }
                // The bar empties as the window closes: green, then amber in the last minute.
                let track = ui::rect(plate.left, line + d(26.), plate.right - plate.left, d(4.));
                ui::rounded(dc, track, d(2.), 0, p.band, p.band);
                let share = left.as_secs_f64() / 300.;
                let fill = (track.right - track.left) as f64 * share.clamp(0., 1.);
                if fill >= 1. {
                    let bar = ui::rect(track.left, track.top, fill as i32, d(4.));
                    ui::rounded(dc, bar, d(2.), 0, tone, tone);
                }
                ui::fill(
                    dc,
                    ui::rect(card.left, d(CODE_ROW - 1.), card.right - card.left, d(1.)),
                    p.stroke,
                );
                let dash = "\u{2014}";
                for (top, label, value, size, spacing) in [
                    (CODE_ROW, "Code", group_code(&pairing.code), 22., d(2.)),
                    (ADDRESS_ROW, "Address", pairing.address.clone(), 15., 0),
                ] {
                    let row = |x: f64, cx: i32| ui::rect(d(x), d(top), cx, d(50.));
                    t.text(
                        dc,
                        label,
                        row(48., d(64.)),
                        12.,
                        400,
                        p.muted,
                        DT_SINGLELINE | DT_VCENTER,
                    );
                    let value = if live { value.as_str() } else { dash };
                    let color = fade(if live { p.text } else { p.muted });
                    t.mono(dc, value, row(120., w - d(212.)), size, color, spacing);
                }
            }
            State::Paired(name) => {
                t.icon(
                    dc,
                    "\u{e73e}",
                    inner(centre - d(64.) + rise, d(56.)),
                    40.,
                    fade(p.ok),
                );
                t.text(
                    dc,
                    &format!("Paired with {name}"),
                    inner(centre + d(4.), d(26.)),
                    17.,
                    600,
                    fade(p.text),
                    DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
                t.text(
                    dc,
                    "It can see and control this PC",
                    inner(centre + d(32.), d(20.)),
                    13.,
                    400,
                    fade(p.muted),
                    DT_CENTER | DT_SINGLELINE,
                );
            }
            State::Failed(error) => {
                t.icon(
                    dc,
                    "\u{e783}",
                    inner(centre - d(56.) + rise, d(44.)),
                    32.,
                    fade(p.error),
                );
                let column = d(320.);
                t.text(
                    dc,
                    error,
                    ui::rect(
                        (card.left + card.right - column) / 2,
                        centre,
                        column,
                        d(80.),
                    ),
                    13.,
                    400,
                    fade(p.text),
                    DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS,
                );
            }
        }
    }
    /// The QR, always dark on white whatever the theme, with whole-pixel modules
    /// centred in the plate. A new code fades in; an expired one leaves the plate
    /// empty, so no camera can read a dead code.
    fn paint_qr(&self, dc: HDC, plate: RECT, live: bool, reveal: f64) {
        let t = &self.theme;
        let p = t.palette;
        let white = ui::rgb(0xffffff);
        if !live {
            let empty = ui::mix(white, p.band, reveal);
            ui::rounded(dc, plate, t.d(8.), 0, empty, empty);
            t.icon(dc, "\u{ed14}", plate, 40., ui::mix(empty, p.muted, reveal));
            return;
        }
        ui::rounded(dc, plate, t.d(8.), t.d(1.), white, p.stroke);
        let Some(qr) = &self.qr else {
            // Too long to encode: say so, and leave the code below to type.
            t.icon(dc, "\u{ed14}", plate, 40., ui::rgb(0x767676));
            return;
        };
        let room = plate.right - plate.left;
        let m = qr.module_px(room);
        let side = qr.side() as i32 * m;
        let (x0, y0) = (
            plate.left + (room - side) / 2,
            plate.top + (room - side) / 2,
        );
        let ink = ui::mix(white, COLORREF(0), reveal);
        unsafe {
            let brush = CreateSolidBrush(ink);
            for y in 0..qr.side() {
                let mut x = 0;
                while x < qr.side() {
                    if !qr.dark(x, y) {
                        x += 1;
                        continue;
                    }
                    // One rectangle per run of dark modules in the row.
                    let start = x;
                    while x < qr.side() && qr.dark(x, y) {
                        x += 1;
                    }
                    let top = y0 + y as i32 * m;
                    let run = RECT {
                        left: x0 + start as i32 * m,
                        top,
                        right: x0 + x as i32 * m,
                        bottom: top + m,
                    };
                    FillRect(dc, &run, brush);
                }
            }
            let _ = DeleteObject(brush.into());
        }
    }
    fn draw_item(&self, draw: &DRAWITEMSTRUCT) {
        let t = &self.theme;
        let p = t.palette;
        let id = draw.CtlID as usize;
        let done = self.copied.is_some_and(|(c, _)| c == id);
        match id {
            COPY_CODE | COPY_ADDRESS => {
                let r = draw.rcItem;
                let hot = draw.itemState.0 & (ODS_SELECTED.0 | ODS_FOCUS.0) != 0;
                let under = p.card;
                ui::fill(draw.hDC, r, under);
                if hot {
                    let fill = ui::mix(under, p.text, 0.08);
                    ui::rounded(draw.hDC, r, t.d(8.), 0, fill, fill);
                }
                // The copy glyph turns into a green check for a moment once copied.
                t.icon(
                    draw.hDC,
                    if done { "\u{e73e}" } else { "\u{e8c8}" },
                    r,
                    16.,
                    if done {
                        p.ok
                    } else {
                        ui::mix(under, p.text, 0.8)
                    },
                );
            }
            _ => {
                ui::fill(draw.hDC, draw.rcItem, p.bg);
                let label = if done {
                    "Copied".to_string()
                } else {
                    super::text(draw.hwndItem)
                };
                // While a code is live nothing needs doing here, so the accent
                // waits for the one forward action of the other states.
                let prominent = id == PRIMARY && !matches!(self.state, State::Open(_));
                ui::button(t, draw, &label, prominent, false, None);
            }
        }
    }
}

const STYLE: WINDOW_STYLE =
    WINDOW_STYLE(WS_CAPTION.0 | WS_SYSMENU.0 | WS_MINIMIZEBOX.0 | WS_CLIPCHILDREN.0);

/// The DPI to draw at and the window's outer size: the monitor's own DPI, or less
/// when its work area is too short for the window, so the whole window scales down
/// evenly and the title bar and buttons stay on screen.
fn fit(dpi: u32, room: i32) -> (u32, i32, i32) {
    let frame = |dpi: u32| {
        let px = |n| crate::design::px(n, dpi);
        let mut r = ui::rect(0, 0, px(WIDTH), px(HEIGHT));
        let _ = unsafe { AdjustWindowRectExForDpi(&mut r, STYLE, false, WINDOW_EX_STYLE(0), dpi) };
        (r.right - r.left, r.bottom - r.top)
    };
    let mut dpi = dpi;
    loop {
        let (w, h) = frame(dpi);
        if h <= room || dpi <= 72 {
            return (dpi, w, h);
        }
        let scaled = (dpi as i64 * room.max(1) as i64 / h as i64) as u32;
        dpi = scaled.clamp(72, dpi - 1);
    }
}

/// Whole seconds left, rounded up, as the countdown shows them.
fn remaining(p: &Pairing) -> u64 {
    let left = p.expires.saturating_duration_since(Instant::now());
    left.as_secs() + u64::from(left.subsec_nanos() > 0)
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => unsafe {
            let paint = ui::Paint::begin(hwnd);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let memory = CreateCompatibleDC(Some(paint.dc));
            let bitmap = CreateCompatibleBitmap(paint.dc, r.right.max(1), r.bottom.max(1));
            let previous = SelectObject(memory, bitmap.into());
            with(|d| d.paint(memory));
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
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            return LRESULT(0);
        },
        WM_DRAWITEM => {
            with(|d| d.draw_item(unsafe { &*(l.0 as *const DRAWITEMSTRUCT) }));
            return LRESULT(1);
        }
        WM_COMMAND => {
            let id = w.0 & 0xffff;
            if (w.0 >> 16) as u32 == BN_CLICKED {
                // DestroyWindow inside `command` re-enters this proc; borrow once.
                with(|d| d.command(id));
            }
            return LRESULT(0);
        }
        WM_TIMER => {
            with(|d| d.tick());
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            with(|d| {
                let r = unsafe { &*(l.0 as *const RECT) };
                let mut info = MONITORINFO {
                    cbSize: size_of::<MONITORINFO>() as u32,
                    ..Default::default()
                };
                let work = unsafe {
                    let monitor = MonitorFromRect(r, MONITOR_DEFAULTTONEAREST);
                    if GetMonitorInfoW(monitor, &mut info).as_bool() {
                        info.rcWork
                    } else {
                        *r
                    }
                };
                let system = unsafe { GetDpiForWindow(hwnd) }.max(96);
                let (dpi, w, h) = fit(system, work.bottom - work.top);
                d.theme = Theme::new(d.theme.dark, dpi);
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top.min(work.bottom - h).max(work.top),
                        w,
                        h,
                        SWP_NOZORDER | SWP_NOACTIVATE,
                    );
                }
                d.layout();
            });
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

pub(super) fn copy(hwnd: HWND, text: &str) -> Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain(Some(0)).collect();
    unsafe {
        OpenClipboard(Some(hwnd))?;
        let result = (|| -> Result<()> {
            EmptyClipboard()?;
            let memory = GlobalAlloc(GMEM_MOVEABLE, wide.len() * 2)?;
            let target = GlobalLock(memory).cast::<u16>();
            anyhow::ensure!(!target.is_null(), "clipboard lock");
            std::ptr::copy_nonoverlapping(wide.as_ptr(), target, wide.len());
            let _ = GlobalUnlock(memory);
            SetClipboardData(13, Some(HANDLE(memory.0)))?;
            Ok(())
        })();
        let _ = CloseClipboard();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open() -> State {
        State::Open(Pairing {
            code: "482913075516".into(),
            address: "192.168.1.20:7455".into(),
            link: crate::qr::tests::LINK.into(),
            expires: Instant::now() + Duration::from_secs(300),
        })
    }

    #[test]
    fn the_qr_reads_as_what_copy_link_copies() {
        let state = open();
        let qr = Qr::new(qr_text(&state).unwrap()).unwrap();
        assert_eq!(
            Some(crate::qr::tests::decode(&qr, 4)),
            clip(&state, COPY_LINK)
        );
    }

    #[test]
    fn the_window_scales_down_to_fit_a_short_screen() {
        assert_eq!(fit(120, 2000).0, 120);
        // 1366x768 at 125%: about 720 px of work area under the taskbar.
        let (dpi, _, h) = fit(120, 720);
        assert!(dpi < 120 && h <= 720, "{dpi} {h}");
    }

    #[test]
    fn an_expired_code_has_no_qr_and_copies_nothing() {
        let State::Open(p) = open() else {
            unreachable!()
        };
        let state = State::Expired(p);
        assert!(qr_text(&state).is_none());
        assert!(clip(&state, COPY_LINK).is_none());
    }
}
