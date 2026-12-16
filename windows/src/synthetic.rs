//! Windows' pointer injection for what a mouse cannot carry: a device's pen, with pressure and
//! tilt, and a pinch or turn as two touch contacts. One synthetic pen and one two-contact touch
//! device for the host, made on the input thread the first time each is needed.
use crate::{
    pen::{PenPoint, Post},
    pinch::{Fingers, Touch},
};
use anyhow::{Context, Result};
use windows::Win32::{
    Foundation::{POINT, RECT},
    UI::{
        Controls::{
            CreateSyntheticPointerDevice, DestroySyntheticPointerDevice, HSYNTHETICPOINTERDEVICE,
            POINTER_FEEDBACK_DEFAULT, POINTER_FEEDBACK_INDIRECT, POINTER_TYPE_INFO,
            POINTER_TYPE_INFO_0,
        },
        Input::Pointer::{
            InjectSyntheticPointerInput, POINTER_CHANGE_FIRSTBUTTON_DOWN,
            POINTER_CHANGE_FIRSTBUTTON_UP, POINTER_CHANGE_NONE, POINTER_FLAG_DOWN,
            POINTER_FLAG_FIRSTBUTTON, POINTER_FLAG_INCONTACT, POINTER_FLAG_INRANGE,
            POINTER_FLAG_UP, POINTER_FLAG_UPDATE, POINTER_FLAGS, POINTER_INFO, POINTER_PEN_INFO,
            POINTER_TOUCH_INFO,
        },
        WindowsAndMessaging::{
            PEN_FLAG_NONE, PEN_MASK_PRESSURE, PEN_MASK_TILT_X, PEN_MASK_TILT_Y, PT_PEN, PT_TOUCH,
            TOUCH_FLAG_NONE, TOUCH_MASK_CONTACTAREA,
        },
    },
};

#[derive(Default)]
pub struct Synthetic {
    pen: Option<HSYNTHETICPOINTERDEVICE>,
    touch: Option<HSYNTHETICPOINTERDEVICE>,
    /// Where the pen last was, in screen pixels: an up or a leave without a place lands there.
    pen_at: POINT,
}

fn device(
    kind: windows::Win32::UI::WindowsAndMessaging::POINTER_INPUT_TYPE,
    contacts: u32,
    slot: &mut Option<HSYNTHETICPOINTERDEVICE>,
) -> Result<HSYNTHETICPOINTERDEVICE> {
    if let Some(d) = *slot {
        return Ok(d);
    }
    // A pen shows Windows' own hover and tap feedback; touch's would draw circles on the PC.
    let feedback = if kind == PT_PEN {
        POINTER_FEEDBACK_DEFAULT
    } else {
        POINTER_FEEDBACK_INDIRECT
    };
    let d = unsafe { CreateSyntheticPointerDevice(kind, contacts, feedback) }
        .context("CreateSyntheticPointerDevice")?;
    *slot = Some(d);
    Ok(d)
}

/// A fraction of `rect` as a screen pixel.
pub fn at(rect: RECT, x: f64, y: f64) -> POINT {
    let finite = |v: f64| if v.is_finite() { v.clamp(0., 1.) } else { 0. };
    let w = (rect.right - rect.left).max(1);
    let h = (rect.bottom - rect.top).max(1);
    POINT {
        x: (rect.left + (finite(x) * w as f64).round() as i32).min(rect.right - 1),
        y: (rect.top + (finite(y) * h as f64).round() as i32).min(rect.bottom - 1),
    }
}

fn info(
    kind: windows::Win32::UI::WindowsAndMessaging::POINTER_INPUT_TYPE,
    id: u32,
    flags: POINTER_FLAGS,
    at: POINT,
) -> POINTER_INFO {
    POINTER_INFO {
        pointerType: kind,
        pointerId: id,
        pointerFlags: flags,
        ptPixelLocation: at,
        ..Default::default()
    }
}

impl Synthetic {
    /// One of PenTablet's posts, its point a fraction of `rect` (None: the pen's last place).
    pub fn pen(&mut self, post: Post, rect: Option<RECT>) -> Result<()> {
        let place = |p: &PenPoint, me: &mut Self| {
            if let Some(r) = rect {
                me.pen_at = at(r, p.x, p.y);
            }
            me.pen_at
        };
        let (flags, change, point) = match &post {
            Post::Hover(p) => (
                POINTER_FLAG_INRANGE | POINTER_FLAG_UPDATE,
                POINTER_CHANGE_NONE,
                Some(*p),
            ),
            Post::Down(p) => (
                POINTER_FLAG_INRANGE
                    | POINTER_FLAG_INCONTACT
                    | POINTER_FLAG_FIRSTBUTTON
                    | POINTER_FLAG_DOWN,
                POINTER_CHANGE_FIRSTBUTTON_DOWN,
                Some(*p),
            ),
            Post::Drag(p) => (
                POINTER_FLAG_INRANGE
                    | POINTER_FLAG_INCONTACT
                    | POINTER_FLAG_FIRSTBUTTON
                    | POINTER_FLAG_UPDATE,
                POINTER_CHANGE_NONE,
                Some(*p),
            ),
            Post::Up(p) => (
                POINTER_FLAG_INRANGE | POINTER_FLAG_UP,
                POINTER_CHANGE_FIRSTBUTTON_UP,
                *p,
            ),
            // Out of range: an update without INRANGE.
            Post::Leave => (POINTER_FLAG_UPDATE, POINTER_CHANGE_NONE, None),
        };
        let location = match &point {
            Some(p) => place(p, self),
            None => self.pen_at,
        };
        let p = point.unwrap_or(PenPoint {
            x: 0.,
            y: 0.,
            pressure: 0,
            tilt_x: 0,
            tilt_y: 0,
        });
        let mut pointer = info(PT_PEN, 0, flags, location);
        pointer.ButtonChangeType = change;
        let pen = POINTER_PEN_INFO {
            pointerInfo: pointer,
            penFlags: PEN_FLAG_NONE,
            penMask: PEN_MASK_PRESSURE | PEN_MASK_TILT_X | PEN_MASK_TILT_Y,
            pressure: p.pressure,
            rotation: 0,
            tiltX: p.tilt_x,
            tiltY: p.tilt_y,
        };
        let d = device(PT_PEN, 1, &mut self.pen)?;
        let input = POINTER_TYPE_INFO {
            r#type: PT_PEN,
            Anonymous: POINTER_TYPE_INFO_0 { penInfo: pen },
        };
        unsafe { InjectSyntheticPointerInput(d, &[input]) }
            .context("InjectSyntheticPointerInput (pen)")
    }

    /// Two contacts going down, moving or lifting together.
    pub fn touch(&mut self, touch: Touch) -> Result<()> {
        let (flags, fingers): (POINTER_FLAGS, Fingers) = match touch {
            Touch::Down(f) => (
                POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_DOWN,
                f,
            ),
            Touch::Move(f) => (
                POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_UPDATE,
                f,
            ),
            Touch::Up(f) => (POINTER_FLAG_UP, f),
        };
        let contact = |id: u32, (x, y): (i32, i32)| {
            let at = POINT { x, y };
            POINTER_TYPE_INFO {
                r#type: PT_TOUCH,
                Anonymous: POINTER_TYPE_INFO_0 {
                    touchInfo: POINTER_TOUCH_INFO {
                        pointerInfo: info(PT_TOUCH, id, flags, at),
                        touchFlags: TOUCH_FLAG_NONE,
                        touchMask: TOUCH_MASK_CONTACTAREA,
                        rcContact: RECT {
                            left: x - 2,
                            top: y - 2,
                            right: x + 2,
                            bottom: y + 2,
                        },
                        ..Default::default()
                    },
                },
            }
        };
        let d = device(PT_TOUCH, 2, &mut self.touch)?;
        unsafe { InjectSyntheticPointerInput(d, &[contact(0, fingers.a), contact(1, fingers.b)]) }
            .context("InjectSyntheticPointerInput (touch)")
    }
}

impl Drop for Synthetic {
    fn drop(&mut self) {
        for d in [self.pen.take(), self.touch.take()].into_iter().flatten() {
            unsafe { DestroySyntheticPointerDevice(d) };
        }
    }
}
