//! The stream window's word on the link and on a locked host, as the phones show them: the line
//! under the toolbar while the link can't keep up (or the off-console view lasts), and the cover
//! over the picture while another user is on the host, then "Unlocking…" until its picture is back.
//! The rules and words are `crate::link_status`.
use super::*;
use super::ui::Theme;
use std::cell::Cell;
use crate::link_status::{self as rules, Host, LinkLine, Shade, Why};

pub(super) const LINK_SURFACE: usize = 236;
pub(super) const LOCK_SURFACE: usize = 237;

pub(super) struct Status {
    line: LinkLine,
    /// The off-console view's line replaces the link's, three lines tall.
    pub(super) view: bool,
    shade: Option<Shade>,
    unlocking_since: Option<Instant>,
    /// Whether the line was last laid out under the clipboard's note, to move it when the note comes or goes.
    under_note: Cell<bool>,
    /// Shared with the session's decoder: set while "Unlocking…" waits for a keyframe.
    pub want_keyframe: Arc<AtomicBool>,
    clock: Instant,
    line_surface: HWND,
    lock_surface: HWND,
}
impl Default for Status {
    fn default() -> Self {
        Self {
            line: LinkLine::default(),
            view: false,
            shade: None,
            unlocking_since: None,
            under_note: Cell::new(false),
            want_keyframe: Arc::new(AtomicBool::new(false)),
            clock: Instant::now(),
            line_surface: HWND::default(),
            lock_surface: HWND::default(),
        }
    }
}

impl App {
    fn status_host(&self) -> Host {
        Host::for_os(self.ledger.host.as_ref().and_then(|h| h.os.as_deref()))
    }
    fn status_surface(&self, id: usize) -> Result<HWND> {
        Ok(unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE,
                w!("STATIC"),
                None,
                WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(SS_OWNERDRAW),
                0,
                0,
                1,
                1,
                Some(self.hwnd),
                Some(HMENU(id as *mut _)),
                Some(GetModuleHandleW(None)?.into()),
                None,
            )?
        })
    }
    /// A session starts: nothing covers, nothing shows.
    pub(super) fn status_start(&mut self) -> Result<()> {
        if self.link_status.line_surface.is_invalid() {
            self.link_status.line_surface = self.status_surface(LINK_SURFACE)?;
            self.link_status.lock_surface = self.status_surface(LOCK_SURFACE)?;
        }
        self.status_end();
        Ok(())
    }
    pub(super) fn status_end(&mut self) {
        let s = &mut self.link_status;
        s.line = LinkLine::default();
        s.view = false;
        s.shade = None;
        s.unlocking_since = None;
        s.want_keyframe.store(false, Ordering::Release);
        for h in [s.line_surface, s.lock_surface] {
            if !h.is_invalid() {
                unsafe {
                    let _ = effects::show(h, SW_HIDE);
                }
            }
        }
    }
    /// A window list: whether another user is on the host, and the off-console view.
    pub(super) fn status_catalog(&mut self, list: &serde_json::Value) {
        let why = rules::why(list);
        let view = rules::off_console_view(list);
        let was = self.link_status.shade;
        let shade = rules::shade_after_list(was, why, view);
        self.link_status.view = view;
        if shade != was {
            tracing::info!(?shade, "lock cover");
            self.set_shade(shade);
        }
        self.status_tick();
    }
    fn set_shade(&mut self, shade: Option<Shade>) {
        let s = &mut self.link_status;
        s.shade = shade;
        let unlocking = shade == Some(Shade::Unlocking);
        s.unlocking_since = unlocking.then(Instant::now);
        s.want_keyframe.store(unlocking, Ordering::Release);
        self.layout_status();
    }
    /// The decoder presented a keyframe while "Unlocking…" waited: the picture is back.
    pub(super) fn status_keyframe(&mut self) {
        let shade = rules::shade_after_frame(self.link_status.shade, true);
        if shade != self.link_status.shade {
            tracing::info!("lock cover lifted on a keyframe");
            self.set_shade(shade);
        }
    }
    /// Every timer tick and after a settings state: the link line's linger, "Unlocking…"'s timeout.
    pub(super) fn status_tick(&mut self) {
        if self.link_status.unlocking_since.is_some_and(|at| at.elapsed().as_secs_f64() >= rules::UNLOCKING_TIMEOUT) {
            tracing::info!("lock cover lifted after its timeout");
            self.set_shade(None);
        }
        let host = self.status_host();
        let report = if self.link_status.view {
            Some(rules::view_line(host))
        } else {
            self.ledger.host.as_ref().and_then(|h| rules::stream_line(h.link.as_ref(), h.away.as_ref(), &self.host_name(), host))
        };
        let allowed = !stream_panel::is_open() && !source_picker::is_open() && self.dialog.is_none() && self.reconnecting.is_none()
            && self.files.shown.is_none();
        let before = self.link_status.line.clone();
        let now = self.link_status.clock.elapsed().as_secs_f64();
        self.link_status.line.update(report, allowed, now);
        let moved = rules::line_moves(self.link_status.line.visible, self.link_status.under_note.get(), self.sync.note.is_some());
        if moved || self.link_status.line.visible != before.visible || self.link_status.line.text != before.text {
            if self.link_status.line.visible && !before.visible {
                tracing::info!(line = self.link_status.line.text.as_deref().unwrap_or(""), "link line");
            }
            self.layout_status();
        }
    }
    /// The away tag before the round trip, while the host counts this connection as away.
    pub(super) fn away_tag(&self) -> Option<String> {
        self.ledger.host.as_ref().and_then(|h| rules::header_line(h.away.as_ref(), self.status_host()))
    }
    /// The line centred under the toolbar (under the clipboard's note when one shows); the cover
    /// over the whole client area, under every other child so the toolbar stays on it.
    pub(super) fn layout_status(&self) {
        let s = &self.link_status;
        if s.line_surface.is_invalid() {
            return;
        }
        let d = |n| self.theme.d(n);
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        unsafe {
            if let Some(text) = s.line.text.as_deref().filter(|_| s.line.visible) {
                let lines = if s.view { 3 } else { 2 };
                let width = d(520.).min(client.right - d(32.));
                let one = self.status_text_width(text) + d(44.);
                let (width, height) = if one <= width { (one.max(d(120.)), d(32.)) } else { (width, d(14.) + d(17.) * lines) };
                s.under_note.set(self.sync.note.is_some());
                let y = if s.under_note.get() { d(96.) } else { d(60.) };
                let _ = effects::move_window(s.line_surface, (client.right - width) / 2, y, width, height, true);
                let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, d(16.), d(16.));
                if SetWindowRgn(s.line_surface, Some(region), true) == 0 {
                    let _ = DeleteObject(region.into());
                }
                let _ = effects::position(s.line_surface, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                let _ = effects::show(s.line_surface, SW_SHOWNOACTIVATE);
                let _ = InvalidateRect(Some(s.line_surface), None, false);
            } else {
                let _ = effects::show(s.line_surface, SW_HIDE);
            }
            if s.shade.is_some() {
                let _ = effects::move_window(s.lock_surface, 0, 0, client.right, client.bottom, true);
                let _ = effects::position(s.lock_surface, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
                let _ = effects::show(s.lock_surface, SW_SHOWNOACTIVATE);
                let _ = InvalidateRect(Some(s.lock_surface), None, false);
            } else {
                let _ = effects::show(s.lock_surface, SW_HIDE);
            }
        }
    }
    fn status_text_width(&self, text: &str) -> i32 {
        unsafe {
            let dc = GetDC(Some(self.hwnd));
            let font = ui::font(self.theme.dpi, 12., 400, &self.theme.face);
            let old = SelectObject(dc, font.into());
            let mut r = RECT::default();
            DrawTextW(dc, &mut text.encode_utf16().collect::<Vec<_>>(), &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            ReleaseDC(Some(self.hwnd), dc);
            r.right - r.left
        }
    }
    /// Paints one of the two surfaces; false for another window.
    pub(super) fn paint_status(&self, hwnd: HWND, dc: HDC, r: RECT) -> bool {
        if hwnd == self.link_status.line_surface && !hwnd.is_invalid() {
            paint_line(&self.theme, dc, r, self.link_status.line.text.as_deref().unwrap_or(""), self.link_status.view);
            return true;
        }
        if hwnd == self.link_status.lock_surface && !hwnd.is_invalid() {
            if let Some(shade) = self.link_status.shade {
                let paired = self.ledger.host.as_ref().and_then(|h| h.session_paired);
                paint_cover(&self.theme, dc, r, shade, &self.host_name(), self.status_host(), paired);
            }
            return true;
        }
        false
    }
}

/// The line's pill: the toolbar's ink, a warn glyph (people for the off-console view), the words.
pub(super) fn paint_line(t: &Theme, dc: HDC, r: RECT, text: &str, view: bool) {
    let p = t.palette;
    let d = |n| t.d(n);
    let bg = ui::rgb(0x292c32);
    ui::fill(dc, r, bg);
    ui::rounded(dc, r, d(16.), d(1.), bg, ui::mix(bg, if view { p.accent } else { p.warn }, 0.35));
    let glyph = if view { "\u{e716}" } else { "\u{e7ba}" };
    t.icon(dc, glyph, ui::rect(d(10.), 0, d(18.), r.bottom), 12., if view { p.accent } else { p.warn });
    let single = r.bottom <= d(32.);
    let flags = if single { DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS } else { DT_WORDBREAK | DT_END_ELLIPSIS };
    let top = if single { 0 } else { d(7.) };
    t.text(dc, text, ui::rect(d(32.), top, r.right - d(44.), r.bottom - top), 12., 400, p.text, DT_LEFT | flags);
}

/// The cover: the window's own background, a glyph (a spinner while unlocking), the title and the
/// line under it, centred.
pub(super) fn paint_cover(t: &Theme, dc: HDC, r: RECT, shade: Shade, name: &str, host: Host, paired: Option<bool>) {
    let p = t.palette;
    let d = |n| t.d(n);
    ui::fill(dc, r, p.bg);
    let w = d(420.).min(r.right - d(40.));
    let x = (r.right - w) / 2;
    let mid = r.bottom / 2;
    let icon = ui::rect((r.right - d(40.)) / 2, mid - d(70.), d(40.), d(40.));
    match shade {
        Shade::Unlocking => ui::spinner(dc, ui::rect((r.right - d(24.)) / 2, mid - d(62.), d(24.), d(24.)), p.accent),
        Shade::Locked(Why::OtherUser) => t.icon(dc, "\u{e716}", icon, 26., p.muted),
        Shade::Locked(Why::ScreenLocked) => t.icon(dc, "\u{e72e}", icon, 26., p.muted),
    }
    t.text(
        dc,
        &rules::shade_title(shade, name, host),
        ui::rect(x, mid - d(20.), w, d(48.)),
        16.,
        600,
        p.text,
        DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS,
    );
    if let Some(detail) = rules::shade_detail(shade, paired) {
        t.text(dc, detail, ui::rect(x, mid + d(32.), w, d(48.)), 13., 400, p.muted, DT_CENTER | DT_WORDBREAK | DT_END_ELLIPSIS);
    }
}

/// Off screen into an RGBA picture, for evidence and previews: no window, no desktop.
fn picture(w: i32, h: i32, draw: impl FnOnce(HDC)) -> Result<image::RgbaImage> {
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, w, h);
        let previous = SelectObject(memory, bitmap.into());
        draw(memory);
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
        image::RgbaImage::from_raw(w as u32, h as u32, bgra).ok_or_else(|| anyhow::anyhow!("status picture"))
    }
}
/// The link line's pill as the window lays it out at `width` (dip) wide at most.
pub fn render_line(text: &str, view: bool, dpi: u32) -> Result<image::RgbaImage> {
    let t = Theme::new(true, dpi);
    let d = |n| t.d(n);
    let lines = if view { 3 } else { 2 };
    let (w, h) = if text.chars().count() < 60 { (d(44.) + d(7.) * text.chars().count() as i32, d(32.)) } else { (d(520.), d(14.) + d(17.) * lines) };
    picture(w, h, |dc| paint_line(&t, dc, ui::rect(0, 0, w, h), text, view))
}
/// The cover over a `w`×`h` (dip) stream window.
pub fn render_cover(shade: Shade, name: &str, host: Host, paired: Option<bool>, w: f64, h: f64, dpi: u32) -> Result<image::RgbaImage> {
    let t = Theme::new(true, dpi);
    let (w, h) = (t.d(w), t.d(h));
    picture(w, h, |dc| paint_cover(&t, dc, ui::rect(0, 0, w, h), shade, name, host, paired))
}
