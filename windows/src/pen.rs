//! A device's pen (kind 45, the Mac's Pen.swift) as what Windows is sent for it: the pen coming
//! into range and leaving it, and each sample as a hover, the tip down, a drag or the tip up, with
//! pressure and tilt. Pure: it decides, `synthetic` injects. The Mac host's PenTablet, ported.
//!
//! What it keeps true, whatever arrives and in whatever order:
//! - every point lies between an enter and a leave;
//! - a down it posted gets exactly one up: its own, a cancel's, a leave's, the session leaving,
//!   or the host's end;
//! - the pen leaves by itself `IDLE_LEAVE` seconds after its last message, when that was neither a
//!   hover nor with the tip down (an iPad whose Pencil cannot hover says nothing after an up).
use crate::payloads::{InputEvent, PenInput, PenSample, PointerAction};

/// A connection, by the host's session number.
pub type Device = usize;

/// One sample as Windows wants it: pressure 0…1024 and tilt in degrees, −90…90 on each axis
/// (x positive to the right, y positive toward the user, which is down the frame).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PenPoint {
    pub x: f64,
    pub y: f64,
    pub pressure: u32,
    pub tilt_x: i32,
    pub tilt_y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Post {
    /// The pointer moves without contact: the pen is over the glass (its first one enters range).
    Hover(PenPoint),
    /// The tip lands.
    Down(PenPoint),
    /// The tip moves on the glass.
    Drag(PenPoint),
    /// The tip lifts; without a point, where the pen last was.
    Up(Option<PenPoint>),
    /// The pen goes out of range.
    Leave,
}

/// Seconds after the last pen message, when it was neither a hover nor with the tip down, at which
/// the pen leaves by itself.
pub const IDLE_LEAVE: f64 = 1.0;
/// The least pressure a point carries while the tip is down: an app may read 0 as no contact.
pub const PRESSURE_FLOOR: f64 = 0.01;
/// Windows' pen pressure scale.
pub const PRESSURE_MAX: u32 = 1024;

#[derive(Default, Debug)]
pub struct PenTablet {
    in_range: bool,
    tip_down: bool,
    hovering: bool,
    owner: Option<Device>,
    last_at: f64,
}

impl PenTablet {
    pub fn tip_down(&self) -> bool {
        self.tip_down
    }
    pub fn in_range(&self) -> bool {
        self.in_range
    }

    /// One pen message from `device`. A message that is not usable (`PenInput::checked`) posts nothing.
    pub fn take(&mut self, input: &PenInput, device: Device, now: f64) -> Vec<Post> {
        let Some(input) = input.checked() else {
            return vec![];
        };
        // While one device draws, another's pen is not this tablet's.
        if self.tip_down && self.owner.is_some_and(|o| o != device) {
            return vec![];
        }
        let samples = input.samples.unwrap_or_default();
        self.last_at = now;
        let mut posts = vec![];
        match input.phase.as_str() {
            PenInput::HOVER => {
                let Some(s) = samples.first() else {
                    return vec![];
                };
                self.owner = Some(device);
                self.hovering = true;
                self.in_range = true;
                if self.tip_down {
                    // A hover with the tip down: its up was lost. The tip lifts here.
                    self.tip_down = false;
                    posts.push(Post::Up(Some(point(s, false))));
                } else {
                    posts.push(Post::Hover(point(s, false)));
                }
            }
            PenInput::DOWN => {
                let Some(s) = samples.first() else {
                    return vec![];
                };
                if self.tip_down {
                    return vec![];
                }
                self.owner = Some(device);
                self.hovering = false;
                if !self.in_range {
                    // Windows takes a pen's contact only after it is in range at that place.
                    self.in_range = true;
                    posts.push(Post::Hover(point(s, false)));
                }
                self.tip_down = true;
                posts.push(Post::Down(point(s, true)));
            }
            PenInput::MOVE => {
                if samples.is_empty() {
                    return vec![];
                }
                self.owner = Some(device);
                self.hovering = false;
                self.in_range = true;
                for s in &samples {
                    posts.push(if self.tip_down {
                        Post::Drag(point(s, true))
                    } else {
                        Post::Hover(point(s, false))
                    });
                }
            }
            PenInput::UP | PenInput::CANCEL => {
                if !self.tip_down {
                    return vec![];
                }
                self.tip_down = false;
                posts.push(Post::Up(samples.first().map(|s| point(s, false))));
            }
            PenInput::LEAVE => {
                if self.owner.is_some_and(|o| o != device) {
                    return vec![];
                }
                posts = self.let_go();
            }
            _ => {}
        }
        posts
    }

    /// `device` left: its pen's tip lifts and the pen leaves.
    pub fn device_left(&mut self, device: Device) -> Vec<Post> {
        if self.owner != Some(device) {
            return vec![];
        }
        self.let_go()
    }

    /// The host is going, or the PC locked: the tip up, the pen out of range.
    pub fn release_all(&mut self) -> Vec<Post> {
        self.let_go()
    }

    /// The pen leaves when nothing came from it for `IDLE_LEAVE` seconds with the tip up.
    pub fn idle(&mut self, now: f64) -> Vec<Post> {
        if self.in_range && !self.tip_down && !self.hovering && now - self.last_at >= IDLE_LEAVE {
            return self.let_go();
        }
        vec![]
    }

    fn let_go(&mut self) -> Vec<Post> {
        let mut posts = vec![];
        if self.tip_down {
            self.tip_down = false;
            posts.push(Post::Up(None));
        }
        if self.in_range {
            self.in_range = false;
            posts.push(Post::Leave);
        }
        self.owner = None;
        self.hovering = false;
        posts
    }
}

/// A sample as a point: its pressure only while the tip is down (never under `PRESSURE_FLOOR`
/// then; full, as a mouse's, when the device sent none), its angles as tilt.
pub fn point(s: &PenSample, tip_down: bool) -> PenPoint {
    let (tilt_x, tilt_y) = tilt(s.alt, s.az);
    let pressure = if tip_down {
        s.p.unwrap_or(1.).clamp(PRESSURE_FLOOR, 1.)
    } else {
        0.
    };
    PenPoint {
        x: s.x,
        y: s.y,
        pressure: (pressure * PRESSURE_MAX as f64).round() as u32,
        tilt_x,
        tilt_y,
    }
}

/// The Pencil's angles as Windows' tilt. With θ the lean from upright (π/2 − altitude), the lean
/// along each axis is θ's sine along the azimuth (0 along +x, π/2 down the frame, which is toward
/// the user, Windows' +y), as an angle from upright. Upright is 0,0. Without both angles: no tilt.
pub fn tilt(altitude: Option<f64>, azimuth: Option<f64>) -> (i32, i32) {
    let (Some(alt), Some(az)) = (altitude, azimuth) else {
        return (0, 0);
    };
    let lean = (std::f64::consts::FRAC_PI_2 - alt.clamp(0., std::f64::consts::FRAC_PI_2)).sin();
    let degrees = |v: f64| (v.clamp(-1., 1.).asin().to_degrees().round() as i32).clamp(-90, 90);
    (degrees(lean * az.cos()), degrees(lean * az.sin()))
}

/// The pointer event a message amounts to on a desktop that takes no pen (the secure desktop):
/// a down the left button's, an up or a cancel its release, a hover or a move a move, each at the
/// message's last sample; None for a leave.
pub fn pointer_event(input: &PenInput) -> Option<InputEvent> {
    let input = input.checked()?;
    let last = input.samples.as_ref().and_then(|s| s.last()).copied();
    let at = |action, s: PenSample| InputEvent::Pointer {
        action,
        x: s.x,
        y: s.y,
    };
    match input.phase.as_str() {
        PenInput::HOVER | PenInput::MOVE => last.map(|s| at(PointerAction::Move, s)),
        PenInput::DOWN => last.map(|s| at(PointerAction::LeftDown, s)),
        PenInput::UP | PenInput::CANCEL => Some(InputEvent::Pointer {
            action: PointerAction::LeftUp,
            x: last.map_or(0., |s| s.x),
            y: last.map_or(0., |s| s.y),
        }),
        _ => None,
    }
}

/// Whether a kind 45 payload only lets something go (an up, a cancel, a leave): what a session
/// without a source, or a locked PC's unpaired device, may still send.
pub fn lets_go(input: &PenInput) -> bool {
    matches!(
        input.phase.as_str(),
        PenInput::UP | PenInput::CANCEL | PenInput::LEAVE
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn pen(phase: &str, samples: &[(f64, f64, Option<f64>)]) -> PenInput {
        PenInput {
            phase: phase.into(),
            samples: (!samples.is_empty()).then(|| {
                samples
                    .iter()
                    .map(|&(x, y, p)| PenSample {
                        x,
                        y,
                        p,
                        alt: None,
                        az: None,
                        t: None,
                    })
                    .collect()
            }),
        }
    }
    fn kinds(posts: &[Post]) -> Vec<&'static str> {
        posts
            .iter()
            .map(|p| match p {
                Post::Hover(_) => "hover",
                Post::Down(_) => "down",
                Post::Drag(_) => "drag",
                Post::Up(_) => "up",
                Post::Leave => "leave",
            })
            .collect()
    }

    #[test]
    fn a_stroke_enters_draws_and_leaves() {
        let mut t = PenTablet::default();
        assert_eq!(
            kinds(&t.take(&pen("hover", &[(0.1, 0.1, None)]), 1, 0.)),
            ["hover"]
        );
        let down = t.take(&pen("down", &[(0.2, 0.2, Some(0.5))]), 1, 0.1);
        assert_eq!(kinds(&down), ["down"]);
        let Post::Down(p) = down[0] else { panic!() };
        assert_eq!(p.pressure, 512);
        let drag = t.take(
            &pen("move", &[(0.3, 0.3, Some(0.)), (0.4, 0.4, None)]),
            1,
            0.2,
        );
        assert_eq!(kinds(&drag), ["drag", "drag"]);
        let Post::Drag(a) = drag[0] else { panic!() };
        let Post::Drag(b) = drag[1] else { panic!() };
        assert_eq!((a.pressure, b.pressure), (10, 1024));
        assert_eq!(
            kinds(&t.take(&pen("up", &[(0.4, 0.4, None)]), 1, 0.3)),
            ["up"]
        );
        assert_eq!(kinds(&t.take(&pen("leave", &[]), 1, 0.4)), ["leave"]);
        assert!(!t.in_range() && !t.tip_down());
    }

    #[test]
    fn a_down_out_of_range_enters_first_and_a_repeat_is_dropped() {
        let mut t = PenTablet::default();
        assert_eq!(
            kinds(&t.take(&pen("down", &[(0.5, 0.5, Some(1.))]), 1, 0.)),
            ["hover", "down"]
        );
        assert!(
            t.take(&pen("down", &[(0.5, 0.5, Some(1.))]), 1, 0.)
                .is_empty()
        );
        // An up without its down posts nothing.
        let mut idle = PenTablet::default();
        assert!(idle.take(&pen("up", &[(0.5, 0.5, None)]), 1, 0.).is_empty());
    }

    #[test]
    fn another_device_waits_while_one_draws() {
        let mut t = PenTablet::default();
        t.take(&pen("down", &[(0.5, 0.5, None)]), 1, 0.);
        assert!(t.take(&pen("move", &[(0.6, 0.6, None)]), 2, 0.).is_empty());
        assert!(t.take(&pen("leave", &[]), 2, 0.).is_empty());
        assert!(t.device_left(2).is_empty());
        assert_eq!(kinds(&t.device_left(1)), ["up", "leave"]);
    }

    #[test]
    fn a_lost_up_lifts_at_the_next_hover_and_idle_leaves_without_hover() {
        let mut t = PenTablet::default();
        t.take(&pen("down", &[(0.5, 0.5, None)]), 1, 0.);
        assert_eq!(
            kinds(&t.take(&pen("hover", &[(0.5, 0.5, None)]), 1, 1.)),
            ["up"]
        );
        // Hovering stays in range however long.
        assert!(t.idle(100.).is_empty());
        t.take(&pen("down", &[(0.5, 0.5, None)]), 1, 100.);
        t.take(&pen("up", &[(0.5, 0.5, None)]), 1, 100.1);
        assert!(t.idle(100.5).is_empty());
        assert_eq!(kinds(&t.idle(101.2)), ["leave"]);
        assert!(t.idle(102.).is_empty());
        t.take(&pen("down", &[(0.5, 0.5, None)]), 1, 200.);
        assert_eq!(kinds(&t.release_all()), ["up", "leave"]);
        assert!(t.release_all().is_empty());
    }

    #[test]
    fn unusable_messages_post_nothing() {
        let mut t = PenTablet::default();
        assert!(t.take(&pen("down", &[]), 1, 0.).is_empty());
        assert!(
            t.take(&pen("scribble", &[(0., 0., None)]), 1, 0.)
                .is_empty()
        );
        assert!(
            t.take(&pen("hover", &[(f64::INFINITY, 0., None)]), 1, 0.)
                .is_empty()
        );
        assert!(!t.in_range());
    }

    #[test]
    fn tilt_follows_the_azimuth() {
        use std::f64::consts::{FRAC_PI_2, FRAC_PI_4, PI};
        assert_eq!(tilt(Some(FRAC_PI_2), Some(1.)), (0, 0));
        assert_eq!(tilt(None, Some(1.)), (0, 0));
        assert_eq!(tilt(Some(FRAC_PI_4), Some(0.)), (45, 0));
        assert_eq!(tilt(Some(FRAC_PI_4), Some(FRAC_PI_2)), (0, 45));
        assert_eq!(tilt(Some(0.), Some(PI)), (-90, 0));
        assert_eq!(tilt(Some(0.), Some(-FRAC_PI_2)), (0, -90));
    }

    #[test]
    fn secure_desktop_gets_the_mouse() {
        let e = pointer_event(&pen("move", &[(0.1, 0.1, None), (0.2, 0.3, None)]));
        assert!(
            matches!(e, Some(InputEvent::Pointer { action: PointerAction::Move, x, y }) if x == 0.2 && y == 0.3)
        );
        assert!(matches!(
            pointer_event(&pen("cancel", &[])),
            Some(InputEvent::Pointer {
                action: PointerAction::LeftUp,
                ..
            })
        ));
        assert!(matches!(
            pointer_event(&pen("down", &[(0.5, 0.5, None)])),
            Some(InputEvent::Pointer {
                action: PointerAction::LeftDown,
                ..
            })
        ));
        assert!(pointer_event(&pen("leave", &[])).is_none());
        assert!(lets_go(&pen("leave", &[])) && !lets_go(&pen("hover", &[])));
    }
}
