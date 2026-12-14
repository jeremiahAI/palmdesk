//! The stream window's own zoom of the picture, as the Mac viewer has it (SillViewerKit's
//! `ViewerZoom`): 1× to 5×, a pinch or Ctrl+wheel keeping the picture's point under the pointer
//! under it, the zoomed picture never leaving a gap on an axis it covers, and while zoomed the
//! wheel pans and the pointer near an edge pushes the view that way. Zoom is this window's view
//! only: the host never hears of it, and every point sent to it maps through `rect`.
//!
//! Pure (no Win32), in client pixels.
use crate::interaction::FrameRect;

pub const MAX_SCALE: f64 = 5.;
/// The menu's and the keys' step, the Mac's Zoom In and Zoom Out.
pub const STEP: f64 = 1.5;
/// Pixels a second the view pans with the pointer at the very edge, per dip (the Mac's 900 pt/s).
pub const EDGE_SPEED: f64 = 900.;
/// The edge band, in dips (the Mac's 48 pt), or a sixth of a small window's side.
pub const MARGIN: f64 = 48.;
/// The zoom label stays this long after the last change, then goes.
pub const LABEL_SECONDS: f64 = 0.9;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ViewZoom {
    scale: f64,
    /// The picture's point (0…1 of its size) at the middle of the view.
    focus: [f64; 2],
}
impl Default for ViewZoom {
    fn default() -> Self {
        Self { scale: 1., focus: [0.5, 0.5] }
    }
}
impl ViewZoom {
    pub fn scale(self) -> f64 {
        self.scale
    }
    pub fn zoomed(self) -> bool {
        self.scale > 1.
    }
    /// Where the picture is drawn in a `view` of client pixels: `fit` scaled up about the focus,
    /// clamped to cover each axis it fills and centred on one it does not.
    pub fn rect(self, fit: FrameRect, view: [f64; 2]) -> FrameRect {
        if fit.width <= 0. || fit.height <= 0. || !self.zoomed() {
            return fit;
        }
        let (w, h) = (fit.width * self.scale, fit.height * self.scale);
        FrameRect {
            x: origin(w, self.focus[0], view[0]),
            y: origin(h, self.focus[1], view[1]),
            width: w,
            height: h,
        }
    }
    /// Zoom to `target` with the picture's point under `at` staying under it, unless an edge stops it.
    pub fn zoom_to(&mut self, target: f64, at: [f64; 2], fit: FrameRect, view: [f64; 2]) {
        let old = self.rect(fit, view);
        if old.width <= 0. || old.height <= 0. || !target.is_finite() {
            return;
        }
        let under = [(at[0] - old.x) / old.width, (at[1] - old.y) / old.height];
        self.scale = target.clamp(1., MAX_SCALE);
        if !self.zoomed() {
            self.reset();
            return;
        }
        let (w, h) = (fit.width * self.scale, fit.height * self.scale);
        self.focus = [
            (view[0] / 2. - (at[0] - under[0] * w)) / w,
            (view[1] / 2. - (at[1] - under[1] * h)) / h,
        ];
        self.settle(fit, view);
    }
    /// A wheel's turn of `delta` (WM_MOUSEWHEEL's, 120 a notch) with Ctrl held, or a touchpad's
    /// pinch, which Windows sends as one: a notch is the menu's step.
    pub fn wheel(&mut self, delta: f64, at: [f64; 2], fit: FrameRect, view: [f64; 2]) {
        if delta.is_finite() {
            self.zoom_to(self.scale * STEP.powf(delta / 120.), at, fit, view);
        }
    }
    /// The menu's and keys' steps, about the middle of the view.
    pub fn step(&mut self, zoom_in: bool, fit: FrameRect, view: [f64; 2]) {
        let factor = if zoom_in { STEP } else { 1. / STEP };
        self.zoom_to(self.scale * factor, [view[0] / 2., view[1] / 2.], fit, view);
    }
    /// The picture moves by `dx`, `dy` pixels, as far as its edges allow.
    pub fn pan(&mut self, dx: f64, dy: f64, fit: FrameRect, view: [f64; 2]) {
        let old = self.rect(fit, view);
        if !self.zoomed() || old.width <= 0. || old.height <= 0. {
            return;
        }
        self.focus = [
            (view[0] / 2. - (old.x + dx)) / old.width,
            (view[1] / 2. - (old.y + dy)) / old.height,
        ];
        self.settle(fit, view);
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// The pan a second the pointer at `at` asks for while zoomed: none outside the edge band
    /// (`margin` pixels) or past an edge with nothing more to show, up to `speed` at the edge itself;
    /// the picture moves away from the edge, showing what lies past it.
    pub fn edge_velocity(self, at: [f64; 2], fit: FrameRect, view: [f64; 2], margin: f64, speed: f64) -> [f64; 2] {
        if !self.zoomed() || at[0] < 0. || at[1] < 0. || at[0] >= view[0] || at[1] >= view[1] {
            return [0., 0.];
        }
        let axis = |p: f64, extent: f64| {
            let band = margin.min(extent / 6.);
            if band <= 0. {
                0.
            } else if p < band {
                speed * (1. - p / band)
            } else if p > extent - band {
                -speed * (1. - (extent - p) / band)
            } else {
                0.
            }
        };
        let r = self.rect(fit, view);
        let mut v = [axis(at[0], view[0]), axis(at[1], view[1])];
        if (v[0] > 0. && r.x >= 0.) || (v[0] < 0. && r.x + r.width <= view[0]) {
            v[0] = 0.;
        }
        if (v[1] > 0. && r.y >= 0.) || (v[1] < 0. && r.y + r.height <= view[1]) {
            v[1] = 0.;
        }
        v
    }
    /// "Fit" at 1× (or "1:1" when the window shows the picture's own pixels), else the zoom in percent.
    pub fn label(self, fit_mode: bool) -> String {
        if self.zoomed() {
            format!("{:.0}%", self.scale * 100.)
        } else if fit_mode {
            "Fit".into()
        } else {
            "1:1".into()
        }
    }
    /// Keeps the focus where the clamped rect puts it, so a pan past an edge is not stored to undo later.
    fn settle(&mut self, fit: FrameRect, view: [f64; 2]) {
        let r = self.rect(fit, view);
        self.focus = [(view[0] / 2. - r.x) / r.width, (view[1] / 2. - r.y) / r.height];
    }
}
fn origin(size: f64, focus: f64, extent: f64) -> f64 {
    if size <= extent {
        return (extent - size) / 2.;
    }
    (extent / 2. - focus * size).clamp(extent - size, 0.)
}

/// Pan pixels for a plain wheel turn while zoomed: a notch is `notch` pixels; up shows what is
/// above (the picture moves down), right shows what is to the right (it moves left).
pub fn wheel_pan(delta: f64, horizontal: bool, notch: f64) -> [f64; 2] {
    let d = delta / 120. * notch;
    if horizontal { [-d, 0.] } else { [0., d] }
}

/// The video processor's source and destination for a picture of `input` pixels drawn at `rect`
/// in a target of `size`: both clipped to the target, the source to whole picture pixels.
/// None when nothing of the picture is on the target.
pub fn blit(rect: FrameRect, size: [u32; 2], input: [u32; 2]) -> Option<([i32; 4], [i32; 4])> {
    if rect.width <= 0. || rect.height <= 0. || input.contains(&0) || size.contains(&0) {
        return None;
    }
    let (sw, sh) = (size[0] as f64, size[1] as f64);
    let (iw, ih) = (input[0] as f64, input[1] as f64);
    let (kx, ky) = (iw / rect.width, ih / rect.height);
    let left = rect.x.max(0.);
    let top = rect.y.max(0.);
    let right = (rect.x + rect.width).min(sw);
    let bottom = (rect.y + rect.height).min(sh);
    if left >= right || top >= bottom {
        return None;
    }
    let source = [
        ((left - rect.x) * kx).floor().clamp(0., iw) as i32,
        ((top - rect.y) * ky).floor().clamp(0., ih) as i32,
        ((right - rect.x) * kx).ceil().clamp(0., iw) as i32,
        ((bottom - rect.y) * ky).ceil().clamp(0., ih) as i32,
    ];
    let dest = [left.round() as i32, top.round() as i32, right.round() as i32, bottom.round() as i32];
    (source[0] < source[2] && source[1] < source[3] && dest[0] < dest[2] && dest[1] < dest[3])
        .then_some((source, dest))
}

#[cfg(test)]
mod tests {
    use super::*;
    const VIEW: [f64; 2] = [1600., 900.];
    fn fit() -> FrameRect {
        FrameRect::layout([1600, 900], [2560, 1440], true)
    }
    fn near(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }
    fn covers(r: FrameRect) -> bool {
        r.x <= 1e-9 && r.y <= 1e-9 && r.x + r.width >= VIEW[0] - 1e-9 && r.y + r.height >= VIEW[1] - 1e-9
    }

    #[test]
    fn limits_and_label() {
        let mut z = ViewZoom::default();
        assert_eq!(z.rect(fit(), VIEW), fit());
        assert_eq!(z.label(true), "Fit");
        assert_eq!(z.label(false), "1:1");
        z.zoom_to(50., [10., 10.], fit(), VIEW);
        assert_eq!(z.scale(), MAX_SCALE);
        assert_eq!(z.label(true), "500%");
        z.zoom_to(0.2, [10., 10.], fit(), VIEW);
        assert_eq!(z, ViewZoom::default());
        z.step(true, fit(), VIEW);
        assert_eq!(z.label(true), "150%");
        z.step(false, fit(), VIEW);
        assert!(!z.zoomed());
        z.zoom_to(f64::NAN, [0., 0.], fit(), VIEW);
        assert!(!z.zoomed());
    }

    #[test]
    fn the_point_under_the_pointer_stays_under_it() {
        let mut z = ViewZoom::default();
        let at = [1000., 300.];
        let before = z.rect(fit(), VIEW).fractions(at[0], at[1]).unwrap();
        z.wheel(240., at, fit(), VIEW);
        assert!(near(z.scale(), 2.25));
        let after = z.rect(fit(), VIEW).fractions(at[0], at[1]).unwrap();
        assert!(near(before[0], after[0]) && near(before[1], after[1]), "{before:?} {after:?}");
        // A touchpad's pinch comes as many small turns: the same end, the same point.
        let mut p = ViewZoom::default();
        for _ in 0..24 {
            p.wheel(10., at, fit(), VIEW);
        }
        assert!(near(p.scale(), 2.25));
        let pinched = p.rect(fit(), VIEW).fractions(at[0], at[1]).unwrap();
        assert!(near(before[0], pinched[0]) && near(before[1], pinched[1]));
    }

    #[test]
    fn an_edge_stops_the_picture() {
        let mut z = ViewZoom::default();
        // Zooming at the corner keeps the corner in the corner: no gap opens.
        z.zoom_to(3., [0., 0.], fit(), VIEW);
        let r = z.rect(fit(), VIEW);
        assert!(near(r.x, 0.) && near(r.y, 0.) && covers(r));
        // A pan past the edge does nothing, and is not stored to undo later.
        z.pan(500., 500., fit(), VIEW);
        assert_eq!(z.rect(fit(), VIEW), r);
        z.pan(-10., 0., fit(), VIEW);
        assert!(near(z.rect(fit(), VIEW).x, -10.));
        z.pan(1e9, -1e9, fit(), VIEW);
        let r = z.rect(fit(), VIEW);
        assert!(near(r.x, 0.) && near(r.y + r.height, VIEW[1]));
    }

    #[test]
    fn a_letterboxed_axis_stays_centred_until_it_fills() {
        // A tall picture in a wide window: pillarboxed.
        let fit = FrameRect::layout([1600, 900], [1080, 1920], true);
        let mut z = ViewZoom::default();
        z.zoom_to(1.5, [800., 450.], fit, VIEW);
        let r = z.rect(fit, VIEW);
        assert!(near(r.x, (VIEW[0] - r.width) / 2.), "{r:?}");
        z.pan(300., 0., fit, VIEW);
        assert!(near(z.rect(fit, VIEW).x, r.x), "an axis it does not fill does not pan");
        z.pan(0., -40., fit, VIEW);
        assert!(near(z.rect(fit, VIEW).y, r.y - 40.));
    }

    #[test]
    fn the_hosts_points_go_through_the_zoomed_picture() {
        // At 2× about the middle the view shows the picture's middle half: the window's
        // top-left corner is the picture's (0.25, 0.25), its middle the picture's middle.
        let mut z = ViewZoom::default();
        z.zoom_to(2., [800., 450.], fit(), VIEW);
        let r = z.rect(fit(), VIEW);
        let f = r.fractions(0., 0.).unwrap();
        assert!(near(f[0], 0.25) && near(f[1], 0.25), "{f:?}");
        let f = r.fractions(800., 450.).unwrap();
        assert!(near(f[0], 0.5) && near(f[1], 0.5));
        let f = r.fractions(1599., 899.).unwrap();
        assert!(near(f[0], 0.75 - 1. / 3200.) && near(f[1], 0.75 - 1. / 1800.), "{f:?}");
        // Panned right to its edge, the window's right edge is the picture's.
        z.pan(-1e9, 0., fit(), VIEW);
        let f = z.rect(fit(), VIEW).clamped(1e9, 450.);
        assert!(near(f[0], 1.));
        // A drag let go outside the window still lands on the picture's edge.
        let f = z.rect(fit(), VIEW).clamped(-50., -50.);
        assert!(near(f[0], 1550. / 3200.) && near(f[1], 400. / 1800.), "{f:?}");
    }

    #[test]
    fn random_zooms_pans_and_points_keep_the_mapping_exact() {
        let mut seed = 0x9e3779b97f4a7c15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1u64 << 53) as f64
        };
        let frames = [[2560, 1440], [1080, 1920], [1600, 900], [3840, 1600]];
        for i in 0..20_000 {
            let frame = frames[i % frames.len()];
            let fit = FrameRect::layout([1600, 900], frame, i % 3 != 0);
            let mut z = ViewZoom::default();
            for _ in 0..4 {
                let at = [next() * VIEW[0], next() * VIEW[1]];
                match (next() * 3.) as u32 {
                    0 => z.wheel((next() - 0.3) * 600., at, fit, VIEW),
                    1 => z.pan((next() - 0.5) * 2000., (next() - 0.5) * 2000., fit, VIEW),
                    _ => z.zoom_to(next() * 6., at, fit, VIEW),
                }
            }
            assert!((1. ..=MAX_SCALE).contains(&z.scale()));
            let r = z.rect(fit, VIEW);
            // Never a gap on an axis the picture covers; centred on one it does not.
            for (o, len, extent) in [(r.x, r.width, VIEW[0]), (r.y, r.height, VIEW[1])] {
                if len >= extent {
                    assert!(o <= 1e-6 && o + len >= extent - 1e-6, "{i}: gap {r:?}");
                } else {
                    assert!((o - (extent - len) / 2.).abs() < 1e-6 || !z.zoomed(), "{i}: {r:?}");
                }
            }
            // A window point maps to the picture's fraction and back to the same window point.
            let at = [next() * VIEW[0], next() * VIEW[1]];
            if let Some(f) = r.fractions(at[0], at[1]) {
                assert!((0. ..1.).contains(&f[0]) && (0. ..1.).contains(&f[1]));
                assert!((r.x + f[0] * r.width - at[0]).abs() < 1e-6 && (r.y + f[1] * r.height - at[1]).abs() < 1e-6);
            }
            // The drawn source is the same part of the picture the window's points map to.
            if let Some((s, d)) = blit(r, [1600, 900], frame) {
                let fx = r.clamped(d[0] as f64, d[1] as f64);
                // Half a window pixel of rounding, in picture pixels, and the source's whole pixel.
                let slack = [1.01 + 0.5 * frame[0] as f64 / r.width, 1.01 + 0.5 * frame[1] as f64 / r.height];
                assert!((fx[0] * frame[0] as f64 - s[0] as f64).abs() <= slack[0], "{i}: {s:?} {d:?} {fx:?}");
                assert!((fx[1] * frame[1] as f64 - s[1] as f64).abs() <= slack[1], "{i}: {s:?} {d:?} {fx:?}");
                assert!(d[0] >= 0 && d[1] >= 0 && d[2] <= 1600 && d[3] <= 900);
                assert!(s[2] <= frame[0] as i32 && s[3] <= frame[1] as i32);
            }
        }
    }

    #[test]
    fn edge_push() {
        let mut z = ViewZoom::default();
        assert_eq!(z.edge_velocity([0., 0.], fit(), VIEW, 48., 900.), [0., 0.], "nothing at fit");
        z.zoom_to(2., [800., 450.], fit(), VIEW);
        assert_eq!(z.edge_velocity([800., 450.], fit(), VIEW, 48., 900.), [0., 0.]);
        let v = z.edge_velocity([0., 450.], fit(), VIEW, 48., 900.);
        assert!(near(v[0], 900.) && v[1] == 0.);
        let v = z.edge_velocity([1600. - 24., 899.], fit(), VIEW, 48., 900.);
        assert!(v[0] < -400. && v[1] < -800., "{v:?}");
        // Nothing more to show to the left: no push that way.
        z.pan(1e9, 0., fit(), VIEW);
        assert_eq!(z.edge_velocity([0., 450.], fit(), VIEW, 48., 900.), [0., 0.]);
        assert_eq!(z.edge_velocity([-5., 450.], fit(), VIEW, 48., 900.), [0., 0.], "outside the window");
    }

    #[test]
    fn wheel_pan_signs() {
        assert_eq!(wheel_pan(120., false, 48.), [0., 48.]);
        assert_eq!(wheel_pan(-120., true, 48.), [48., 0.]);
    }

    #[test]
    fn blit_at_fit_and_one_to_one_matches_the_old_rule() {
        // At fit the whole picture goes into the layout rect.
        let r = FrameRect::layout([1600, 1000], [2560, 1440], true);
        assert_eq!(blit(r, [1600, 1000], [2560, 1440]), Some(([0, 0, 2560, 1440], [0, 50, 1600, 950])));
        // 1:1 larger than the window crops the middle, pixel for pixel.
        let r = FrameRect::layout([1600, 900], [2560, 1440], false);
        assert_eq!(blit(r, [1600, 900], [2560, 1440]), Some(([480, 270, 2080, 1170], [0, 0, 1600, 900])));
        assert_eq!(blit(FrameRect::default(), [1600, 900], [2560, 1440]), None);
    }
}
