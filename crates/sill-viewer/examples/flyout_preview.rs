//! The tray flyout with sample data: `flyout_preview [hosting|streaming|recording|empty]`.
#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use sill_viewer::gui::flyout::{Content, Device, show};
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let state = std::env::args().nth(1).unwrap_or_else(|| "hosting".into());
    let recording = state == "recording";
    let streaming = state == "streaming" || recording;
    let names = ["Studio iPad", "MacBook Pro", "iPhone", "Work MacBook Air", "Living room Mac mini"];
    let devices = if state == "empty" {
        vec![]
    } else {
        names.iter().enumerate().map(|(i, n)| Device { name: (*n).into(), connected: streaming && i == 0, recording: recording && i == 0 }).collect()
    };
    show(Content {
        title: if streaming { "Streaming" } else { "Hosting" },
        status: if streaming { "Streaming Desktop to Studio iPad".into() } else { "Waiting for a device".into() },
        notice: recording.then(|| "Studio iPad is recording the stream.".into()),
        streaming,
        devices,
        anchor: None,
        pair: Box::new(|| {}),
        open: Box::new(|| {}),
        settings: Box::new(|| {}),
    })
}
#[cfg(not(windows))]
fn main() {}
