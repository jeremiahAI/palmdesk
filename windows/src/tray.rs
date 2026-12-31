use crate::{payloads::StreamSource, session::Host};
use anyhow::{Result, ensure};
use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};
// Console close callbacks run on a Windows control thread. Keep only a Weak
// host and wait a bounded interval for native placement cleanup before returning.
static CONSOLE_HOST: std::sync::Mutex<Option<std::sync::Weak<Host>>> = std::sync::Mutex::new(None);
fn end_session(host: &Host) {
    host.request_shutdown();
    if let Some(input) = host.input.get() {
        input.stop();
        let deadline = std::time::Instant::now() + Duration::from_secs(4);
        while !input.stopped() && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
    }
}
unsafe extern "system" fn console_control(code: u32) -> windows::core::BOOL {
    use windows::Win32::System::Console::*;
    if !matches!(
        code,
        CTRL_CLOSE_EVENT | CTRL_LOGOFF_EVENT | CTRL_SHUTDOWN_EVENT
    ) {
        return windows::core::BOOL(0);
    }
    let host = CONSOLE_HOST
        .lock()
        .ok()
        .and_then(|h| h.as_ref().and_then(std::sync::Weak::upgrade));
    if let Some(host) = host {
        end_session(&host);
        return windows::core::BOOL(1);
    }
    windows::core::BOOL(0)
}
pub struct ConsoleHandler;
impl ConsoleHandler {
    pub fn register(host: &Arc<Host>) -> Result<Self> {
        *CONSOLE_HOST.lock().unwrap() = Some(Arc::downgrade(host));
        unsafe {
            windows::Win32::System::Console::SetConsoleCtrlHandler(Some(console_control), true)?;
        }
        Ok(Self)
    }
}
impl Drop for ConsoleHandler {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Console::SetConsoleCtrlHandler(
                Some(console_control),
                false,
            );
        }
        if let Ok(mut host) = CONSOLE_HOST.lock() {
            *host = None;
        }
    }
}
const CALLBACK: u32 = WM_APP + 1;
struct TrayContext {
    host: Arc<Host>,
    icon: NOTIFYICONDATAW,
    restart: u32,
    /// Posted by the Sill window (Ctrl+, and its Settings item).
    open_settings: u32,
    show_icon: bool,
    state: Option<TrayState>,
    tip: String,
}
/// What the notification-area icon shows. Attention outranks streaming: it
/// needs the user, while a stream only needs to be noticed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayState {
    Idle,
    Streaming,
    Attention,
}
impl TrayState {
    pub fn of(streaming: bool, attention: bool) -> Self {
        match (streaming, attention) {
            (_, true) => Self::Attention,
            (true, false) => Self::Streaming,
            (false, false) => Self::Idle,
        }
    }
    /// Icon resource id in app.rc.
    fn resource(self) -> u16 {
        match self {
            Self::Idle => 4,
            Self::Streaming => 2,
            Self::Attention => 3,
        }
    }
}
fn load_icon(state: TrayState) -> HICON {
    use windows::Win32::{System::LibraryLoader::GetModuleHandleW, UI::Controls::*};
    unsafe {
        GetModuleHandleW(None)
            .ok()
            .and_then(|module| {
                LoadIconMetric(
                    Some(module.into()),
                    PCWSTR(state.resource() as usize as *const u16),
                    LIM_SMALL,
                )
                .ok()
            })
            .or_else(|| LoadIconW(None, IDI_APPLICATION).ok())
            .unwrap_or_default()
    }
}
fn set_tip(icon: &mut NOTIFYICONDATAW, text: &str) {
    icon.szTip = [0; 128];
    let tip: Vec<u16> = text.encode_utf16().take(icon.szTip.len() - 1).collect();
    icon.szTip[..tip.len()].copy_from_slice(&tip);
}
/// Keeps the icon and its tooltip in step with the host, once a second.
fn refresh(context: &mut TrayContext) {
    let host = &context.host;
    let state = TrayState::of(
        !host.connected.lock().unwrap().is_empty(),
        host.virtual_display_missing(),
    );
    // A device recording the stream goes first, as in the Mac host's menu.
    let tip = match host.recording_notice() {
        Some(notice) => format!("Palmstation — {notice} {}", status(host)),
        None => format!("Palmstation — {}", status(host)),
    };
    if context.state == Some(state) && context.tip == tip {
        return;
    }
    if context.state != Some(state) {
        let old = std::mem::replace(&mut context.icon.hIcon, load_icon(state));
        unsafe {
            let _ = DestroyIcon(old);
        }
        context.state = Some(state);
    }
    set_tip(&mut context.icon, &tip);
    context.tip = tip;
    if context.show_icon {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &context.icon);
        }
    }
}
thread_local! { static CONTEXT: std::cell::RefCell<Option<TrayContext>> = const {std::cell::RefCell::new(None)}; }
unsafe extern "system" fn wndproc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_QUERYENDSESSION {
        return LRESULT(1);
    }
    let handled = CONTEXT.with(|context| {
        let context = context.borrow();
        let Some(context) = context.as_ref() else {
            return false;
        };
        if m == WM_ENDSESSION && w.0 != 0 {
            end_session(&context.host);
            return true;
        }
        if m == context.restart && context.show_icon {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &context.icon);
            }
            return true;
        }
        if m == context.open_settings {
            if w.0 == sill_viewer::design::OPEN_PAIRING {
                open_pairing(context.host.clone());
            } else {
                crate::settings_window::open(context.host.clone(), w.0);
            }
            return true;
        }
        if m == CALLBACK && l.0 as u32 == WM_LBUTTONUP {
            let id = NOTIFYICONIDENTIFIER {
                cbSize: std::mem::size_of::<NOTIFYICONIDENTIFIER>() as u32,
                hWnd: h,
                uID: 1,
                ..Default::default()
            };
            let anchor = unsafe { Shell_NotifyIconGetRect(&id) }.ok();
            open_flyout(context.host.clone(), anchor);
            return true;
        }
        if m == CALLBACK && [WM_RBUTTONUP, WM_CONTEXTMENU].contains(&(l.0 as u32)) {
            if let Err(e) = menu(h, &context.host) {
                tracing::warn!("tray menu: {e:#}");
            }
            return true;
        }
        false
    });
    if handled {
        LRESULT(0)
    } else {
        unsafe { DefWindowProcW(h, m, w, l) }
    }
}
unsafe fn append(menu: HMENU, flags: MENU_ITEM_FLAGS, id: usize, text: &str) -> Result<()> {
    let text = crate::apps::wide(text);
    unsafe {
        AppendMenuW(menu, flags, id, PCWSTR(text.as_ptr()))?;
    }
    Ok(())
}
fn status(host: &Host) -> String {
    let connected = host
        .connected
        .lock()
        .unwrap()
        .values()
        .cloned()
        .collect::<Vec<_>>()
        .join(", ");
    if connected.is_empty() {
        return "Waiting for a device".into();
    }
    let source = host.desired.lock().unwrap().source;
    let title = match source {
        StreamSource::Window { id } => host
            .catalog
            .borrow()
            .iter()
            .find(|w| w.id == id)
            .map_or_else(|| "Window".into(), |w| w.title.clone()),
        StreamSource::Desktop {} => "Desktop".into(),
        StreamSource::None {} => "No stream".into(),
    };
    format!("Streaming {title} to {connected}")
}
fn menu(hwnd: HWND, host: &Arc<Host>) -> Result<()> {
    unsafe {
        let menu = CreatePopupMenu()?;
        let result = (|| -> Result<()> {
            if let Some(notice) = host.recording_notice() {
                append(menu, MF_STRING | MF_DISABLED, 0, &format!("\u{25cf} {notice}"))?;
            }
            append(menu, MF_STRING | MF_DISABLED, 0, &status(host))?;
            append(menu, MF_SEPARATOR, 0, "")?;
            append(menu, MF_STRING, 4, "Open Palmstation")?;
            SetMenuDefaultItem(menu, 4, 0)?;
            append(menu, MF_STRING, 1, "Pair a Device…")?;
            if host.virtual_display_missing() {
                append(
                    menu,
                    MF_STRING | MF_DISABLED,
                    0,
                    "Virtual Display unavailable",
                )?;
            }
            append(menu, MF_SEPARATOR, 0, "")?;
            if let Some(offer) = host.updater.get().and_then(|u| u.available_offer()) {
                append(
                    menu,
                    MF_STRING,
                    6,
                    &format!("Palmstation {} Is Available\u{2026}", offer.label()),
                )?;
            }
            append(menu, MF_STRING, 5, "Settings…")?;
            append(menu, MF_STRING, 2, "Open log folder")?;
            append(menu, MF_SEPARATOR, 0, "")?;
            append(menu, MF_STRING, 3, "Quit Palmstation")?;
            let mut point = POINT::default();
            GetCursorPos(&mut point)?;
            let _ = SetForegroundWindow(hwnd);
            let selected = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                Some(0),
                hwnd,
                None,
            )
            .0 as usize;
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            match selected {
                4 => open_connect()?,
                5 | 6 => crate::settings_window::open(host.clone(), crate::settings_window::GENERAL),
                1 => open_pairing(host.clone()),
                2 => {
                    let path = host.identity.lock().unwrap().directory.clone();
                    let path = crate::apps::wide(&path.to_string_lossy());
                    ShellExecuteW(
                        None,
                        w!("open"),
                        PCWSTR(path.as_ptr()),
                        None,
                        None,
                        SW_SHOWNORMAL,
                    );
                }
                3 => {
                    host.request_shutdown();
                }
                _ => {}
            }
            Ok(())
        })();
        let _ = DestroyMenu(menu);
        result
    }
}
/// The left-click flyout, on its own thread.
fn open_flyout(host: Arc<Host>, anchor: Option<RECT>) {
    std::thread::spawn(move || {
        use sill_viewer::gui::flyout::{Content, Device, show};
        let connected: Vec<String> = host.connected.lock().unwrap().values().cloned().collect();
        let live = host.connected_keys();
        let recording = host.recording_keys();
        let devices = host
            .identity
            .lock()
            .unwrap()
            .devices
            .iter()
            .map(|d| Device {
                connected: live.contains(&d.fingerprint),
                recording: recording.contains(&d.fingerprint),
                name: d.name.clone(),
            })
            .collect();
        let (pair, settings) = (host.clone(), host.clone());
        let content = Content {
            title: if connected.is_empty() { "Hosting" } else { "Streaming" },
            status: status(&host),
            notice: host.recording_notice(),
            streaming: !connected.is_empty(),
            devices,
            anchor,
            pair: Box::new(move || open_pairing(pair.clone())),
            open: Box::new(|| {
                if let Err(e) = open_connect() {
                    tracing::warn!("open Palmdesk: {e:#}");
                }
            }),
            settings: Box::new(move || {
                crate::settings_window::open(settings.clone(), crate::settings_window::GENERAL)
            }),
        };
        if let Err(e) = show(content) {
            tracing::warn!("tray flyout: {e:#}");
        }
    });
}
/// "Pair a device", on its own thread; an open dialog comes forward instead.
pub fn open_pairing(host: Arc<Host>) {

                    std::thread::spawn(move || {
                        let opener = host.clone();
                        // Devices before this window opened; one more means it paired.
                        let baseline = std::rc::Rc::new(std::cell::Cell::new(0));
                        let seen = baseline.clone();
                        let counted = host.clone();
                        let result = sill_viewer::gui::pairing::show(
                            move || {
                                baseline.set(opener.identity.lock().unwrap().devices.len());
                                let open = opener.open_pairing_window(&crate::host_addresses())?;
                                Ok(sill_viewer::gui::pairing::Pairing {
                                    code: open.code,
                                    address: open.address,
                                    link: open.link,
                                    expires: std::time::Instant::now()
                                        + std::time::Duration::from_secs(300),
                                })
                            },
                            move || {
                                let devices = &counted.identity.lock().unwrap().devices;
                                (devices.len() > seen.get())
                                    .then(|| devices.last().map(|d| d.name.clone()))
                                    .flatten()
                            },
                        );
                        if let Err(e) = result {
                            tracing::error!("pairing window: {e:#}");
                        }
                    });
}
pub fn start(host: Arc<Host>, show_icon: bool) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        unsafe {
            if windows::Win32::System::Com::CoInitializeEx(
                None,
                windows::Win32::System::Com::COINIT_APARTMENTTHREADED,
            )
            .is_err()
            {
                return;
            }
        }
        let result = (|| -> Result<()> {
            let hwnd = crate::platform_window::hidden_window("PalmdeskTray", Some(wndproc))?;
            let mut icon = NOTIFYICONDATAW {
                cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: hwnd,
                uID: 1,
                uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
                uCallbackMessage: CALLBACK,
                ..Default::default()
            };
            icon.hIcon = load_icon(TrayState::Idle);
            let tip = "Palmstation — Waiting for a device".to_string();
            set_tip(&mut icon, &tip);
            if show_icon {
                unsafe {
                    ensure!(
                        Shell_NotifyIconW(NIM_ADD, &icon).as_bool(),
                        "Shell_NotifyIconW"
                    );
                }
            }
            let restart = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
            let open_settings = unsafe { RegisterWindowMessageW(w!("PalmdeskOpenSettings")) };
            unsafe {
                ChangeWindowMessageFilterEx(hwnd, restart, MSGFLT_ALLOW, None)?;
                ChangeWindowMessageFilterEx(hwnd, open_settings, MSGFLT_ALLOW, None)?;
            }
            CONTEXT.with(|c| {
                *c.borrow_mut() = Some(TrayContext {
                    host: host.clone(),
                    icon,
                    restart,
                    open_settings,
                    show_icon,
                    state: Some(TrayState::Idle),
                    tip,
                })
            });
            let mut tick = 0u32;
            tracing::info!("tray started");
            while !host.shutdown.load(Ordering::Acquire) {
                tick = tick.wrapping_add(1);
                if tick % 50 == 1 {
                    CONTEXT.with(|c| {
                        if let Some(context) = c.borrow_mut().as_mut() {
                            refresh(context);
                        }
                    });
                }
                let mut message = MSG::default();
                unsafe {
                    while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            unsafe {
                let icon = CONTEXT
                    .with(|c| c.borrow_mut().take())
                    .map_or(icon, |context| context.icon);
                let _ = Shell_NotifyIconW(NIM_DELETE, &icon);
                let _ = DestroyIcon(icon.hIcon);
                let _ = DestroyWindow(hwnd);
            }
            Ok(())
        })();
        if let Err(e) = result {
            tracing::error!("tray: {e:#}");
        }
        unsafe {
            windows::Win32::System::Com::CoUninitialize();
        }
    })
}

#[cfg(test)]
mod tests {
    use super::TrayState;
    #[test]
    fn attention_outranks_streaming() {
        assert_eq!(TrayState::of(false, false), TrayState::Idle);
        assert_eq!(TrayState::of(true, false), TrayState::Streaming);
        assert_eq!(TrayState::of(true, true), TrayState::Attention);
        assert_eq!(TrayState::of(false, true), TrayState::Attention);
    }
}

/// Brings Sill forward, or runs the same executable as an isolated viewer
/// process. Normal hosts inherit their current user's token; an elevated host
/// refuses to launch a viewer.
pub fn open_connect() -> Result<()> {
    if sill_viewer::instance::focus() {
        return Ok(());
    }
    sill_viewer::instance::launch_viewer()
}
