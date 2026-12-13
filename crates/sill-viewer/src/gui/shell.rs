//! The main window's frame: the navigation pane, the device details pane and the
//! motion that ties them together. Everything here is drawn by hand into the
//! window's own double-buffered paint, so it can move at 40 fps without flicker.
use super::*;
use crate::design::{Page, Presence, ease_out};

/// Motion steps per 25 ms timer tick: 200 ms ease-out curves.
const STEP: f64 = 25. / 200.;

impl App {
    /// Pane and details widths for this client width, in pixels.
    pub(super) fn frame_widths(&self, width: i32) -> (i32, i32, bool) {
        let dips = width as f64 * 96. / self.theme.dpi.max(1) as f64;
        let shell = crate::design::shell(
            dips,
            self.page == Page::Devices && self.selected().is_some(),
            self.is_stream,
        );
        (
            self.theme.d(shell.pane),
            self.theme.d(shell.details),
            shell.rail,
        )
    }
    /// The Devices grid's horizontal span: right of the pane, left of the details.
    pub(super) fn content(&self, r: &RECT) -> (i32, i32) {
        let (pane, details, _) = self.frame_widths(r.right);
        (pane, (r.right - details).max(pane + 1))
    }
    fn pane_items(&self, r: &RECT) -> Vec<(Page, RECT)> {
        let d = |n| self.theme.d(n);
        let (pane, _, _) = self.frame_widths(r.right);
        Page::ALL
            .iter()
            .enumerate()
            .map(|(i, page)| {
                (
                    *page,
                    ui::rect(d(8.), d(76.) + i as i32 * d(44.), pane - d(16.), d(40.)),
                )
            })
            .collect()
    }
    /// The pane's footer item: Settings, which opens in the host's own window.
    fn settings_item(&self, r: &RECT) -> RECT {
        let d = |n| self.theme.d(n);
        let (pane, _, _) = self.frame_widths(r.right);
        ui::rect(d(8.), r.bottom - d(56.), pane - d(16.), d(40.))
    }
    fn settings_at(&self, x: i32, y: i32) -> bool {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        let i = self.settings_item(&r);
        x >= i.left && x < i.right && y >= i.top && y < i.bottom
    }
    fn page_at(&self, x: i32, y: i32) -> Option<Page> {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
        }
        self.pane_items(&r)
            .into_iter()
            .find(|(_, i)| x >= i.left && x < i.right && y >= i.top && y < i.bottom)
            .map(|(p, _)| p)
    }
    pub(super) fn show_page(&mut self, page: Page) -> Result<()> {
        if self.is_stream || self.page == page {
            return Ok(());
        }
        self.page = page;
        self.page_anim = 0.;
        self.layout()?;
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
        Ok(())
    }
    /// Clicks and hover on the pane, outside a stream.
    pub(super) fn pane_mouse(&mut self, msg: u32, l: LPARAM) -> Result<()> {
        let (x, y) = (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
        let hit = self.page_at(x, y);
        let gear = self.settings_at(x, y);
        match msg {
            WM_MOUSEMOVE => {
                if hit != self.pane_hover || gear != self.settings_hover {
                    self.pane_hover = hit;
                    self.settings_hover = gear;
                    self.invalidate_pane();
                }
                if !self.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        dwHoverTime: 0,
                    };
                    self.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
                }
            }
            WM_LBUTTONUP => {
                if let Some(page) = hit {
                    self.show_page(page)?;
                } else if gear {
                    open_settings()?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    pub(super) fn pane_leave(&mut self) {
        self.tracking = false;
        if self.pane_hover.take().is_some() | std::mem::take(&mut self.settings_hover) {
            self.invalidate_pane();
        }
    }
    fn invalidate_pane(&self) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut r);
            let (pane, _, _) = self.frame_widths(r.right);
            let _ = InvalidateRect(
                Some(self.hwnd),
                Some(&ui::rect(0, 0, pane, r.bottom)),
                false,
            );
        }
    }
    /// Advances every running animation one tick. Returns true while any still moves.
    pub(super) fn shell_tick(&mut self) -> Result<()> {
        let animate = ui::animations();
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
        }
        // Selection bar slides between pane items.
        if let Some((_, item)) = self
            .pane_items(&r)
            .into_iter()
            .find(|(p, _)| *p == self.page)
        {
            let goal = (item.top + (item.bottom - item.top - self.theme.d(16.)) / 2) as f64;
            let old = self.bar;
            self.bar = if animate && old >= 0. {
                old + (goal - old) * 0.35
            } else {
                goal
            };
            if (self.bar - goal).abs() < 0.5 {
                self.bar = goal;
            }
            if old != self.bar {
                self.invalidate_pane();
            }
        }
        let mut relayout = false;
        // Page content and the details pane ease in.
        for anim in [&mut self.page_anim, &mut self.details_anim] {
            if *anim < 1. {
                *anim = if animate { (*anim + STEP).min(1.) } else { 1. };
                relayout = true;
            }
        }
        if relayout {
            self.layout_details()?;
            let (pane, _, _) = self.frame_widths(r.right);
            unsafe {
                let _ = InvalidateRect(
                    Some(self.hwnd),
                    Some(&ui::rect(pane, 0, r.right - pane, r.bottom)),
                    false,
                );
            }
        }
        // New tiles fade and rise in, staggered.
        for (i, h) in self.tiles.iter().enumerate() {
            if let Some(a) = self.appear.get_mut(i)
                && *a < 1.
            {
                *a = if animate { (*a + STEP).min(1.) } else { 1. };
                unsafe {
                    let _ = InvalidateRect(Some(*h), None, false);
                }
            }
        }
        Ok(())
    }
    /// The details pane's buttons follow its slide.
    pub(super) fn layout_details(&mut self) -> Result<()> {
        if self.is_stream || self.children.len() < 7 {
            return Ok(());
        }
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
        }
        let d = |n| self.theme.d(n);
        let (_, details, _) = self.frame_widths(r.right);
        let show = details > 0 && self.page == Page::Devices;
        let x = r.right - details + self.details_offset();
        let buttons = [self.children[2], self.children[4], self.children[3]];
        let top = d(232.) + 4 * d(52.) + d(8.);
        for (i, h) in buttons.into_iter().enumerate() {
            unsafe {
                effects::move_window(
                    h,
                    x + d(24.),
                    top + i as i32 * d(44.),
                    details - d(48.),
                    d(36.),
                    true,
                )?;
                let _ = effects::show(h, if show { SW_SHOW } else { SW_HIDE });
            }
        }
        unsafe {
            effects::move_window(
                self.details_close,
                x + details - d(44.),
                d(12.),
                d(32.),
                d(32.),
                true,
            )?;
            let _ = effects::show(self.details_close, if show { SW_SHOW } else { SW_HIDE });
        }
        Ok(())
    }
    fn details_offset(&self) -> i32 {
        ((1. - ease_out(self.details_anim)) * self.theme.d(32.) as f64) as i32
    }
    /// A device's identity colour, shared by its tile and its details.
    pub(super) fn hue(&self, row: &Row) -> COLORREF {
        let key = row.id.clone().unwrap_or_else(|| row.name.clone());
        self.theme
            .palette
            .hue(crate::design::device_hue(&key, ui::HUES.len()))
    }
    pub(super) fn paint_pane(&self, dc: HDC, r: RECT) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let (pane, _, rail) = self.frame_widths(r.right);
        let bg = ui::mix(p.bg, p.accent, if t.dark { 0.06 } else { 0.05 });
        ui::fill(dc, ui::rect(0, 0, pane, r.bottom), bg);
        ui::fill(dc, ui::rect(pane - d(1.), 0, d(1.), r.bottom), p.stroke);
        // Brand: the app icon, and the name when there is room.
        let size = d(24.);
        let x = if rail { (pane - size) / 2 } else { d(20.) };
        if !self.brand.is_invalid() {
            unsafe {
                let _ = DrawIconEx(dc, x, d(24.), self.brand, size, size, 0, None, DI_NORMAL);
            }
        }
        if !rail {
            t.text(
                dc,
                "Sill",
                ui::rect(x + size + d(10.), d(22.), pane - d(70.), d(28.)),
                16.,
                700,
                p.text,
                DT_SINGLELINE | DT_VCENTER,
            );
        }
        for (page, item) in self.pane_items(&r) {
            let selected = page == self.page;
            let hot = self.pane_hover == Some(page);
            if selected || hot {
                let fill = if selected {
                    ui::mix(bg, p.accent, 0.18)
                } else {
                    ui::mix(bg, p.text, 0.07)
                };
                ui::rounded(dc, item, d(6.), 0, fill, fill);
            }
            let color = if selected {
                p.accent
            } else {
                ui::mix(bg, p.text, 0.82)
            };
            let icon = if rail {
                item
            } else {
                ui::rect(item.left + d(10.), item.top, d(24.), item.bottom - item.top)
            };
            t.icon(dc, page.glyph(), icon, 16., color);
            if !rail {
                t.text(
                    dc,
                    page.title(),
                    ui::rect(
                        item.left + d(44.),
                        item.top,
                        item.right - item.left - d(52.),
                        item.bottom - item.top,
                    ),
                    14.,
                    if selected { 600 } else { 400 },
                    if selected {
                        p.text
                    } else {
                        ui::mix(bg, p.text, 0.82)
                    },
                    DT_SINGLELINE | DT_VCENTER,
                );
            }
        }
        let item = self.settings_item(&r);
        if self.settings_hover {
            let fill = ui::mix(bg, p.text, 0.07);
            ui::rounded(dc, item, d(6.), 0, fill, fill);
        }
        let ink = ui::mix(bg, p.text, 0.82);
        let icon = if rail {
            item
        } else {
            ui::rect(item.left + d(10.), item.top, d(24.), item.bottom - item.top)
        };
        t.icon(dc, "\u{e713}", icon, 16., ink);
        if !rail {
            t.text(
                dc,
                "Settings",
                ui::rect(item.left + d(44.), item.top, item.right - item.left - d(52.), item.bottom - item.top),
                14.,
                400,
                ink,
                DT_SINGLELINE | DT_VCENTER,
            );
        }
        if self.bar >= 0. {
            let bar = ui::rect(d(8.), self.bar as i32, d(3.), d(16.));
            ui::rounded(dc, bar, d(2.), 0, p.accent, p.accent);
        }
    }
    pub(super) fn paint_details(&self, dc: HDC, r: RECT) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let (_, details, _) = self.frame_widths(r.right);
        let Some(row) = self.selected() else {
            return;
        };
        if details == 0 || self.page != Page::Devices {
            return;
        }
        let x = r.right - details + self.details_offset();
        let reveal = ease_out(self.details_anim);
        let fade = |c| ui::mix(p.bg, c, reveal);
        let area = ui::rect(x, 0, r.right - x, r.bottom);
        ui::fill(dc, area, fade(p.card));
        ui::fill(dc, ui::rect(x, 0, d(1.), r.bottom), fade(p.stroke));
        let hue = self.hue(row);
        let host = self.saved.iter().find(|h| Some(&h.id) == row.id.as_ref());
        // Hero: the device's own colour, its glyph, name and status.
        ui::fill(
            dc,
            ui::rect(x + d(1.), 0, details, d(148.)),
            fade(ui::mix(p.card, hue, if t.dark { 0.3 } else { 0.16 })),
        );
        t.icon(
            dc,
            ui::glyph(crate::design::platform(
                host.and_then(|h| h.platform_hint()),
                &row.name,
            )),
            ui::rect(x, d(28.), details, d(92.)),
            48.,
            fade(hue),
        );
        t.text(
            dc,
            &row.name,
            ui::rect(x + d(24.), d(164.), details - d(48.), d(28.)),
            20.,
            700,
            fade(p.text),
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        let presence = presence_of(row, &self.saved);
        let (dot, color) = presence_mark(presence, &p);
        t.text(
            dc,
            dot,
            ui::rect(x + d(24.), d(198.), d(12.), d(18.)),
            9.,
            400,
            fade(color),
            DT_SINGLELINE | DT_VCENTER,
        );
        t.text(
            dc,
            &presence.label(),
            ui::rect(x + d(40.), d(196.), details - d(64.), d(20.)),
            13.,
            400,
            fade(if presence == Presence::NeedsPairing {
                p.warn
            } else {
                p.muted
            }),
            DT_SINGLELINE | DT_VCENTER,
        );
        let last = host
            .and_then(|h| h.last_connected)
            .map(crate::design::absolute_date)
            .unwrap_or_else(|| "Never".into());
        let rows = [
            (
                "Address",
                row.addresses
                    .first()
                    .map_or_else(|| "—".into(), ToString::to_string),
            ),
            (
                "Paired",
                if host.is_some() {
                    "Yes".into()
                } else {
                    "Not yet".into()
                },
            ),
            ("Last connected", last),
            (
                "Keyboard",
                mode_name(host.map(|h| h.key_mode).unwrap_or_default()).into(),
            ),
        ];
        for (i, (label, value)) in rows.iter().enumerate() {
            let y = d(232.) + i as i32 * d(52.);
            ui::fill(
                dc,
                ui::rect(x + d(24.), y, details - d(48.), d(1.)),
                fade(p.stroke),
            );
            t.text(
                dc,
                label,
                ui::rect(x + d(24.), y + d(8.), details - d(48.), d(18.)),
                12.,
                400,
                fade(p.muted),
                DT_SINGLELINE,
            );
            t.text(
                dc,
                value,
                ui::rect(x + d(24.), y + d(26.), details - d(48.), d(20.)),
                13.,
                500,
                fade(p.text),
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        }
    }
    /// This PC and Activity: a heading, then the page's own content.
    pub(super) fn paint_page(&self, dc: HDC, r: RECT) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let (left, right) = self.content(&r);
        let rise = ((1. - ease_out(self.page_anim)) * d(12.) as f64) as i32;
        let reveal = ease_out(self.page_anim);
        t.text(
            dc,
            self.page.title(),
            ui::rect(left + d(32.), d(24.) + rise, right - left - d(64.), d(36.)),
            26.,
            700,
            ui::mix(p.bg, p.text, reveal),
            DT_SINGLELINE | DT_END_ELLIPSIS,
        );
        let y = (r.bottom / 2 - d(54.)).max(d(120.)) + rise;
        t.icon(
            dc,
            self.page.glyph(),
            ui::rect(left, y, right - left, d(54.)),
            44.,
            ui::mix(p.bg, p.muted, reveal),
        );
        t.text(
            dc,
            match self.page {
                Page::ThisPc => "Hosting status appears here",
                _ => "Connections and pairing appear here",
            },
            ui::rect(left, y + d(66.), right - left, d(26.)),
            15.,
            600,
            ui::mix(p.bg, p.text, reveal),
            DT_CENTER | DT_SINGLELINE,
        );
    }
}
/// Settings live in the host, which owns every value; ask its tray to open them.
pub(super) fn open_settings() -> Result<()> {
    unsafe {
        let tray = FindWindowExW(Some(HWND_MESSAGE), None, w!("SillTray"), PCWSTR::null())
            .ok()
            .filter(|h| !h.is_invalid())
            .context("Sill isn't hosting on this PC, so there are no settings to change")?;
        let message = RegisterWindowMessageW(w!("SillOpenSettings"));
        // Its foreground right passes to the host, so Settings comes to the front.
        let _ = AllowSetForegroundWindow(ASFW_ANY);
        PostMessageW(Some(tray), message, WPARAM(0), LPARAM(0))?;
    }
    Ok(())
}
pub(super) fn presence_mark(presence: Presence, p: &ui::Palette) -> (&'static str, COLORREF) {
    match presence {
        Presence::Nearby => ("\u{25cf}", p.ok),
        Presence::NeedsPairing => ("\u{25cf}", p.warn),
        Presence::Offline(_) => ("\u{25cb}", p.muted),
    }
}
