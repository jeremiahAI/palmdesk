//! Shows the pairing dialog with sample data, for design review:
//! `pairing_preview open|short|expired|paired|failed`.
#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use std::time::{Duration, Instant};
    // The real host declares this in its manifest.
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let state = std::env::args().nth(1).unwrap_or_else(|| "open".into());
    let started = Instant::now();
    let left = match state.as_str() {
        "short" => 42,
        "expired" => 0,
        _ => 272,
    };
    let fail = state == "failed";
    let paired = state == "paired";
    sill_viewer::gui::pairing::show(
        move || {
            anyhow::ensure!(
                !fail,
                "Pairing could not start: port 7455 is in use by another app."
            );
            Ok(sill_viewer::gui::pairing::Pairing {
                code: "482913075516".into(),
                address: "192.168.1.20:7455".into(),
                link: "sill://pair?sample".into(),
                expires: Instant::now() + Duration::from_secs(left),
            })
        },
        move || {
            (paired && started.elapsed() > Duration::from_millis(600)).then(|| "Pixel 9".into())
        },
    )
}
#[cfg(not(windows))]
fn main() {}
