//! Settings, built from this host's live state. Every row reads and writes the
//! host directly, so a change applies at once and reaches connected devices.
use crate::session::Host;
use sill_core::payloads::ChangeSettings;
use sill_viewer::design::{FRAME_RATES, QUALITIES, SCALES, nearest};
use sill_viewer::gui::settings::{Page, Row};
use std::sync::Arc;

/// Settings pages, in pane order.
pub const GENERAL: usize = 0;
pub const STREAMING: usize = 1;
pub const SCREEN: usize = 3;
pub const PRIVACY: usize = 4;

/// Opens Settings on its own thread; an open window comes forward instead. Streaming, Screen & Lock and Privacy &
/// Security follow the host live: a device connecting, leaving, renamed or removed, or the away quality taking over,
/// shows within a second.
pub fn open(host: Arc<Host>, start: usize) {
    std::thread::spawn(move || {
        let live = host.clone();
        let refresh: sill_viewer::gui::settings::Refresh =
            Box::new(move |page| match page {
                STREAMING => Some(streaming_rows(&live)),
                SCREEN => Some(screen_rows(&live)),
                PRIVACY => Some(privacy_rows(&live)),
                _ => None,
            });
        if let Err(e) = sill_viewer::gui::settings::show_live(pages(&host), start, Some(refresh)) {
            tracing::error!("settings window: {e:#}");
        }
    });
}

/// A paired device's caption: what it watches while connected, else when it paired.
pub fn device_caption(connected: bool, watching: Option<&str>, paired_at: f64, now: f64) -> String {
    if connected {
        return match watching {
            Some(title) => format!("Watching {title}"),
            None => "Connected \u{b7} nothing chosen yet".into(),
        };
    }
    let days = ((now - paired_at) / 86_400.).floor().max(0.) as u64;
    match days {
        0 => "Paired today".into(),
        1 => "Paired yesterday".into(),
        n => format!("Paired {n} days ago"),
    }
}

/// Privacy & Security: Pair a device, each paired device (connected ones first) with Rename…, Disconnect and Remove…,
/// then Remove all.
fn privacy_rows(host: &Arc<Host>) -> Vec<Row> {
    let mut devices = host.identity.lock().unwrap().devices.clone();
    let live = host.connected_keys();
    let recording = host.recording_keys();
    let watching = host.watching();
    let now = sill_core::wire::now();
    devices.sort_by(|a, b| {
        live.contains(&b.fingerprint)
            .cmp(&live.contains(&a.fingerprint))
            .then(b.paired_at.total_cmp(&a.paired_at))
    });
    let mut rows = vec![Row::Action {
        title: "Pair a device",
        caption: "Show a code for your Mac or phone".into(),
        button: "Pair\u{2026}",
        confirm: None,
        run: {
            let host = host.clone();
            Box::new(move || {
                crate::tray::open_pairing(host.clone());
                Ok(())
            })
        },
    }];
    if devices.is_empty() {
        rows.push(Row::Status { title: "Paired devices", caption: "No device can connect yet".into(), ok: true });
    }
    for device in devices {
        let connected = live.contains(&device.fingerprint);
        let key = device.fingerprint.clone();
        rows.push(Row::Device {
            caption: crate::recording::caption(
                recording.contains(&device.fingerprint),
                device_caption(connected, watching.as_deref(), device.paired_at, now),
            ),
            name: device.name,
            connected,
            rename: {
                let (host, key) = (host.clone(), key.clone());
                Box::new(move |name| host.rename_device(&key, name))
            },
            disconnect: {
                let (host, key) = (host.clone(), key.clone());
                Box::new(move || {
                    host.disconnect_device(&key);
                    Ok(())
                })
            },
            remove: {
                let host = host.clone();
                Box::new(move || host.remove_device(&key))
            },
        });
    }
    if rows.len() > 2 {
        rows.push(Row::Action {
            title: "Remove all paired devices",
            caption: "Each device must pair again to connect".into(),
            button: "Remove all\u{2026}",
            confirm: Some(
                "Remove every paired device? Connected devices are disconnected, and each must pair again.".into(),
            ),
            run: {
                let host = host.clone();
                Box::new(move || {
                    let devices = host.identity.lock().unwrap().devices.clone();
                    for device in devices {
                        host.remove_device(&device.fingerprint)?;
                    }
                    Ok(())
                })
            },
        });
    }
    rows
}

/// Streaming: frame rate, the home quality, the away quality, speed and audio. Quality and Resolution are used at
/// home; their away twins while every connected device is away from home (through Tailscale or over the internet).
fn streaming_rows(host: &Arc<Host>) -> Vec<Row> {
    let settings = host.desired.lock().unwrap().settings.clone();
    let (away_now, home, away) = host.qualities();
    let rates: Vec<f64> = FRAME_RATES.iter().map(|r| f64::from(*r)).collect();
    let bitrates: Vec<f64> = QUALITIES.iter().map(|q| f64::from(q.1)).collect();
    let scales: Vec<f64> = SCALES.iter().map(|s| s.1).collect();
    let change = |host: &Arc<Host>, make: fn(&mut ChangeSettings, usize)| {
        let host = host.clone();
        Box::new(move |value: usize| {
            let mut change = ChangeSettings::default();
            make(&mut change, value);
            host.change_settings_here(change)
        }) as Box<dyn Fn(usize) -> anyhow::Result<()>>
    };
    let toggle = |host: &Arc<Host>, make: fn(&mut ChangeSettings, bool)| {
        let host = host.clone();
        Box::new(move |value: bool| {
            let mut change = ChangeSettings::default();
            make(&mut change, value);
            host.change_settings_here(change)
        }) as Box<dyn Fn(bool) -> anyhow::Result<()>>
    };
    let quality = |host: &Arc<Host>, away: bool| {
        let host = host.clone();
        Box::new(move |i: usize| host.set_quality(away, Some(QUALITIES[i].1), None)) as Box<dyn Fn(usize) -> anyhow::Result<()>>
    };
    let resolution = |host: &Arc<Host>, away: bool| {
        let host = host.clone();
        Box::new(move |i: usize| host.set_quality(away, None, Some(SCALES[i].1))) as Box<dyn Fn(usize) -> anyhow::Result<()>>
    };
    let (home_note, away_note) = if away_now {
        ("Kept for when a device is at home", "Streaming at this now")
    } else {
        ("", "Through Tailscale or over the internet")
    };
    vec![
        Row::Choice {
            title: "Frame rate",
            caption: "Frames per second".into(),
            options: vec!["30", "60", "120"],
            selected: nearest(&rates, f64::from(settings.max_fps)),
            change: change(host, |c, i| c.max_fps = Some(FRAME_RATES[i])),
        },
        Row::Choice {
            title: "Quality",
            caption: if away_now { home_note.into() } else { "Up to 8, 15 or 40 Mbps per stream".into() },
            options: QUALITIES.iter().map(|q| q.0).collect(),
            selected: nearest(&bitrates, f64::from(home.0)),
            change: quality(host, false),
        },
        Row::Choice {
            title: "Resolution",
            caption: if away_now { home_note.into() } else { "Share of this display's pixels to send".into() },
            options: SCALES.iter().map(|s| s.0).collect(),
            selected: nearest(&scales, home.1),
            change: resolution(host, false),
        },
        Row::Choice {
            title: "Quality away from home",
            caption: away_note.into(),
            options: QUALITIES.iter().map(|q| q.0).collect(),
            selected: nearest(&bitrates, f64::from(away.0)),
            change: quality(host, true),
        },
        Row::Choice {
            title: "Resolution away from home",
            caption: away_note.into(),
            options: SCALES.iter().map(|s| s.0).collect(),
            selected: nearest(&scales, away.1),
            change: resolution(host, true),
        },
        Row::Toggle {
            title: "Prioritize speed",
            caption: "Lower latency, softer detail".into(),
            value: settings.prioritize_speed,
            enabled: true,
            change: toggle(host, |c, on| c.prioritize_speed = Some(on)),
        },
        Row::Toggle {
            title: "Send audio",
            caption: "Play this PC's sound on the device".into(),
            value: settings.send_audio,
            enabled: true,
            change: toggle(host, |c, on| c.send_audio = Some(on)),
        },
    ]
}

/// Screen & Lock: darken this PC's own screen while a device uses it, and lock it when the last one leaves. Each
/// switch's own choices show only while it is on.
fn screen_rows(host: &Arc<Host>) -> Vec<Row> {
    use crate::privacy::{Config, Darken, WAITS, Words};
    let config = host.privacy_config();
    let set = |host: &Arc<Host>, apply: fn(&mut Config, bool)| {
        let host = host.clone();
        Box::new(move |on: bool| host.set_privacy(|c| apply(c, on))) as Box<dyn Fn(bool) -> anyhow::Result<()>>
    };
    let wait = |host: &Arc<Host>, apply: fn(&mut Config, u32)| {
        let host = host.clone();
        Box::new(move |i: usize| host.set_privacy(|c| apply(c, WAITS[i]))) as Box<dyn Fn(usize) -> anyhow::Result<()>>
    };
    let waited = |seconds: u32| WAITS.iter().position(|w| *w == seconds).unwrap_or(0);
    let mut rows = vec![Row::Toggle {
        title: Words::DARKEN,
        caption: "Devices still see the desktop".into(),
        value: config.darken != Darken::Off,
        enabled: true,
        change: set(host, |c, on| c.darken = if on { Darken::Any } else { Darken::Off }),
    }];
    if config.darken != Darken::Off {
        rows.push(Row::Toggle {
            title: Words::DARKEN_AWAY,
            caption: "Through Tailscale or over the internet".into(),
            value: config.darken == Darken::Away,
            enabled: true,
            change: set(host, |c, on| c.darken = if on { Darken::Away } else { Darken::Any }),
        });
        rows.push(Row::Toggle {
            title: Words::DARKEN_KEYS,
            caption: "Off: they still reach its apps, unseen".into(),
            value: config.darken_keys_lock,
            enabled: true,
            change: set(host, |c, on| c.darken_keys_lock = on),
        });
        rows.push(Row::Choice {
            title: Words::DARKEN_WAIT,
            caption: "Then its screen shows again".into(),
            options: Words::WAIT_CHOICES.to_vec(),
            selected: waited(config.darken_wait),
            change: wait(host, |c, s| c.darken_wait = s),
        });
        if config.darken_wait == WAITS[0] {
            rows.push(Row::Toggle {
                title: Words::DARKEN_DROPS,
                caption: "Time for the device to come back".into(),
                value: config.darken_covers_drops,
                enabled: true,
                change: set(host, |c, on| c.darken_covers_drops = on),
            });
        }
        if let Some(note) = host.curtain_note() {
            rows.push(Row::Status { title: "Screen cover", caption: note, ok: false });
        }
    }
    rows.push(Row::Toggle {
        title: Words::LOCK,
        caption: "As Windows-L does".into(),
        value: config.lock_after_session,
        enabled: true,
        change: set(host, |c, on| c.lock_after_session = on),
    });
    if config.lock_after_session {
        rows.push(Row::Toggle {
            title: Words::LOCK_SLEEPS,
            caption: "A key or a click wakes it".into(),
            value: config.lock_sleeps_display,
            enabled: true,
            change: set(host, |c, on| c.lock_sleeps_display = on),
        });
        rows.push(Row::Toggle {
            title: Words::LOCK_AWAY,
            caption: "Not when only devices at home were connected".into(),
            value: config.lock_only_after_away,
            enabled: true,
            change: set(host, |c, on| c.lock_only_after_away = on),
        });
        rows.push(Row::Choice {
            title: Words::LOCK_WAIT,
            caption: "A device back by then keeps it unlocked".into(),
            options: Words::WAIT_CHOICES.to_vec(),
            selected: waited(config.lock_wait),
            change: wait(host, |c, s| c.lock_wait = s),
        });
    }
    rows
}

fn pages(host: &Arc<Host>) -> Vec<Page> {
    let settings = host.desired.lock().unwrap().settings.clone();
    let directory = host.identity.lock().unwrap().directory.clone();
    let app = crate::launch::AppSettings::load(&directory);
    let files = crate::file_hub::Config::from_settings(&app);
    let (available, _, note) = host.virtual_status();
    let toggle = |host: &Arc<Host>, make: fn(&mut ChangeSettings, bool)| {
        let host = host.clone();
        Box::new(move |value: bool| {
            let mut change = ChangeSettings::default();
            make(&mut change, value);
            host.change_settings_here(change)
        }) as Box<dyn Fn(bool) -> anyhow::Result<()>>
    };
    vec![
        Page {
            title: "General",
            glyph: "\u{e713}",
            rows: vec![
                Row::Toggle {
                    title: "Open the Sill window when you sign in",
                    caption: "Off: Sill starts in the tray".into(),
                    value: !app.start_minimized,
                    enabled: true,
                    change: {
                        let directory = directory.clone();
                        Box::new(move |open| {
                            let mut app = crate::launch::AppSettings::load(&directory);
                            app.start_minimized = !open;
                            app.save(&directory)
                        })
                    },
                },
                Row::Toggle {
                    title: "Share files with devices",
                    caption: "Send Files and Get Files on your iPhone and iPad".into(),
                    value: app.share_files,
                    enabled: true,
                    change: {
                        let (host, directory) = (host.clone(), directory.clone());
                        Box::new(move |on| {
                            let mut app = crate::launch::AppSettings::load(&directory);
                            app.share_files = on;
                            app.save(&directory)?;
                            crate::file_hub::apply(&host, &app);
                            Ok(())
                        })
                    },
                },
                Row::Folder {
                    title: "Save files in",
                    caption: "Get Files on a device opens here too".into(),
                    label: crate::file_hub::place(&files.folder),
                    path: files.folder,
                    needs: Some(1),
                    choose: {
                        let host = host.clone();
                        Box::new(move |folder| {
                            crate::file_hub::check_folder(folder)?;
                            let mut app = crate::launch::AppSettings::load(&directory);
                            app.files_folder =
                                (folder != crate::file_hub::default_folder()).then(|| folder.to_path_buf());
                            app.save(&directory)?;
                            crate::file_hub::apply(&host, &app);
                            Ok(crate::file_hub::place(folder))
                        })
                    },
                },
            ],
        },
        Page { title: "Streaming", glyph: "\u{e714}", rows: streaming_rows(host) },
        Page {
            title: "Displays",
            glyph: "\u{e7f4}",
            rows: vec![
                Row::Toggle {
                    title: "Virtual display",
                    caption: "Stream a display that only your devices see".into(),
                    value: settings.virtual_display,
                    enabled: available,
                    change: toggle(host, |c, on| c.virtual_display = Some(on)),
                },
                Row::Status {
                    title: "Display driver",
                    caption: note.unwrap_or_else(|| "Installed".into()),
                    ok: available,
                },
            ],
        },
        Page { title: "Screen & Lock", glyph: "\u{e7e8}", rows: screen_rows(host) },
        Page { title: "Privacy & Security", glyph: "\u{e72e}", rows: privacy_rows(host) },
    ]
}

/// This PC's facts for the Sill window, read in the viewer process.
pub fn this_pc() -> sill_viewer::gui::this_pc::Status {
    use sill_viewer::gui::this_pc::{Check, Event, Status};
    Status {
        name: std::env::var("COMPUTERNAME").unwrap_or_default(),
        addresses: crate::host_addresses(),
        checks: crate::install::readiness()
            .into_iter()
            .map(|(title, detail, ok)| Check { title, detail, ok })
            .collect(),
        activity: crate::identity::default_directory()
            .map(|dir| crate::activity::read(&dir, 50))
            .unwrap_or_default()
            .into_iter()
            .map(|e| Event { at: e.at, kind: e.kind, title: e.title, detail: e.detail, ok: e.ok, outgoing: e.outgoing })
            .collect(),
        folder: crate::identity::default_directory().ok(),
    }
}

#[cfg(test)]
mod tests {
    use super::device_caption;

    #[test]
    fn a_device_caption_says_what_it_watches_or_when_it_paired() {
        let now = 1_000_000.;
        assert_eq!(device_caption(true, Some("Notepad"), 0., now), "Watching Notepad");
        assert_eq!(device_caption(true, None, 0., now), "Connected \u{b7} nothing chosen yet");
        assert_eq!(device_caption(false, None, now - 60., now), "Paired today");
        assert_eq!(device_caption(false, None, now - 90_000., now), "Paired yesterday");
        assert_eq!(device_caption(false, Some("Notepad"), now - 5. * 86_400., now), "Paired 5 days ago");
        assert_eq!(device_caption(false, None, now + 10., now), "Paired today");
    }
}
