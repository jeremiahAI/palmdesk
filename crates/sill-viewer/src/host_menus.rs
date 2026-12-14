//! The host's menus (kinds 24, 25 and 27), as the phones and the Mac viewer show them: the top
//! level the host last sent, the menus this viewer asked for and what came back, and the choices
//! it sent. Pure logic, so it is tested on any platform; the window's toolbar button and popup are
//! in `gui::host_menus`.
//!
//! The rules (the Mac's `MacMenuState`, trimmed to what a popup menu needs):
//! - Nothing before the first top level: an older host never sends one, and then no button shows.
//! - A top level replaces the one before; what was fetched for another version is dropped.
//! - One kind 27 per menu (id, title, version); an answer settles only the fetch with its token.
//! - A fetch that waits longer than the timeout settles with "‹host› didn’t answer…".
//! - Stale (the host says the app isn't answering): nothing is fetched, the note shows alone.
//! - A press goes only for an enabled item, with the version it was shown in and the title as the
//!   host sent it (a fetch too: the host checks the title, and the one shown is cleaned). A
//!   `pressed: false` answer is a refusal to tell the user; `pressed: true` is nothing.
//! - Separators split sections: leading, trailing and doubled ones are dropped, as are items
//!   without a title. `more` adds a last disabled row; nothing at all gives "No items".
use serde_json::{Value, json};
use std::collections::HashMap;

pub const CHANGED: &str = "The menus changed. Open the menu again.";
const TITLE_LIMIT: usize = 100;
const KEY_LIMIT: usize = 16;
const NOTE_LIMIT: usize = 300;
const MAX_TOP: usize = 32;
const MAX_ITEMS: usize = 500;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Item,
    Submenu,
    Note,
    Separator,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Off,
    On,
    Mixed,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: Kind,
    /// The host's id ("2.9"); none for a note or a separator.
    pub id: Option<String>,
    /// The title shown: control characters out, trimmed, at most 100 characters.
    pub title: String,
    /// The title as the host sent it, sent back as it came in a fetch or a press: a host checks
    /// it, and the cleaned one may differ.
    pub host_title: String,
    pub enabled: bool,
    pub mark: Mark,
    /// The shortcut as the host draws it ("⇧⌘S", "Ctrl+S"); display only.
    pub key: Option<String>,
    /// The version of the tree the row came from.
    pub version: i64,
}
impl Row {
    fn note(text: &str, version: i64) -> Row {
        Row {
            kind: Kind::Note,
            id: None,
            title: text.into(),
            host_title: String::new(),
            enabled: false,
            mark: Mark::Off,
            key: None,
            version,
        }
    }
    fn separator(version: i64) -> Row {
        Row {
            kind: Kind::Separator,
            id: None,
            title: String::new(),
            host_title: String::new(),
            enabled: false,
            mark: Mark::Off,
            key: None,
            version,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Top {
    pub version: i64,
    pub app: Option<String>,
    pub menus: Vec<Row>,
    pub note: Option<String>,
    pub stale: bool,
}
/// What a menu shows: its rows, or one line in place of them.
#[derive(Clone, Debug, PartialEq)]
pub enum Content {
    Rows(Vec<Row>),
    Message(String),
}
/// What a kind 24 did.
#[derive(Clone, Debug, PartialEq)]
pub enum Received {
    Top,
    /// The answer to a fetch: the (version, id, title) whose content is now known.
    Answered(i64, String, String),
    /// The host refused a press: the note to tell the user.
    Refused(String),
    Nothing,
}
struct Waiting {
    token: u64,
    version: i64,
    id: String,
    title: String,
    sent_at: f64,
}

pub struct HostMenus {
    top: Option<Top>,
    content: HashMap<(i64, String, String), Content>,
    waiting: Vec<Waiting>,
    choices: Vec<u64>,
    next_token: u64,
}
impl Default for HostMenus {
    fn default() -> Self {
        Self::new()
    }
}
impl HostMenus {
    pub fn new() -> Self {
        // Token 1 is the session's subscription.
        Self {
            top: None,
            content: HashMap::new(),
            waiting: vec![],
            choices: vec![],
            next_token: 2,
        }
    }
    pub fn top(&self) -> Option<&Top> {
        self.top.as_ref()
    }
    /// The toolbar button's title: the app's name, or "Menus"; none when there is nothing to show
    /// (no top level yet, or no menus and no note: Sill frontmost on a Mac, a PC's Desktop).
    pub fn title(&self) -> Option<String> {
        let top = self.top.as_ref()?;
        if top.menus.is_empty() && top.note.is_none() {
            return None;
        }
        Some(top.app.clone().unwrap_or_else(|| "Menus".into()))
    }
    pub fn receive(&mut self, m: &Value) -> Received {
        if let Some(menus) = m["menus"].as_array() {
            let Some(version) = m["version"].as_i64() else { return Received::Nothing };
            let stale = m["stale"].as_bool() == Some(true);
            let app = clean(m["app"].as_str(), TITLE_LIMIT);
            let mut note = clean(m["note"].as_str(), NOTE_LIMIT);
            if stale && note.is_none() {
                note = Some(format!("{} isn’t responding.", app.as_deref().unwrap_or("The app")));
            }
            let mut seen = vec![];
            let menus = menus
                .iter()
                .filter_map(|i| {
                    let id = i["id"].as_str()?;
                    let ok = !id.is_empty()
                        && id.len() <= 4
                        && id.bytes().all(|b| b.is_ascii_digit())
                        && !(id.len() > 1 && id.starts_with('0'))
                        && !seen.contains(&id.to_string());
                    let title = clean(i["title"].as_str(), TITLE_LIMIT)?;
                    if !ok {
                        return None;
                    }
                    seen.push(id.to_string());
                    Some(Row {
                        kind: Kind::Submenu,
                        id: Some(id.into()),
                        title,
                        host_title: i["title"].as_str().unwrap_or_default().into(),
                        enabled: i["enabled"].as_bool() != Some(false),
                        mark: Mark::Off,
                        key: None,
                        version,
                    })
                })
                .take(MAX_TOP)
                .collect();
            // A menu filled while the app wasn't answering (or before it stopped) is asked again.
            if self.top.as_ref().is_some_and(|t| t.stale != stale) {
                self.content.clear();
            }
            self.content.retain(|k, _| k.0 == version);
            self.waiting.retain(|w| w.version == version);
            self.top = Some(Top {
                version,
                app,
                menus,
                note,
                stale,
            });
            return Received::Top;
        }
        let Some(token) = m["answering"].as_u64() else { return Received::Nothing };
        if let Some(i) = self.waiting.iter().position(|w| w.token == token) {
            let w = self.waiting.remove(i);
            let content = if m["version"].as_i64() != Some(w.version) {
                Content::Message(CHANGED.into())
            } else {
                let items = m["items"].as_array().cloned().unwrap_or_default();
                Content::Rows(rows(
                    &items,
                    m["stale"].as_bool() == Some(true),
                    clean(m["note"].as_str(), NOTE_LIMIT),
                    m["more"].as_i64().unwrap_or(0).max(0),
                    w.version,
                ))
            };
            self.content
                .insert((w.version, w.id.clone(), w.title.clone()), content);
            return Received::Answered(w.version, w.id, w.title);
        }
        if let Some(i) = self.choices.iter().position(|t| *t == token) {
            self.choices.remove(i);
            if m["pressed"].as_bool() == Some(false) {
                return Received::Refused(
                    clean(m["note"].as_str(), NOTE_LIMIT).unwrap_or_else(|| CHANGED.into()),
                );
            }
        }
        Received::Nothing
    }
    /// What a menu shows now, if known.
    pub fn content(&self, version: i64, id: &str, title: &str) -> Option<&Content> {
        self.content
            .get(&(version, id.to_string(), title.to_string()))
    }
    /// A menu opened: the kind 27 to send, or none (known, already asked, stale, or of an older
    /// tree, which gets its content at once).
    pub fn fetch(&mut self, version: i64, id: &str, title: &str, now: f64) -> Option<Value> {
        let top = self.top.as_ref()?;
        let key = (version, id.to_string(), title.to_string());
        if self.content.contains_key(&key) {
            return None;
        }
        if version != top.version {
            self.content.insert(key, Content::Message(CHANGED.into()));
            return None;
        }
        if top.stale {
            let rows = rows(&[], true, top.note.clone(), 0, version);
            self.content.insert(key, Content::Rows(rows));
            return None;
        }
        if self
            .waiting
            .iter()
            .any(|w| w.version == version && w.id == id && w.title == title)
        {
            return None;
        }
        let token = self.token();
        self.waiting.push(Waiting {
            token,
            version,
            id: id.into(),
            title: title.into(),
            sent_at: now,
        });
        Some(json!({"token": token, "version": version, "id": id, "title": title}))
    }
    /// A row chosen: the kind 25 to send, or the refusal to tell (stale). None for a row that
    /// can't be chosen.
    pub fn press(&mut self, row: &Row) -> Option<Result<Value, String>> {
        let top = self.top.as_ref()?;
        if row.kind != Kind::Item || !row.enabled {
            return None;
        }
        let id = row.id.clone()?;
        if row.version != top.version {
            return Some(Err(CHANGED.into()));
        }
        if top.stale {
            return Some(Err(top.note.clone().unwrap_or_else(|| CHANGED.into())));
        }
        let token = self.token();
        self.choices.push(token);
        if self.choices.len() > 16 {
            self.choices.remove(0);
        }
        Some(Ok(
            json!({"token": token, "version": row.version, "id": id, "title": row.host_title}),
        ))
    }
    /// Every fetch that has waited `timeout` seconds settles with the no-answer line; returns
    /// the menus it settled.
    pub fn expire(&mut self, now: f64, timeout: f64, host: &str) -> Vec<(i64, String, String)> {
        let mut done = vec![];
        let line = format!("{host} didn’t answer. Open the menu again.");
        self.waiting.retain(|w| {
            if now - w.sent_at < timeout {
                return true;
            }
            done.push((w.version, w.id.clone(), w.title.clone()));
            false
        });
        for k in &done {
            self.content.insert(k.clone(), Content::Message(line.clone()));
        }
        done
    }
    /// A new popup: the menus that didn't answer, or answered for another tree, are asked again.
    pub fn reopen(&mut self) {
        self.content.retain(|_, c| !matches!(c, Content::Message(_)));
    }
    pub fn waiting(&self) -> bool {
        !self.waiting.is_empty()
    }
    fn token(&mut self) -> u64 {
        let t = self.next_token;
        self.next_token += 1;
        t
    }
}

fn clean(s: Option<&str>, limit: usize) -> Option<String> {
    let s: String = s?
        .chars()
        .filter(|c| !c.is_control())
        .take(limit)
        .collect();
    let s = s.trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// A menu's rows from the host's items: sections, marks, the stale note, "n more", "No items".
pub fn rows(items: &[Value], stale: bool, note: Option<String>, more: i64, version: i64) -> Vec<Row> {
    let mut out: Vec<Row> = vec![];
    if let Some(n) = &note {
        out.push(Row::note(n, version));
    }
    let lead = out.len();
    for i in items.iter().take(MAX_ITEMS) {
        if i["separator"].as_bool() == Some(true) {
            if out.len() > lead && out.last().is_some_and(|r| r.kind != Kind::Separator) {
                out.push(Row::separator(version));
            }
            continue;
        }
        let Some(title) = clean(i["title"].as_str(), TITLE_LIMIT) else { continue };
        let Some(id) = i["id"].as_str().filter(|s| !s.is_empty()) else { continue };
        let mark = match i["mark"].as_str() {
            None | Some("") => Mark::Off,
            Some("-" | "–") => Mark::Mixed,
            _ => Mark::On,
        };
        let submenu = i["submenu"].as_bool() == Some(true);
        out.push(Row {
            kind: if submenu { Kind::Submenu } else { Kind::Item },
            id: Some(id.into()),
            title,
            host_title: i["title"].as_str().unwrap_or_default().into(),
            enabled: !stale && i["enabled"].as_bool() != Some(false),
            mark,
            key: if submenu { None } else { clean(i["key"].as_str(), KEY_LIMIT) },
            version,
        });
    }
    while out.last().is_some_and(|r| r.kind == Kind::Separator) {
        out.pop();
    }
    if more > 0 {
        out.push(Row::note(&format!("{more} more on the host"), version));
    }
    if out.is_empty() {
        out.push(Row::note("No items", version));
    }
    out
}

/// A shortcut as this PC's keys type it: a Mac's ⌃⌥⇧⌘ become the keys the viewer sends them from
/// (in Shortcuts mode Ctrl is ⌘ and Win is ⌃; in Exact mode Ctrl is ⌃ and Win is ⌘). A shortcut
/// without Mac symbols (a PC host's "Ctrl+S") is shown as it came.
pub fn pc_key(key: &str, shortcuts: bool) -> String {
    let symbols = ['⌃', '⌥', '⇧', '⌘'];
    if !key.chars().any(|c| symbols.contains(&c)) {
        return key.into();
    }
    let has = |c| key.contains(c);
    let (ctrl, win) = if shortcuts { ('⌘', '⌃') } else { ('⌃', '⌘') };
    let rest: String = key.chars().filter(|c| !symbols.contains(c)).collect();
    let rest = match rest.trim() {
        "⌫" => "Backspace".to_string(),
        "⌦" => "Delete".into(),
        "↩" | "⏎" => "Enter".into(),
        "⎋" => "Esc".into(),
        "⇥" => "Tab".into(),
        "←" => "Left".into(),
        "→" => "Right".into(),
        "↑" => "Up".into(),
        "↓" => "Down".into(),
        other => other.to_string(),
    };
    let mut parts = vec![];
    if has(ctrl) {
        parts.push("Ctrl");
    }
    if has(win) {
        parts.push("Win");
    }
    if has('⌥') {
        parts.push("Alt");
    }
    if has('⇧') {
        parts.push("Shift");
    }
    parts.push(&rest);
    parts.join("+")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn top(menus: &mut HostMenus, version: i64) {
        assert_eq!(
            menus.receive(&json!({"version": version, "app": "Finder", "menus": [
                {"id": "1", "title": "Finder", "submenu": true},
                {"id": "2", "title": "File", "submenu": true},
                {"id": "2", "title": "Dup", "submenu": true},
                {"id": "x", "title": "Bad", "submenu": true},
            ]})),
            Received::Top
        );
    }

    #[test]
    fn no_button_before_a_top_level_or_with_nothing_to_show() {
        let mut m = HostMenus::new();
        assert_eq!(m.title(), None);
        m.receive(&json!({"version": 1, "menus": []}));
        assert_eq!(m.title(), None);
        m.receive(&json!({"version": 2, "menus": [], "note": "This window has no accessible menu."}));
        assert_eq!(m.title().as_deref(), Some("Menus"));
        top(&mut m, 3);
        assert_eq!(m.title().as_deref(), Some("Finder"));
        let titles: Vec<_> = m.top().unwrap().menus.iter().map(|r| r.title.clone()).collect();
        assert_eq!(titles, ["Finder", "File"]);
    }

    #[test]
    fn one_fetch_per_menu_and_answers_by_token() {
        let mut m = HostMenus::new();
        top(&mut m, 4);
        let f = m.fetch(4, "2", "File", 0.).unwrap();
        assert_eq!(f, json!({"token": 2, "version": 4, "id": "2", "title": "File"}));
        assert!(m.fetch(4, "2", "File", 0.).is_none());
        assert_eq!(m.receive(&json!({"answering": 99, "version": 4, "items": []})), Received::Nothing);
        let got = m.receive(&json!({"answering": 2, "version": 4, "menu": "2", "items": [
            {"separator": true},
            {"id": "2.1", "title": "New Window", "key": "⌘N"},
            {"separator": true}, {"separator": true},
            {"id": "2.3", "title": "As List", "mark": "✓", "enabled": false},
            {"id": "2.4", "title": "Recent", "submenu": true},
            {"id": "2.5"},
            {"separator": true},
        ], "more": 3}));
        assert_eq!(got, Received::Answered(4, "2".into(), "File".into()));
        let Some(Content::Rows(rows)) = m.content(4, "2", "File") else { panic!() };
        let kinds: Vec<_> = rows.iter().map(|r| r.kind).collect();
        assert_eq!(kinds, [Kind::Item, Kind::Separator, Kind::Item, Kind::Submenu, Kind::Note]);
        assert_eq!(rows[0].key.as_deref(), Some("⌘N"));
        assert_eq!(rows[2].mark, Mark::On);
        assert!(!rows[2].enabled);
        assert_eq!(rows[4].title, "3 more on the host");
        assert!(m.fetch(4, "2", "File", 0.).is_none(), "known content is not asked again");
    }

    #[test]
    fn a_new_popup_asks_again_what_did_not_answer() {
        let mut m = HostMenus::new();
        top(&mut m, 5);
        assert!(m.fetch(5, "2", "File", 0.).is_some());
        assert_eq!(m.expire(5., 4., "Mac").len(), 1);
        assert!(m.fetch(5, "2", "File", 6.).is_none(), "the same popup keeps the no-answer line");
        m.reopen();
        assert!(m.fetch(5, "2", "File", 7.).is_some(), "a new popup asks again");
    }

    #[test]
    fn the_app_answering_again_refills_its_menus() {
        let mut m = HostMenus::new();
        m.receive(&json!({"version": 6, "app": "Finder", "stale": true, "note": "Finder isn’t responding.",
            "menus": [{"id": "2", "title": "File", "submenu": true}]}));
        assert!(m.fetch(6, "2", "File", 0.).is_none());
        assert!(matches!(m.content(6, "2", "File"), Some(Content::Rows(_))));
        m.receive(&json!({"version": 6, "app": "Finder", "menus": [{"id": "2", "title": "File", "submenu": true}]}));
        assert!(m.fetch(6, "2", "File", 1.).is_some());
    }

    #[test]
    fn titles_go_back_as_the_host_sent_them() {
        let mut m = HostMenus::new();
        let long = format!("  {}  ", "x".repeat(120));
        m.receive(&json!({"version": 8, "app": "Notes", "menus": [{"id": "1", "title": long, "submenu": true}]}));
        let row = m.top().unwrap().menus[0].clone();
        assert_eq!(row.title, "x".repeat(98), "two spaces and 98 x within the 100 kept, trimmed");
        assert_eq!(row.host_title, long);
        let f = m.fetch(8, "1", &row.host_title, 0.).unwrap();
        assert_eq!(f["title"], json!(long));
        m.receive(&json!({"answering": f["token"], "version": 8, "items": [{"id": "1.1", "title": "\tSave\u{7}"}]}));
        let Some(Content::Rows(rows)) = m.content(8, "1", &long).cloned() else { panic!() };
        assert_eq!(rows[0].title, "Save");
        let p = m.press(&rows[0]).unwrap().unwrap();
        assert_eq!(p["title"], json!("\tSave\u{7}"));
    }

    #[test]
    fn a_row_of_an_older_tree_is_not_pressed() {
        let mut m = HostMenus::new();
        top(&mut m, 7);
        let row = Row { kind: Kind::Item, id: Some("2.1".into()), title: "New".into(), host_title: "New".into(), enabled: true,
            mark: Mark::Off, key: None, version: 6 };
        assert_eq!(m.press(&row), Some(Err(CHANGED.into())));
        let row = Row { version: 7, ..row };
        assert!(matches!(m.press(&row), Some(Ok(_))));
    }

    #[test]
    fn a_new_tree_drops_the_old_and_old_rows_say_changed() {
        let mut m = HostMenus::new();
        top(&mut m, 1);
        m.fetch(1, "1", "Finder", 0.).unwrap();
        top(&mut m, 2);
        assert!(!m.waiting());
        assert_eq!(m.receive(&json!({"answering": 2, "version": 1, "items": []})), Received::Nothing);
        assert!(m.fetch(1, "1", "Finder", 0.).is_none());
        assert_eq!(m.content(1, "1", "Finder"), Some(&Content::Message(CHANGED.into())));
        // An answer of another version than asked.
        let t = m.fetch(2, "1", "Finder", 0.).unwrap()["token"].clone();
        m.receive(&json!({"answering": t, "version": 3, "items": []}));
        assert_eq!(m.content(2, "1", "Finder"), Some(&Content::Message(CHANGED.into())));
    }

    #[test]
    fn stale_shows_the_note_and_refuses_presses() {
        let mut m = HostMenus::new();
        m.receive(&json!({"version": 5, "app": "Pages", "stale": true, "menus": [{"id": "1", "title": "File"}]}));
        assert!(m.fetch(5, "1", "File", 0.).is_none());
        let Some(Content::Rows(rows)) = m.content(5, "1", "File") else { panic!() };
        assert_eq!(rows[0].title, "Pages isn’t responding.");
        let row = Row { kind: Kind::Item, id: Some("1.1".into()), title: "Open".into(), host_title: "Open".into(), enabled: true, mark: Mark::Off, key: None, version: 5 };
        assert_eq!(m.press(&row), Some(Err("Pages isn’t responding.".into())));
    }

    #[test]
    fn presses_and_refusals() {
        let mut m = HostMenus::new();
        top(&mut m, 7);
        let mut row = Row { kind: Kind::Item, id: Some("2.1".into()), title: "New".into(), host_title: "New".into(), enabled: false, mark: Mark::Off, key: None, version: 7 };
        assert_eq!(m.press(&row), None);
        row.enabled = true;
        let p = m.press(&row).unwrap().unwrap();
        assert_eq!(p, json!({"token": 2, "version": 7, "id": "2.1", "title": "New"}));
        assert_eq!(m.receive(&json!({"answering": 2, "pressed": true})), Received::Nothing);
        let p = m.press(&row).unwrap().unwrap();
        assert_eq!(
            m.receive(&json!({"answering": p["token"], "pressed": false, "note": "Open the menus again."})),
            Received::Refused("Open the menus again.".into())
        );
    }

    #[test]
    fn a_fetch_that_waits_too_long_says_so() {
        let mut m = HostMenus::new();
        top(&mut m, 1);
        m.fetch(1, "2", "File", 10.).unwrap();
        assert!(m.expire(12., 4., "Studio").is_empty());
        assert_eq!(m.expire(14., 4., "Studio"), [(1, "2".to_string(), "File".to_string())]);
        assert_eq!(
            m.content(1, "2", "File"),
            Some(&Content::Message("Studio didn’t answer. Open the menu again.".into()))
        );
    }

    #[test]
    fn empty_menus_and_shortcuts() {
        assert_eq!(rows(&[], false, None, 0, 1)[0].title, "No items");
        assert_eq!(pc_key("⌥⌘A", true), "Ctrl+Alt+A");
        assert_eq!(pc_key("⌥⌘A", false), "Win+Alt+A");
        assert_eq!(pc_key("⌃⇧B", true), "Win+Shift+B");
        assert_eq!(pc_key("⌘⌫", true), "Ctrl+Backspace");
        assert_eq!(pc_key("F5", true), "F5");
        assert_eq!(pc_key("Ctrl+S", true), "Ctrl+S");
    }
}
