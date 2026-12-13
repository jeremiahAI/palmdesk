//! "Pair a device": the code, the address and the time left, in one small window
//! the host's tray opens. It runs its own message loop on the caller's thread.
use super::ui::{self, Theme};
use crate::design::{countdown, ease_out, group_code};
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
            Controls::*, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*,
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
const HEIGHT: f64 = 388.;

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
        if let Ok(existing) = FindWindowW(w!("SillPairing"), PCWSTR::null())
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
            lpszClassName: w!("SillPairing"),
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
        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96);
        let theme = Theme::new(ui::system_dark(), dpi);
        let mut frame = ui::rect(0, 0, theme.d(WIDTH), theme.d(HEIGHT));
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_CLIPCHILDREN;
        let _ = AdjustWindowRectEx(&mut frame, style, false, WINDOW_EX_STYLE(0));
        let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("SillPairing"),
            w!("Pair a device"),
            style,
            work.left + (work.right - work.left - w) / 2,
            work.top + (work.bottom - work.top - h) / 2,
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
                buttons,
                open: Box::new(open),
                poll: Box::new(poll),
            })
        });
        with(|d| d.layout());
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
        place(self.buttons[0], w - d(80.), d(128.), d(40.), d(40.), open);
        place(self.buttons[1], w - d(80.), d(240.), d(40.), d(40.), open);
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
            State::Open(_) | State::Paired(_) => "Done",
            State::Expired(_) => "Start again",
            State::Failed(_) => "Try again",
        };
        unsafe {
            let label = super::wide(label);
            let _ = SetWindowTextW(self.buttons[3], PCWSTR(label.as_ptr()));
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
    fn set(&mut self, state: State) {
        self.state = state;
        self.shown = if ui::animations() { 0. } else { 1. };
        self.layout();
    }
    fn command(&mut self, id: usize) {
        let text = match (&self.state, id) {
            (State::Open(p), COPY_CODE) => Some(p.code.clone()),
            (State::Open(p), COPY_ADDRESS) => Some(p.address.clone()),
            (State::Open(p), COPY_LINK) => Some(p.link.clone()),
            _ => None,
        };
        if let Some(text) = text {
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
        if self.shown < 1. {
            self.shown = (self.shown + 0.125).min(1.);
        }
        if let State::Open(p) = &self.state {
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
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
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
                State::Open(_) => "Enter this code in Sill on your Mac or phone",
                State::Expired(_) => "Codes last five minutes",
                State::Paired(_) => "It can connect to this PC now",
                State::Failed(_) => "No code is open",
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
        let card = ui::rect(d(28.), d(100.), w - d(56.), d(124.));
        ui::rounded(dc, card, d(12.), d(1.), p.card, p.stroke);
        match &self.state {
            State::Open(pairing) | State::Expired(pairing) => {
                let live = matches!(self.state, State::Open(_));
                let left = pairing.expires.saturating_duration_since(Instant::now());
                let (time, short) = countdown(left.as_secs() + u64::from(left.subsec_nanos() > 0));
                let tone = if !live {
                    p.muted
                } else if short {
                    p.warn
                } else {
                    p.ok
                };
                t.mono(
                    dc,
                    &group_code(&pairing.code),
                    ui::rect(
                        card.left + d(24.),
                        card.top + d(20.) + rise,
                        d(300.),
                        d(48.),
                    ),
                    32.,
                    fade(if live { p.text } else { p.muted }),
                    d(2.),
                );
                t.text(
                    dc,
                    if live { "Expires in" } else { "Code expired" },
                    ui::rect(card.left + d(24.), card.top + d(76.), d(200.), d(18.)),
                    12.,
                    400,
                    fade(p.muted),
                    DT_SINGLELINE | DT_VCENTER,
                );
                if live {
                    t.text(
                        dc,
                        &time,
                        ui::rect(card.left + d(90.), card.top + d(76.), d(80.), d(18.)),
                        12.,
                        600,
                        fade(tone),
                        DT_SINGLELINE | DT_VCENTER,
                    );
                }
                // The bar empties as the window closes: green, then amber in the last minute.
                let track = ui::rect(
                    card.left + d(24.),
                    card.bottom - d(18.),
                    card.right - card.left - d(48.),
                    d(4.),
                );
                ui::rounded(dc, track, d(2.), 0, p.band, p.band);
                let share = left.as_secs_f64() / 300.;
                let fill = (track.right - track.left) as f64 * share.clamp(0., 1.);
                if fill >= 1. {
                    let bar = ui::rect(track.left, track.top, fill as i32, d(4.));
                    ui::rounded(dc, bar, d(2.), 0, tone, tone);
                }
                if live {
                    t.text(
                        dc,
                        "Address",
                        ui::rect(d(28.), d(240.), d(200.), d(18.)),
                        12.,
                        400,
                        p.muted,
                        DT_SINGLELINE,
                    );
                    t.mono(
                        dc,
                        &pairing.address,
                        ui::rect(d(28.), d(258.), w - d(124.), d(22.)),
                        15.,
                        p.text,
                        0,
                    );
                }
            }
            State::Paired(name) => {
                t.icon(
                    dc,
                    "\u{e73e}",
                    ui::rect(
                        card.left,
                        card.top + d(14.) + rise,
                        card.right - card.left,
                        d(52.),
                    ),
                    34.,
                    fade(p.ok),
                );
                t.text(
                    dc,
                    &format!("Paired with {name}"),
                    ui::rect(
                        card.left + d(16.),
                        card.top + d(72.),
                        card.right - card.left - d(32.),
                        d(24.),
                    ),
                    17.,
                    600,
                    fade(p.text),
                    DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
            State::Failed(error) => {
                t.icon(
                    dc,
                    "\u{e783}",
                    ui::rect(
                        card.left,
                        card.top + d(14.) + rise,
                        card.right - card.left,
                        d(44.),
                    ),
                    28.,
                    fade(p.error),
                );
                t.text(
                    dc,
                    error,
                    ui::rect(
                        card.left + d(20.),
                        card.top + d(62.),
                        card.right - card.left - d(40.),
                        d(52.),
                    ),
                    13.,
                    400,
                    fade(p.text),
                    DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS,
                );
            }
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
                let under = if id == COPY_CODE { p.card } else { p.bg };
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
                ui::button(t, draw, &label, id == PRIMARY, false, None);
            }
        }
    }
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
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
                d.theme = Theme::new(d.theme.dark, dpi);
                let r = unsafe { &*(l.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(
                        hwnd,
                        None,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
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
