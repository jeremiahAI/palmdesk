//! A device's pinch and turn (`InputEvent::Magnify`, `InputEvent::Rotate`) as two touch contacts
//! on the PC, which is how Windows apps (Photos, Maps, Edge, the Store's) take a zoom and a turn;
//! and kind 28's trackpad gestures as the shortcuts Windows' own touchpad gestures stand for. Pure:
//! it decides, `synthetic` injects.
use crate::payloads::{InputEvent, PinchPhase, TrackpadGesture};

/// Where the two fingers are, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fingers {
    pub a: (i32, i32),
    pub b: (i32, i32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down(Fingers),
    Move(Fingers),
    Up(Fingers),
}

/// The fingers start this fraction of the smaller side of the picture apart from their middle.
pub const START_RADIUS: f64 = 0.12;
/// The least distance from the middle: closer, Windows may read two fingers as one.
pub const MIN_RADIUS: f64 = 12.;

/// One pinch open from one device: magnify and rotate share its two fingers, and either may be
/// open alone or both at once (one hand pinching and turning).
#[derive(Debug, Default)]
pub struct TwoFingers {
    owner: Option<usize>,
    magnifying: bool,
    rotating: bool,
    center: (f64, f64),
    /// The picture when the pinch began: no finger is put outside it.
    bounds: Option<Area>,
    radius: f64,
    max_radius: f64,
    /// Radians in screen coordinates (y down): positive turns clockwise as seen.
    angle: f64,
    last: Option<Fingers>,
}

/// The picture's rectangle on the screen, and the screen's own bounds, in pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Area {
    pub left: f64,
    pub top: f64,
    pub width: f64,
    pub height: f64,
}

impl TwoFingers {
    pub fn active(&self) -> bool {
        self.magnifying || self.rotating
    }

    /// One event from `device` with the picture at `picture`; anything not a pinch or a turn, or
    /// from another device while one is open, posts nothing.
    pub fn take(&mut self, event: &InputEvent, device: usize, picture: Area) -> Vec<Touch> {
        let (phase, x, y, change) = match *event {
            InputEvent::Magnify {
                phase,
                x,
                y,
                amount,
            } => (phase, x, y, Change::Scale(amount)),
            InputEvent::Rotate {
                phase,
                x,
                y,
                degrees,
            } => (phase, x, y, Change::Turn(degrees)),
            _ => return vec![],
        };
        if self.active() && self.owner != Some(device) {
            return vec![];
        }
        let magnify = matches!(change, Change::Scale(_));
        let mut out = vec![];
        match phase {
            PinchPhase::Began => {
                if !self.active() {
                    if !(x.is_finite() && y.is_finite())
                        || picture.width < 1.
                        || picture.height < 1.
                    {
                        return vec![];
                    }
                    let side = picture.width.min(picture.height);
                    self.owner = Some(device);
                    self.bounds = Some(picture);
                    self.center = (
                        picture.left + x.clamp(0., 1.) * picture.width,
                        picture.top + y.clamp(0., 1.) * picture.height,
                    );
                    self.radius = (side * START_RADIUS).max(MIN_RADIUS);
                    self.max_radius = (side / 2.).max(self.radius);
                    self.angle = 0.;
                    let f = self.fingers();
                    self.last = Some(f);
                    out.push(Touch::Down(f));
                }
                if magnify {
                    self.magnifying = true;
                } else {
                    self.rotating = true;
                }
            }
            PinchPhase::Changed => {
                let open = if magnify {
                    self.magnifying
                } else {
                    self.rotating
                };
                if !open {
                    return vec![];
                }
                match change {
                    Change::Scale(a) if a.is_finite() => {
                        self.radius = (self.radius * (1. + a.clamp(-0.9, 10.)))
                            .clamp(MIN_RADIUS, self.max_radius)
                    }
                    // The Mac's degrees turn counterclockwise as seen; y runs down here.
                    Change::Turn(d) if d.is_finite() => {
                        self.angle -= d.clamp(-180., 180.).to_radians()
                    }
                    _ => return vec![],
                }
                let f = self.fingers();
                if self.last != Some(f) {
                    self.last = Some(f);
                    out.push(Touch::Move(f));
                }
            }
            PinchPhase::Ended => {
                if magnify {
                    self.magnifying = false;
                } else {
                    self.rotating = false;
                }
                if !self.active()
                    && let Some(f) = self.last.take()
                {
                    self.owner = None;
                    out.push(Touch::Up(f));
                }
            }
        }
        out
    }

    /// The device left, the PC locked or the host is going: the fingers lift.
    pub fn release(&mut self, device: Option<usize>) -> Vec<Touch> {
        if device.is_some() && device != self.owner {
            return vec![];
        }
        self.magnifying = false;
        self.rotating = false;
        self.owner = None;
        self.last.take().map(Touch::Up).into_iter().collect()
    }

    fn fingers(&self) -> Fingers {
        let (dx, dy) = (
            self.radius * self.angle.cos(),
            self.radius * self.angle.sin(),
        );
        // A pinch at the picture's edge: the outer finger stays on the picture's last pixel,
        // never on a window beside it.
        let p = |sx: f64, sy: f64| {
            let (sx, sy) = match self.bounds {
                Some(b) => (
                    sx.clamp(b.left, b.left + b.width - 1.),
                    sy.clamp(b.top, b.top + b.height - 1.),
                ),
                None => (sx, sy),
            };
            (sx.round() as i32, sy.round() as i32)
        };
        Fingers {
            a: p(self.center.0 - dx, self.center.1 - dy),
            b: p(self.center.0 + dx, self.center.1 + dy),
        }
    }
}

enum Change {
    Scale(f64),
    Turn(f64),
}

/// At most this many gestures a second from one device, as the Mac host: a stroke makes one, so
/// more is a runaway or hostile client.
pub const GESTURES_PER_SECOND: usize = 4;

/// Whether one more gesture at `now` (seconds) fits under `GESTURES_PER_SECOND`, given the times
/// of that device's recent ones; a gesture let through is recorded.
pub fn gesture_allowed(recent: &mut Vec<f64>, now: f64) -> bool {
    recent.retain(|at| now - at < 1.);
    if recent.len() >= GESTURES_PER_SECOND {
        return false;
    }
    recent.push(now);
    true
}

/// Virtual-key codes.
const WIN: u16 = 0x5b;
const CONTROL: u16 = 0xa2;
const TAB: u16 = 0x09;
const LEFT: u16 = 0x25;
const RIGHT: u16 = 0x27;
const D: u16 = 0x44;

/// The keys a trackpad gesture stands for on Windows, pressed in order and let go in reverse:
/// what Windows' own three-finger touchpad gestures do. Swipe left: the next desktop, to the right
/// (natural direction, as the Mac's next Space); right: the previous one. Up: Task View, the
/// Mission Control of Windows. Down and spread: the desktop. Pinch (the Mac's Apps): Start.
pub fn chord(gesture: &TrackpadGesture) -> Option<&'static [u16]> {
    Some(match gesture.gesture.as_str() {
        TrackpadGesture::SWIPE_LEFT => &[WIN, CONTROL, RIGHT],
        TrackpadGesture::SWIPE_RIGHT => &[WIN, CONTROL, LEFT],
        TrackpadGesture::SWIPE_UP => &[WIN, TAB],
        TrackpadGesture::SWIPE_DOWN | TrackpadGesture::SPREAD => &[WIN, D],
        TrackpadGesture::PINCH => &[WIN],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const PICTURE: Area = Area {
        left: 100.,
        top: 50.,
        width: 1000.,
        height: 500.,
    };
    fn magnify(phase: PinchPhase, amount: f64) -> InputEvent {
        InputEvent::Magnify {
            phase,
            x: 0.5,
            y: 0.5,
            amount,
        }
    }
    fn rotate(phase: PinchPhase, degrees: f64) -> InputEvent {
        InputEvent::Rotate {
            phase,
            x: 0.5,
            y: 0.5,
            degrees,
        }
    }
    fn gap(f: Fingers) -> f64 {
        (((f.b.0 - f.a.0) as f64).powi(2) + ((f.b.1 - f.a.1) as f64).powi(2)).sqrt()
    }

    #[test]
    fn a_pinch_at_the_edge_keeps_both_fingers_on_the_picture() {
        let mut t = TwoFingers::default();
        let corner = InputEvent::Magnify {
            phase: PinchPhase::Began,
            x: 0.,
            y: 1.,
            amount: 0.,
        };
        let mut all = t.take(&corner, 1, PICTURE);
        for _ in 0..20 {
            all.extend(t.take(&magnify(PinchPhase::Changed, 0.5), 1, PICTURE));
        }
        all.extend(t.take(&magnify(PinchPhase::Ended, 0.), 1, PICTURE));
        let inside = |(x, y): (i32, i32)| (100..1100).contains(&x) && (50..550).contains(&y);
        for touch in all {
            let (Touch::Down(f) | Touch::Move(f) | Touch::Up(f)) = touch;
            assert!(inside(f.a) && inside(f.b), "{f:?}");
        }
    }

    #[test]
    fn a_device_gets_four_gestures_a_second() {
        let mut recent = vec![];
        assert!((0..4).all(|i| gesture_allowed(&mut recent, f64::from(i) * 0.1)));
        assert!(!gesture_allowed(&mut recent, 0.5));
        assert!(gesture_allowed(&mut recent, 1.05));
    }

    #[test]
    fn a_pinch_spreads_the_fingers_about_its_place_and_lifts_them() {
        let mut t = TwoFingers::default();
        let down = t.take(&magnify(PinchPhase::Began, 0.), 1, PICTURE);
        let [Touch::Down(f)] = down[..] else {
            panic!("{down:?}")
        };
        assert_eq!(
            f,
            Fingers {
                a: (540, 300),
                b: (660, 300)
            }
        );
        let moved = t.take(&magnify(PinchPhase::Changed, 0.5), 1, PICTURE);
        let [Touch::Move(f)] = moved[..] else {
            panic!()
        };
        assert_eq!(gap(f), 180.);
        assert_eq!((f.a.0 + f.b.0) / 2, 600);
        let [Touch::Move(f)] = t.take(&magnify(PinchPhase::Changed, -0.5), 1, PICTURE)[..] else {
            panic!()
        };
        assert_eq!(gap(f), 90.);
        assert!(matches!(
            t.take(&magnify(PinchPhase::Ended, 0.), 1, PICTURE)[..],
            [Touch::Up(_)]
        ));
        assert!(!t.active());
    }

    #[test]
    fn the_spread_stays_on_the_picture_and_never_collapses() {
        let mut t = TwoFingers::default();
        t.take(&magnify(PinchPhase::Began, 0.), 1, PICTURE);
        let [Touch::Move(f)] = t.take(&magnify(PinchPhase::Changed, 10.), 1, PICTURE)[..] else {
            panic!()
        };
        assert_eq!(gap(f), 500.);
        assert!(
            t.take(&magnify(PinchPhase::Changed, 1.), 1, PICTURE)
                .is_empty()
        );
        let [Touch::Move(f)] = t.take(&magnify(PinchPhase::Changed, -0.9), 1, PICTURE)[..] else {
            panic!()
        };
        assert_eq!(gap(f), 50.);
        for _ in 0..5 {
            t.take(&magnify(PinchPhase::Changed, -0.9), 1, PICTURE);
        }
        assert_eq!(gap(t.last.unwrap()), 2. * MIN_RADIUS);
    }

    #[test]
    fn a_turn_shares_the_fingers_and_the_last_end_lifts_them() {
        let mut t = TwoFingers::default();
        assert_eq!(t.take(&magnify(PinchPhase::Began, 0.), 1, PICTURE).len(), 1);
        assert!(
            t.take(&rotate(PinchPhase::Began, 0.), 1, PICTURE)
                .is_empty()
        );
        // 90° counterclockwise as seen: the right finger goes up (y smaller).
        let [Touch::Move(f)] = t.take(&rotate(PinchPhase::Changed, 90.), 1, PICTURE)[..] else {
            panic!()
        };
        assert_eq!(
            f,
            Fingers {
                a: (600, 360),
                b: (600, 240)
            }
        );
        assert!(
            t.take(&magnify(PinchPhase::Ended, 0.), 1, PICTURE)
                .is_empty()
        );
        assert!(t.active());
        assert!(matches!(
            t.take(&rotate(PinchPhase::Ended, 0.), 1, PICTURE)[..],
            [Touch::Up(_)]
        ));
    }

    #[test]
    fn strays_and_other_devices_post_nothing() {
        let mut t = TwoFingers::default();
        assert!(
            t.take(&magnify(PinchPhase::Changed, 0.1), 1, PICTURE)
                .is_empty()
        );
        assert!(
            t.take(&magnify(PinchPhase::Ended, 0.), 1, PICTURE)
                .is_empty()
        );
        t.take(&magnify(PinchPhase::Began, 0.), 1, PICTURE);
        assert!(
            t.take(&magnify(PinchPhase::Changed, 0.1), 2, PICTURE)
                .is_empty()
        );
        assert!(
            t.take(&magnify(PinchPhase::Ended, 0.), 2, PICTURE)
                .is_empty()
        );
        assert!(
            t.take(&magnify(PinchPhase::Changed, f64::NAN), 1, PICTURE)
                .is_empty()
        );
        assert!(t.release(Some(2)).is_empty());
        assert!(matches!(t.release(Some(1))[..], [Touch::Up(_)]));
        assert!(t.release(None).is_empty());
        let mut empty = TwoFingers::default();
        let none = Area {
            width: 0.,
            ..PICTURE
        };
        assert!(
            empty
                .take(&magnify(PinchPhase::Began, 0.), 1, none)
                .is_empty()
        );
        assert!(!empty.active());
    }

    #[test]
    fn gestures_are_windows_shortcuts() {
        let g = |name: &str| {
            chord(&TrackpadGesture {
                gesture: name.into(),
                fingers: Some(3),
            })
        };
        assert_eq!(g("swipeLeft"), Some(&[WIN, CONTROL, RIGHT][..]));
        assert_eq!(g("swipeRight"), Some(&[WIN, CONTROL, LEFT][..]));
        assert_eq!(g("swipeUp"), Some(&[WIN, TAB][..]));
        assert_eq!(g("spread"), g("swipeDown"));
        assert_eq!(g("pinch"), Some(&[WIN][..]));
        assert_eq!(g("twirl"), None);
        assert!(TrackpadGesture::NAMES.iter().all(|n| g(n).is_some()));
    }
}
