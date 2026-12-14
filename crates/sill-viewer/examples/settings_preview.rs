//! Settings with sample pages: `settings_preview [page] [off]`; `off` turns file sharing off.
#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use sill_viewer::gui::settings::{Page, Row, show};
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(
            windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
        );
    }
    let start = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(0);
    let share = std::env::args().nth(2).is_none_or(|a| a != "off");
    fn ok<T>(_: T) -> anyhow::Result<()> {
        Ok(())
    }
    let pages = vec![
        Page { title: "General", glyph: "\u{e713}", rows: vec![
            Row::Toggle { title: "Open the Sill window when you sign in", caption: "Off: Sill starts in the tray".into(), value: true, enabled: true, change: Box::new(ok::<_>) },
            Row::Toggle { title: "Share files with devices", caption: "Send Files and Get Files on your iPhone and iPad".into(), value: share, enabled: true, change: Box::new(ok::<_>) },
            Row::Folder { title: "Save files in", caption: "Get Files on a device opens here too".into(), path: r"C:\Users\Public\Downloads".into(), label: "Downloads \u{203a} Sill".into(), needs: Some(1), choose: Box::new(|p| Ok(p.display().to_string())) },
        ]},
        Page { title: "Streaming", glyph: "\u{e714}", rows: vec![
            Row::Choice { title: "Frame rate", caption: "Frames per second".into(), options: vec!["30", "60", "120"], selected: 1, change: Box::new(ok::<_>) },
            Row::Choice { title: "Quality", caption: "Up to 8, 15 or 40 Mbps per stream".into(), options: vec!["Low", "Standard", "High"], selected: 1, change: Box::new(ok::<_>) },
            Row::Choice { title: "Resolution", caption: "Share of this display's pixels to send".into(), options: vec!["Half", "\u{be}", "Full"], selected: 2, change: Box::new(ok::<_>) },
            Row::Toggle { title: "Prioritize speed", caption: "Lower latency, softer detail".into(), value: false, enabled: true, change: Box::new(ok::<_>) },
            Row::Toggle { title: "Send audio", caption: "Play this PC's sound on the device".into(), value: true, enabled: true, change: Box::new(ok::<_>) },
        ]},
        Page { title: "Displays", glyph: "\u{e7f4}", rows: vec![
            Row::Toggle { title: "Virtual display", caption: "Stream a display that only your devices see".into(), value: false, enabled: false, change: Box::new(ok::<_>) },
            Row::Status { title: "Display driver", caption: "Run sill-windows install as Administrator to add it".into(), ok: false },
        ]},
        Page { title: "Privacy & Security", glyph: "\u{e72e}", rows: vec![
            Row::Status { title: "Paired devices", caption: "2 devices can connect to this PC".into(), ok: true },
            Row::Action { title: "Pair a device", caption: "Show a code for your Mac or phone".into(), button: "Pair…", confirm: None, run: Box::new(|| Ok(())) },
            Row::Action { title: "Remove all paired devices", caption: "Each device must pair again to connect".into(), button: "Remove all…", confirm: Some("Remove every paired device?".into()), run: Box::new(|| Err(anyhow::anyhow!("Couldn't save the device list"))) },
        ]},
    ];
    show(pages, start)
}
#[cfg(not(windows))]
fn main() {}
