//! The stream window's Windows Ink pen (`crate::pen`): a PT_PEN pointer's WM_POINTER messages as
//! kind 45 under View → Pen pressure and tilt, for a host whose window list says `pencil`.
//!
//! A frame this takes is not passed on, so Windows makes no mouse message of it. A frame it
//! leaves (another pointer type, the switch off, the eraser or barrel button, outside the picture,
//! over the toolbar, capture released) goes to DefWindowProc, which promotes it to the mouse, as
//! before.
use super::{App, effects};
use crate::{
    pen::{self, Reading, Route},
    session::Command,
};
use anyhow::Result;
use std::sync::atomic::Ordering;
use windows::Win32::{
    Foundation::{POINT, RECT, WPARAM},
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    UI::{
        Input::Pointer::{
            GetPointerPenInfo, GetPointerPenInfoHistory, GetPointerType, POINTER_FLAG_DOWN,
            POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE, POINTER_FLAG_UP, POINTER_FLAG_UPDATE,
            POINTER_FLAGS, POINTER_PEN_INFO,
        },
        WindowsAndMessaging::{
            GetWindowRect, PEN_FLAG_BARREL, PEN_FLAG_ERASER, PEN_FLAG_INVERTED, PEN_MASK_PRESSURE,
            PEN_MASK_TILT_X, PEN_MASK_TILT_Y, POINTER_INPUT_TYPE, PT_PEN, WM_POINTERDOWN,
            WM_POINTERUP, WM_POINTERUPDATE,
        },
    },
};

/// The most history entries one frame reads: a frame's coalesced readings are a few dozen at most.
const HISTORY_MAX: u32 = 256;

impl App {
    /// A WM_POINTER message: whether it was the pen's here (true: not passed to DefWindowProc).
    pub(super) fn pen_pointer(&mut self, msg: u32, w: WPARAM) -> Result<bool> {
        let id = (w.0 & 0xffff) as u32;
        let mut kind = POINTER_INPUT_TYPE::default();
        if unsafe { GetPointerType(id, &mut kind) }.is_err() || kind != PT_PEN {
            return Ok(false);
        }
        if !matches!(msg, WM_POINTERDOWN | WM_POINTERUPDATE | WM_POINTERUP) {
            // Leave, capture changed: the pen has gone from this window.
            self.pen_gone();
            return Ok(false);
        }
        if !self.is_stream || self.commands.is_none() {
            return Ok(false);
        }
        let mut info = POINTER_PEN_INFO::default();
        if unsafe { GetPointerPenInfo(id, &mut info) }.is_err() {
            return Ok(false);
        }
        let contact = info.pointerInfo.pointerFlags.0 & POINTER_FLAG_INCONTACT.0 != 0;
        let history = if msg == WM_POINTERUPDATE && contact {
            pen_history(id, &info)
        } else {
            vec![info]
        };
        let captured = self.capture.load(Ordering::Acquire);
        Ok(self.pen_frame(msg, &info, &history, captured))
    }

    /// One pen frame (`history` oldest first, the frame's own reading last): whether it was the
    /// pen's here.
    fn pen_frame(
        &mut self,
        msg: u32,
        info: &POINTER_PEN_INFO,
        history: &[POINTER_PEN_INFO],
        captured: bool,
    ) -> bool {
        let eraser = info.penFlags & (PEN_FLAG_INVERTED | PEN_FLAG_ERASER | PEN_FLAG_BARREL) != 0;
        let mode = pen::pen_mode(self.pen_pressure, captured, self.host_pencil);
        let freq = performance_frequency();
        let (reading, over) = self.pen_reading(info, freq, captured);
        let contact = info.pointerInfo.pointerFlags.0 & POINTER_FLAG_INCONTACT.0 != 0;
        let route = match msg {
            WM_POINTERDOWN if over => {
                let route = self.pen.tip_down(reading, mode, eraser);
                if matches!(route, Route::Pen(_)) && self.pen.down() {
                    self.gesture_cancel();
                    unsafe {
                        let _ = effects::focus(Some(self.hwnd));
                    }
                }
                route
            }
            // A tip landing outside the picture is Windows' (a click there recaptures, as a
            // mouse's does); a pen hover told before it leaves first.
            WM_POINTERDOWN => self.pen_away(),
            WM_POINTERUPDATE if contact => {
                let readings: Vec<Reading> = history
                    .iter()
                    .map(|e| self.pen_reading(e, freq, captured).0)
                    .collect();
                self.pen.moves(&readings)
            }
            WM_POINTERUPDATE if over => self.pen.hover(reading, mode, eraser),
            WM_POINTERUPDATE => self.pen_away(),
            _ => self.pen.tip_up(reading),
        };
        let (messages, taken) = match route {
            Route::Pen(m) => (m, true),
            Route::Mouse(m) => (m, false),
        };
        for m in messages {
            self.send(Command::Pen(m));
        }
        taken
    }

    /// The pen is over the window but away from the picture: what it said before ends.
    fn pen_away(&mut self) -> Route {
        if self.pen.down() {
            return Route::Pen(vec![]);
        }
        Route::Mouse(self.pen.gone())
    }

    /// The pen has gone (out of range or the window, focus lost, the switch off, the stream
    /// ending): a cancel if its tip was down, then a leave.
    pub(super) fn pen_gone(&mut self) {
        for m in self.pen.gone() {
            self.send(Command::Pen(m));
        }
    }

    /// One reading in frame fractions (clamped while the tip is down), and whether it is over
    /// the picture and not the toolbar.
    fn pen_reading(&self, info: &POINTER_PEN_INFO, freq: i64, captured: bool) -> (Reading, bool) {
        let screen = info.pointerInfo.ptPixelLocation;
        let mut point = screen;
        unsafe {
            let _ = ScreenToClient(self.hwnd, &mut point);
        }
        let rect = self.rect();
        let inside = rect.fractions(point.x as f64, point.y as f64);
        let toolbar = self.toolbar_visible && {
            let mut r = RECT::default();
            unsafe { GetWindowRect(self.toolbar_panel, &mut r) }.is_ok() && contains(r, screen)
        };
        let xy = inside.unwrap_or_else(|| rect.clamped(point.x as f64, point.y as f64));
        (
            reading(info, xy, freq),
            inside.is_some() && !toolbar && captured,
        )
    }

    /// TEST ONLY (`SILL_TEST_PEN='<s>[ eraser]'`): once the picture shows, after that many
    /// seconds, one stroke of made-up Windows Ink frames through `pen_frame`, as the window's
    /// own messages would carry them, with capture taken as given (a background-started window
    /// has no focus). No input reaches Windows.
    pub(super) fn pen_test_tick(&mut self) {
        let Some((at, eraser)) = self.pen_test else {
            return;
        };
        if self.frame == [0, 0] {
            return;
        }
        let since = *self
            .pen_test_since
            .get_or_insert_with(std::time::Instant::now);
        if since.elapsed().as_secs_f64() < at {
            return;
        }
        self.pen_test = None;
        let rect = self.rect();
        let mut origin = POINT::default();
        unsafe {
            let _ = ClientToScreen(self.hwnd, &mut origin);
        }
        let freq = performance_frequency().max(1);
        let mut now = 0i64;
        unsafe {
            let _ = QueryPerformanceCounter(&mut now);
        }
        let frame = |i: usize, x: f64, flags: POINTER_FLAGS, pressure: f64| {
            let tilt = (i as f64 / 30.).min(1.);
            let mut info = POINTER_PEN_INFO {
                penFlags: if eraser {
                    PEN_FLAG_INVERTED | PEN_FLAG_ERASER
                } else {
                    0
                },
                penMask: PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y,
                pressure: pressure.round() as u32,
                tiltX: (30. * (1. - tilt)).round() as i32,
                tiltY: (-30. * tilt).round() as i32,
                ..Default::default()
            };
            info.pointerInfo.pointerType = PT_PEN;
            info.pointerInfo.pointerFlags = flags;
            info.pointerInfo.ptPixelLocation = POINT {
                x: origin.x + (rect.x + x * rect.width).round() as i32,
                y: origin.y + (rect.y + 0.5 * rect.height).round() as i32,
            };
            // 4 ms apart, as a 240 Hz pen.
            info.pointerInfo.PerformanceCount = (now + i as i64 * freq / 250) as u64;
            info
        };
        let hover = POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE;
        let contact = POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_UPDATE;
        let mut taken = vec![];
        let first = frame(0, 0.3, hover, 0.);
        taken.push(self.pen_frame(WM_POINTERUPDATE, &first, &[first], true));
        let down = frame(1, 0.3, contact | POINTER_FLAG_DOWN, 205.);
        taken.push(self.pen_frame(WM_POINTERDOWN, &down, &[down], true));
        // Ten frames of three coalesced readings each: pressure 0.2 to 1, x 0.3 to 0.7.
        for f in 0..10 {
            let history: Vec<POINTER_PEN_INFO> = (0..3)
                .map(|k| {
                    let i = 2 + f * 3 + k;
                    let u = (f * 3 + k + 1) as f64 / 30.;
                    frame(i, 0.3 + 0.4 * u, contact, 205. + (1024. - 205.) * u)
                })
                .collect();
            let last = *history.last().unwrap_or(&down);
            taken.push(self.pen_frame(WM_POINTERUPDATE, &last, &history, true));
        }
        let up = frame(32, 0.7, POINTER_FLAG_INRANGE | POINTER_FLAG_UP, 0.);
        taken.push(self.pen_frame(WM_POINTERUP, &up, &[up], true));
        self.pen_gone();
        tracing::info!(eraser, ?taken, "pen test stroke: 13 frames, 30 readings");
    }
}

/// Every reading since the last frame, oldest first (GetPointerPenInfoHistory gives the newest
/// first); the frame's own reading when there is no history.
fn pen_history(id: u32, info: &POINTER_PEN_INFO) -> Vec<POINTER_PEN_INFO> {
    let count = info.pointerInfo.historyCount.clamp(1, HISTORY_MAX);
    let mut entries = vec![POINTER_PEN_INFO::default(); count as usize];
    let mut n = count;
    if count > 1
        && unsafe { GetPointerPenInfoHistory(id, &mut n, Some(entries.as_mut_ptr())) }.is_ok()
    {
        entries.truncate(n.min(count) as usize);
        entries.reverse();
        entries
    } else {
        vec![*info]
    }
}

/// TEST ONLY: `SILL_TEST_PEN='<s>[ eraser]'`.
pub(super) fn pen_test() -> Option<(f64, bool)> {
    let spec = std::env::var("SILL_TEST_PEN").ok()?;
    let mut words = spec.split_whitespace();
    let at = words.next()?.parse().ok()?;
    Some((at, words.next() == Some("eraser")))
}

fn contains(r: RECT, p: POINT) -> bool {
    p.x >= r.left && p.x < r.right && p.y >= r.top && p.y < r.bottom
}

fn performance_frequency() -> i64 {
    let mut f = 0i64;
    if unsafe { QueryPerformanceFrequency(&mut f) }.is_err() {
        return 0;
    }
    f
}

/// A pen frame as `pen::Reading`: pressure and tilt only where the pen gives them, the time from
/// the frame's performance counter (its message time when it has none).
fn reading(info: &POINTER_PEN_INFO, xy: [f64; 2], freq: i64) -> Reading {
    let counter = info.pointerInfo.PerformanceCount;
    let ms = if counter != 0 && freq > 0 {
        counter as f64 * 1000. / freq as f64
    } else {
        f64::from(info.pointerInfo.dwTime)
    };
    let tilt = PEN_MASK_TILT_X | PEN_MASK_TILT_Y;
    Reading {
        x: xy[0],
        y: xy[1],
        pressure: (info.penMask & PEN_MASK_PRESSURE != 0).then_some(f64::from(info.pressure)),
        tilt: (info.penMask & tilt == tilt)
            .then_some((f64::from(info.tiltX), f64::from(info.tiltY))),
        ms,
    }
}
