//! The stream window's link line and locked-host cover, with sample signals, drawn off screen:
//! `stream_status_preview <folder>` writes one PNG per state (no window, no desktop).
#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use sill_viewer::gui::status::{render_cover, render_line};
    use sill_viewer::link_status::{self as rules, Away, Host, Link, Shade, Why};
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let folder = std::path::PathBuf::from(std::env::args().nth(1).unwrap_or_else(|| ".".into()));
    std::fs::create_dir_all(&folder)?;
    let behind = |suggested: Option<u64>| Link {
        state: "behind".into(),
        bitrate: 15_000_000,
        suggested_bitrate: suggested,
        suggested_capture_scale: suggested.map(|_| 1.),
    };
    let held = Away {
        home_bitrate: 40_000_000,
        home_capture_scale: 2.,
        away_bitrate: 4_000_000,
        away_capture_scale: 1.,
        this_connection_away: true,
        away_running: false,
    };
    let lines = [
        ("link-line-behind", rules::stream_line(Some(&behind(Some(4_000_000))), None, "MacBook Pro", Host::Mac).unwrap(), false),
        ("link-line-lowest", rules::stream_line(Some(&behind(None)), None, "MacBook Pro", Host::Mac).unwrap(), false),
        ("link-line-held", rules::stream_line(Some(&behind(Some(4_000_000))), Some(&held), "MacBook Pro", Host::Mac).unwrap(), false),
        ("link-line-off-console-view", rules::view_line(Host::Mac), true),
    ];
    let covers = [
        ("locked-other-user-mac", Shade::Locked(Why::OtherUser), "MacBook Pro", Host::Mac),
        ("locked-other-user-pc", Shade::Locked(Why::OtherUser), "Studio PC", Host::Pc),
        ("locked-unlocking", Shade::Unlocking, "MacBook Pro", Host::Mac),
    ];
    for dpi in [96, 144] {
        for (name, text, view) in &lines {
            let path = folder.join(format!("{name}@{dpi}.png"));
            render_line(text, *view, dpi)?.save(&path)?;
            println!("{}", path.display());
        }
        for (name, shade, host_name, host) in &covers {
            let path = folder.join(format!("{name}@{dpi}.png"));
            render_cover(*shade, host_name, *host, Some(true), 960., 600., dpi)?.save(&path)?;
            println!("{}", path.display());
        }
    }
    Ok(())
}
#[cfg(not(windows))]
fn main() {}
