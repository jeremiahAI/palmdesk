use crate::{
    payloads::StreamSource,
    session::Host,
    wire::{Message, kind},
};
use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, Instant},
};
use windows::Win32::Foundation::RECT;
use windows::Win32::{
    System::Com::*,
    UI::{Accessibility::*, WindowsAndMessaging::*},
};

/// The focused element's reading, with its frame and the caret's as fractions of the streamed
/// picture (TextFocus `field` and `caret`) when they can be read; a password field sends no caret.
fn focused(source: StreamSource, uia: Option<&IUIAutomation>) -> Focus {
    let mut frames = Frames::default();
    let (editable, secure) = flags(source, uia, &mut frames);
    let mut focus = Focus { editable, secure, field: None, caret: None };
    if editable && let Ok(picture) = crate::sizer::source_rect(source) {
        let p = ltrb(picture);
        focus.field = frames.field.and_then(|r| crate::stage2::picture_frame(r, p));
        if !secure {
            focus.caret = frames.caret.and_then(|r| crate::stage2::picture_frame(r, p));
        }
    }
    focus
}

pub use crate::stage2::Focus;

#[derive(Default)]
struct Frames {
    field: Option<(i32, i32, i32, i32)>,
    caret: Option<(i32, i32, i32, i32)>,
}

fn ltrb(r: RECT) -> (i32, i32, i32, i32) {
    (r.left, r.top, r.right, r.bottom)
}

/// The system caret (classic edits, and most apps that keep one for accessibility tools), in screen pixels.
unsafe fn system_caret(info: &GUITHREADINFO) -> Option<(i32, i32, i32, i32)> {
    if info.hwndCaret.0.is_null() || info.rcCaret.bottom <= info.rcCaret.top {
        return None;
    }
    let mut a = windows::Win32::Foundation::POINT { x: info.rcCaret.left, y: info.rcCaret.top };
    let mut b = windows::Win32::Foundation::POINT { x: info.rcCaret.right, y: info.rcCaret.bottom };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(info.hwndCaret, &mut a);
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(info.hwndCaret, &mut b);
    }
    Some((a.x, a.y, b.x.max(a.x + 1), b.y))
}

/// UIA's caret range (TextPattern2), for apps with no system caret (Chromium, WinUI); a degenerate
/// range that answers no rectangle is widened to its character. Reads geometry only, never text.
unsafe fn uia_caret(element: &IUIAutomationElement) -> Option<(i32, i32, i32, i32)> {
    unsafe {
        let pattern = element
            .GetCurrentPatternAs::<IUIAutomationTextPattern2>(UIA_TextPattern2Id)
            .ok()?;
        let mut active = windows::core::BOOL::default();
        let range = pattern.GetCaretRange(&mut active).ok()?;
        if let Some(r) = first_rect(&range) {
            return Some((r.0, r.1, r.0 + 1, r.3));
        }
        let wide = range.Clone().ok()?;
        wide.ExpandToEnclosingUnit(TextUnit_Character).ok()?;
        first_rect(&wide).map(|r| (r.0, r.1, r.0 + 1, r.3))
    }
}

unsafe fn first_rect(range: &IUIAutomationTextRange) -> Option<(i32, i32, i32, i32)> {
    use windows::Win32::System::Ole::*;
    unsafe {
        let array = range.GetBoundingRectangles().ok()?;
        if array.is_null() {
            return None;
        }
        let mut out = None;
        if let (Ok(lower), Ok(upper)) = (SafeArrayGetLBound(array, 1), SafeArrayGetUBound(array, 1))
            && upper - lower >= 3
        {
            let mut data: *mut core::ffi::c_void = std::ptr::null_mut();
            if SafeArrayAccessData(array, &mut data).is_ok() {
                let v = std::slice::from_raw_parts(data as *const f64, 4);
                if v.iter().all(|x| x.is_finite()) && v[3] > 0.0 {
                    let (l, t) = (v[0].round() as i32, v[1].round() as i32);
                    out = Some((l, t, l + v[2].round() as i32, t + v[3].round() as i32));
                }
                let _ = SafeArrayUnaccessData(array);
            }
        }
        let _ = SafeArrayDestroy(array);
        out
    }
}

fn flags(source: StreamSource, uia: Option<&IUIAutomation>, frames: &mut Frames) -> (bool, bool) {
    unsafe {
        let foreground = GetForegroundWindow();
        match source {
            StreamSource::None {} => return (false, false),
            StreamSource::Window { id }
                if GetAncestor(foreground, GA_ROOT) != crate::sizer::hwnd(id) =>
            {
                return (false, false);
            }
            _ => {}
        }
        let thread = GetWindowThreadProcessId(foreground, None);
        let mut info = GUITHREADINFO {
            cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        let caret = GetGUIThreadInfo(thread, &mut info).is_ok() && !info.hwndCaret.0.is_null();
        // Query password status before the caret fallback: never label a known password edit unsecure.
        if let Some(uia) = uia
            && let Ok(element) = uia.GetFocusedElement()
        {
            let belongs = (|| {
                let walker = uia.ControlViewWalker().ok()?;
                let mut ancestor = element.clone();
                for _ in 0..64 {
                    if let Ok(handle) = ancestor.CurrentNativeWindowHandle()
                        && !handle.0.is_null()
                        && GetAncestor(handle, GA_ROOT) == foreground
                    {
                        return Some(true);
                    }
                    ancestor = walker.GetParentElement(&ancestor).ok()?;
                }
                None
            })()
            .unwrap_or(false);
            if belongs {
                let password = element.CurrentIsPassword().is_ok_and(|v| v.as_bool());
                let control = element.CurrentControlType().ok();
                let value = element
                    .GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)
                    .ok();
                let read_only = value
                    .as_ref()
                    .and_then(|v| v.CurrentIsReadOnly().ok())
                    .map(|v| v.as_bool());
                let text_edit = element
                    .GetCurrentPropertyValue(UIA_IsTextEditPatternAvailablePropertyId)
                    .ok()
                    .and_then(|v| bool::try_from(&v).ok())
                    .unwrap_or(false);
                let reading = crate::stage2::uia_text_focus(
                    control == Some(UIA_EditControlTypeId),
                    control == Some(UIA_DocumentControlTypeId),
                    read_only,
                    text_edit,
                    password,
                );
                if reading.0 {
                    frames.field = element.CurrentBoundingRectangle().ok().map(ltrb);
                    frames.caret = system_caret(&info).or_else(|| uia_caret(&element));
                }
                return reading;
            }
        }
        let mut class = [0u16; 128];
        let n = GetClassNameW(info.hwndFocus, &mut class).max(0) as usize;
        let edit = String::from_utf16_lossy(&class[..n])
            .to_lowercase()
            .contains("edit");
        let style = GetWindowLongW(info.hwndFocus, GWL_STYLE) as u32;
        if edit && style & ES_READONLY as u32 != 0 {
            return (false, false);
        }
        let secure = edit && style & ES_PASSWORD as u32 != 0;
        if caret || edit {
            let mut r = RECT::default();
            if edit && GetWindowRect(info.hwndFocus, &mut r).is_ok() {
                frames.field = Some(ltrb(r));
            }
            frames.caret = system_caret(&info);
        }
        (caret || edit, secure)
    }
}
pub fn start(host: Arc<Host>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        let uia = crate::uia::automation();
        let mut previous = Focus::default();
        let mut candidate = previous;
        let mut since = Instant::now();
        while !host.shutdown.load(Ordering::Acquire) {
            if host.has_sessions() && !host.lock_snapshot().reading.protected() {
                let source = host.desired.lock().unwrap().source;
                let next = focused(source, uia.as_ref());
                if next != candidate {
                    candidate = next;
                    since = Instant::now();
                }
                if candidate != previous && since.elapsed() >= Duration::from_millis(120) {
                    // Frames follow typing: only a change of field kind is logged.
                    if (candidate.editable, candidate.secure) != (previous.editable, previous.secure) {
                        tracing::info!(
                            editable = candidate.editable,
                            secure = candidate.secure,
                            "text focus changed"
                        );
                    }
                    previous = candidate;
                    if let Ok(m) = Message::json(kind::TEXT_FOCUS, &previous.json()) {
                        host.publish("focus", m);
                    }
                }
            } else {
                if previous.editable {
                    tracing::info!(editable = false, secure = false, "text focus changed");
                }
                previous = Focus::default();
                candidate = previous;
                since = Instant::now();
                host.state.lock().unwrap().remove("focus");
            }
            std::thread::sleep(Duration::from_millis(75));
        }
        drop(uia);
        CoUninitialize();
    })
}
