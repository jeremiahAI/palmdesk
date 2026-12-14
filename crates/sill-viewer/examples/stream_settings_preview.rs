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
        "virtualDisplayNote":"Install the Sill display driver to use it.","softwareEncoder":false,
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
    let states = [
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
