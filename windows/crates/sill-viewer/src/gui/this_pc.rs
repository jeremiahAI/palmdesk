//! This PC and Activity: the two pages beside Devices. This PC shows whether
//! the host is running, what the installer set up, and where devices can reach
//! this PC. The host binary supplies those facts; the window only draws them.
use super::*;
use crate::design::{Page, ease_out};
use std::sync::OnceLock;
use windows::Win32::UI::Shell::ShellExecuteW;

pub struct Check {
    pub title: &'static str,
    pub detail: &'static str,
    pub ok: bool,
}
#[derive(Default)]
pub struct Status {
    pub name: String,
    pub addresses: Vec<String>,
    /// The port the host listens on (0: not known, shown as the default).
    pub port: u16,
    pub checks: Vec<Check>,
    /// Where the host keeps its logs.
    pub folder: Option<std::path::PathBuf>,
    /// What happened, newest first.
    pub activity: Vec<Event>,
}
/// One line on the Activity page.
pub struct Event {
    /// Seconds since 1970.
    pub at: u64,
    /// "files", "connections" or "pairing".
    pub kind: String,
    pub title: String,
    pub detail: String,
    pub ok: bool,
    /// From this PC to a device.
    pub outgoing: bool,
}
static PROVIDER: OnceLock<fn() -> Status> = OnceLock::new();
/// Set once by the host binary, before the window opens.
pub fn provide(status: fn() -> Status) {
    let _ = PROVIDER.set(status);
}
pub(super) fn status() -> Status {
    PROVIDER.get().map(|f| f()).unwrap_or_default()
}
/// The host's hidden tray window, when Sill is hosting in this session.
pub(super) fn tray() -> Option<HWND> {
    unsafe { FindWindowW(w!("PalmdeskTray"), PCWSTR::null()) }
        .ok()
        .filter(|h| !h.is_invalid())
}
const CHIPS: [(&str, f64); 5] = [("All", 64.), ("Connections", 120.), ("Pairing", 88.), ("Files", 72.), ("Errors", 80.)];
/// The Activity list: where it starts, and each line's height.
const LIST_TOP: f64 = 136.;
const LINE: f64 = 64.;

/// "Just now", "5 min ago", "3 h ago", "Yesterday", "4 days ago".
fn ago(at: u64, now: u64) -> String {
    match now.saturating_sub(at) {
        0..60 => "Just now".into(),
        s @ 60..3600 => format!("{} min ago", s / 60),
        s @ 3600..86_400 => format!("{} h ago", s / 3600),
        86_400..172_800 => "Yesterday".into(),
        s => format!("{} days ago", s / 86_400),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Target {
    Pair,
    Copy(usize),
    Chip(usize),
    Logs,
}

impl App {
    /// The Activity lines the chosen chip lets through.
    fn shown(&self) -> Vec<&Event> {
        let Some(pc) = &self.pc else { return vec![] };
        pc.activity
            .iter()
            .filter(|e| match self.chip {
                1 => e.kind == "connections",
                2 => e.kind == "pairing",
                3 => e.kind == "files",
                4 => !e.ok,
                _ => true,
            })
            .collect()
    }
    /// Values in "Reachable at": (label, value).
    fn reachable(&self) -> Vec<(&'static str, String)> {
        let Some(pc) = &self.pc else { return vec![] };
        let mut rows = vec![("Name", pc.name.clone())];
        rows.extend(pc.addresses.iter().map(|a| ("Address", a.clone())));
        rows.push(("Port", if pc.port == 0 { 7455 } else { pc.port }.to_string()));
        rows
    }
    /// This PC's cards: hero, then Ready and Reachable side by side when there is room.
    fn pc_cards(&self, r: &RECT) -> (RECT, RECT, RECT) {
        let d = |n| self.theme.d(n);
        let (left, right) = self.content(r);
        let (x, w) = (left + d(32.), right - left - d(64.));
        let hero = ui::rect(x, d(84.), w, d(112.));
        let checks = self.pc.as_ref().map_or(0, |pc| pc.checks.len()) as i32;
        let ready_h = d(56.) + checks * d(56.) + d(8.);
        let reach_h = d(56.) + self.reachable().len() as i32 * d(56.) + d(8.);
        let top = hero.bottom + d(16.);
        if w >= d(720.) {
            let half = (w - d(16.)) / 2;
            (
                hero,
                ui::rect(x, top, half, ready_h),
                ui::rect(x + half + d(16.), top, w - half - d(16.), reach_h),
            )
        } else {
            (
                hero,
                ui::rect(x, top, w, ready_h),
                ui::rect(x, top + ready_h + d(16.), w, reach_h),
            )
        }
    }
    /// Everything clickable on the current page, in the window's coordinates.
    pub(super) fn page_targets(&self, r: &RECT) -> Vec<(RECT, Target)> {
        let d = |n| self.theme.d(n);
        match self.page {
            Page::ThisPc => {
                let (hero, _, reach) = self.pc_cards(r);
                let mut targets = vec![];
                if self.hosting {
                    targets.push((
                        ui::rect(hero.right - d(176.), hero.top + d(38.), d(152.), d(36.)),
                        Target::Pair,
                    ));
                }
                for i in 0..self.reachable().len() {
                    targets.push((
                        ui::rect(reach.left + d(8.), reach.top + d(52.) + i as i32 * d(56.), reach.right - reach.left - d(16.), d(52.)),
                        Target::Copy(i),
                    ));
                }
                targets
            }
            Page::Activity => {
                let (left, right) = self.content(r);
                let mut x = left + d(32.);
                let mut targets: Vec<_> = CHIPS
                    .iter()
                    .enumerate()
                    .map(|(i, (_, w))| {
                        let chip = ui::rect(x, d(84.), d(*w), d(32.));
                        x += d(*w) + d(8.);
                        (chip, Target::Chip(i))
                    })
                    .collect();
                if self.pc.as_ref().is_some_and(|pc| pc.folder.is_some()) {
                    // Under the empty state; beside the chips once there is a list.
                    let logs = if self.shown().is_empty() {
                        let y = (r.bottom / 2 - d(20.)).max(d(160.)) + d(124.);
                        ui::rect((left + right) / 2 - d(88.), y, d(176.), d(36.))
                    } else {
                        ui::rect(right - d(32.) - d(176.), d(82.), d(176.), d(36.))
                    };
                    targets.push((logs, Target::Logs));
                }
                targets
            }
            Page::Devices => vec![],
        }
    }
    pub(super) fn page_target_at(&self, x: i32, y: i32) -> Option<Target> {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        self.page_targets(&r)
            .into_iter()
            .find(|(t, _)| x >= t.left && x < t.right && y >= t.top && y < t.bottom)
            .map(|(_, target)| target)
    }
    /// Reads the host's facts again; called when This PC or Activity opens.
    pub(super) fn refresh_pc(&mut self) {
        self.hosting = tray().is_some();
        self.pc = Some(status());
    }
    pub(super) fn page_click(&mut self, target: Target) -> Result<()> {
        match target {
            Target::Pair => unsafe {
                let tray = tray().context("Palmdesk isn't hosting on this PC")?;
                let message = RegisterWindowMessageW(w!("PalmdeskOpenSettings"));
                let _ = AllowSetForegroundWindow(ASFW_ANY);
                PostMessageW(Some(tray), message, WPARAM(crate::design::OPEN_PAIRING), LPARAM(0))?;
            },
            Target::Copy(i) => {
                if let Some((_, value)) = self.reachable().get(i) {
                    super::pairing::copy(self.hwnd, value)?;
                    self.copied = Some((i, Instant::now()));
                }
            }
            Target::Chip(i) => self.chip = i,
            Target::Logs => {
                if let Some(folder) = self.pc.as_ref().and_then(|pc| pc.folder.clone()) {
                    let path = wide(&folder.to_string_lossy());
                    unsafe {
                        ShellExecuteW(None, w!("open"), PCWSTR(path.as_ptr()), None, None, SW_SHOWNORMAL);
                    }
                }
            }
        }
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        Ok(())
    }
    /// Per-tick motion for these pages: the chip highlight and the copy check.
    pub(super) fn page_tick(&mut self) -> bool {
        let mut moved = false;
        let goal = self.chip as f64;
        if self.chip_x != goal {
            self.chip_x = if ui::animations() { self.chip_x + (goal - self.chip_x) * 0.35 } else { goal };
            if (self.chip_x - goal).abs() < 0.01 {
                self.chip_x = goal;
            }
            moved = true;
        }
        if self.copied.is_some_and(|(_, at)| at.elapsed() > Duration::from_millis(1500)) {
            self.copied = None;
            moved = true;
        }
        moved
    }

    pub(super) fn paint_page(&self, dc: HDC, r: RECT) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let (left, right) = self.content(&r);
        let reveal = ease_out(self.page_anim);
        let rise = ((1. - reveal) * d(12.) as f64) as i32;
        let fade = |c| ui::mix(p.bg, c, reveal);
        t.text(
            dc,
            self.page.title(),
            ui::rect(left + d(32.), d(24.) + rise, right - left - d(64.), d(36.)),
            26.,
            700,
            fade(p.text),
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        let targets = self.page_targets(&r);
        let target = |want: Target| targets.iter().find(|(_, t)| *t == want).map(|(r, _)| *r);
        let shift = |mut r: RECT, by: i32| {
            r.top += by;
            r.bottom += by;
            r
        };
        match self.page {
            Page::ThisPc => self.paint_this_pc(dc, &r, rise, reveal, &target, &shift),
            Page::Activity => {
                // Filter chips; the highlight slides between them.
                let chips: Vec<RECT> = (0..CHIPS.len()).filter_map(|i| target(Target::Chip(i))).collect();
                for (i, chip) in chips.iter().enumerate() {
                    let c = shift(*chip, rise);
                    let hot = self.page_hover == Some(Target::Chip(i));
                    let fill = if hot { ui::mix(p.bg, p.text, 0.08) } else { p.card };
                    ui::rounded(dc, c, c.bottom - c.top, d(1.), fade(fill), fade(p.stroke));
                }
                if let (Some(a), Some(b)) = (
                    chips.get(self.chip_x.floor() as usize),
                    chips.get((self.chip_x.ceil() as usize).min(chips.len() - 1)),
                ) {
                    let f = self.chip_x.fract();
                    let lerp = |x: i32, y: i32| x + ((y - x) as f64 * f) as i32;
                    let pill = shift(ui::rect(lerp(a.left, b.left), a.top, lerp(a.right - a.left, b.right - b.left), a.bottom - a.top), rise);
                    let wash = ui::mix(p.bg, p.accent, if t.dark { 0.3 } else { 0.18 });
                    ui::rounded(dc, pill, pill.bottom - pill.top, d(1.), fade(wash), fade(p.accent));
                }
                for (i, chip) in chips.iter().enumerate() {
                    let on = 1. - (self.chip_x - i as f64).abs().min(1.);
                    t.text(
                        dc,
                        CHIPS[i].0,
                        shift(*chip, rise),
                        13.,
                        if i == self.chip { 600 } else { 400 },
                        fade(ui::mix(p.text, p.accent, on * 0.6)),
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                }
                let shown = self.shown();
                if !shown.is_empty() {
                    self.paint_activity(dc, &r, &shown, rise);
                    if let Some(logs) = target(Target::Logs) {
                        self.paint_button(dc, shift(logs, rise), "\u{e838}", "Open log folder", Target::Logs, reveal);
                    }
                    return;
                }
                // Empty state, in the chosen chip's words.
                let (empty, hint) = match self.chip {
                    1 => ("No connections yet", "Devices that connect to this PC will be listed here"),
                    2 => ("No pairing yet", "Devices you pair with this PC will be listed here"),
                    3 => ("No files yet", "Files sent between this PC and your devices will be listed here"),
                    4 => ("No problems", "Anything that goes wrong will be listed here"),
                    _ => ("Nothing here yet", "Files, connections and pairing will be listed here"),
                };
                let y = (r.bottom / 2 - d(20.)).max(d(160.)) + rise;
                let hue = p.hue(2);
                let tile = ui::rect((left + right) / 2 - d(32.), y - d(40.), d(64.), d(64.));
                let wash = ui::mix(p.bg, hue, if t.dark { 0.26 } else { 0.16 });
                ui::rounded(dc, tile, d(16.), 0, fade(wash), fade(wash));
                t.icon(dc, Page::Activity.glyph(), tile, 28., fade(hue));
                t.text(dc, empty, ui::rect(left, y + d(40.), right - left, d(26.)), 17., 600, fade(p.text), DT_CENTER | DT_SINGLELINE);
                t.text(
                    dc,
                    hint,
                    ui::rect(left, y + d(70.), right - left, d(22.)),
                    13.,
                    400,
                    fade(p.muted),
                    DT_CENTER | DT_SINGLELINE,
                );
                if let Some(logs) = target(Target::Logs) {
                    self.paint_button(dc, shift(logs, rise), "\u{e838}", "Open log folder", Target::Logs, reveal);
                }
            }
            Page::Devices => {}
        }
    }
    /// One card of lines, newest first: a tile for the direction (or a warning), the title, the
    /// detail muted beneath, and when on the right. Lines rise in one after another.
    fn paint_activity(&self, dc: HDC, r: &RECT, shown: &[&Event], rise: i32) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let (left, right) = self.content(r);
        let (x, w) = (left + d(32.), right - left - d(64.));
        let room = ((r.bottom - d(LIST_TOP) - d(24.) - d(8.)) / d(LINE)).max(1) as usize;
        let lines = &shown[..shown.len().min(room)];
        let card = ui::rect(x, d(LIST_TOP) + rise, w, lines.len() as i32 * d(LINE) + d(8.));
        let fade = |c| ui::mix(p.bg, c, ease_out(self.page_anim));
        ui::rounded(dc, card, d(10.), d(1.), fade(p.card), fade(p.stroke));
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        for (i, e) in lines.iter().enumerate() {
            // Up to eight lines stagger by 30 ms at the window's 25 ms tick.
            let beat = ease_out((self.page_anim * 1.25 - 0.04 * i.min(8) as f64).clamp(0., 1.));
            let fade = |c| ui::mix(p.bg, c, beat);
            let y = card.top + d(4.) + i as i32 * d(LINE) + ((1. - beat) * d(8.) as f64) as i32;
            if i > 0 {
                ui::fill(dc, ui::rect(card.left + d(68.), y, card.right - card.left - d(88.), d(1.)), fade(p.stroke));
            }
            let tone = if e.ok { p.accent } else { p.warn };
            let glyph = match (e.ok, e.outgoing) {
                (false, _) => "\u{e7ba}",
                (true, true) => "\u{e898}",
                (true, false) => "\u{e896}",
            };
            let tile = ui::rect(card.left + d(20.), y + d(14.), d(36.), d(36.));
            let wash = ui::mix(p.card, tone, if t.dark { 0.22 } else { 0.14 });
            ui::rounded(dc, tile, d(10.), 0, fade(wash), fade(wash));
            t.icon(dc, glyph, tile, 15., fade(tone));
            let when = ago(e.at, now);
            let text = ui::rect(tile.right + d(14.), y, card.right - tile.right - d(14.) - d(120.), d(LINE));
            t.text(dc, &e.title, ui::rect(text.left, y + d(12.), text.right - text.left, d(22.)), 14., 600, fade(p.text), DT_SINGLELINE | DT_END_ELLIPSIS);
            t.text(dc, &e.detail, ui::rect(text.left, y + d(34.), text.right - text.left, d(20.)), 12., 400, fade(p.muted), DT_SINGLELINE | DT_END_ELLIPSIS);
            t.text(dc, &when, ui::rect(card.right - d(120.), y, d(100.), d(LINE)), 12., 400, fade(p.muted), DT_RIGHT | DT_VCENTER | DT_SINGLELINE);
        }
    }
    fn paint_button(&self, dc: HDC, b: RECT, glyph: &str, label: &str, target: Target, reveal: f64) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let hot = self.page_hover == Some(target);
        let fill = if hot { ui::mix(p.card, p.accent, 0.16) } else { p.band };
        ui::rounded(dc, b, d(6.), d(1.), ui::mix(p.bg, fill, reveal), ui::mix(p.bg, p.stroke, reveal));
        t.icon(dc, glyph, ui::rect(b.left + d(12.), b.top, d(20.), b.bottom - b.top), 14., ui::mix(p.bg, p.accent, reveal));
        t.text(
            dc,
            label,
            ui::rect(b.left + d(38.), b.top, b.right - b.left - d(46.), b.bottom - b.top),
            13.,
            500,
            ui::mix(p.bg, p.text, reveal),
            DT_VCENTER | DT_SINGLELINE,
        );
    }
    fn paint_this_pc(
        &self,
        dc: HDC,
        r: &RECT,
        rise: i32,
        reveal: f64,
        target: &dyn Fn(Target) -> Option<RECT>,
        shift: &dyn Fn(RECT, i32) -> RECT,
    ) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let fade = |c| ui::mix(p.bg, c, reveal);
        let (hero, ready, reach) = self.pc_cards(r);
        // Hero: green while hosting, red when the host is not running.
        let tone = if self.hosting { p.ok } else { p.error };
        let hero = shift(hero, rise);
        let band = ui::mix(p.card, tone, if t.dark { 0.14 } else { 0.08 });
        ui::rounded(dc, hero, d(10.), d(1.), fade(band), fade(ui::mix(p.stroke, tone, 0.35)));
        let tile = ui::rect(hero.left + d(24.), hero.top + d(24.), d(64.), d(64.));
        let wash = ui::mix(p.card, tone, if t.dark { 0.3 } else { 0.18 });
        ui::rounded(dc, tile, d(16.), 0, fade(wash), fade(wash));
        t.icon(dc, Page::ThisPc.glyph(), tile, 28., fade(tone));
        let dot = ui::rect(tile.right - d(14.), tile.bottom - d(14.), d(12.), d(12.));
        ui::rounded(dc, dot, d(12.), d(2.), fade(tone), fade(band));
        let text_right = target(Target::Pair).map_or(hero.right - d(24.), |b| b.left - d(16.));
        t.text(
            dc,
            if self.hosting { "Hosting" } else { "Not hosting" },
            ui::rect(tile.right + d(20.), hero.top + d(28.), text_right - tile.right - d(20.), d(30.)),
            20.,
            700,
            fade(p.text),
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        t.text(
            dc,
            if self.hosting { "Your devices can connect to this PC" } else { "Palmdesk isn't running on this PC, so devices can't connect" },
            ui::rect(tile.right + d(20.), hero.top + d(60.), text_right - tile.right - d(20.), d(22.)),
            13.,
            400,
            fade(p.muted),
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        if let Some(pair) = target(Target::Pair) {
            let b = shift(pair, rise);
            let hot = self.page_hover == Some(Target::Pair);
            let fill = if hot { ui::mix(p.accent, p.text, 0.12) } else { p.accent };
            ui::rounded(dc, b, d(6.), 0, fade(fill), fade(fill));
            let ink = if t.dark { ui::rgb(0x16181c) } else { ui::rgb(0xffffff) };
            t.icon(dc, "\u{e71b}", ui::rect(b.left + d(12.), b.top, d(20.), b.bottom - b.top), 14., fade(ink));
            t.text(dc, "Pair a device…", ui::rect(b.left + d(36.), b.top, b.right - b.left - d(42.), b.bottom - b.top), 13., 600, fade(ink), DT_VCENTER | DT_SINGLELINE);
        }
        // Cards rise in a beat after the hero.
        let later = ease_out((self.page_anim * 1.25 - 0.25).clamp(0., 1.));
        let rise2 = ((1. - later) * d(16.) as f64) as i32;
        let fade2 = |c| ui::mix(p.bg, c, later);
        let card = |c: RECT, title: &str| {
            let c = shift(c, rise2);
            ui::rounded(dc, c, d(10.), d(1.), fade2(p.card), fade2(p.stroke));
            t.text(dc, title, ui::rect(c.left + d(20.), c.top + d(18.), c.right - c.left - d(40.), d(24.)), 15., 600, fade2(p.text), DT_SINGLELINE);
            c
        };
        let ready = card(ready, "Ready");
        let checks = self.pc.as_ref().map_or(&[][..], |pc| &pc.checks[..]);
        let done = checks.iter().filter(|c| c.ok).count();
        if !checks.is_empty() {
            t.text(
                dc,
                &format!("{done} of {}", checks.len()),
                ui::rect(ready.left, ready.top + d(18.), ready.right - ready.left - d(20.), d(24.)),
                13.,
                600,
                fade2(if done == checks.len() { p.ok } else { p.warn }),
                DT_RIGHT | DT_SINGLELINE,
            );
        }
        for (i, check) in checks.iter().enumerate() {
            let y = ready.top + d(52.) + i as i32 * d(56.);
            let tone = if check.ok { p.ok } else { p.warn };
            let mark = ui::rect(ready.left + d(20.), y + d(10.), d(28.), d(28.));
            let wash = ui::mix(p.card, tone, if t.dark { 0.2 } else { 0.14 });
            ui::rounded(dc, mark, d(28.), 0, fade2(wash), fade2(wash));
            t.icon(dc, if check.ok { "\u{e73e}" } else { "\u{e7ba}" }, mark, 13., fade2(tone));
            t.text(dc, check.title, ui::rect(mark.right + d(14.), y + d(4.), ready.right - mark.right - d(34.), d(22.)), 14., 600, fade2(p.text), DT_SINGLELINE | DT_END_ELLIPSIS);
            t.text(dc, check.detail, ui::rect(mark.right + d(14.), y + d(26.), ready.right - mark.right - d(34.), d(20.)), 12., 400, fade2(p.muted), DT_SINGLELINE | DT_END_ELLIPSIS);
        }
        let reach_card = card(reach, "Reachable at");
        for (i, (label, value)) in self.reachable().iter().enumerate() {
            let Some(row) = target(Target::Copy(i)) else { continue };
            let row = shift(row, rise2);
            let hot = self.page_hover == Some(Target::Copy(i));
            if hot {
                let fill = ui::mix(p.card, p.text, 0.05);
                ui::rounded(dc, row, d(6.), 0, fade2(fill), fade2(fill));
            }
            t.text(dc, label, ui::rect(row.left + d(12.), row.top + d(6.), row.right - row.left - d(60.), d(18.)), 12., 400, fade2(p.muted), DT_SINGLELINE);
            t.mono(dc, value, ui::rect(row.left + d(12.), row.top + d(24.), row.right - row.left - d(60.), d(22.)), 14., fade2(p.text), 0);
            let copied = self.copied.is_some_and(|(c, _)| c == i);
            t.icon(
                dc,
                if copied { "\u{e73e}" } else { "\u{e8c8}" },
                ui::rect(row.right - d(44.), row.top, d(32.), row.bottom - row.top),
                14.,
                fade2(if copied { p.ok } else if hot { p.accent } else { p.muted }),
            );
        }
        let _ = reach_card;
    }
}
