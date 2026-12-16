//! The host's menus from the stream toolbar, as the phones and the Mac viewer show them: a button
//! after Source, named for the host's app, opens a popup of the app's top-level menus. Each menu
//! fills when it opens ("Loading…" until the host answers; every top-level menu is asked for as
//! the popup opens), shortcuts show right-aligned as this PC's keys type them, and choosing an
//! item presses it on the host. No button when the host sends no menus. The rules are
//! `crate::host_menus`.
use super::*;
use crate::host_menus::{Content, HostMenus, Kind, Mark, Received, Row};
use std::collections::HashMap;

/// The toolbar button.
pub(super) const HOST_MENUS: usize = 251;
/// Popup items: this base plus the row's index in `Menus::rows`.
const ROW_BASE: usize = 40000;
/// Rows one popup can choose: ids stay below 65000, under the 16 bits WM_COMMAND carries.
const ROW_LIMIT: usize = 25000;
/// Submenus asked for ahead when their menu fills.
const PREFETCH: usize = 8;
/// How long a fetch waits for the host.
const TIMEOUT: f64 = 4.;

/// What a popup submenu shows: a top-level menu or a row's submenu, with what it was shown as.
#[derive(Clone)]
struct Source {
    version: i64,
    id: String,
    title: String,
}

#[derive(Default)]
pub(super) struct Menus {
    pub(super) state: HostMenus,
    /// The button's title as last laid out.
    shown: Option<String>,
    /// The open popup's submenus, and the rows its items press.
    open: HashMap<isize, Source>,
    rows: Vec<Row>,
    /// Counts the popups: a MENU_DONE carries its popup's, so a late one can't close a newer popup.
    popup: isize,
    clock: Option<Instant>,
    /// TEST ONLY (`SILL_TEST_HOST_MENUS`): steps "<s> menus|menu TITLE|choose TOP/ITEM", after
    /// the first top level, and when the open test popup closes.
    test: Vec<(f64, String)>,
    test_since: Option<Instant>,
    test_close: Option<Instant>,
}

impl App {
    fn menus_now(&mut self) -> f64 {
        self.host_menus.clock.get_or_insert_with(Instant::now).elapsed().as_secs_f64()
    }
    /// Kind 24.
    pub(super) fn host_menus_event(&mut self, v: serde_json::Value) -> Result<()> {
        match self.host_menus.state.receive(&v) {
            Received::Top => {
                // A popup of an older tree would keep showing "Loading…" for menus the host no
                // longer answers: it closes, and opens again on the new one.
                let version = self.host_menus.state.top().map(|t| t.version);
                if self.host_menus.open.values().any(|s| Some(s.version) != version) {
                    unsafe {
                        let _ = EndMenu();
                    }
                }
                self.host_menus_button()?;
                if self.host_menus.test_since.is_none() {
                    self.host_menus.test_since = Some(Instant::now());
                    self.host_menus.test = test_steps();
                }
            }
            Received::Answered(version, id, title) => {
                let menus: Vec<isize> = self
                    .host_menus
                    .open
                    .iter()
                    .filter(|(_, s)| s.version == version && s.id == id && s.title == title)
                    .map(|(h, _)| *h)
                    .collect();
                for h in menus {
                    self.fill_host_menu(HMENU(h as *mut _));
                }
            }
            Received::Refused(note) => self.host_menu_refused(&note),
            Received::Nothing => {}
        }
        Ok(())
    }
    fn host_menu_refused(&mut self, note: &str) {
        tracing::info!("host menu item refused");
        unsafe {
            let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_ICONWARNING);
        }
        self.show_note(crate::clipboard::Note::menu_refused(note));
    }
    /// The connection ended or a new one starts: nothing of the last one's menus is kept.
    pub(super) fn host_menus_reset(&mut self) -> Result<()> {
        if !self.host_menus.open.is_empty() {
            unsafe {
                let _ = EndMenu();
            }
        }
        // The title shown stays until host_menus_button lays the toolbar out without it, and the
        // popups keep counting, so a late MENU_DONE of the last connection's popup is never a new one's.
        let shown = self.host_menus.shown.take();
        let popup = self.host_menus.popup;
        self.host_menus = Menus { shown, popup, ..Default::default() };
        self.host_menus_button()
    }
    /// The toolbar button's title, and its width (0 hides it), from the top level.
    pub(super) fn host_menus_button(&mut self) -> Result<()> {
        let title = self.host_menus.state.title();
        if title == self.host_menus.shown {
            return Ok(());
        }
        self.host_menus.shown = title.clone();
        if let Some(h) = self.toolbar_button(HOST_MENUS) {
            let label = format!("{} ▾", title.as_deref().unwrap_or("Menus"));
            unsafe {
                let _ = SetWindowTextW(h, PCWSTR(wide(&label).as_ptr()));
                let _ = InvalidateRect(Some(h), None, false);
            }
        }
        self.layout_toolbar(self.toolbar_visible)
    }
    /// The button's width in dips: its title's, at most 160; 0 without one.
    pub(super) fn host_menus_width(&self) -> i32 {
        let Some(title) = &self.host_menus.shown else { return 0 };
        (30 + 7 * title.chars().count() as i32).clamp(64, 160)
    }
    /// Every timer tick: fetches that waited too long settle, and the test steps run.
    pub(super) fn host_menus_tick(&mut self) {
        let now = self.menus_now();
        let host = self.host_name();
        for (version, id, title) in self.host_menus.state.expire(now, TIMEOUT, &host) {
            let open: Vec<isize> = self
                .host_menus
                .open
                .iter()
                .filter(|(_, s)| s.version == version && s.id == id && s.title == title)
                .map(|(h, _)| *h)
                .collect();
            for h in open {
                self.fill_host_menu(HMENU(h as *mut _));
            }
        }
        if self.host_menus.test_close.is_some_and(|at| Instant::now() >= at) {
            self.host_menus.test_close = None;
            unsafe {
                let _ = EndMenu();
            }
        }
        let Some(since) = self.host_menus.test_since else { return };
        let elapsed = since.elapsed().as_secs_f64();
        if self.menu_open || self.host_menus.test.first().is_none_or(|(at, _)| *at > elapsed) {
            return;
        }
        let (_, step) = self.host_menus.test.remove(0);
        self.host_menus_test(&step);
    }
    /// The toolbar button: the popup under it.
    pub(super) fn open_host_menus(&mut self) -> Result<()> {
        let Some(top) = self.host_menus.state.top().cloned() else { return Ok(()) };
        // No menus to show (the button is hidden): nothing opens.
        if self.host_menus.state.title().is_none() {
            return Ok(());
        }
        // One menu at a time: a click while one is open only closes it.
        if self.menu_open {
            return Ok(());
        }
        let Some(button) = self.toolbar_button(HOST_MENUS) else { return Ok(()) };
        let now = self.menus_now();
        self.host_menus.state.reopen();
        unsafe {
            let root = CreatePopupMenu()?;
            self.host_menus.open.clear();
            self.host_menus.rows.clear();
            if let Err(e) = self.build_host_menus(root, &top, now) {
                self.host_menus.open.clear();
                let _ = DestroyMenu(root);
                return Err(e);
            }
            let mut r = RECT::default();
            GetWindowRect(button, &mut r)?;
            self.popup_host_menu(root, POINT { x: r.left, y: r.bottom + self.theme.d(6.) });
        }
        Ok(())
    }
    /// The popup's top level: the host's note, then one submenu per enabled menu, each asked for now.
    unsafe fn build_host_menus(&mut self, root: HMENU, top: &crate::host_menus::Top, now: f64) -> Result<()> {
        unsafe {
            if let Some(note) = &top.note {
                AppendMenuW(root, MF_STRING | MF_GRAYED, 0, PCWSTR(wide(&menu_text(note)).as_ptr()))?;
                if !top.menus.is_empty() {
                    AppendMenuW(root, MF_SEPARATOR, 0, None)?;
                }
            }
            for row in &top.menus {
                let id = row.id.clone().unwrap_or_default();
                if row.enabled {
                    let sub = CreatePopupMenu()?;
                    let added = AppendMenuW(sub, MF_STRING | MF_GRAYED, 0, w!("Loading…")).and_then(|_| {
                        AppendMenuW(root, MF_POPUP, sub.0 as usize, PCWSTR(wide(&menu_text(&row.title)).as_ptr()))
                    });
                    if let Err(e) = added {
                        let _ = DestroyMenu(sub);
                        return Err(e.into());
                    }
                    self.host_menus.open.insert(
                        sub.0 as isize,
                        Source { version: row.version, id: id.clone(), title: row.host_title.clone() },
                    );
                    // Asked for now: the answers are back before the pointer reaches the menus.
                    if let Some(fetch) = self.host_menus.state.fetch(row.version, &id, &row.host_title, now) {
                        self.send(Command::Menu(sill_core::wire::kind::FETCH_MENU, fetch));
                    }
                } else {
                    AppendMenuW(root, MF_STRING | MF_GRAYED, 0, PCWSTR(wide(&menu_text(&row.title)).as_ptr()))?;
                }
            }
            if top.menus.is_empty() && top.note.is_none() {
                AppendMenuW(root, MF_STRING | MF_GRAYED, 0, w!("No Menus"))?;
            }
        }
        Ok(())
    }
    /// Shows a popup the host's menus fill as they open; the item chosen comes back as MENU_DONE.
    unsafe fn popup_host_menu(&mut self, root: HMENU, at: POINT) {
        self.release();
        self.menu_open = true;
        self.host_menus.popup += 1;
        let popup = self.host_menus.popup;
        let hwnd = self.hwnd;
        effects::defer(move || unsafe {
            let cleanup = PopupMenu(root);
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = SetForegroundWindow(hwnd);
                // Notifications on: WM_INITMENUPOPUP fills each submenu as it opens.
                let command = TrackPopupMenu(
                    cleanup.0,
                    TPM_RETURNCMD | TPM_LEFTALIGN | TPM_TOPALIGN,
                    at.x,
                    at.y,
                    Some(0),
                    hwnd,
                    None,
                )
                .0 as usize;
                let _ = PostMessageW(Some(hwnd), MENU_DONE, WPARAM(command), LPARAM(popup));
                let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            }
            drop(cleanup);
        });
    }
    /// The popup's menu loop ended (WM_EXITMENULOOP, before the popup is destroyed): no answer
    /// fills its menus after this, and a handle Windows gives out again is not taken for one.
    pub(super) fn host_menus_exit_loop(&mut self) {
        self.host_menus.open.clear();
    }
    /// A popup closed (MENU_DONE, with the host popup's number, or 0 for the window's other
    /// menus): false for a host popup that a newer one has replaced, whose choice is dropped.
    pub(super) fn host_menus_closed(&mut self, popup: isize) -> bool {
        if popup != 0 && popup != self.host_menus.popup {
            return false;
        }
        self.host_menus.open.clear();
        self.host_menus.test_close = None;
        true
    }
    /// WM_INITMENUPOPUP: one of the popup's submenus opens. True when it is one of the host's.
    pub(super) fn host_menu_opening(&mut self, menu: HMENU) -> bool {
        let Some(source) = self.host_menus.open.get(&(menu.0 as isize)).cloned() else { return false };
        let now = self.menus_now();
        if let Some(fetch) = self.host_menus.state.fetch(source.version, &source.id, &source.title, now) {
            self.send(Command::Menu(sill_core::wire::kind::FETCH_MENU, fetch));
        }
        self.fill_host_menu(menu);
        true
    }
    /// A submenu's items from what is known of it: "Loading…" until the host answers.
    fn fill_host_menu(&mut self, menu: HMENU) {
        let Some(source) = self.host_menus.open.get(&(menu.0 as isize)).cloned() else { return };
        let content = self.host_menus.state.content(source.version, &source.id, &source.title).cloned();
        let shortcuts = self.host.as_ref().is_none_or(|h| h.key_mode == KeyMode::MacShortcuts);
        unsafe {
            // Its own submenus, and theirs, go with it: DeleteMenu destroys them, and a handle Windows
            // gives out again must not keep their source.
            while GetMenuItemCount(Some(menu)) > 0 {
                let sub = GetSubMenu(menu, 0);
                if !sub.is_invalid() {
                    forget_submenus(&mut self.host_menus.open, sub);
                }
                if DeleteMenu(menu, 0, MF_BYPOSITION).is_err() {
                    break;
                }
            }
            match content {
                None => {
                    let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, w!("Loading…"));
                }
                Some(Content::Message(line)) => {
                    let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(wide(&menu_text(&line)).as_ptr()));
                }
                Some(Content::Rows(rows)) => {
                    let mut prefetched = 0;
                    for row in rows {
                        match row.kind {
                            Kind::Separator => {
                                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                            }
                            Kind::Note => {
                                let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(wide(&menu_text(&row.title)).as_ptr()));
                            }
                            Kind::Submenu => {
                                let flags = if row.enabled { MF_POPUP } else { MF_POPUP | MF_GRAYED };
                                let Ok(sub) = CreatePopupMenu() else { continue };
                                let _ = AppendMenuW(sub, MF_STRING | MF_GRAYED, 0, w!("Loading…"));
                                if AppendMenuW(menu, flags, sub.0 as usize, PCWSTR(wide(&menu_text(&row.title)).as_ptr())).is_err() {
                                    let _ = DestroyMenu(sub);
                                    continue;
                                }
                                let id = row.id.clone().unwrap_or_default();
                                self.host_menus.open.insert(
                                    sub.0 as isize,
                                    Source { version: row.version, id: id.clone(), title: row.host_title.clone() },
                                );
                                // Asked for now, one level ahead: an open popup doesn't grow when
                                // rows arrive in it, so the answer should be here before it opens.
                                if row.enabled && prefetched < PREFETCH {
                                    prefetched += 1;
                                    let now = self.menus_now();
                                    if let Some(fetch) = self.host_menus.state.fetch(row.version, &id, &row.host_title, now) {
                                        self.send(Command::Menu(sill_core::wire::kind::FETCH_MENU, fetch));
                                    }
                                }
                            }
                            Kind::Item => {
                                let index = self.host_menus.rows.len();
                                let mut label = menu_text(&row.title);
                                if let Some(key) = &row.key {
                                    label = format!("{label}\t{}", menu_text(&crate::host_menus::pc_key(key, shortcuts)));
                                }
                                let mut flags = MF_STRING;
                                // Command ids are 16 bits: past the last one, rows show but can't be chosen.
                                if !row.enabled || index >= ROW_LIMIT {
                                    flags |= MF_GRAYED;
                                }
                                if row.mark != Mark::Off {
                                    flags |= MF_CHECKED;
                                }
                                let command = if index < ROW_LIMIT { ROW_BASE + index } else { 0 };
                                let _ = AppendMenuW(menu, flags, command, PCWSTR(wide(&label).as_ptr()));
                                if row.mark == Mark::Mixed {
                                    // A dash-like bullet for "mixed", as a radio check draws it.
                                    let info = MENUITEMINFOW {
                                        cbSize: std::mem::size_of::<MENUITEMINFOW>() as u32,
                                        fMask: MIIM_FTYPE,
                                        fType: MFT_STRING | MFT_RADIOCHECK,
                                        ..Default::default()
                                    };
                                    let last = GetMenuItemCount(Some(menu)) - 1;
                                    let _ = SetMenuItemInfoW(menu, last.max(0) as u32, true, &info);
                                }
                                if index < ROW_LIMIT {
                                    self.host_menus.rows.push(row);
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    /// MENU_DONE with one of the popup's items: pressed on the host. True when it was one.
    pub(super) fn host_menu_chosen(&mut self, id: usize) -> bool {
        if !(ROW_BASE..ROW_BASE + ROW_LIMIT).contains(&id) {
            return false;
        }
        if let Some(row) = self.host_menus.rows.get(id - ROW_BASE).cloned() {
            self.press_host_menu(&row);
        }
        true
    }
    fn press_host_menu(&mut self, row: &Row) {
        match self.host_menus.state.press(row) {
            Some(Ok(press)) => self.send(Command::Menu(sill_core::wire::kind::PRESS_MENU_ITEM, press)),
            Some(Err(note)) => self.host_menu_refused(&note),
            None => {}
        }
    }
    /// TEST ONLY: one `SILL_TEST_HOST_MENUS` step.
    fn host_menus_test(&mut self, step: &str) {
        let (verb, arg) = step.split_once(' ').unwrap_or((step, ""));
        tracing::info!(step, "host menus test step");
        match verb {
            "menus" => {
                if let Err(e) = self.open_host_menus() {
                    tracing::warn!("host menus test: {e:#}");
                }
                self.host_menus_test_capture();
            }
            "menu" => {
                let Some(top) = self.host_menus.state.top().cloned() else { return };
                let Some(row) = top.menus.iter().find(|r| r.title == arg) else {
                    tracing::warn!("host menus test: no menu {arg}");
                    return;
                };
                let Some(button) = self.toolbar_button(HOST_MENUS) else { return };
                unsafe {
                    let Ok(sub) = CreatePopupMenu() else { return };
                    self.host_menus.open.clear();
                    self.host_menus.rows.clear();
                    self.host_menus.open.insert(
                        sub.0 as isize,
                        Source { version: row.version, id: row.id.clone().unwrap_or_default(), title: row.host_title.clone() },
                    );
                    self.host_menu_opening(sub);
                    let mut r = RECT::default();
                    let _ = GetWindowRect(button, &mut r);
                    self.popup_host_menu(sub, POINT { x: r.left, y: r.bottom + self.theme.d(6.) });
                }
                self.host_menus_test_capture();
            }
            "choose" => {
                let Some((menu, item)) = arg.split_once('/') else { return };
                let Some(top) = self.host_menus.state.top().cloned() else { return };
                let Some(m) = top.menus.iter().find(|r| r.title == menu) else {
                    tracing::warn!("host menus test: no menu {menu}");
                    return;
                };
                let id = m.id.clone().unwrap_or_default();
                let Some(Content::Rows(rows)) = self.host_menus.state.content(m.version, &id, &m.host_title).cloned() else {
                    tracing::warn!("host menus test: {menu} not fetched yet");
                    return;
                };
                match rows.iter().find(|r| r.title == item) {
                    Some(row) => {
                        tracing::info!(id = row.id.as_deref().unwrap_or(""), "host menus test: choose");
                        self.press_host_menu(row);
                    }
                    None => tracing::warn!("host menus test: no item {item}"),
                }
            }
            _ => tracing::warn!(step, "host menus test: unknown step"),
        }
    }
    /// TEST ONLY: the popup closes after 5 s; the window's rectangle is logged for a capture of it
    /// and the popup (screen pixels).
    fn host_menus_test_capture(&mut self) {
        self.host_menus.test_close = Some(Instant::now() + Duration::from_secs(5));
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.hwnd, &mut r);
        }
        tracing::info!(left = r.left, top = r.top, right = r.right, bottom = r.bottom, "host menus shown");
    }
}

/// A host's title in a Windows menu: `&` would underline the next letter.
fn menu_text(s: &str) -> String {
    s.replace('&', "&&")
}

/// `menu` and every submenu under it, out of the open menus' sources.
fn forget_submenus(open: &mut HashMap<isize, Source>, menu: HMENU) {
    open.remove(&(menu.0 as isize));
    let count = unsafe { GetMenuItemCount(Some(menu)) };
    for index in 0..count.max(0) {
        let sub = unsafe { GetSubMenu(menu, index) };
        if !sub.is_invalid() {
            forget_submenus(open, sub);
        }
    }
}

/// TEST ONLY: `SILL_TEST_HOST_MENUS='6 menus; 12 menu File; 18 choose View/as List'`, seconds
/// after the first top level.
fn test_steps() -> Vec<(f64, String)> {
    let Ok(spec) = std::env::var("SILL_TEST_HOST_MENUS") else { return vec![] };
    let mut steps: Vec<(f64, String)> = spec
        .split(';')
        .filter_map(|s| {
            let (at, step) = s.trim().split_once(' ')?;
            Some((at.parse().ok()?, step.trim().to_string()))
        })
        .collect();
    steps.sort_by(|a, b| a.0.total_cmp(&b.0));
    steps
}
