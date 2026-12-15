//! A touchpad's gestures as the host takes them, the way the Mac viewer and the iOS app send them.
//!
//! - Two fingers scroll as a gesture: `scrollGesture(began)` → `scroll` deltas… → `ended`, then,
//!   after a flick, `momentumBegan` → decaying deltas… → `momentumEnded`, the viewer making the
//!   momentum itself (the iOS app's ScrollMomentum). A precision touchpad's two fingers reach a
//!   Win32 window as fine `WM_MOUSEWHEEL` steps with no lift, so the fingers have lifted when no
//!   step came for `LIFT_GAP`. A mouse's wheel notch stays a bare `scroll`, as before.
//! - A pinch goes to the host as `magnify` only under Pinch: Zoom on host, and only to a host whose
//!   window list says `pinch` 1 or more (`pinch_owner`); otherwise the picture zooms here.
//! - Three- and four-finger swipes never reach a window (Windows keeps them for its own desktops),
//!   so no kind 28 (`TrackpadGesture`) is sent.
//!
//! Pure: the window feeds it messages and its 25 ms timer, and sends what it returns.
use sill_core::payloads::{InputEvent, PinchPhase, ScrollPhase};
use std::time::{Duration, Instant};

/// No touchpad step for this long: the fingers have lifted.
pub const LIFT_GAP: Duration = Duration::from_millis(90);
/// Lift-off speed, in frames per second, below which a scroll just stops (the iOS app's
/// 150 pt/s on a ~1000 pt frame).
pub const MIN_SPEED: f64 = 0.15;
/// Velocity kept per 1/60 s, as the iOS app's coast: a 1.5–2 s tail, like a Mac trackpad's.
pub const DECAY_PER_TICK: f64 = 0.96;
/// Stop once a 1/60 s tick would move less than this fraction of the frame.
pub const STOP_BELOW: f64 = 0.0003;
/// Velocity is measured over the steps of this last stretch of the stroke.
const VELOCITY_WINDOW: Duration = Duration::from_millis(100);

/// Who a pinch belongs to (the iOS app's PinchRouting).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Owner {
    /// The picture zooms on this PC; nothing is sent.
    Picture,
    /// The host gets `magnify`; the picture is left as it is.
    Host,
}

/// Pinch: Zoom on host (`zoom_on_host`), for a host whose window list says `pinch` (`host_pinch`).
pub fn pinch_owner(zoom_on_host: bool, host_pinch: Option<u64>) -> Owner {
    if zoom_on_host && host_pinch.is_some_and(|g| g >= 1) {
        Owner::Host
    } else {
        Owner::Picture
    }
}

#[derive(Debug, Default)]
pub struct Scroll {
    /// Between `began` and `ended`: the fingers are on the touchpad.
    fingers: bool,
    /// Between `momentumBegan` and `momentumEnded`.
    coasting: bool,
    xy: [f64; 2],
    last_step: Option<Instant>,
    last_tick: Option<Instant>,
    /// Recent steps, for the lift-off velocity.
    recent: Vec<(Instant, [f64; 2])>,
    /// Frames per second, decaying while coasting.
    velocity: [f64; 2],
}

impl Scroll {
    /// Whether the window's timer has work: fingers waiting for their lift, or a coast.
    pub fn active(&self) -> bool {
        self.fingers || self.coasting
    }

    /// One wheel step at `xy` (fractions of the frame) of `delta` (fractions of the frame,
    /// natural sign). A touchpad's opens or continues a gesture; a mouse's ends any gesture first
    /// and goes bare.
    pub fn step(
        &mut self,
        now: Instant,
        xy: [f64; 2],
        delta: [f64; 2],
        touchpad: bool,
    ) -> Vec<InputEvent> {
        if !(delta[0].is_finite() && delta[1].is_finite()) {
            return vec![];
        }
        let mut out = self.stop_coast();
        if !touchpad {
            out.extend(self.lift(now, false));
            out.push(scroll(xy, delta));
            return out;
        }
        if !self.fingers {
            self.fingers = true;
            self.xy = xy;
            self.recent.clear();
            out.push(boundary(ScrollPhase::Began, xy));
        }
        self.last_step = Some(now);
        self.recent.push((now, delta));
        self.recent
            .retain(|(at, _)| now.saturating_duration_since(*at) <= VELOCITY_WINDOW);
        // The host routes a whole gesture to where it began: every delta goes there.
        out.push(scroll(self.xy, delta));
        out
    }

    /// The window's timer: the fingers' lift once no step came for `LIFT_GAP`, then the coast.
    pub fn tick(&mut self, now: Instant) -> Vec<InputEvent> {
        let mut out = vec![];
        if self.fingers
            && self
                .last_step
                .is_none_or(|at| now.saturating_duration_since(at) >= LIFT_GAP)
        {
            out.extend(self.lift(now, true));
            return out;
        }
        if self.coasting {
            let dt = self
                .last_tick
                .map_or(1. / 60., |at| {
                    now.saturating_duration_since(at).as_secs_f64()
                })
                .min(0.1);
            self.last_tick = Some(now);
            let keep = DECAY_PER_TICK.powf(dt * 60.);
            self.velocity = [self.velocity[0] * keep, self.velocity[1] * keep];
            let per_tick = self.velocity[0].hypot(self.velocity[1]) / 60.;
            if per_tick < STOP_BELOW {
                out.extend(self.stop_coast());
            } else {
                out.push(scroll(
                    self.xy,
                    [self.velocity[0] * dt, self.velocity[1] * dt],
                ));
            }
        }
        out
    }

    /// Anything else the fingers or the window do (a click, a pinch, focus lost) ends the scroll
    /// and its coast at once.
    pub fn cancel(&mut self, now: Instant) -> Vec<InputEvent> {
        let mut out = self.stop_coast();
        out.extend(self.lift(now, false));
        out
    }

    /// The fingers lift: `ended`, and with `coast` after a flick the momentum's first step.
    fn lift(&mut self, now: Instant, coast: bool) -> Vec<InputEvent> {
        if !self.fingers {
            return vec![];
        }
        self.fingers = false;
        let mut out = vec![boundary(ScrollPhase::Ended, self.xy)];
        let velocity = self.lift_velocity();
        self.recent.clear();
        if coast && velocity[0].hypot(velocity[1]) > MIN_SPEED {
            self.coasting = true;
            self.velocity = velocity;
            self.last_tick = Some(now);
            out.push(boundary(ScrollPhase::MomentumBegan, self.xy));
            out.push(scroll(self.xy, [velocity[0] / 60., velocity[1] / 60.]));
        }
        out
    }

    fn stop_coast(&mut self) -> Vec<InputEvent> {
        if !self.coasting {
            return vec![];
        }
        self.coasting = false;
        self.velocity = [0., 0.];
        vec![boundary(ScrollPhase::MomentumEnded, self.xy)]
    }

    /// Frames per second over the stroke's last `VELOCITY_WINDOW`, from its first step there to
    /// its last; one step alone is no flick.
    fn lift_velocity(&self) -> [f64; 2] {
        let (Some(first), Some(last)) = (self.recent.first(), self.recent.last()) else {
            return [0., 0.];
        };
        let span = last.0.saturating_duration_since(first.0).as_secs_f64();
        if self.recent.len() < 2 || span <= 0. {
            return [0., 0.];
        }
        // The first step's motion happened before it arrived: the span counts the rest.
        let moved = self.recent[1..]
            .iter()
            .fold([0., 0.], |a, (_, d)| [a[0] + d[0], a[1] + d[1]]);
        [moved[0] / span, moved[1] / span]
    }
}

fn scroll(xy: [f64; 2], d: [f64; 2]) -> InputEvent {
    InputEvent::Scroll {
        x: xy[0].clamp(0., 1.),
        y: xy[1].clamp(0., 1.),
        dx: d[0],
        dy: d[1],
    }
}
fn boundary(phase: ScrollPhase, xy: [f64; 2]) -> InputEvent {
    InputEvent::ScrollGesture {
        phase,
        x: xy[0].clamp(0., 1.),
        y: xy[1].clamp(0., 1.),
    }
}

/// A pinch to the host: a touchpad's pinch reaches a Win32 window as Ctrl+wheel steps, each a
/// change of size, with no begin or end, so the pinch ends when no step came for `LIFT_GAP`.
#[derive(Debug, Default)]
pub struct Pinch {
    open: bool,
    xy: [f64; 2],
    last_step: Option<Instant>,
}

/// One notch of Ctrl+wheel (120) is this change of size: 10 % larger, as browsers zoom a notch.
pub const AMOUNT_PER_NOTCH: f64 = 0.1;

impl Pinch {
    pub fn active(&self) -> bool {
        self.open
    }
    /// One Ctrl+wheel step of `delta` (positive: spread, larger) with the fingers at `xy`.
    pub fn step(&mut self, now: Instant, xy: [f64; 2], delta: i32) -> Vec<InputEvent> {
        let mut out = vec![];
        if !self.open {
            self.open = true;
            self.xy = [xy[0].clamp(0., 1.), xy[1].clamp(0., 1.)];
            out.push(magnify(PinchPhase::Began, self.xy, 0.));
        }
        self.last_step = Some(now);
        let amount = (f64::from(delta) / 120. * AMOUNT_PER_NOTCH).clamp(-0.5, 0.5);
        out.push(magnify(PinchPhase::Changed, self.xy, amount));
        out
    }
    pub fn tick(&mut self, now: Instant) -> Vec<InputEvent> {
        if self.open
            && self
                .last_step
                .is_none_or(|at| now.saturating_duration_since(at) >= LIFT_GAP)
        {
            return self.cancel();
        }
        vec![]
    }
    pub fn cancel(&mut self) -> Vec<InputEvent> {
        if !self.open {
            return vec![];
        }
        self.open = false;
        vec![magnify(PinchPhase::Ended, self.xy, 0.)]
    }
}
fn magnify(phase: PinchPhase, xy: [f64; 2], amount: f64) -> InputEvent {
    InputEvent::Magnify {
        phase,
        x: xy[0],
        y: xy[1],
        amount,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn names(events: &[InputEvent]) -> Vec<String> {
        events
            .iter()
            .map(|e| match e {
                InputEvent::Scroll { .. } => "scroll".into(),
                InputEvent::ScrollGesture { phase, .. } => format!("{phase:?}"),
                InputEvent::Magnify { phase, .. } => format!("magnify {phase:?}"),
                e => format!("{e:?}"),
            })
            .collect()
    }
    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn a_flick_scrolls_lifts_and_coasts_to_a_stop() {
        let t0 = Instant::now();
        let mut s = Scroll::default();
        assert_eq!(
            names(&s.step(t0, [0.5, 0.5], [0., 0.01], true)),
            ["Began", "scroll"]
        );
        for i in 1..6 {
            assert_eq!(
                names(&s.step(at(t0, i * 10), [0.6, 0.6], [0., 0.01], true)),
                ["scroll"]
            );
        }
        // Every delta goes where the gesture began.
        assert!(matches!(
            s.step(at(t0, 60), [0.9, 0.9], [0., 0.01], true)[0],
            InputEvent::Scroll { x: 0.5, y: 0.5, .. }
        ));
        assert!(s.tick(at(t0, 100)).is_empty());
        let lift = s.tick(at(t0, 160));
        assert_eq!(names(&lift), ["Ended", "MomentumBegan", "scroll"]);
        let InputEvent::Scroll { dy, .. } = lift[2] else {
            panic!()
        };
        assert!((dy - 1. / 60.).abs() < 1e-9, "1 frame/s lift-off: {dy}");
        let mut ticks = 0;
        let mut end = vec![];
        while ticks < 1000 {
            ticks += 1;
            end = s.tick(at(t0, 160 + ticks * 25));
            if names(&end) != ["scroll"] {
                break;
            }
        }
        assert_eq!(names(&end), ["MomentumEnded"]);
        // 0.96 per 1/60 s from 1 frame/s to 0.018 frame/s: ~1.7 s.
        assert!((60..=75).contains(&ticks), "{ticks} ticks");
        assert!(!s.active());
    }

    #[test]
    fn a_slow_drag_stops_without_a_coast_and_a_new_stroke_ends_the_coast() {
        let t0 = Instant::now();
        let mut s = Scroll::default();
        s.step(t0, [0.5, 0.5], [0., 0.001], true);
        s.step(at(t0, 50), [0.5, 0.5], [0., 0.001], true);
        assert_eq!(names(&s.tick(at(t0, 200))), ["Ended"]);
        assert!(!s.active());
        for i in 0..5 {
            s.step(at(t0, 300 + i * 10), [0.5, 0.5], [0., 0.02], true);
        }
        assert_eq!(names(&s.tick(at(t0, 440)))[..2], ["Ended", "MomentumBegan"]);
        assert_eq!(
            names(&s.step(at(t0, 460), [0.5, 0.5], [0., 0.01], true)),
            ["MomentumEnded", "Began", "scroll"]
        );
        assert_eq!(names(&s.cancel(at(t0, 470))), ["Ended"]);
        assert!(s.cancel(at(t0, 480)).is_empty());
    }

    #[test]
    fn a_mouse_notch_stays_a_bare_scroll_and_closes_an_open_gesture() {
        let t0 = Instant::now();
        let mut s = Scroll::default();
        assert_eq!(
            names(&s.step(t0, [0.5, 0.5], [0., 0.05], false)),
            ["scroll"]
        );
        assert!(!s.active());
        s.step(t0, [0.5, 0.5], [0., 0.01], true);
        assert_eq!(
            names(&s.step(at(t0, 5), [0.5, 0.5], [0., 0.05], false)),
            ["Ended", "scroll"]
        );
        assert!(s.step(t0, [0.5, 0.5], [f64::NAN, 0.], true).is_empty());
    }

    #[test]
    fn a_pinch_goes_to_the_host_only_when_chosen_and_taken() {
        assert_eq!(pinch_owner(false, Some(1)), Owner::Picture);
        assert_eq!(pinch_owner(true, None), Owner::Picture);
        assert_eq!(pinch_owner(true, Some(0)), Owner::Picture);
        assert_eq!(pinch_owner(true, Some(1)), Owner::Host);
    }

    #[test]
    fn ctrl_wheel_steps_are_one_magnify_stroke() {
        let t0 = Instant::now();
        let mut p = Pinch::default();
        let first = p.step(t0, [0.25, 0.75], 60);
        assert_eq!(names(&first), ["magnify Began", "magnify Changed"]);
        assert!(
            matches!(first[1], InputEvent::Magnify { amount, x: 0.25, .. } if (amount - 0.05).abs() < 1e-9)
        );
        let second = p.step(at(t0, 20), [0.9, 0.9], -120);
        assert!(
            matches!(second[..], [InputEvent::Magnify { phase: PinchPhase::Changed, amount, x: 0.25, .. }] if (amount + 0.1).abs() < 1e-9)
        );
        assert!(p.tick(at(t0, 60)).is_empty());
        assert_eq!(names(&p.tick(at(t0, 120))), ["magnify Ended"]);
        assert!(!p.active() && p.cancel().is_empty());
        let wire = serde_json::to_value(&first[0]).unwrap();
        assert_eq!(
            wire,
            serde_json::json!({"magnify":{"_0":"began","x":0.25,"y":0.75,"amount":0.0}})
        );
    }
}
