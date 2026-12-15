//! What the stream window's source picker shows and how its keys move, from
//! plain values (no windows), so the picker and its tests read the same rules.
//! The Mac viewer keeps the same rules in `SourcePickerModel.swift`.
//!
//! Top to bottom: the Desktop, one section per app with open windows (the shown
//! app first, then the host's order), then the installed apps to open, shown
//! only while filtering or after All apps.

use sill_core::payloads::StreamSource;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Window {
    pub id: u32,
    pub title: String,
    pub app_name: String,
    pub bundle_id: String,
}
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct App {
    pub name: String,
    #[serde(rename = "bundleID")]
    pub bundle_id: String,
}

/// The window list's windows, leniently: a window without an id is skipped.
pub fn windows(catalog: &serde_json::Value) -> Vec<Window> {
    catalog["windows"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|w| {
            Some(Window {
                id: u32::try_from(w["id"].as_u64()?).ok()?,
                title: w["title"].as_str().unwrap_or("").to_owned(),
                app_name: w["appName"].as_str().unwrap_or("").to_owned(),
                bundle_id: w["bundleID"].as_str().unwrap_or("").to_owned(),
            })
        })
        .take(4000)
        .collect()
}
/// What the window list says is shown.
pub fn active(catalog: &serde_json::Value) -> StreamSource {
    serde_json::from_value(catalog["active"].clone()).unwrap_or_default()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Item {
    Desktop,
    Window(u32),
    App(String),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    /// The app's bundle ID for an app's windows; "" for the Desktop, "apps" for the apps to open.
    pub id: String,
    pub title: String,
    pub items: Vec<Item>,
}
pub const DESKTOP_ID: &str = "";
pub const APPS_ID: &str = "apps";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Left,
    Right,
    Up,
    Down,
    First,
    Last,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Model {
    pub sections: Vec<Section>,
}

/// The section a window goes in: its app's bundle ID, or its app's name when
/// the host sent no bundle ID, so two such apps never share one.
fn group(w: &Window) -> String {
    if w.bundle_id.is_empty() {
        format!("name:{}", w.app_name)
    } else {
        w.bundle_id.clone()
    }
}

/// Lowercase with the common Latin accents taken off, so "cafe" finds "Café".
fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' => 'd',
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ė' | 'ę' | 'ě' => 'e',
            'ì' | 'í' | 'î' | 'ï' | 'ī' | 'į' => 'i',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ś' | 'š' | 'ş' => 's',
            'ť' => 't',
            'ù' | 'ú' | 'û' | 'ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c => c,
        })
        .collect()
}

impl Model {
    /// `filter` keeps the windows whose title or app name contains it (case and
    /// common accents ignored) and the installed apps whose name does; the
    /// Desktop stays while the filter is empty or "desktop" matches it. A locked
    /// host lists nothing but the Desktop. Apps already open are not offered again.
    pub fn new(
        windows: &[Window],
        apps: &[App],
        active: StreamSource,
        filter: &str,
        show_all_apps: bool,
        locked: bool,
    ) -> Self {
        let needle = fold(filter.trim());
        let matches = |text: &str| needle.is_empty() || fold(text).contains(&needle);
        let mut sections = Vec::new();
        if matches("Desktop") {
            sections.push(Section {
                id: DESKTOP_ID.into(),
                title: "Desktop".into(),
                items: vec![Item::Desktop],
            });
        }
        if locked {
            return Self { sections };
        }
        let mut order: Vec<String> = Vec::new();
        let mut by_app: std::collections::HashMap<String, (&str, Vec<Item>)> = Default::default();
        for w in windows {
            if !(matches(&w.title) || matches(&w.app_name)) {
                continue;
            }
            let key = group(w);
            by_app
                .entry(key.clone())
                .or_insert_with(|| {
                    order.push(key);
                    (&w.app_name, Vec::new())
                })
                .1
                .push(Item::Window(w.id));
        }
        if let StreamSource::Window { id } = active
            && let Some(shown) = windows.iter().find(|w| w.id == id)
            && let Some(at) = order.iter().position(|b| *b == group(shown))
        {
            let b = order.remove(at);
            order.insert(0, b);
        }
        for bundle in order {
            if let Some((name, items)) = by_app.remove(&bundle) {
                sections.push(Section {
                    id: bundle,
                    title: name.into(),
                    items,
                });
            }
        }
        if show_all_apps || !needle.is_empty() {
            let open: std::collections::HashSet<&str> =
                windows.iter().map(|w| w.bundle_id.as_str()).collect();
            let mut closed: Vec<&App> = apps
                .iter()
                .filter(|a| !open.contains(a.bundle_id.as_str()) && matches(&a.name))
                .collect();
            closed.sort_by_key(|a| fold(&a.name));
            if !closed.is_empty() {
                sections.push(Section {
                    id: APPS_ID.into(),
                    title: "Open an App".into(),
                    items: closed
                        .iter()
                        .map(|a| Item::App(a.bundle_id.clone()))
                        .collect(),
                });
            }
        }
        Self { sections }
    }

    pub fn items(&self) -> Vec<&Item> {
        self.sections.iter().flat_map(|s| &s.items).collect()
    }

    /// The tile the keys start on: the shown source if it is listed, else the first.
    pub fn start(&self, active: StreamSource) -> Option<Item> {
        let shown = match active {
            StreamSource::Desktop {} => Some(Item::Desktop),
            StreamSource::Window { id } => Some(Item::Window(id)),
            StreamSource::None {} => None,
        };
        let items = self.items();
        match shown {
            Some(s) if items.contains(&&s) => Some(s),
            _ => items.first().map(|i| (*i).clone()),
        }
    }

    /// The tile a key moves to, in a grid of `columns` per row where every
    /// section starts a row. Left and right run through the list in reading
    /// order; up and down go to the row above or below, at the same column or the
    /// row's last tile when it is shorter. Nothing moves past either end.
    pub fn step(&self, from: Option<&Item>, by: Move, columns: usize) -> Option<Item> {
        let columns = columns.max(1);
        let all = self.items();
        let first = (*all.first()?).clone();
        let Some(index) = from.and_then(|f| all.iter().position(|i| *i == f)) else {
            return Some(first);
        };
        let last = all.len() - 1;
        Some(match by {
            Move::First => first,
            Move::Last => all[last].clone(),
            Move::Left => all[index.saturating_sub(1)].clone(),
            Move::Right => all[(index + 1).min(last)].clone(),
            Move::Up | Move::Down => {
                let rows: Vec<&[Item]> = self
                    .sections
                    .iter()
                    .flat_map(|s| s.items.chunks(columns))
                    .collect();
                let here = all[index];
                let Some(row) = rows.iter().position(|r| r.contains(here)) else {
                    return Some(here.clone());
                };
                let column = rows[row].iter().position(|i| i == here).unwrap_or(0);
                let target = if by == Move::Up {
                    row.checked_sub(1)
                } else {
                    Some(row + 1)
                };
                match target.and_then(|t| rows.get(t)) {
                    Some(r) => r[column.min(r.len() - 1)].clone(),
                    None => here.clone(),
                }
            }
        })
    }
}

/// How many tiles of `minimum` wide fit across `width` with `spacing` between them.
pub fn columns(width: f64, minimum: f64, spacing: f64) -> usize {
    (((width + spacing) / (minimum + spacing)) as usize).max(1)
}

/// The toolbar's label for what is shown: "Desktop", "Display 2 of 3", or the
/// window's app and title.
pub fn label(
    active: StreamSource,
    windows: &[Window],
    displays: Option<&crate::desktop::Displays>,
) -> String {
    match active {
        StreamSource::Desktop {} => match displays {
            Some(d) => format!("Display {} of {}", d.current, d.count),
            None => "Desktop".into(),
        },
        StreamSource::Window { id } => match windows.iter().find(|w| w.id == id) {
            Some(w) if w.title.is_empty() => w.app_name.clone(),
            Some(w) => format!("{} \u{2014} {}", w.app_name, w.title),
            None => "Source".into(),
        },
        StreamSource::None {} => "Source".into(),
    }
}

/// A screen reader's words for a tile, as the phones say them ("Edge window: Inbox, showing now").
pub fn spoken(w: &Window, showing: bool) -> String {
    format!(
        "{} window: {}{}",
        w.app_name,
        if w.title.is_empty() {
            "Untitled"
        } else {
            &w.title
        },
        if showing { ", showing now" } else { "" }
    )
}

/// A thumbnail's window and JPEG from a kind 3 payload: the window id (big-endian) then the picture.
pub fn thumbnail(payload: &[u8]) -> Option<(u32, &[u8])> {
    let (id, jpeg) = payload.split_first_chunk::<4>()?;
    (!jpeg.is_empty()).then(|| (u32::from_be_bytes(*id), jpeg))
}
/// An app icon's bundle ID and PNG from a kind 4 payload: a big-endian length, the ID, then the picture.
pub fn app_icon(payload: &[u8]) -> Option<(String, &[u8])> {
    let (len, rest) = payload.split_first_chunk::<2>()?;
    let len = u16::from_be_bytes(*len) as usize;
    let id = std::str::from_utf8(rest.get(..len)?).ok()?;
    let png = &rest[len..];
    (!id.is_empty() && !png.is_empty()).then(|| (id.to_owned(), png))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn w(id: u32, title: &str, app: &str) -> Window {
        Window {
            id,
            title: title.into(),
            app_name: app.into(),
            bundle_id: format!("id.{}", app.to_lowercase()),
        }
    }
    fn a(name: &str) -> App {
        App {
            name: name.into(),
            bundle_id: format!("id.{}", name.to_lowercase()),
        }
    }
    fn sample() -> Vec<Window> {
        vec![
            w(1, "Inbox", "Mail"),
            w(2, "Release notes", "Safari"),
            w(3, "Weekend plan", "Safari"),
            w(4, "Groceries", "Notes"),
        ]
    }
    fn titles(m: &Model) -> Vec<&str> {
        m.sections.iter().map(|s| s.title.as_str()).collect()
    }

    #[test]
    fn groups_windows_by_app_with_the_shown_app_first() {
        let m = Model::new(
            &sample(),
            &[],
            StreamSource::Window { id: 3 },
            "",
            false,
            false,
        );
        assert_eq!(titles(&m), ["Desktop", "Safari", "Mail", "Notes"]);
        assert_eq!(m.sections[1].items, [Item::Window(2), Item::Window(3)]);
        let m = Model::new(&sample(), &[], StreamSource::Desktop {}, "", false, false);
        assert_eq!(titles(&m), ["Desktop", "Mail", "Safari", "Notes"]);
    }

    #[test]
    fn apps_to_open_only_with_all_apps_or_a_filter_and_never_open_ones() {
        let apps = [a("Mail"), a("Calendar"), a("Books")];
        let m = Model::new(&sample(), &apps, StreamSource::Desktop {}, "", false, false);
        assert!(!titles(&m).contains(&"Open an App"));
        let m = Model::new(&sample(), &apps, StreamSource::Desktop {}, "", true, false);
        let last = m.sections.last().unwrap();
        assert_eq!(last.id, APPS_ID);
        assert_eq!(
            last.items,
            [
                Item::App("id.books".into()),
                Item::App("id.calendar".into())
            ]
        );
        let m = Model::new(
            &sample(),
            &apps,
            StreamSource::Desktop {},
            "cal",
            false,
            false,
        );
        assert_eq!(titles(&m), ["Open an App"]);
    }

    #[test]
    fn filter_ignores_case_and_accents_and_matches_app_names() {
        let mut windows = sample();
        windows.push(w(5, "Café menu", "Notes"));
        let m = Model::new(
            &windows,
            &[],
            StreamSource::Desktop {},
            "  CAFE ",
            false,
            false,
        );
        assert_eq!(m.items(), [&Item::Window(5)]);
        let m = Model::new(
            &windows,
            &[],
            StreamSource::Desktop {},
            "safari",
            false,
            false,
        );
        assert_eq!(m.items(), [&Item::Window(2), &Item::Window(3)]);
        let m = Model::new(
            &windows,
            &[],
            StreamSource::Desktop {},
            "desk",
            false,
            false,
        );
        assert_eq!(m.items(), [&Item::Desktop]);
        let m = Model::new(&windows, &[], StreamSource::Desktop {}, "zzq", false, false);
        assert!(m.sections.is_empty());
    }

    #[test]
    fn a_locked_host_lists_only_the_desktop() {
        let m = Model::new(
            &sample(),
            &[a("Books")],
            StreamSource::Desktop {},
            "",
            true,
            true,
        );
        assert_eq!(m.items(), [&Item::Desktop]);
    }

    #[test]
    fn starts_on_the_shown_source_else_the_first() {
        let m = Model::new(
            &sample(),
            &[],
            StreamSource::Window { id: 4 },
            "",
            false,
            false,
        );
        assert_eq!(
            m.start(StreamSource::Window { id: 4 }),
            Some(Item::Window(4))
        );
        assert_eq!(
            m.start(StreamSource::Window { id: 99 }),
            Some(Item::Desktop)
        );
        assert_eq!(Model::default().start(StreamSource::Desktop {}), None);
    }

    #[test]
    fn arrows_move_by_rows_per_section_and_stop_at_the_ends() {
        let mut windows = sample();
        windows.push(w(6, "Third", "Safari"));
        // Rows at 2 columns: [Desktop] [1] [2 3] [6] [4]  (Mail first: Desktop shown)
        let m = Model::new(&windows, &[], StreamSource::Desktop {}, "", false, false);
        let d = Some(&Item::Desktop);
        assert_eq!(m.step(d, Move::Down, 2), Some(Item::Window(1)));
        assert_eq!(
            m.step(Some(&Item::Window(1)), Move::Down, 2),
            Some(Item::Window(2))
        );
        assert_eq!(
            m.step(Some(&Item::Window(3)), Move::Down, 2),
            Some(Item::Window(6))
        );
        assert_eq!(
            m.step(Some(&Item::Window(3)), Move::Up, 2),
            Some(Item::Window(1))
        );
        assert_eq!(m.step(d, Move::Up, 2), Some(Item::Desktop));
        assert_eq!(m.step(d, Move::Left, 2), Some(Item::Desktop));
        assert_eq!(
            m.step(Some(&Item::Window(4)), Move::Right, 2),
            Some(Item::Window(4))
        );
        assert_eq!(
            m.step(Some(&Item::Window(4)), Move::Down, 2),
            Some(Item::Window(4))
        );
        assert_eq!(m.step(None, Move::Right, 2), Some(Item::Desktop));
        assert_eq!(m.step(d, Move::Last, 0), Some(Item::Window(4)));
        assert_eq!(
            m.step(Some(&Item::Window(4)), Move::First, 3),
            Some(Item::Desktop)
        );
    }

    #[test]
    fn columns_labels_and_payloads() {
        assert_eq!(columns(600., 180., 12.), 3);
        assert_eq!(columns(100., 180., 12.), 1);
        let windows = sample();
        let two = crate::desktop::Displays {
            current: 2,
            count: 3,
            name: None,
        };
        assert_eq!(label(StreamSource::Desktop {}, &windows, None), "Desktop");
        assert_eq!(
            label(StreamSource::Desktop {}, &windows, Some(&two)),
            "Display 2 of 3"
        );
        assert_eq!(
            label(StreamSource::Window { id: 1 }, &windows, None),
            "Mail \u{2014} Inbox"
        );
        assert_eq!(
            label(StreamSource::Window { id: 9 }, &windows, None),
            "Source"
        );
        assert_eq!(spoken(&windows[0], true), "Mail window: Inbox, showing now");
        assert_eq!(
            thumbnail(&[0, 0, 1, 2, 0xff, 0xd8]),
            Some((258, &[0xff, 0xd8][..]))
        );
        assert_eq!(thumbnail(&[0, 0, 1]), None);
        assert_eq!(
            app_icon(&[0, 2, b'i', b'd', 0x89]),
            Some(("id".into(), &[0x89][..]))
        );
        assert_eq!(app_icon(&[0, 9, b'i']), None);
        let catalog = serde_json::json!({"windows":[{"id":7,"title":"T","appName":"A","bundleID":"b"},{"title":"no id"}],"active":{"window":{"_0":7}}});
        assert_eq!(
            super::windows(&catalog),
            vec![Window {
                id: 7,
                title: "T".into(),
                app_name: "A".into(),
                bundle_id: "b".into()
            }]
        );
        assert_eq!(active(&catalog), StreamSource::Window { id: 7 });
    }

    #[test]
    fn apps_without_a_bundle_id_keep_their_own_sections() {
        let mut windows = vec![w(1, "One", "Alpha"), w(2, "Two", "Beta")];
        for x in &mut windows {
            x.bundle_id.clear();
        }
        let m = Model::new(&windows, &[], StreamSource::Desktop {}, "", false, false);
        assert_eq!(titles(&m), ["Desktop", "Alpha", "Beta"]);
        assert!(
            m.sections
                .iter()
                .all(|s| s.id != DESKTOP_ID || s.title == "Desktop")
        );
    }
}
