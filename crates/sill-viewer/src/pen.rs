//! A Windows Ink pen as the host takes it: kind 45 (`PenInput`), the messages the iPad's Pencil and
//! the Mac viewer's tablet send, with pressure and tilt.
//!
//! - A stroke goes as a pen's or as the mouse's, fixed as the tip lands (`pen_mode`): the View
//!   menu's Pen Pressure and Tilt, and only to a host whose window list says `pencil` 1 or more.
//!   Otherwise the window leaves the pen to Windows, which promotes it to the mouse, as before.
//! - The eraser end and a barrel-button press go as the mouse: the wire has no eraser, and the
//!   iPad's Pencil sends none.
//! - Hover (the pen in range, the tip up) goes as `hover` with no pressure; the pen leaving the
//!   window, the picture or range, focus going or the stream ending, is a `cancel` if the tip is
//!   down, then a `leave`, so the host never holds the button.
//! - Pressure is Windows' 0…1024 as 0…1; tilt is Windows' degrees as the wire's altitude and
//!   azimuth, the inverse of the host's `pen::tilt` (tiltX = asin(lean·cos az), tiltY =
//!   asin(lean·sin az)); each point's `t` is milliseconds since its stroke's down.
//!
//! Pure: the window feeds it each pointer frame's readings and sends what it returns.
use sill_core::payloads::{PenInput, PenSample};

/// Windows' full pressure (POINTER_PEN_INFO's `pressure`, 0…1024).
pub const FULL_PRESSURE: f64 = 1024.;

/// Whether a stroke that starts now goes as a pen's: the switch, a stream, and a host that takes
/// kind 45 (its window list's `pencil`).
pub fn pen_mode(switch_on: bool, connected: bool, host_pencil: Option<u64>) -> bool {
    switch_on && connected && host_pencil.is_some_and(|g| g >= u64::from(PenInput::GENERATION))
}

/// Windows' tilt in degrees as the wire's (altitude, azimuth) in radians; None for no reading.
pub fn angles(tilt_x: f64, tilt_y: f64) -> Option<(f64, f64)> {
    if !tilt_x.is_finite() || !tilt_y.is_finite() {
        return None;
    }
    let sx = tilt_x.clamp(-90., 90.).to_radians().sin();
    let sy = tilt_y.clamp(-90., 90.).to_radians().sin();
    let lean = sx.hypot(sy).min(1.);
    let az = if lean == 0. { 0. } else { sy.atan2(sx) };
    Some((std::f64::consts::FRAC_PI_2 - lean.asin(), az))
}

/// One pen reading as the window sees it: where in the frame (fractions), pressure 0…1024 if the
/// pen gives one, tilt in degrees if it gives it, and when, in milliseconds on any steady clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub x: f64,
    pub y: f64,
    pub pressure: Option<f64>,
    pub tilt: Option<(f64, f64)>,
    pub ms: f64,
}

/// What the window does with a pointer frame.
#[derive(Clone, Debug, PartialEq)]
pub enum Route {
    /// Send these (none: the frame is swallowed, as a repeated down).
    Pen(Vec<PenInput>),
    /// Send these first (a pen hover's leave), then leave the frame to Windows, which makes it
    /// the mouse's.
    Mouse(Vec<PenInput>),
}

/// The stroke on the glass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stroke {
    Pen,
    Mouse,
    /// A pen stroke the pen's going ended: the rest of it, to the tip's lift, says nothing.
    Cancelled,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WindowsPen {
    stroke: Option<Stroke>,
    began: f64,
    /// A hover or a stroke was sent and no leave since.
    told: bool,
}

fn round(v: f64) -> f64 {
    (if v.is_finite() { v.clamp(0., 1.) } else { 0. } * 100_000.).round() / 100_000.
}

fn sample(r: &Reading, pressure: bool, t: Option<f64>) -> PenSample {
    let (alt, az) = r.tilt.and_then(|(x, y)| angles(x, y)).unzip();
    PenSample {
        x: round(r.x),
        y: round(r.y),
        p: if pressure {
            r.pressure
                .filter(|p| p.is_finite())
                .map(|p| (p / FULL_PRESSURE).clamp(0., 1.))
        } else {
            None
        },
        alt,
        az,
        t: t.map(|t| (t.max(0.) * 10.).round() / 10.),
    }
}

fn message(phase: &str, samples: Vec<PenSample>) -> PenInput {
    PenInput {
        phase: phase.into(),
        samples: (!samples.is_empty()).then_some(samples),
    }
}

impl WindowsPen {
    /// Whether a pen stroke is on the glass.
    pub fn down(&self) -> bool {
        self.stroke == Some(Stroke::Pen)
    }

    /// The pen in range with its tip up. `eraser` is the eraser end or the barrel button.
    pub fn hover(&mut self, r: Reading, pen_mode: bool, eraser: bool) -> Route {
        match self.stroke {
            Some(Stroke::Pen) => return Route::Pen(vec![]),
            Some(Stroke::Mouse) => return Route::Mouse(vec![]),
            Some(Stroke::Cancelled) => self.stroke = None,
            None => {}
        }
        if !pen_mode || eraser {
            return Route::Mouse(self.gone());
        }
        self.told = true;
        Route::Pen(vec![message(
            PenInput::HOVER,
            vec![sample(&r, false, None)],
        )])
    }

    /// The tip lands: the stroke's route is fixed here. A down is always a new contact, so a
    /// mouse stroke still open lost its up (capture taken away) and is over.
    pub fn tip_down(&mut self, r: Reading, pen_mode: bool, eraser: bool) -> Route {
        if self.stroke == Some(Stroke::Pen) {
            return Route::Pen(vec![]);
        }
        let pen = pen_mode && !eraser;
        self.stroke = Some(if pen { Stroke::Pen } else { Stroke::Mouse });
        if !pen {
            let told = self.gone();
            self.stroke = Some(Stroke::Mouse);
            return Route::Mouse(told);
        }
        self.began = r.ms;
        self.told = true;
        Route::Pen(vec![message(PenInput::DOWN, vec![sample(&r, true, None)])])
    }

    /// The tip moves on the glass: every reading since the last frame, oldest first.
    pub fn moves(&mut self, readings: &[Reading]) -> Route {
        match self.stroke {
            Some(Stroke::Pen) => {}
            Some(Stroke::Cancelled) => return Route::Pen(vec![]),
            Some(Stroke::Mouse) | None => return Route::Mouse(vec![]),
        }
        let samples: Vec<PenSample> = readings
            .iter()
            .map(|r| sample(r, true, Some(r.ms - self.began)))
            .collect();
        Route::Pen(
            samples
                .chunks(PenInput::MAX_SAMPLES)
                .map(|c| message(PenInput::MOVE, c.to_vec()))
                .collect(),
        )
    }

    /// The tip lifts.
    pub fn tip_up(&mut self, r: Reading) -> Route {
        match self.stroke.take() {
            Some(Stroke::Pen) => Route::Pen(vec![message(
                PenInput::UP,
                vec![sample(&r, false, Some(r.ms - self.began))],
            )]),
            Some(Stroke::Cancelled) => Route::Pen(vec![]),
            Some(Stroke::Mouse) | None => Route::Mouse(vec![]),
        }
    }

    /// The pen is gone (out of range, out of the window or picture, focus lost, the stream
    /// ended): a cancel if its tip is down, then a leave if anything was said. The rest of a
    /// cancelled stroke says nothing; a mouse stroke stays Windows'.
    pub fn gone(&mut self) -> Vec<PenInput> {
        let mut out = vec![];
        if self.stroke == Some(Stroke::Pen) {
            out.push(message(PenInput::CANCEL, vec![]));
            self.stroke = Some(Stroke::Cancelled);
        }
        if self.told {
            out.push(message(PenInput::LEAVE, vec![]));
            self.told = false;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::FRAC_PI_2;

    fn at(x: f64, pressure: f64, ms: f64) -> Reading {
        Reading {
            x,
            y: 0.5,
            pressure: Some(pressure),
            tilt: Some((30., -20.)),
            ms,
        }
    }
    fn phases(route: &Route) -> Vec<&str> {
        match route {
            Route::Pen(m) => m.iter().map(|m| m.phase.as_str()).collect(),
            Route::Mouse(m) => std::iter::once("mouse")
                .chain(m.iter().map(|m| m.phase.as_str()))
                .collect(),
        }
    }
    /// The host's `pen::tilt`, copied: what it posts for the wire's angles.
    fn host_tilt(alt: f64, az: f64) -> (i32, i32) {
        let lean = (FRAC_PI_2 - alt.clamp(0., FRAC_PI_2)).sin();
        let degrees = |v: f64| (v.clamp(-1., 1.).asin().to_degrees().round() as i32).clamp(-90, 90);
        (degrees(lean * az.cos()), degrees(lean * az.sin()))
    }

    #[test]
    fn pen_mode_needs_the_switch_a_stream_and_the_host() {
        assert!(pen_mode(true, true, Some(1)));
        assert!(pen_mode(true, true, Some(2)));
        assert!(!pen_mode(false, true, Some(1)));
        assert!(!pen_mode(true, false, Some(1)));
        assert!(!pen_mode(true, true, None));
        assert!(!pen_mode(true, true, Some(0)));
    }

    #[test]
    fn tilt_round_trips_through_the_hosts() {
        for tx in (-60..=60).step_by(5) {
            for ty in (-60..=60).step_by(5) {
                // Past a lean of 1 Windows' two tilts are no real pen; the cap keeps it upright-safe.
                let (sx, sy) = (
                    (tx as f64).to_radians().sin(),
                    (ty as f64).to_radians().sin(),
                );
                if sx.hypot(sy) > 0.999 {
                    continue;
                }
                let (alt, az) = angles(tx as f64, ty as f64).unwrap();
                assert!((0. ..=FRAC_PI_2).contains(&alt));
                assert_eq!(host_tilt(alt, az), (tx, ty), "tilt {tx},{ty}");
            }
        }
    }

    #[test]
    fn upright_flat_and_no_number() {
        assert_eq!(angles(0., 0.), Some((FRAC_PI_2, 0.)));
        let (alt, az) = angles(90., 0.).unwrap();
        assert!(alt.abs() < 1e-9 && az.abs() < 1e-9);
        let (alt, _) = angles(90., 90.).unwrap();
        assert!(alt.abs() < 1e-9, "a lean past 1 is capped");
        assert_eq!(angles(f64::NAN, 0.), None);
        assert_eq!(angles(0., f64::INFINITY), None);
    }

    #[test]
    fn a_stroke_as_the_host_takes_it() {
        let mut pen = WindowsPen::default();
        let hover = pen.hover(at(0.2, 0., 100.), true, false);
        let Route::Pen(m) = &hover else { panic!() };
        assert_eq!(m[0].phase, "hover");
        let s = m[0].samples.as_ref().unwrap()[0];
        assert_eq!((s.p, s.t), (None, None), "a hover has no pressure nor time");
        assert_eq!(s.x, 0.2);

        let Route::Pen(m) = pen.tip_down(at(0.3, 205., 1000.), true, false) else {
            panic!()
        };
        assert_eq!(m.len(), 1);
        let s = m[0].samples.as_ref().unwrap()[0];
        assert_eq!(m[0].phase, "down");
        assert!((s.p.unwrap() - 205. / 1024.).abs() < 1e-9);
        assert_eq!(s.t, None);
        assert!(s.alt.is_some() && s.az.is_some());
        assert!(pen.down());

        assert_eq!(
            phases(&pen.tip_down(at(0.3, 300., 1001.), true, false)),
            Vec::<&str>::new()
        );

        let Route::Pen(m) = pen.moves(&[at(0.4, 512., 1004.2), at(0.5, 2000., 1008.34)]) else {
            panic!()
        };
        let s = m[0].samples.as_ref().unwrap();
        assert_eq!(m[0].phase, "move");
        assert_eq!((s[0].t, s[1].t), (Some(4.2), Some(8.3)));
        assert_eq!((s[0].p, s[1].p), (Some(0.5), Some(1.)), "over full is full");

        let Route::Pen(m) = pen.tip_up(at(0.5, 0., 1012.5)) else {
            panic!()
        };
        let s = m[0].samples.as_ref().unwrap()[0];
        assert_eq!((m[0].phase.as_str(), s.p, s.t), ("up", None, Some(12.5)));
        assert!(!pen.down());
        assert_eq!(
            pen.gone()
                .iter()
                .map(|m| m.phase.as_str())
                .collect::<Vec<_>>(),
            ["leave"]
        );
        assert_eq!(pen.gone(), vec![], "nothing more to say");
    }

    #[test]
    fn moves_go_in_messages_of_32_at_most() {
        let mut pen = WindowsPen::default();
        pen.tip_down(at(0., 100., 0.), true, false);
        let readings: Vec<Reading> = (0..70)
            .map(|i| at(i as f64 / 70., 100., i as f64))
            .collect();
        let Route::Pen(m) = pen.moves(&readings) else {
            panic!()
        };
        let sizes: Vec<usize> = m
            .iter()
            .map(|m| m.samples.as_ref().unwrap().len())
            .collect();
        assert_eq!(sizes, [32, 32, 6]);
        assert!(
            m.iter().all(|m| m.checked().is_some()),
            "the host takes each"
        );
    }

    #[test]
    fn the_mouse_when_off_or_the_host_takes_no_pen() {
        let mut pen = WindowsPen::default();
        assert_eq!(
            pen.hover(at(0.2, 0., 0.), false, false),
            Route::Mouse(vec![])
        );
        assert_eq!(
            pen.tip_down(at(0.2, 100., 0.), false, false),
            Route::Mouse(vec![])
        );
        assert_eq!(pen.moves(&[at(0.3, 100., 1.)]), Route::Mouse(vec![]));
        assert_eq!(
            pen.hover(at(0.3, 0., 1.), true, false),
            Route::Mouse(vec![]),
            "held to its stroke"
        );
        assert_eq!(pen.tip_up(at(0.3, 0., 2.)), Route::Mouse(vec![]));
        assert_eq!(pen.gone(), vec![]);
    }

    #[test]
    fn the_route_is_fixed_as_the_tip_lands() {
        let mut pen = WindowsPen::default();
        pen.tip_down(at(0.2, 100., 0.), true, false);
        // The switch goes off mid-stroke: the stroke stays the pen's to its end.
        assert_eq!(phases(&pen.moves(&[at(0.3, 100., 1.)])), ["move"]);
        assert_eq!(phases(&pen.tip_up(at(0.3, 0., 2.))), ["up"]);
        // And the other way.
        let mut pen = WindowsPen::default();
        assert_eq!(
            pen.tip_down(at(0.2, 100., 0.), false, false),
            Route::Mouse(vec![])
        );
        assert_eq!(pen.moves(&[at(0.3, 100., 1.)]), Route::Mouse(vec![]));
    }

    #[test]
    fn the_eraser_is_the_mouse_and_ends_a_hover() {
        let mut pen = WindowsPen::default();
        assert_eq!(pen.hover(at(0.2, 0., 0.), true, true), Route::Mouse(vec![]));
        assert_eq!(
            pen.tip_down(at(0.2, 100., 0.), true, true),
            Route::Mouse(vec![])
        );
        assert_eq!(pen.moves(&[at(0.3, 100., 1.)]), Route::Mouse(vec![]));
        assert_eq!(pen.tip_up(at(0.3, 0., 2.)), Route::Mouse(vec![]));
        // A pen hover, then the pen turned over: the host hears it leave first.
        let mut pen = WindowsPen::default();
        pen.hover(at(0.2, 0., 0.), true, false);
        assert_eq!(
            phases(&pen.hover(at(0.2, 0., 1.), true, true)),
            ["mouse", "leave"]
        );
        assert_eq!(pen.hover(at(0.2, 0., 2.), true, true), Route::Mouse(vec![]));
        // A pen hover, then the tip lands as the mouse's (a barrel press): leave, then the mouse.
        let mut pen = WindowsPen::default();
        pen.hover(at(0.2, 0., 0.), true, false);
        assert_eq!(
            phases(&pen.tip_down(at(0.2, 100., 1.), true, true)),
            ["mouse", "leave"]
        );
        assert_eq!(pen.moves(&[at(0.3, 100., 2.)]), Route::Mouse(vec![]));
        assert_eq!(pen.tip_up(at(0.3, 0., 3.)), Route::Mouse(vec![]));
    }

    #[test]
    fn the_pen_going_with_its_tip_down_cancels_then_leaves() {
        let mut pen = WindowsPen::default();
        pen.tip_down(at(0.2, 100., 0.), true, false);
        let m = pen.gone();
        assert_eq!(
            m.iter().map(|m| m.phase.as_str()).collect::<Vec<_>>(),
            ["cancel", "leave"]
        );
        assert!(m.iter().all(|m| m.checked().is_some()));
        assert_eq!(
            pen.moves(&[at(0.3, 100., 1.)]),
            Route::Pen(vec![]),
            "nothing after"
        );
        assert_eq!(pen.tip_up(at(0.3, 0., 2.)), Route::Pen(vec![]));
        // The next stroke starts afresh.
        assert_eq!(
            phases(&pen.tip_down(at(0.3, 100., 3.), true, false)),
            ["down"]
        );
    }

    #[test]
    fn a_mouse_stroke_that_lost_its_up_ends_at_the_next_down() {
        let mut pen = WindowsPen::default();
        assert!(matches!(
            pen.tip_down(at(0.3, 300., 0.), false, false),
            Route::Mouse(_)
        ));
        // Its up went to another window; the switch is turned on and the tip lands again.
        assert_eq!(
            phases(&pen.tip_down(at(0.4, 300., 50.), true, false)),
            ["down"]
        );
    }

    #[test]
    fn a_contact_this_never_took_is_the_mouses() {
        // A down outside the picture went to Windows: its moves and lift go there too.
        let mut pen = WindowsPen::default();
        assert_eq!(pen.moves(&[at(0.3, 100., 1.)]), Route::Mouse(vec![]));
        assert_eq!(pen.tip_up(at(0.3, 0., 2.)), Route::Mouse(vec![]));
    }

    #[test]
    fn no_pressure_nor_tilt_from_the_pen() {
        let mut pen = WindowsPen::default();
        let r = Reading {
            x: 2.,
            y: f64::NAN,
            pressure: None,
            tilt: None,
            ms: 0.,
        };
        let Route::Pen(m) = pen.tip_down(r, true, false) else {
            panic!()
        };
        let s = m[0].samples.as_ref().unwrap()[0];
        assert_eq!((s.x, s.y, s.p, s.alt, s.az), (1., 0., None, None, None));
        assert!(m[0].checked().is_some());
    }
}
