//! The stream window's zoom (`crate::zoom`): Ctrl+wheel and a touchpad's pinch zoom about the
//! pointer, the wheel pans while zoomed, the pointer near an edge pushes the view, the View
//! menu's Zoom in / Zoom out / Zoom to fit (Ctrl+= / Ctrl+- / Ctrl+0 with the keyboard released),
//! and the level in a pill at the bottom while it changes. The renderer draws through the
//! same `ViewZoom` (in `Settings`), and every point sent to the host maps through `App::rect`.
use super::ui::Theme;
use super::*;
use crate::zoom::{self as rules, ViewZoom};

pub(super) const ZOOM_SURFACE: usize = 238;
pub(super) const ZOOM_IN: usize = 241;
pub(super) const ZOOM_OUT: usize = 242;
pub(super) const ZOOM_FIT: usize = 243;
/// WM_MOUSEWHEEL's Ctrl flag. A precision touchpad's pinch comes as Ctrl+wheel with it set.
const MK_CONTROL: usize = 0x0008;

pub(super) struct Zoom {
    surface: HWND,
    /// When the level last changed, while its pill shows.
    changed: Option<Instant>,
    /// The last edge-push frame, for its time step.
    tick: Option<Instant>,
}
impl Default for Zoom {
    fn default() -> Self {
        Self { surface: HWND::default(), changed: None, tick: None }
    }
}

impl App {
    pub(super) fn view_zoom(&self) -> ViewZoom {
        self.settings.lock().map(|s| s.zoom).unwrap_or_default()
    }
    /// A session starts at fit, the pill hidden.
    pub(super) fn zoom_start(&mut self) -> Result<()> {
        if self.zoom.surface.is_invalid() {
            self.zoom.surface = unsafe {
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
                    Some(HMENU(ZOOM_SURFACE as *mut _)),
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?
            };
        }
        self.zoom.changed = None;
        self.change_zoom(false, |z, _, _| z.reset());
        self.layout_zoom();
        Ok(())
    }
    /// Back to fit without the pill: a new picture size, or Fit / 1:1 chosen.
    pub(super) fn zoom_reset(&mut self) {
        self.change_zoom(false, |z, _, _| z.reset());
    }
    /// Applies `f` to the zoom with the picture's fit rect and the view, and redraws when it moved.
    fn change_zoom(&mut self, show: bool, f: impl FnOnce(&mut ViewZoom, FrameRect, [f64; 2])) -> bool {
        let Ok(mut s) = self.settings.lock() else {
            return false;
        };
        let before = s.zoom;
        let fit = FrameRect::layout(s.size, self.frame, s.fit);
        let view = [s.size[0] as f64, s.size[1] as f64];
        f(&mut s.zoom, fit, view);
        let (after, fit_mode) = (s.zoom, s.fit);
        if after == before {
            drop(s);
            // At a limit the pill still answers the gesture.
            if show && self.frame != [0, 0] {
                self.show_zoom_level();
            }
            return false;
        }
        s.repaint = true;
        drop(s);
        if after.scale() != before.scale() {
            tracing::info!(zoom = after.label(fit_mode), "view zoom");
        }
        self.send(Command::Redraw);
        if show {
            self.show_zoom_level();
        }
        if self.ime {
            self.place_ime();
        }
        true
    }
    fn show_zoom_level(&mut self) {
        self.zoom.changed = Some(Instant::now());
        self.layout_zoom();
    }
    /// A wheel turn in the stream window: true when the zoom took it (Ctrl held, or zoomed in),
    /// so it never reaches the host.
    pub(super) fn zoom_wheel(&mut self, msg: u32, w: WPARAM, point: POINT) -> bool {
        if self.frame == [0, 0] {
            return false;
        }
        let delta = (w.0 >> 16) as i16 as f64;
        let at = [point.x as f64, point.y as f64];
        if w.0 & MK_CONTROL != 0 && msg == WM_MOUSEWHEEL && !self.pinch_goes_to_host() {
            if self.change_zoom(true, |z, fit, view| z.wheel(delta, at, fit, view)) {
                // An edge can stop the point under the pointer from staying there.
                self.zoom_moved_under_pointer();
            }
            return true;
        }
        if self.view_zoom().zoomed() {
            let [dx, dy] = rules::wheel_pan(delta, msg == WM_MOUSEHWHEEL, self.theme.d(48.) as f64);
            self.change_zoom(false, |z, fit, view| z.pan(dx, dy, fit, view));
            self.zoom_moved_under_pointer();
            return true;
        }
        false
    }
    /// The View menu's and the keys' steps.
    pub(super) fn zoom_command(&mut self, id: usize) {
        if self.frame == [0, 0] {
            return;
        }
        let moved = match id {
            ZOOM_IN => self.change_zoom(true, |z, fit, view| z.step(true, fit, view)),
            ZOOM_OUT => self.change_zoom(true, |z, fit, view| z.step(false, fit, view)),
            _ => self.change_zoom(true, |z, _, _| z.reset()),
        };
        // A step about the middle moves the picture under the pointer.
        if moved {
            self.zoom_moved_under_pointer();
        }
    }
    /// The picture moved under a still pointer: the host's pointer goes with what is under it now.
    fn zoom_moved_under_pointer(&mut self) {
        if !self.capture.load(Ordering::Acquire) || self.commands.is_none() {
            return;
        }
        let mut p = POINT::default();
        unsafe {
            if GetCursorPos(&mut p).is_err() {
                return;
            }
            let _ = ScreenToClient(self.hwnd, &mut p);
        }
        let rect = self.rect();
        let at = if self.buttons != 0 {
            Some(rect.clamped(p.x as f64, p.y as f64))
        } else {
            rect.fractions(p.x as f64, p.y as f64)
        };
        if let Some(at) = at {
            self.xy = at;
            self.send(Command::Input(input::pointer(PointerAction::Move, at)));
        }
    }
    /// Each frame of the window's timer: the pointer in an edge band pushes the zoomed view that
    /// way, and the pill goes a moment after the last change.
    pub(super) fn zoom_tick(&mut self, point: POINT, over_toolbar: bool) {
        if self.zoom.changed.is_some_and(|at| at.elapsed().as_secs_f64() >= rules::LABEL_SECONDS) {
            self.zoom.changed = None;
            self.layout_zoom();
        }
        let now = Instant::now();
        let dt = self.zoom.tick.map_or(0., |t| (now - t).as_secs_f64().min(0.05));
        let zoom = self.view_zoom();
        let pushing = zoom.zoomed()
            && self.commands.is_some()
            && self.frame != [0, 0]
            && self.in_front()
            && !over_toolbar
            && !self.menu_open
            && !stream_panel::is_open()
            && !source_picker::is_open();
        if !pushing {
            self.zoom.tick = None;
            return;
        }
        self.zoom.tick = Some(now);
        let (fit, view) = match self.settings.lock() {
            Ok(s) => (FrameRect::layout(s.size, self.frame, s.fit), [s.size[0] as f64, s.size[1] as f64]),
            Err(_) => return,
        };
        let scale = self.theme.d(100.) as f64 / 100.;
        let v = zoom.edge_velocity(
            [point.x as f64, point.y as f64],
            fit,
            view,
            rules::MARGIN * scale,
            rules::EDGE_SPEED * scale,
        );
        if v != [0., 0.] && dt > 0. && self.change_zoom(false, |z, fit, view| z.pan(v[0] * dt, v[1] * dt, fit, view)) {
            self.zoom_moved_under_pointer();
        }
    }
    /// The pill, centred near the bottom, while the level changes.
    pub(super) fn layout_zoom(&self) {
        let surface = self.zoom.surface;
        if surface.is_invalid() {
            return;
        }
        unsafe {
            if self.zoom.changed.is_none() || self.frame == [0, 0] {
                let _ = effects::show(surface, SW_HIDE);
                return;
            }
            let d = |n| self.theme.d(n);
            let mut client = RECT::default();
            let _ = GetClientRect(self.hwnd, &mut client);
            let (w, h) = (d(96.), d(36.));
            let _ = effects::move_window(surface, (client.right - w) / 2, client.bottom - h - d(40.), w, h, true);
            let region = CreateRoundRectRgn(0, 0, w + 1, h + 1, h, h);
            if SetWindowRgn(surface, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
            let _ = effects::position(surface, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = effects::show(surface, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(surface), None, false);
        }
    }
    /// Paints the pill; false for another window.
    pub(super) fn paint_zoom(&self, hwnd: HWND, dc: HDC, r: RECT) -> bool {
        if hwnd != self.zoom.surface || hwnd.is_invalid() {
            return false;
        }
        let fit = self.settings.lock().map(|s| s.fit).unwrap_or(true);
        paint_level(&self.theme, dc, r, &self.view_zoom().label(fit));
        true
    }
}

/// The pill: the toolbar's ink, a magnifier, the level.
pub(super) fn paint_level(t: &Theme, dc: HDC, r: RECT, label: &str) {
    let p = t.palette;
    let d = |n| t.d(n);
    let bg = ui::rgb(0x292c32);
    ui::fill(dc, r, bg);
    ui::rounded(dc, r, r.bottom, d(1.), bg, ui::mix(bg, p.text, 0.18));
    t.icon(dc, "\u{e71e}", ui::rect(d(12.), 0, d(18.), r.bottom), 13., p.muted);
    t.text(dc, label, ui::rect(d(32.), 0, r.right - d(44.), r.bottom), 14., 600, p.text, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
}
