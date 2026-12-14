//! The stream window's touchpad: two-finger scrolls with their coast, and a pinch to the host
//! under View → Pinch zooms the host (`crate::gestures`).
use super::App;
use crate::{
    gestures::{self, Owner},
    input,
    session::Command,
};
use std::time::Instant;
use windows::Win32::{
    Foundation::WPARAM,
    UI::{
        Input::{GetCurrentInputMessageSource, IMDT_TOUCHPAD, INPUT_MESSAGE_SOURCE},
        WindowsAndMessaging::{WM_MOUSEHWHEEL, WM_MOUSEWHEEL},
    },
};

/// The wheel message's Ctrl key (`MK_CONTROL`): a touchpad's pinch.
const MK_CONTROL: usize = 0x0008;

impl App {
    /// A pinch (Ctrl+wheel) goes to the host rather than zooming the picture here.
    pub(super) fn pinch_goes_to_host(&self) -> bool {
        gestures::pinch_owner(self.pinch_on_host, self.host_pinch) == Owner::Host
    }
    /// A wheel message over the captured picture.
    pub(super) fn gesture_wheel(&mut self, msg: u32, w: WPARAM) -> anyhow::Result<()> {
        let delta = (w.0 >> 16) as i16 as i32;
        let now = Instant::now();
        if msg == WM_MOUSEWHEEL && w.0 & MK_CONTROL != 0 && self.pinch_goes_to_host() {
            let mut events = self.wheel.cancel(now);
            events.extend(self.pinch.step(now, self.xy, delta));
            self.gesture_send(events);
            return Ok(());
        }
        let mut events = self.pinch.cancel();
        let [dx, dy] = crate::interaction::wheel(f64::from(delta), msg == WM_MOUSEHWHEEL);
        input::scroll(self.xy, dx, dy)?;
        events.extend(self.wheel.step(now, self.xy, [dx, dy], touchpad()));
        self.gesture_send(events);
        Ok(())
    }
    /// The window's 25 ms timer: a lift once the steps stop, and the coast after a flick.
    pub(super) fn gesture_tick(&mut self) {
        if !self.wheel.active() && !self.pinch.active() {
            return;
        }
        let now = Instant::now();
        let mut events = self.wheel.tick(now);
        events.extend(self.pinch.tick(now));
        self.gesture_send(events);
    }
    /// A click, a key-up of everything or focus lost: a scroll or pinch in progress ends now.
    pub(super) fn gesture_cancel(&mut self) {
        let mut events = self.wheel.cancel(Instant::now());
        events.extend(self.pinch.cancel());
        self.gesture_send(events);
    }
    fn gesture_send(&self, events: Vec<sill_core::payloads::InputEvent>) {
        for event in events {
            self.send(Command::Input(event));
        }
    }
}

/// Windows says the message now being handled came from a precision touchpad. Only then is a wheel
/// step a gesture: a smooth-scrolling mouse's fine steps stay bare scrolls, with no coast.
fn touchpad() -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    unsafe { GetCurrentInputMessageSource(&mut source) }.is_ok()
        && source.deviceType == IMDT_TOUCHPAD
}
