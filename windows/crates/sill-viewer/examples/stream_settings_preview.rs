//! The stream window's Stream settings panel with sample hosts, drawn off screen:
//! `stream_settings_preview <folder>` writes one PNG per state (no window, no desktop).
#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use serde_json::json;
    use sill_viewer::gui::stream_panel::render;
    use sill_viewer::stream_settings::{Field, HostState, Ledger, Value1, View};
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let folder = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&folder)?;
    let windows = json!({"os":"windows","settings":{"maxFPS":60,"bitrate":15000000,"captureScale":1.0,"prioritizeSpeed":false,
        "virtualDisplay":false,"sendAudio":true},"persistent":true,"virtualDisplayAvailable":false,
        "virtualDisplayNote":"Install the Palmdesk display driver to use it.","softwareEncoder":false,
        "stream":{"width":2560,"height":1440,"fps":60,"mbps":15}});
    let mac = json!({"os":"macos","settings":{"maxFPS":120,"bitrate":40000000,"captureScale":2,"prioritizeSpeed":true,
        "virtualDisplay":true,"sendAudio":false},"persistent":false,"virtualDisplayAvailable":true,"softwareEncoder":true,
        "stream":{"width":1512,"height":948,"fps":120,"mbps":40}});
    let ledger = |v: &serde_json::Value| {
        let mut l = Ledger::default();
        l.receive(HostState::parse(v).unwrap());
        l
    };
    let mut pending = ledger(&windows);
    pending.pick(Field::MaxFps, Value1::Number(120.), 0.);
    pending.pick(Field::PrioritizeSpeed, Value1::Switch(true), 0.);
    // Away from home, the link behind, from the host's own kind 16 (sill-windows sends `away`; a Mac
    // host sends both).
    let mut mac_away = mac.clone();
    mac_away["softwareEncoder"] = json!(false);
    mac_away["away"] = json!({"homeBitrate":40000000,"homeCaptureScale":2.0,"awayBitrate":15000000,"awayCaptureScale":2.0,
        "thisConnectionAway":true,"awayRunning":true});
    let mut mac_behind = mac_away.clone();
    mac_behind["settings"]["bitrate"] = json!(15000000);
    mac_behind["link"] = json!({"state":"behind","withheldPerSecond":14,"bitrate":15000000,"suggestedBitrate":4000000,"suggestedCaptureScale":1.0});
    let mut mac_held = mac_behind.clone();
    mac_held["away"]["awayRunning"] = json!(false);
    let mut pc_away = windows.clone();
    pc_away["away"] = json!({"homeBitrate":40000000,"homeCaptureScale":1.0,"awayBitrate":8000000,"awayCaptureScale":0.5,
        "thisConnectionAway":true,"awayRunning":true});
    let states = [
        ("mac-host-away", View::new(&ledger(&mac_away), "MacBook Pro", false, None)),
        ("mac-host-away-behind", View::new(&ledger(&mac_behind), "MacBook Pro", false, None)),
        ("mac-host-home-held", View::new(&ledger(&mac_held), "MacBook Pro", false, None)),
        ("windows-host-away", View::new(&ledger(&pc_away), "Studio PC", false, None)),
        ("windows-host", View::new(&ledger(&windows), "Studio PC", false, None)),
        ("windows-host-pending", View::new(&pending, "Studio PC", false, None)),
        ("mac-host-limits", View::new(&ledger(&mac), "MacBook Pro", false, Some("MacBook Pro kept its quality as it was."))),
        ("loading", View::new(&Ledger::default(), "Studio PC", false, None)),
        ("older-host", View::new(&Ledger::default(), "Studio PC", true, None)),
    ];
    for dpi in [96, 144] {
        for (name, view) in &states {
            let path = folder.join(format!("{name}@{dpi}.png"));
            render(view, dpi)?.save(&path)?;
            println!("{}", path.display());
        }
    }
    Ok(())
}
#[cfg(not(windows))]
fn main() {}
