//! Settings with sample pages: `settings_preview [page] [off]`; `off` turns file sharing off.
//! Screen & Lock's switches open and close their own rows. Privacy's devices work: Rename renames, Disconnect turns the iPad's dot off, Remove takes a row away.
#[cfg(windows)]
fn main() -> anyhow::Result<()> {
    use sill_viewer::gui::settings::{Page, Row, show_live};
    use std::{cell::RefCell, rc::Rc};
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
    // (name, connected, caption when not connected)
    type Devices = Rc<RefCell<Vec<(String, bool, &'static str)>>>;
    let devices: Devices = Rc::new(RefCell::new(vec![
        ("iPad Pro".into(), true, "Paired 3 days ago"),
        ("iPhone".into(), false, "Paired yesterday"),
    ]));
    fn privacy(devices: &Devices) -> Vec<Row> {
        let mut rows = vec![Row::Action { title: "Pair a device", caption: "Show a code for your Mac or phone".into(), button: "Pair…", confirm: None, run: Box::new(|| Ok(())) }];
        for (i, (name, connected, paired)) in devices.borrow().iter().enumerate() {
            let (a, b, c) = (devices.clone(), devices.clone(), devices.clone());
            rows.push(Row::Device {
                name: name.clone(),
                caption: if *connected { "Watching Notes \u{2014} Notepad".into() } else { (*paired).into() },
                connected: *connected,
                rename: Box::new(move |n| { a.borrow_mut()[i].0 = n.trim().into(); Ok(()) }),
                disconnect: Box::new(move || { b.borrow_mut()[i].1 = false; Ok(()) }),
                remove: Box::new(move || { c.borrow_mut().remove(i); Ok(()) }),
            });
        }
        rows.push(Row::Action { title: "Remove all paired devices", caption: "Each device must pair again to connect".into(), button: "Remove all…", confirm: Some("Remove every paired device?".into()), run: Box::new(|| Err(anyhow::anyhow!("Couldn't save the device list"))) });
        rows
    }
    // Darken, Only while away, Lock: the switches whose rows come and go.
    type Screen = Rc<RefCell<[bool; 3]>>;
    let screen: Screen = Rc::new(RefCell::new([true, false, true]));
    fn screen_rows(state: &Screen) -> Vec<Row> {
        let flip = |k: usize| {
            let state = state.clone();
            Box::new(move |on: bool| { state.borrow_mut()[k] = on; Ok(()) }) as Box<dyn Fn(bool) -> anyhow::Result<()>>
        };
        let [darken, away, lock] = *state.borrow();
        let mut rows = vec![Row::Toggle { title: "Darken this PC\u{2019}s screen", caption: "Devices still see the desktop".into(), value: darken, enabled: true, change: flip(0) }];
        if darken {
            rows.push(Row::Toggle { title: "Only while a device is away from home", caption: "Through Tailscale or over the internet".into(), value: away, enabled: true, change: flip(1) });
            rows.push(Row::Toggle { title: "A key or click on this PC locks it", caption: "Off: they still reach its apps, unseen".into(), value: true, enabled: true, change: Box::new(ok::<_>) });
            rows.push(Row::Choice { title: "Stay dark after the last device leaves", caption: "Then its screen shows again".into(), options: vec!["5 sec", "30 sec"], selected: 0, change: Box::new(ok::<_>) });
            rows.push(Row::Toggle { title: "Stay dark 30 seconds if a connection drops", caption: "Time for the device to come back".into(), value: true, enabled: true, change: Box::new(ok::<_>) });
        }
        rows.push(Row::Toggle { title: "Lock this PC when the last device leaves", caption: "As Windows-L does".into(), value: lock, enabled: true, change: flip(2) });
        if lock {
            rows.push(Row::Toggle { title: "Turn off its display too", caption: "A key or a click wakes it".into(), value: true, enabled: true, change: Box::new(ok::<_>) });
            rows.push(Row::Toggle { title: "Only after a device away from home", caption: "Not when only devices at home were connected".into(), value: false, enabled: true, change: Box::new(ok::<_>) });
            rows.push(Row::Choice { title: "Wait before locking", caption: "A device back by then keeps it unlocked".into(), options: vec!["5 sec", "30 sec"], selected: 1, change: Box::new(ok::<_>) });
        }
        rows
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
            Row::Choice { title: "Quality away from home", caption: "Through Tailscale or over the internet".into(), options: vec!["Low", "Standard", "High"], selected: 0, change: Box::new(ok::<_>) },
            Row::Choice { title: "Resolution away from home", caption: "Through Tailscale or over the internet".into(), options: vec!["Half", "\u{be}", "Full"], selected: 1, change: Box::new(ok::<_>) },
            Row::Toggle { title: "Prioritize speed", caption: "Lower latency, softer detail".into(), value: false, enabled: true, change: Box::new(ok::<_>) },
            Row::Toggle { title: "Send audio", caption: "Play this PC's sound on the device".into(), value: true, enabled: true, change: Box::new(ok::<_>) },
        ]},
        Page { title: "Displays", glyph: "\u{e7f4}", rows: vec![
            Row::Toggle { title: "Virtual display", caption: "Stream a display that only your devices see".into(), value: false, enabled: false, change: Box::new(ok::<_>) },
            Row::Status { title: "Display driver", caption: "Run sill-windows install as Administrator to add it".into(), ok: false },
        ]},
        Page { title: "Screen & Lock", glyph: "\u{e7e8}", rows: screen_rows(&screen) },
        Page { title: "Privacy & Security", glyph: "\u{e72e}", rows: privacy(&devices) },
    ];
    let live = devices.clone();
    show_live(pages, start, Some(Box::new(move |page| match page {
        3 => Some(screen_rows(&screen)),
        4 => Some(privacy(&live)),
        _ => None,
    })))
}
#[cfg(not(windows))]
fn main() {}
