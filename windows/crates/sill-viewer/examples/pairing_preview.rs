//! Shows the pairing dialog with sample data, for design review:
//! `pairing_preview open|short|expired|paired|failed`. `SILL_PREVIEW_LINK` and
//! `SILL_PREVIEW_CODE` show a real host's pairing link and code instead, to scan.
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
                code: std::env::var("SILL_PREVIEW_CODE").unwrap_or_else(|_| "482913075516".into()),
                address: "192.168.1.20:7455".into(),
                link: std::env::var("SILL_PREVIEW_LINK").unwrap_or_else(|_| "sill://pair?v=1&m=K7QX2MDV9P4HNT3R&k=Z3K8N2QW5RTY7UPA4SDF6GHJ9KLZ2XCV8BNM3QWE5RTY7UPA4SD&s=F6GHJ9KLZ2XCV8BNM3QWE5R&n=Studio%20PC&p=7455&a=192.168.1.20&a=10.0.0.7".into()),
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
