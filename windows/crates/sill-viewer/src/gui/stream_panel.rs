//! The stream window's Stream settings panel: the host's quality, resolution,
//! frame rate, encoding speed, virtual display and sound, set from the toolbar
//! the way a phone's Settings panel sets them. It drops from the toolbar's
//! button, fades in, and closes on Esc or when it loses focus.
//!
//! The panel only draws a `View` and reports picks: each pick goes to the
//! stream window as a `PICK` message (the field's index in `wparam`, its value
//! from `Value1::encode` in `lparam`), where the ledger sends it and hands the
//! panel the next `View`. It lives on the stream window's thread.
use super::ui::{self, Theme};
use crate::design::ease_out;
use crate::stream_settings::{Field, Phase, Switch, Value1, View};
use anyhow::Result;
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

/// To the owner: a pick (`wparam` < `CLOSED`) or the panel closing (`wparam` == `CLOSED`).
pub const PICK: u32 = WM_APP + 30;
pub const CLOSED: usize = 100;
const WIDTH: f64 = 360.;
const ROW: f64 = 52.;
const SWITCH_ROW: f64 = 80.;
const CALLOUT: f64 = 56.;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Target {
    Quality,
    Scale(usize),
    Rate(usize),
    Switch(Field),
    /// The link callout's button: the host's suggestion.
    Suggest,
}
struct Panel {
    hwnd: HWND,
    owner: HWND,
    theme: Theme,
    view: View,
    hover: Option<Target>,
    tracking: bool,
    shown: f64,
    /// Final top edge; the window starts 8 px higher and drops to it.
    top: i32,
}
thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
    /// A click on the toolbar button first closes the panel (it loses focus);
    /// this keeps that same click from opening it again.
    static LAST_CLOSED: RefCell<Option<Instant>> = const { RefCell::new(None) };
}
fn with<T>(f: impl FnOnce(&mut Panel) -> T) -> Option<T> {
    PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}
pub fn is_open() -> bool {
    PANEL.with(|p| p.try_borrow().map(|p| p.is_some()).unwrap_or(true))
}
/// The toolbar button's press: true when it should open the panel, false when that press only closed it.
pub fn should_open() -> bool {
    !LAST_CLOSED.with(|c| c.borrow().is_some_and(|at| at.elapsed() < Duration::from_millis(300)))
}
pub fn close() {
    if let Some(hwnd) = with(|p| p.hwnd) {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}
/// The ledger moved: show its new `View`, and resize to fit.
pub fn update(view: View) {
    with(|p| {
        p.view = view;
        let (w, h) = p.size();
        unsafe {
            let _ = SetWindowPos(p.hwnd, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            let _ = InvalidateRect(Some(p.hwnd), None, false);
        }
    });
}

/// Opens the panel under `anchor` (the toolbar button, in screen pixels), kept inside the owner's window.
pub fn show(owner: HWND, anchor: RECT, view: View, dpi: u32) -> Result<()> {
    if is_open() {
        close();
        return Ok(());
    }
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("PalmdeskStreamSettings"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            ..Default::default()
        });
        let theme = Theme::new(true, dpi);
        let (w, h) = size(&theme, &view);
        let mut window = RECT::default();
        let _ = GetWindowRect(owner, &mut window);
        let gap = theme.d(8.);
        let x = ((anchor.left + anchor.right) / 2 - w / 2).clamp(window.left + gap, (window.right - w - gap).max(window.left + gap));
        let top = anchor.bottom + theme.d(10.);
        let animate = ui::animations();
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            w!("PalmdeskStreamSettings"),
            w!("Stream settings"),
            WS_POPUP,
            x,
            if animate { top - theme.d(8.) } else { top },
            w,
            h,
            Some(owner),
            None,
            Some(instance.into()),
            None,
        )?;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), if animate { 0 } else { 255 }, LWA_ALPHA);
        ui::chrome(hwnd, true);
        super::effects::flush();
        PANEL.with(|p| {
            *p.borrow_mut() = Some(Panel {
                hwnd,
                owner,
                theme,
                view,
                hover: None,
                tracking: false,
                shown: if animate { 0. } else { 1. },
                top,
            })
        });
        SetTimer(Some(hwnd), 1, 16, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
    }
    Ok(())
}

/// Where everything goes, top to bottom, in pixels.
struct Geometry {
    callouts: i32,
    picture: RECT,
    switches: RECT,
    switch_rows: Vec<(Field, RECT)>,
    footer: RECT,
    /// The link's callout card, and its button when it has one.
    link: Option<(RECT, Option<RECT>)>,
    height: i32,
}
/// The link callout: its text, then its button, in an orange card (the phones' callout).
const LINK_TEXT: f64 = 40.;
fn link_card(t: &Theme, view: &View, y: i32) -> Option<(RECT, Option<RECT>)> {
    let c = view.link_callout.as_ref()?;
    let d = |n| t.d(n);
    let h = d(12.) + d(LINK_TEXT) + if c.button.is_some() { d(36.) } else { 0 };
    let card = ui::rect(d(16.), y, d(WIDTH) - d(32.), h);
    let button = c.button.as_ref().map(|_| ui::rect(card.left + d(38.), card.top + d(8.) + d(LINK_TEXT), d(170.), d(28.)));
    Some((card, button))
}
/// The away line's height under the title, when the host counts this connection as away.
fn away_band(t: &Theme, view: &View) -> i32 {
    if view.away_line.is_some() { t.d(20.) } else { 0 }
}
fn footer_height(t: &Theme, view: &View, base: f64) -> i32 {
    t.d(base) + if view.away_note.is_some() { t.d(70.) } else { 0 }
}
fn switches(view: &View) -> Vec<(Field, &Switch)> {
    let mut rows = vec![(Field::PrioritizeSpeed, &view.prioritize_speed)];
    if let Some(s) = &view.virtual_display {
        rows.push((Field::VirtualDisplay, s));
    }
    if let Some(s) = &view.send_audio {
        rows.push((Field::SendAudio, s));
    }
    rows
}
fn geometry(t: &Theme, view: &View) -> Geometry {
    let d = |n| t.d(n);
    let w = d(WIDTH);
    let mut y = d(72.) + away_band(t, view);
    let callouts = y;
    y += view.callouts.len() as i32 * (d(CALLOUT) + d(8.));
    let link = if view.phase == Phase::Ready { link_card(t, view, y) } else { None };
    if let Some((card, _)) = link {
        y = card.bottom + d(8.);
    }
    if view.phase != Phase::Ready {
        let picture = ui::rect(d(16.), y, w - d(32.), d(96.));
        let footer = ui::rect(d(20.), picture.bottom + d(12.), w - d(40.), d(36.));
        return Geometry { callouts, picture, switches: picture, switch_rows: vec![], footer, link, height: footer.bottom + d(16.) };
    }
    let picture = ui::rect(d(16.), y, w - d(32.), d(ROW) * 3);
    y = picture.bottom + d(12.);
    let rows = switches(view);
    let card = ui::rect(d(16.), y, w - d(32.), d(SWITCH_ROW) * rows.len() as i32);
    let switch_rows = rows
        .iter()
        .enumerate()
        .map(|(i, (f, _))| (*f, ui::rect(card.left, card.top + i as i32 * d(SWITCH_ROW), card.right - card.left, d(SWITCH_ROW))))
        .collect();
    let footer = ui::rect(d(20.), card.bottom + d(12.), w - d(40.), footer_height(t, view, 48.));
    Geometry { callouts, picture, switches: card, switch_rows, footer, link, height: footer.bottom + d(16.) }
}
fn size(t: &Theme, view: &View) -> (i32, i32) {
    (t.d(WIDTH), geometry(t, view).height)
}
/// The three picture rows' controls: Quality's menu button and the two segmented controls.
fn controls(t: &Theme, view: &View, g: &Geometry) -> Vec<(RECT, Target)> {
    let d = |n| t.d(n);
    let row = |i: i32| g.picture.top + i * d(ROW);
    let right = g.picture.right - d(12.);
    let mut out = vec![(ui::rect(right - d(156.), row(0) + d(10.), d(156.), d(32.)), Target::Quality)];
    for (k, i, count, each) in [(0, 1, view.scales.len(), 72.), (1, 2, view.rates.len(), 60.)] {
        let width = d(each) * count as i32;
        for j in 0..count {
            let r = ui::rect(right - width + d(each) * j as i32, row(i) + d(10.), d(each), d(32.));
            out.push((r, if k == 0 { Target::Scale(j) } else { Target::Rate(j) }));
        }
    }
    out
}
fn switch_rect(t: &Theme, row: RECT) -> RECT {
    ui::rect(row.right - t.d(12.) - t.d(44.), row.top + t.d(14.), t.d(44.), t.d(22.))
}

impl Panel {
    fn size(&self) -> (i32, i32) {
        size(&self.theme, &self.view)
    }
    fn hit(&self, x: i32, y: i32) -> Option<Target> {
        let inside = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if self.view.phase != Phase::Ready {
            return None;
        }
        let g = geometry(&self.theme, &self.view);
        if let Some((_, t)) = controls(&self.theme, &self.view, &g).into_iter().find(|(r, _)| inside(r)) {
            return Some(t);
        }
        if let Some((_, Some(button))) = g.link
            && inside(&button)
        {
            return Some(Target::Suggest);
        }
        // A whole switch row toggles, as Windows Settings' rows do.
        let rows = switches(&self.view);
        g.switch_rows
            .iter()
            .zip(rows)
            .find(|((_, r), (_, s))| inside(r) && s.enabled)
            .map(|((f, _), _)| Target::Switch(*f))
    }
    fn tick(&mut self) {
        if !self.view.pending.is_empty() {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        if self.shown >= 1. {
            return;
        }
        self.shown = (self.shown + 16. / 200.).min(1.);
        let e = ease_out(self.shown);
        unsafe {
            let _ = SetLayeredWindowAttributes(self.hwnd, COLORREF(0), (e * 255.) as u8, LWA_ALPHA);
            let mut r = RECT::default();
            let _ = GetWindowRect(self.hwnd, &mut r);
            let y = self.top - ((1. - e) * self.theme.d(8.) as f64) as i32;
            let _ = SetWindowPos(self.hwnd, None, r.left, y, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

fn pick(owner: HWND, field: Field, value: Value1) {
    unsafe {
        let _ = PostMessageW(Some(owner), PICK, WPARAM(field.index()), LPARAM(value.encode(field) as isize));
    }
}
/// What a click on `target` picks; Quality opens its menu first.
fn run(hwnd: HWND, owner: HWND, theme: &Theme, v: &View, target: Target) {
    match target {
        Target::Scale(i) => {
            if let Some((_, s)) = v.scales.get(i) {
                pick(owner, Field::CaptureScale, Value1::Number(*s));
            }
        }
        Target::Rate(i) => {
            if let Some(r) = v.rates.get(i) {
                pick(owner, Field::MaxFps, Value1::Number(*r as f64));
            }
        }
        Target::Switch(f) => {
            if let Some((_, s)) = switches(v).into_iter().find(|(g, _)| *g == f) {
                pick(owner, f, Value1::Switch(!s.on));
            }
        }
        // The suggestion as the phones send it: the quality, and the resolution if it changes.
        Target::Suggest => {
            if let Some((_, bitrate, scale)) = v.link_callout.as_ref().and_then(|c| c.button.clone()) {
                pick(owner, Field::Bitrate, Value1::Number(bitrate as f64));
                if let Some(scale) = scale {
                    pick(owner, Field::CaptureScale, Value1::Number(scale));
                }
            }
        }
        Target::Quality => unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            for (i, (bitrate, label)) in v.qualities.iter().enumerate() {
                let flags = if *bitrate == v.bitrate { MF_STRING | MF_CHECKED } else { MF_STRING };
                let text: Vec<u16> = label.encode_utf16().chain([0]).collect();
                let _ = AppendMenuW(menu, flags, i + 1, PCWSTR(text.as_ptr()));
            }
            let g = geometry(theme, v);
            let button = controls(theme, v, &g)[0].0;
            let mut at = POINT { x: button.left, y: button.bottom + theme.d(4.) };
            let _ = ClientToScreen(hwnd, &mut at);
            let chosen = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN, at.x, at.y, None, hwnd, None);
            let _ = DestroyMenu(menu);
            if chosen.0 > 0
                && let Some((bitrate, _)) = v.qualities.get(chosen.0 as usize - 1)
            {
                pick(owner, Field::Bitrate, Value1::Number(*bitrate as f64));
            }
        },
    }
}
/// Draws `view` as the panel shows it, `hover` lit.
fn paint(t: &Theme, view: &View, hover: Option<Target>, dc: HDC) {
    let p = t.palette;
    let d = |n| t.d(n);
    let (w, h) = size(t, view);
    let g = geometry(t, view);
    let ink = ui::rgb(0x16181c);
    ui::fill(dc, ui::rect(0, 0, w, h), p.bg);
    // Header: the title, then what streams now.
    t.icon(dc, "\u{e9e9}", ui::rect(d(16.), d(18.), d(22.), d(24.)), 16., p.accent);
    t.text(dc, "Stream settings", ui::rect(d(46.), d(16.), w - d(62.), d(26.)), 16., 700, p.text, DT_SINGLELINE | DT_VCENTER);
    let sub = match (&view.running, view.phase.clone()) {
        (Some(r), Phase::Ready) => format!("{} · {r}", view.host_name),
        _ => view.host_name.clone(),
    };
    t.text(dc, &sub, ui::rect(d(46.), d(42.), w - d(62.), d(18.)), 12., 400, p.muted, DT_SINGLELINE | DT_END_ELLIPSIS);
    // Away from home: the quality the host streams at for this connection, under the title (a globe).
    if let Some(line) = &view.away_line {
        t.icon(dc, "\u{e774}", ui::rect(d(46.), d(62.), d(16.), d(18.)), 11., p.accent);
        t.text(dc, line, ui::rect(d(66.), d(62.), w - d(82.), d(18.)), 12., 400, p.muted, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    }
    // Callouts: the encoder busy, a refused change.
    for (i, text) in view.callouts.iter().enumerate() {
        let r = ui::rect(d(16.), g.callouts + i as i32 * (d(CALLOUT) + d(8.)), w - d(32.), d(CALLOUT));
        ui::rounded(dc, r, d(8.), d(1.), ui::mix(p.card, p.warn, 0.12), ui::mix(p.stroke, p.warn, 0.4));
        t.icon(dc, "\u{e7ba}", ui::rect(r.left + d(10.), r.top, d(20.), r.bottom - r.top), 14., p.warn);
        t.text(dc, text, ui::rect(r.left + d(38.), r.top + d(8.), r.right - r.left - d(48.), r.bottom - r.top - d(12.)), 12., 400, p.text, DT_WORDBREAK | DT_END_ELLIPSIS);
    }
    // The link can't keep up: what the host says, and its suggestion as a button.
    if let (Some((card, button)), Some(c)) = (g.link, &view.link_callout) {
        ui::rounded(dc, card, d(8.), d(1.), ui::mix(p.card, p.warn, 0.12), ui::mix(p.stroke, p.warn, 0.4));
        t.icon(dc, "\u{e7ba}", ui::rect(card.left + d(10.), card.top + d(8.), d(20.), d(LINK_TEXT)), 14., p.warn);
        t.text(dc, &c.text, ui::rect(card.left + d(38.), card.top + d(10.), card.right - card.left - d(48.), d(LINK_TEXT)), 12., 400, p.text, DT_WORDBREAK | DT_END_ELLIPSIS);
        if let (Some(b), Some((title, _, _))) = (button, &c.button) {
            let hot = hover == Some(Target::Suggest);
            let fill = if hot { ui::mix(p.accent, p.text, 0.15) } else { p.accent };
            ui::rounded(dc, b, d(5.), 0, fill, fill);
            t.text(dc, title, b, 12., 600, ink, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
        }
    }
    if view.phase != Phase::Ready {
        let card = g.picture;
        ui::rounded(dc, card, d(10.), d(1.), p.card, p.stroke);
        let text = if view.phase == Phase::Loading {
            ui::spinner(dc, ui::rect(card.left + d(20.), card.top + d(38.), d(20.), d(20.)), p.accent);
            format!("Getting settings from {}…", view.host_name)
        } else {
            t.icon(dc, "\u{e946}", ui::rect(card.left + d(20.), card.top + d(36.), d(20.), d(24.)), 16., p.muted);
            format!("{} doesn’t take settings from here. Change them on {} itself.", view.host_name, view.host_name)
        };
        t.text(dc, &text, ui::rect(card.left + d(52.), card.top + d(28.), card.right - card.left - d(68.), d(44.)), 13., 400, p.text, DT_WORDBREAK | DT_VCENTER);
        return;
    }
    // Picture: Quality, Resolution, Frame rate.
    ui::rounded(dc, g.picture, d(10.), d(1.), p.card, p.stroke);
    let labels = [("Quality", Field::Bitrate), ("Resolution", Field::CaptureScale), ("Frame rate", Field::MaxFps)];
    for (i, (label, field)) in labels.iter().enumerate() {
        let top = g.picture.top + i as i32 * d(ROW);
        if i > 0 {
            ui::fill(dc, ui::rect(g.picture.left + d(16.), top, g.picture.right - g.picture.left - d(32.), d(1.)), p.stroke);
        }
        t.text(dc, label, ui::rect(g.picture.left + d(16.), top, d(110.), d(ROW)), 14., 400, p.text, DT_SINGLELINE | DT_VCENTER);
        if view.pending.contains(field) {
            ui::spinner(dc, ui::rect(g.picture.left + d(104.), top + d(18.), d(16.), d(16.)), p.accent);
        }
    }
    let controls = controls(t, view, &g);
    let (quality, _) = controls[0];
    let hot = hover == Some(Target::Quality);
    ui::rounded(dc, quality, d(5.), d(1.), if hot { ui::mix(p.band, p.text, 0.08) } else { p.band }, p.stroke);
    t.text(dc, &view.quality, ui::rect(quality.left + d(12.), quality.top, quality.right - quality.left - d(40.), quality.bottom - quality.top), 13., 600, p.text, DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS);
    t.icon(dc, "\u{e70d}", ui::rect(quality.right - d(30.), quality.top, d(22.), quality.bottom - quality.top), 11., p.muted);
    for group in [true, false] {
        let segs: Vec<(RECT, usize)> = controls
            .iter()
            .filter_map(|(r, tg)| match (tg, group) {
                (Target::Scale(i), true) | (Target::Rate(i), false) => Some((*r, *i)),
                _ => None,
            })
            .collect();
        let (Some(first), Some(last)) = (segs.first(), segs.last()) else { continue };
        let band = ui::rect(first.0.left, first.0.top, last.0.right - first.0.left, first.0.bottom - first.0.top);
        ui::rounded(dc, band, d(6.), d(1.), p.band, p.stroke);
        let selected = if group { view.scale_index } else { view.rate_index };
        for (r, i) in segs {
            let label = if group { view.scales[i].0.clone() } else { format!("{} fps", view.rates[i]) };
            let on = i == selected;
            let hot = hover == Some(if group { Target::Scale(i) } else { Target::Rate(i) });
            if on {
                let pill = ui::rect(r.left + d(3.), r.top + d(3.), r.right - r.left - d(6.), r.bottom - r.top - d(6.));
                ui::rounded(dc, pill, d(4.), 0, p.accent, p.accent);
            } else if hot {
                let pill = ui::rect(r.left + d(3.), r.top + d(3.), r.right - r.left - d(6.), r.bottom - r.top - d(6.));
                let fill = ui::mix(p.band, p.text, 0.08);
                ui::rounded(dc, pill, d(4.), 0, fill, fill);
            }
            t.text(dc, &label, r, 13., if on { 600 } else { 400 }, if on { ink } else { p.text }, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
    }
    // Switches: encoding speed, virtual display, sound.
    ui::rounded(dc, g.switches, d(10.), d(1.), p.card, p.stroke);
    let names = |f| match f {
        Field::PrioritizeSpeed => "Prioritize encoding speed",
        Field::VirtualDisplay => "Virtual display",
        _ => "Send audio",
    };
    for (i, ((field, row), (_, s))) in g.switch_rows.iter().zip(switches(view)).enumerate() {
        if i > 0 {
            ui::fill(dc, ui::rect(row.left + d(16.), row.top, row.right - row.left - d(32.), d(1.)), p.stroke);
        }
        let hot = hover == Some(Target::Switch(*field));
        if hot {
            let wash = ui::mix(p.card, p.text, 0.04);
            ui::rounded(dc, ui::rect(row.left + d(4.), row.top + d(4.), row.right - row.left - d(8.), row.bottom - row.top - d(8.)), d(6.), 0, wash, wash);
        }
        let text = if s.enabled { p.text } else { p.muted };
        let name = names(*field);
        let mut x = row.left + d(16.);
        t.text(dc, name, ui::rect(x, row.top + d(10.), d(220.), d(22.)), 14., 400, text, DT_SINGLELINE | DT_VCENTER);
        if *field == Field::SendAudio {
            // "Beta", a tag after the name.
            x += d(82.);
            let tag = ui::rect(x, row.top + d(13.), d(38.), d(17.));
            ui::rounded(dc, tag, d(4.), 0, ui::mix(p.card, p.accent, 0.22), ui::mix(p.card, p.accent, 0.22));
            t.text(dc, "Beta", tag, 10., 600, p.accent, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
        let caption = ui::rect(row.left + d(16.), row.top + d(32.), row.right - row.left - d(92.), d(44.));
        t.text(dc, &s.caption, caption, 11., 400, if s.warning { p.warn } else { p.muted }, DT_WORDBREAK | DT_END_ELLIPSIS);
        let c = switch_rect(t, *row);
        if s.pending {
            ui::spinner(dc, ui::rect(c.left - d(26.), c.top + d(3.), d(16.), d(16.)), p.accent);
        }
        // Win11 switch, as the app's own Settings draws it.
        let track = if !s.enabled { p.band } else if s.on { p.accent } else { p.card };
        let edge = if !s.enabled { p.stroke } else if s.on { p.accent } else { ui::mix(p.card, p.text, 0.55) };
        ui::rounded(dc, c, c.bottom - c.top, d(1.), track, edge);
        let size = if s.on { d(14.) } else { d(12.) };
        let x = if s.on { c.right - d(5.) - size } else { c.left + d(5.) };
        let y = c.top + (c.bottom - c.top - size) / 2;
        let dot = if s.on { ink } else if s.enabled { ui::mix(p.card, p.text, 0.7) } else { p.stroke };
        ui::rounded(dc, ui::rect(x, y, size, size), size, 0, dot, dot);
    }
    let mut footer = view.footer.clone();
    if let Some(note) = &view.away_note {
        footer.push_str("\n\n");
        footer.push_str(note);
    }
    t.text(dc, &footer, g.footer, 11., 400, p.muted, DT_WORDBREAK);
}

/// The panel drawn off screen into an RGBA picture, for evidence and previews: no window, no desktop.
pub fn render(view: &View, dpi: u32) -> Result<image::RgbaImage> {
    let theme = Theme::new(true, dpi);
    let (w, h) = size(&theme, view);
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let previous = SelectObject(memory, bitmap.into());
        paint(&theme, view, None, memory);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bgra = vec![0u8; (w * h * 4) as usize];
        SelectObject(memory, previous);
        GetDIBits(memory, bitmap, 0, h as u32, Some(bgra.as_mut_ptr().cast()), &mut info, DIB_RGB_COLORS);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        image::RgbaImage::from_raw(w as u32, h as u32, bgra).ok_or_else(|| anyhow::anyhow!("panel picture"))
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let point = || (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => unsafe {
            let painted = ui::Paint::begin(hwnd);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let memory = CreateCompatibleDC(Some(painted.dc));
            let bitmap = CreateCompatibleBitmap(painted.dc, r.right.max(1), r.bottom.max(1));
            let previous = SelectObject(memory, bitmap.into());
            if with(|p| paint(&p.theme, &p.view, p.hover, memory)).is_some() {
                let _ = BitBlt(painted.dc, 0, 0, r.right, r.bottom, Some(memory), 0, 0, SRCCOPY);
            }
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            return LRESULT(0);
        },
        // Losing focus closes it, except to its own Quality menu.
        WM_ACTIVATE if (w.0 & 0xffff) as u32 == WA_INACTIVE => unsafe {
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        },
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|p| {
                let hover = p.hit(x, y);
                if hover != p.hover {
                    p.hover = hover;
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                if !p.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    p.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|p| {
                p.tracking = false;
                if p.hover.take().is_some() {
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            // The menu runs its own loop: take what it needs out of the borrow first.
            let target = with(|p| p.hit(x, y)).flatten();
            if let Some(target) = target {
                if let Some((owner, dpi, view)) = with(|p| (p.owner, p.theme.dpi, p.view.clone())) {
                    run(hwnd, owner, &Theme::new(true, dpi), &view, target);
                }
            }
            return LRESULT(0);
        }
        WM_KEYDOWN if VIRTUAL_KEY(w.0 as u16) == VK_ESCAPE => unsafe {
            // Focus back to the stream, so its keys go to the host again.
            if let Some(owner) = with(|p| p.owner) {
                let _ = SetForegroundWindow(owner);
            }
            let _ = DestroyWindow(hwnd);
            return LRESULT(0);
        },
        WM_TIMER => {
            with(|p| p.tick());
            return LRESULT(0);
        }
        WM_DESTROY => {
            let owner = with(|p| p.owner);
            PANEL.with(|p| p.borrow_mut().take());
            LAST_CLOSED.with(|c| *c.borrow_mut() = Some(Instant::now()));
            if let Some(owner) = owner {
                unsafe {
                    let _ = PostMessageW(Some(owner), PICK, WPARAM(CLOSED), LPARAM(0));
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}
