//! Settings: a small window with its own pane, one card per setting, and
//! changes that apply at once. The host builds the pages and owns every value;
//! this module only draws them and reports changes.
use super::ui::{self, Theme};
use crate::design::ease_out;
use anyhow::Result;
use std::cell::RefCell;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::WM_MOUSELEAVE, HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};

pub enum Row {
    Toggle {
        title: &'static str,
        caption: String,
        value: bool,
        enabled: bool,
        /// Asked first, with OK and Cancel, before it turns on; `None` turns at once.
        confirm: Option<String>,
        change: Box<dyn Fn(bool) -> Result<()>>,
    },
    Choice {
        title: &'static str,
        caption: String,
        options: Vec<&'static str>,
        selected: usize,
        change: Box<dyn Fn(usize) -> Result<()>>,
    },
    /// A fact about this PC, with a green check or an amber warning.
    Status {
        title: &'static str,
        caption: String,
        ok: bool,
    },
    Action {
        title: &'static str,
        caption: String,
        button: &'static str,
        /// Asked first, with OK and Cancel; `None` runs at once.
        confirm: Option<String>,
        run: Box<dyn Fn() -> Result<()>>,
    },
    /// A folder, shown as a chip, with Change… and Open on a second line.
    Folder {
        title: &'static str,
        caption: String,
        path: std::path::PathBuf,
        /// The chip's words: a friendly name for a well-known folder, else the path.
        label: String,
        /// The toggle row this folder belongs to; while it is off, so is this row.
        needs: Option<usize>,
        /// A folder chosen in the picker: checks and keeps it, and returns its label.
        choose: Box<dyn Fn(&std::path::Path) -> Result<String>>,
    },
    /// One paired device: its name (a green dot while it is connected), a caption, Disconnect while connected, and
    /// a More menu with Rename… (in place), Disconnect and Remove… (asked first).
    Device {
        name: String,
        caption: String,
        connected: bool,
        rename: Box<dyn Fn(&str) -> Result<()>>,
        disconnect: Box<dyn Fn() -> Result<()>>,
        remove: Box<dyn Fn() -> Result<()>>,
    },
    /// A short text this PC keeps (a port, an address name), shown in a box with Change…. Change… opens a field over
    /// the box: Return saves (unless `check` blocks it), Esc or leaving the field puts the value back.
    Field {
        title: &'static str,
        caption: String,
        value: String,
        /// Shown in the empty box, and in the field while nothing is typed.
        placeholder: &'static str,
        /// The box's width in px at 100 %.
        width: f64,
        limit: usize,
        /// What is wrong with the typed text: (message, blocks saving); `None` when it is fine.
        check: Box<dyn Fn(&str) -> Option<(String, bool)>>,
        save: Box<dyn Fn(&str) -> Result<()>>,
    },
}
/// What a row is across a reload: its kind and its title (a device's name).
fn row_key(row: &Row) -> (std::mem::Discriminant<Row>, String) {
    let title = match row {
        Row::Toggle { title, .. }
        | Row::Choice { title, .. }
        | Row::Status { title, .. }
        | Row::Action { title, .. }
        | Row::Folder { title, .. }
        | Row::Field { title, .. } => (*title).to_string(),
        Row::Device { name, .. } => name.clone(),
    };
    (std::mem::discriminant(row), title)
}
/// A page's rows again, from the host's state now (`None`: this page does not change by itself).
pub type Refresh = Box<dyn Fn(usize) -> Option<Vec<Row>>>;
pub struct Page {
    pub title: &'static str,
    pub glyph: &'static str,
    pub rows: Vec<Row>,
}

const WIDTH: f64 = 780.;
const HEIGHT: f64 = 560.;
const PANE: f64 = 220.;
const ROW: f64 = 76.;
/// A folder row: the title and caption, then the chip and its buttons.
const TALL: f64 = 124.;
const CHANGE: f64 = 96.;
const OPEN: f64 = 72.;
/// A device row's segments: Rename… (0), Disconnect (1) and Remove… (2) run; More (3) opens a menu of all three.
/// The row shows Disconnect while the device is connected, then More, as Windows' own device cards do.
const DEVICE_BUTTONS: [(usize, &str, f64); 2] = [(1, "Disconnect", 100.), (MORE, "\u{e712}", 40.)];
const MORE: usize = 3;
const GAP: f64 = 8.;
/// The rename field's control id.
const RENAME: i32 = 401;
/// A text row's field: leaving it puts the value back.
const FIELD: i32 = 402;

struct Window {
    hwnd: HWND,
    theme: Theme,
    pages: Vec<Page>,
    page: usize,
    /// Keyboard focus: pane items first, then the current page's rows.
    focus: Option<usize>,
    hover: Option<usize>,
    /// The hovered button of a row with more than one (a folder's Change… or Open).
    hover_segment: Option<(usize, usize)>,
    /// The focused folder row's button for the keyboard: 0 Change…, 1 Open (Left and Right move it).
    key_segment: usize,
    tracking: bool,
    /// Animated values: pane bar top, page reveal, and per-row control position.
    bar: f64,
    reveal: f64,
    knobs: Vec<f64>,
    error: Option<(usize, String)>,
    /// The device row being renamed, and its field.
    editing: Option<(usize, HWND)>,
    refresh: Option<Refresh>,
    /// Timer ticks (25 ms) since the page last refreshed.
    since_refresh: u32,
    /// How far the page's rows are scrolled up, in pixels.
    scroll: i32,
}

thread_local! {
    static WINDOW: RefCell<Option<Window>> = const { RefCell::new(None) };
}
fn with<T>(f: impl FnOnce(&mut Window) -> T) -> Option<T> {
    WINDOW.with(|w| {
        w.try_borrow_mut()
            .ok()
            .and_then(|mut w| w.as_mut().map(f))
    })
}

/// Shows Settings and returns when it closes. An open one comes forward instead.
pub fn show(pages: Vec<Page>, start: usize) -> Result<()> {
    show_live(pages, start, None)
}

/// As `show`, with the current page's rows rebuilt by `refresh` about once a second and after each device action, so
/// a device connecting or leaving shows at once.
pub fn show_live(pages: Vec<Page>, start: usize, refresh: Option<Refresh>) -> Result<()> {
    unsafe {
        if let Ok(existing) = FindWindowW(w!("PalmdeskSettings"), PCWSTR::null())
            && !existing.is_invalid()
        {
            let _ = ShowWindow(existing, SW_RESTORE);
            let _ = SetForegroundWindow(existing);
            return Ok(());
        }
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: instance.into(),
            lpszClassName: w!("PalmdeskSettings"),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: LoadIconW(Some(instance.into()), PCWSTR(1 as *const u16))
                .or_else(|_| LoadIconW(None, IDI_APPLICATION))?,
            ..Default::default()
        });
        let dpi = windows::Win32::UI::HiDpi::GetDpiForSystem().max(96);
        let theme = Theme::new(ui::system_dark(), dpi);
        let style = WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX;
        let mut frame = ui::rect(0, 0, theme.d(WIDTH), theme.d(HEIGHT));
        let _ = AdjustWindowRectEx(&mut frame, style, false, WINDOW_EX_STYLE(0));
        let (w, h) = (frame.right - frame.left, frame.bottom - frame.top);
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("PalmdeskSettings"),
            w!("Palmdesk Settings"),
            style,
            work.left + (work.right - work.left - w) / 2,
            work.top + (work.bottom - work.top - h) / 2,
            w,
            h,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        ui::chrome(hwnd, theme.dark);
        super::effects::flush();
        let page = start.min(pages.len().saturating_sub(1));
        let mut window = Window {
            hwnd,
            theme,
            pages,
            page,
            focus: None,
            hover: None,
            hover_segment: None,
            key_segment: 0,
            tracking: false,
            bar: -1.,
            reveal: 1.,
            knobs: vec![],
            error: None,
            editing: None,
            refresh,
            since_refresh: 0,
            scroll: 0,
        };
        window.knobs = window.goals();
        WINDOW.with(|w| *w.borrow_mut() = Some(window));
        SetTimer(Some(hwnd), 1, 25, None);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            // The rename field: Return saves, Esc puts the name back.
            if msg.message == WM_KEYDOWN
                && matches!(VIRTUAL_KEY(msg.wParam.0 as u16), VK_RETURN | VK_ESCAPE)
                && with(|s| s.editing.is_some_and(|(_, edit)| edit == msg.hwnd)) == Some(true)
            {
                let save = VIRTUAL_KEY(msg.wParam.0 as u16) == VK_RETURN;
                with(|s| s.finish_rename(save));
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        WINDOW.with(|w| w.borrow_mut().take());
    }
    Ok(())
}

impl Window {
    fn d(&self, n: f64) -> i32 {
        self.theme.d(n)
    }
    fn rows(&self) -> &[Row] {
        &self.pages[self.page].rows
    }
    /// Where each row's control rests: 0/1 for a toggle, the index for a choice.
    fn goals(&self) -> Vec<f64> {
        self.rows()
            .iter()
            .map(|row| match row {
                Row::Toggle { value, .. } => f64::from(u8::from(*value)),
                Row::Choice { selected, .. } => *selected as f64,
                _ => 0.,
            })
            .collect()
    }
    fn item(&self, i: usize) -> RECT {
        let d = |n| self.d(n);
        ui::rect(d(10.), d(72.) + i as i32 * d(44.), d(PANE - 20.), d(40.))
    }
    /// A device row's buttons, right to left from its control's left edge: (segment, rect, label).
    fn device_buttons(&self, i: usize) -> Vec<(usize, RECT, &'static str)> {
        let Row::Device { connected, .. } = &self.rows()[i] else { return vec![] };
        let c = self.control(i);
        let mut x = c.left;
        let mut out = vec![];
        for (k, label, width) in DEVICE_BUTTONS {
            if k == 1 && !connected {
                continue;
            }
            out.push((k, ui::rect(x, c.top, self.d(width), c.bottom - c.top), label));
            x += self.d(width + GAP);
        }
        out
    }
    fn height(row: &Row) -> f64 {
        if matches!(row, Row::Folder { .. }) { TALL } else { ROW }
    }
    fn card(&self, i: usize) -> RECT {
        let d = |n| self.d(n);
        let left = d(PANE + 32.);
        let top: f64 = self.rows()[..i].iter().map(|r| Self::height(r) + 8.).sum();
        ui::rect(
            left,
            d(88. + top) - self.scroll,
            d(WIDTH) - left - d(32.),
            d(Self::height(&self.rows()[i])),
        )
    }
    /// The top of the rows' area: rows scroll under the page title, never over it.
    fn rows_top(&self) -> i32 {
        self.d(80.)
    }
    /// The farthest the rows scroll: the last card's bottom, with a margin, at the window's bottom.
    fn max_scroll(&self) -> i32 {
        let content: f64 = self.rows().iter().map(|r| Self::height(r) + 8.).sum();
        (self.d(88. + content + 16.) - self.d(HEIGHT)).max(0)
    }
    fn scroll_to(&mut self, scroll: i32) {
        let next = scroll.clamp(0, self.max_scroll());
        if next != self.scroll {
            self.finish_rename(true);
            self.scroll = next;
            self.invalidate();
        }
    }
    /// Scrolls just enough that row `i` shows whole.
    fn reveal_row(&mut self, i: usize) {
        let card = self.card(i);
        let (top, bottom) = (self.rows_top() + self.d(8.), self.d(HEIGHT) - self.d(16.));
        if card.top < top {
            self.scroll_to(self.scroll - (top - card.top));
        } else if card.bottom > bottom {
            self.scroll_to(self.scroll + (card.bottom - bottom));
        }
    }
    /// Whether a row takes clicks: a disabled toggle, or a folder whose toggle is off, does not.
    fn live(&self, i: usize) -> bool {
        match &self.rows()[i] {
            Row::Toggle { enabled, .. } => *enabled,
            Row::Folder { needs: Some(t), .. } => {
                matches!(self.rows().get(*t), Some(Row::Toggle { value: true, enabled: true, .. }))
            }
            _ => true,
        }
    }
    /// A text row's box, and its Change… button: (box, button).
    fn field_parts(&self, i: usize) -> (RECT, RECT) {
        let c = self.control(i);
        let button = ui::rect(c.right - self.d(CHANGE), c.top, self.d(CHANGE), c.bottom - c.top);
        (ui::rect(c.left, c.top, button.left - self.d(GAP) - c.left, c.bottom - c.top), button)
    }
    /// A folder row's chip, left of its buttons on the second line.
    fn chip(&self, i: usize) -> RECT {
        let d = |n| self.d(n);
        let (card, c) = (self.card(i), self.control(i));
        ui::rect(card.left + d(20.), c.top, c.left - d(10.) - card.left - d(20.), c.bottom - c.top)
    }
    /// The interactive part of a row's card, right-aligned.
    fn control(&self, i: usize) -> RECT {
        let d = |n| self.d(n);
        let card = self.card(i);
        let (w, h) = match &self.rows()[i] {
            Row::Toggle { .. } => (d(44.), d(22.)),
            Row::Choice { options, .. } => (d(76.) * options.len() as i32, d(32.)),
            Row::Action { .. } => (d(150.), d(32.)),
            Row::Status { .. } => (d(24.), d(24.)),
            Row::Field { width, .. } => (d(*width) + d(GAP) + d(CHANGE), d(32.)),
            Row::Device { connected, .. } => {
                let shown = DEVICE_BUTTONS.iter().filter(|(k, _, _)| *k != 1 || *connected);
                let (sum, n) = shown.fold((0., 0.), |(sum, n), (_, _, w)| (sum + w, n + 1.));
                (d(sum + GAP * (n - 1.)), d(32.))
            }
            Row::Folder { .. } => {
                let w = d(CHANGE) + d(8.) + d(OPEN);
                return ui::rect(card.right - d(20.) - w, card.top + d(72.), w, d(32.));
            }
        };
        ui::rect(
            card.right - d(20.) - w,
            card.top + (card.bottom - card.top - h) / 2,
            w,
            h,
        )
    }
    /// Pane items are 0..pages, rows follow.
    fn hit(&self, x: i32, y: i32) -> Option<(usize, Option<usize>)> {
        let inside = |r: RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if let Some(i) = (0..self.pages.len()).find(|i| inside(self.item(*i))) {
            return Some((i, None));
        }
        if y < self.rows_top() {
            return None;
        }
        (0..self.rows().len())
            .find(|i| inside(self.control(*i)) && self.live(*i))
            .and_then(|i| {
                let c = self.control(i);
                let segment = match &self.rows()[i] {
                    Row::Choice { options, .. } => {
                        let each = (c.right - c.left) / options.len().max(1) as i32;
                        Some(((x - c.left) / each.max(1)) as usize)
                    }
                    // Change…, the gap, then Open.
                    Row::Folder { .. } => match x - c.left {
                        x if x < self.d(CHANGE) => Some(0),
                        x if x >= self.d(CHANGE + 8.) => Some(1),
                        _ => return None,
                    },
                    Row::Device { .. } => {
                        Some(self.device_buttons(i).into_iter().find(|(_, b, _)| inside(*b)).map(|(k, _, _)| k)?)
                    }
                    _ => None,
                };
                Some((self.pages.len() + i, segment))
            })
    }
    fn invalidate(&self) {
        unsafe {
            let _ = InvalidateRect(Some(self.hwnd), None, false);
        }
    }
    fn show_page(&mut self, page: usize) {
        if page == self.page || page >= self.pages.len() {
            return;
        }
        self.finish_rename(false);
        self.page = page;
        self.error = None;
        self.scroll = 0;
        self.knobs = self.goals();
        self.reveal = if ui::animations() { 0. } else { 1. };
        self.invalidate();
    }
    /// Activates a focus target: a pane item, or a row (with a choice segment).
    fn activate(&mut self, target: usize, segment: Option<usize>) {
        let pages = self.pages.len();
        if target < pages {
            self.show_page(target);
            return;
        }
        let i = target - pages;
        if !self.live(i) {
            return;
        }
        let device = matches!(self.rows()[i], Row::Device { .. });
        // More asks which; the device's focused button is the one Enter presses.
        let segment = if device { segment.map(|_| self.device_segment(i, segment)) } else { segment };
        let segment = if device && segment == Some(MORE) {
            match self.device_menu(i) {
                Some(picked) => Some(picked),
                None => return,
            }
        } else {
            segment
        };
        // Rename… puts a field over the name, Change… one over a text row's box; nothing runs until it is saved.
        if device && segment.unwrap_or(0) == 0 || matches!(self.rows()[i], Row::Field { .. }) {
            self.start_rename(i);
            return;
        }
        let hwnd = self.hwnd;
        let page = self.page;
        let result = match &mut self.pages[page].rows[i] {
            Row::Toggle {
                value,
                enabled,
                confirm,
                change,
                ..
            } if *enabled => {
                let next = !*value;
                let go = !next || confirm.as_ref().is_none_or(|text| unsafe {
                    let text = super::wide(text);
                    MessageBoxW(
                        Some(hwnd),
                        PCWSTR(text.as_ptr()),
                        w!("Palmdesk Settings"),
                        MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2,
                    ) == IDOK
                });
                if go { change(next).map(|_| *value = next) } else { Ok(()) }
            }
            Row::Choice {
                selected,
                options,
                change,
                ..
            } => {
                let next = segment.unwrap_or((*selected + 1) % options.len().max(1));
                if next == *selected || next >= options.len() {
                    Ok(())
                } else {
                    change(next).map(|_| *selected = next)
                }
            }
            Row::Action { confirm, run, .. } => {
                let go = confirm.as_ref().is_none_or(|text| unsafe {
                    let text = super::wide(text);
                    MessageBoxW(
                        Some(hwnd),
                        PCWSTR(text.as_ptr()),
                        w!("Palmdesk Settings"),
                        MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2,
                    ) == IDOK
                });
                if go { run() } else { Ok(()) }
            }
            Row::Folder { path, label, choose, .. } => {
                if segment == Some(1) {
                    open_folder(path)
                } else if let Some(chosen) = pick_folder(hwnd, path) {
                    choose(&chosen).map(|named| {
                        *path = chosen;
                        *label = named;
                    })
                } else {
                    Ok(())
                }
            }
            Row::Device { name, disconnect, remove, .. } => match segment.unwrap_or(0) {
                0 => Ok(()),
                1 => disconnect(),
                _ => {
                    let text = super::wide(&format!(
                        "Remove {name}? It is disconnected if it is connected, and must pair again to connect."
                    ));
                    let go = unsafe {
                        MessageBoxW(
                            Some(hwnd),
                            PCWSTR(text.as_ptr()),
                            w!("Palmdesk Settings"),
                            MB_OKCANCEL | MB_ICONWARNING | MB_DEFBUTTON2,
                        ) == IDOK
                    };
                    if go { remove() } else { Ok(()) }
                }
            },
            _ => Ok(()),
        };
        self.error = result.err().map(|e| (i, format!("{e:#}")));
        // A page that follows the host shows what a change brought at once: a device gone, or rows a toggle opens.
        if self.error.is_none() {
            self.reload();
        }
        if !ui::animations() {
            self.knobs = self.goals();
        }
        self.invalidate();
    }
    /// The device button a segment means: itself when the row shows it, else the row's first button.
    fn device_segment(&self, i: usize, segment: Option<usize>) -> usize {
        let shown: Vec<usize> = self.device_buttons(i).into_iter().map(|(k, _, _)| k).collect();
        segment.filter(|k| shown.contains(k)).unwrap_or(shown.first().copied().unwrap_or(MORE))
    }
    /// More's menu, under its button: Rename…, Disconnect while connected, and Remove…. The segment picked, if any.
    fn device_menu(&self, i: usize) -> Option<usize> {
        let Row::Device { connected, .. } = &self.rows()[i] else { return None };
        let (_, button, _) = self.device_buttons(i).into_iter().find(|(k, _, _)| *k == MORE)?;
        unsafe {
            let menu = CreatePopupMenu().ok()?;
            let _ = AppendMenuW(menu, MF_STRING, 1, w!("Rename\u{2026}"));
            if *connected {
                let _ = AppendMenuW(menu, MF_STRING, 2, w!("Disconnect"));
            }
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, 3, w!("Remove\u{2026}"));
            let mut at = POINT { x: button.right, y: button.bottom + self.d(4.) };
            let _ = ClientToScreen(self.hwnd, &mut at);
            let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTALIGN, at.x, at.y, Some(0), self.hwnd, None).0;
            let _ = DestroyMenu(menu);
            (1..=3).contains(&picked).then(|| picked as usize - 1)
        }
    }
    /// Rebuilds the current page's rows from the host (a device connected, left, was renamed or removed); kept while
    /// a name is being typed.
    fn reload(&mut self) {
        self.since_refresh = 0;
        if self.editing.is_some() {
            return;
        }
        let Some(rows) = self.refresh.as_ref().and_then(|r| r(self.page)) else { return };
        let count = rows.len();
        let old_keys: Vec<_> = self.rows().iter().map(row_key).collect();
        self.pages[self.page].rows = rows;
        if let Some((r, _)) = &self.error
            && *r >= count
        {
            self.error = None;
        }
        let pages = self.pages.len();
        if self.focus.is_some_and(|f| f >= pages + count) {
            self.focus = None;
        }
        // A control that was already there (same kind, same title) keeps sliding from where it was, wherever rows
        // opened or closed above it; new ones start in place.
        let goals = self.goals();
        let old = std::mem::take(&mut self.knobs);
        self.knobs = goals
            .iter()
            .enumerate()
            .map(|(i, g)| {
                let key = row_key(&self.rows()[i]);
                old_keys.iter().position(|k| *k == key).and_then(|j| old.get(j).copied()).unwrap_or(*g)
            })
            .collect();
        self.scroll = self.scroll.min(self.max_scroll());
        self.invalidate();
    }
    /// Rename… : a field over the device's name, its text selected. Change… : one over a text row's box.
    fn start_rename(&mut self, i: usize) {
        self.finish_rename(false);
        let card = self.card(i);
        let d = |n| self.d(n);
        let (r, text, limit, id, placeholder) = match &self.rows()[i] {
            Row::Device { name, .. } => (
                ui::rect(card.left + d(34.), card.top + d(12.), self.control(i).left - card.left - d(54.), d(28.)),
                name.clone(),
                64,
                RENAME,
                "",
            ),
            Row::Field { value, limit, placeholder, .. } => {
                let (field, _) = self.field_parts(i);
                let r = ui::rect(field.left, field.top + d(2.), field.right - field.left, field.bottom - field.top - d(4.));
                (r, value.clone(), *limit, FIELD, *placeholder)
            }
            _ => return,
        };
        let text = super::wide(&text);
        unsafe {
            let Ok(edit) = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                PCWSTR(text.as_ptr()),
                WS_CHILD | WS_VISIBLE | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                Some(self.hwnd),
                Some(HMENU(id as usize as *mut _)),
                None,
                None,
            ) else {
                return;
            };
            SendMessageW(edit, WM_SETFONT, Some(WPARAM(self.theme.body.0 as usize)), Some(LPARAM(1)));
            SendMessageW(edit, 0x00C5 /* EM_SETLIMITTEXT */, Some(WPARAM(limit)), Some(LPARAM(0)));
            if !placeholder.is_empty() {
                let cue = super::wide(placeholder);
                SendMessageW(edit, 0x1501 /* EM_SETCUEBANNER */, Some(WPARAM(1)), Some(LPARAM(cue.as_ptr() as isize)));
            }
            SendMessageW(edit, 0x00B1 /* EM_SETSEL */, Some(WPARAM(0)), Some(LPARAM(-1)));
            let _ = SetFocus(Some(edit));
            self.editing = Some((i, edit));
        }
        self.invalidate();
    }
    /// Ends a rename: `save` keeps what was typed (Return, or the field losing focus), else the name stays.
    fn finish_rename(&mut self, save: bool) {
        let Some((i, edit)) = self.editing.take() else { return };
        let typed = unsafe {
            let mut buffer = [0u16; 300];
            let n = GetWindowTextW(edit, &mut buffer);
            String::from_utf16_lossy(&buffer[..n.max(0) as usize])
        };
        unsafe {
            let _ = DestroyWindow(edit);
            let _ = SetFocus(Some(self.hwnd));
        }
        match self.pages[self.page].rows.get(i) {
            Some(Row::Device { name, rename, .. }) if save && typed.trim() != name => {
                self.error = rename(typed.trim()).err().map(|e| (i, format!("{e:#}")));
            }
            Some(Row::Field { value, check, save: keep, .. }) if save => {
                let typed = typed.trim();
                self.error = match check(typed) {
                    Some((problem, true)) => Some((i, problem)),
                    warning if typed != value => match keep(typed) {
                        Ok(()) => warning.map(|(w, _)| (i, w)),
                        Err(e) => Some((i, format!("{e:#}"))),
                    },
                    _ => None,
                };
            }
            _ => {}
        }
        self.reload();
        self.invalidate();
    }
    fn key(&mut self, key: VIRTUAL_KEY) -> bool {
        let count = self.pages.len() + self.rows().len();
        let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
        match key {
            VK_TAB if ctrl => {
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0;
                let pages = self.pages.len();
                self.show_page(if shift { (self.page + pages - 1) % pages } else { (self.page + 1) % pages });
            }
            VK_TAB | VK_DOWN => {
                self.key_segment = 0;
                let shift = unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0 && key == VK_TAB;
                self.focus = Some(match (self.focus, shift) {
                    (None, false) => self.page,
                    (None, true) => count - 1,
                    (Some(f), false) => (f + 1) % count,
                    (Some(f), true) => (f + count - 1) % count,
                });
            }
            VK_UP => {
                self.key_segment = 0;
                self.focus = Some(self.focus.map_or(count - 1, |f| (f + count - 1) % count));
            }
            VK_SPACE | VK_RETURN => {
                if let Some(f) = self.focus {
                    let pages = self.pages.len();
                    let segments = f >= pages && matches!(self.rows()[f - pages], Row::Folder { .. } | Row::Device { .. });
                    self.activate(f, segments.then_some(self.key_segment));
                }
            }
            VK_LEFT | VK_RIGHT => {
                let pages = self.pages.len();
                if let Some(f) = self.focus.filter(|f| *f >= pages)
                    && matches!(self.rows()[f - pages], Row::Folder { .. })
                {
                    self.key_segment = usize::from(key == VK_RIGHT);
                } else if let Some(f) = self.focus.filter(|f| *f >= pages)
                    && matches!(self.rows()[f - pages], Row::Device { .. })
                {
                    // Left and Right move between the row's buttons.
                    let shown: Vec<usize> = self.device_buttons(f - pages).iter().map(|(k, _, _)| *k).collect();
                    let at = shown.iter().position(|k| *k == self.key_segment).unwrap_or(0);
                    let next = if key == VK_RIGHT { (at + 1).min(shown.len() - 1) } else { at.saturating_sub(1) };
                    self.key_segment = shown[next];
                } else if let Some(f) = self.focus.filter(|f| *f >= pages)
                    && let Row::Choice { selected, options, .. } = &self.rows()[f - pages]
                {
                    let next = if key == VK_LEFT {
                        selected.saturating_sub(1)
                    } else {
                        (selected + 1).min(options.len() - 1)
                    };
                    self.activate(f, Some(next));
                }
            }
            VK_ESCAPE => unsafe {
                let _ = DestroyWindow(self.hwnd);
            },
            _ => return false,
        }
        if let Some(f) = self.focus.filter(|f| *f >= self.pages.len()) {
            self.reveal_row(f - self.pages.len());
        }
        self.invalidate();
        true
    }
    fn tick(&mut self) {
        self.since_refresh += 1;
        if self.since_refresh >= 40 {
            self.reload();
        }
        let animate = ui::animations();
        let step = |old: f64, goal: f64, rate: f64| {
            let next = if animate { old + (goal - old) * rate } else { goal };
            if (next - goal).abs() < 0.01 { goal } else { next }
        };
        let item = self.item(self.page);
        let goal = (item.top + (item.bottom - item.top - self.d(16.)) / 2) as f64;
        let mut moved = false;
        let bar = if self.bar < 0. { goal } else { step(self.bar, goal, 0.35) };
        moved |= bar != self.bar;
        self.bar = bar;
        if self.reveal < 1. {
            self.reveal = (self.reveal + 0.125).min(1.);
            moved = true;
        }
        let goals = self.goals();
        self.knobs.resize(goals.len(), 0.);
        for (k, g) in self.knobs.iter_mut().zip(goals) {
            let next = step(*k, g, 0.35);
            moved |= next != *k;
            *k = next;
        }
        if moved {
            self.invalidate();
        }
    }
    fn paint(&self, dc: HDC) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| self.d(n);
        let (w, h) = (d(WIDTH), d(HEIGHT));
        ui::fill(dc, ui::rect(0, 0, w, h), p.bg);
        // Pane.
        let pane = ui::mix(p.bg, p.accent, if t.dark { 0.06 } else { 0.05 });
        ui::fill(dc, ui::rect(0, 0, d(PANE), h), pane);
        ui::fill(dc, ui::rect(d(PANE) - d(1.), 0, d(1.), h), p.stroke);
        t.text(
            dc,
            "Settings",
            ui::rect(d(22.), d(22.), d(PANE - 40.), d(30.)),
            20.,
            700,
            p.text,
            DT_SINGLELINE | DT_VCENTER,
        );
        for (i, page) in self.pages.iter().enumerate() {
            let r = self.item(i);
            let selected = i == self.page;
            let hot = self.hover == Some(i) || self.focus == Some(i);
            if selected || hot {
                let fill = if selected {
                    ui::mix(pane, p.accent, 0.18)
                } else {
                    ui::mix(pane, p.text, 0.07)
                };
                ui::rounded(dc, r, d(6.), 0, fill, fill);
            }
            if self.focus == Some(i) {
                ui::rounded(dc, r, d(6.), d(1.), ui::mix(pane, p.accent, 0.18 * f64::from(u8::from(selected))), p.accent);
            }
            let tone = if selected { p.hue(i) } else { ui::mix(pane, p.text, 0.82) };
            t.icon(dc, page.glyph, ui::rect(r.left + d(10.), r.top, d(24.), d(40.)), 16., tone);
            t.text(
                dc,
                page.title,
                ui::rect(r.left + d(44.), r.top, r.right - r.left - d(52.), d(40.)),
                14.,
                if selected { 600 } else { 400 },
                if selected { p.text } else { ui::mix(pane, p.text, 0.82) },
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        }
        if self.bar >= 0. {
            let bar = ui::rect(d(10.), self.bar as i32, d(3.), d(16.));
            ui::rounded(dc, bar, d(2.), 0, p.accent, p.accent);
        }
        // Page: the title, then one card per row, rising in.
        let reveal = ease_out(self.reveal);
        let rise = ((1. - reveal) * d(10.) as f64) as i32;
        let fade = |c| ui::mix(p.bg, c, reveal);
        // Each page has its own colour: a tile beside the title, and its pane glyph.
        let hue = p.hue(self.page);
        let tile = ui::rect(d(PANE + 32.), d(26.) + rise, d(40.), d(40.));
        let wash = ui::mix(p.bg, hue, if t.dark { 0.28 } else { 0.18 });
        ui::rounded(dc, tile, d(10.), 0, fade(wash), fade(wash));
        t.icon(dc, self.pages[self.page].glyph, tile, 20., fade(hue));
        t.text(
            dc,
            self.pages[self.page].title,
            ui::rect(d(PANE + 88.), d(26.) + rise, w - d(PANE + 120.), d(40.)),
            26.,
            700,
            fade(p.text),
            DT_SINGLELINE | DT_VCENTER,
        );
        let pages = self.pages.len();
        let saved = unsafe { SaveDC(dc) };
        unsafe {
            let _ = IntersectClipRect(dc, d(PANE), self.rows_top(), w, h);
        }
        for (i, row) in self.rows().iter().enumerate() {
            let mut card = self.card(i);
            card.top += rise;
            card.bottom += rise;
            let focus = self.focus == Some(pages + i);
            let hot = self.hover == Some(pages + i);
            let fill = if hot { ui::mix(p.card, p.text, 0.03) } else { p.card };
            ui::rounded(dc, card, d(8.), d(1.), fade(fill), fade(if focus { p.accent } else { p.stroke }));
            let (title, caption) = match row {
                Row::Toggle { title, caption, .. }
                | Row::Choice { title, caption, .. }
                | Row::Status { title, caption, .. }
                | Row::Action { title, caption, .. }
                | Row::Folder { title, caption, .. }
                | Row::Field { title, caption, .. } => (*title, caption.as_str()),
                Row::Device { name, caption, .. } => (name.as_str(), caption.as_str()),
            };
            // A device's name and caption start after its dot: green while connected, an outline otherwise.
            let indent = if let Row::Device { connected, .. } = row {
                let dot = ui::rect(card.left + d(20.), card.top + d(22.), d(8.), d(8.));
                let (fill, edge) = if *connected { (p.ok, p.ok) } else { (p.card, ui::mix(p.card, p.text, 0.45)) };
                ui::rounded(dc, dot, d(8.), d(1.), fade(fill), fade(edge));
                d(14.)
            } else {
                0
            };
            // A row that is off keeps its place but steps back.
            let live = self.live(i);
            let fade = |c| if live { fade(c) } else { fade(ui::mix(p.card, c, 0.45)) };
            let error = self.error.as_ref().filter(|(r, _)| *r == i).map(|(_, e)| e.as_str());
            let text_width = if matches!(row, Row::Folder { .. }) {
                card.right - card.left - d(40.)
            } else {
                self.control(i).left - card.left - d(40.) - indent
            };
            let renaming = self.editing.is_some_and(|(r, _)| r == i);
            // The rename field covers the name; DrawTextW must not get an empty string, so the name isn't drawn.
            if !renaming {
                t.text(
                    dc,
                    title,
                    ui::rect(card.left + d(20.) + indent, card.top + d(16.), text_width, d(22.)),
                    14.,
                    600,
                    fade(p.text),
                    DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
            t.text(
                dc,
                error.unwrap_or(caption),
                ui::rect(card.left + d(20.) + indent, card.top + d(40.), text_width, d(20.)),
                12.,
                400,
                fade(if error.is_some() { p.error } else { p.muted }),
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            let mut c = self.control(i);
            c.top += rise;
            c.bottom += rise;
            let knob = self.knobs.get(i).copied().unwrap_or(0.);
            match row {
                Row::Toggle { enabled, .. } => {
                    // Windows 11 switch: a 40×20 track and a 12 px knob kept 4 px from the track's edge either
                    // way. Off is one quiet gray (outline and knob); on fills with accent, and the knob takes the same ink as
                    // a chosen segment so both controls read as one set. Drawn smoothed, not stair-stepped.
                    let on = knob.clamp(0., 1.);
                    let ink = if t.dark { ui::rgb(0x16181c) } else { ui::rgb(0xffffff) };
                    let (edge, fill, dot) = if *enabled {
                        (
                            ui::mix(ui::mix(p.card, p.text, 0.6), p.accent, on),
                            ui::mix(ui::mix(p.card, p.text, 0.04), p.accent, on),
                            ui::mix(ui::mix(p.card, p.text, 0.6), ink, on),
                        )
                    } else {
                        (p.stroke, p.band, ui::mix(p.card, p.text, 0.35))
                    };
                    let (edge, fill, dot) = (fade(edge), fade(fill), fade(dot));
                    let (w, h) = (d(40.), d(20.));
                    let track = ui::rect(c.right - w, c.top + (c.bottom - c.top - h) / 2, w, h);
                    let (line, inset, size) = (d(1.), d(4.), d(12.));
                    ui::smooth(dc, track, |dc, r, k| {
                        let (h, line, inset, size) = (r.bottom - r.top, line * k, inset * k, size * k);
                        ui::rounded(dc, r, h / 2, 0, edge, edge);
                        let inner = RECT { left: r.left + line, top: r.top + line, right: r.right - line, bottom: r.bottom - line };
                        ui::rounded(dc, inner, h / 2 - line, 0, fill, fill);
                        let travel = (r.right - r.left) - 2 * inset - size;
                        let x = r.left + inset + (travel as f64 * on).round() as i32;
                        let y = r.top + (h - size) / 2;
                        ui::rounded(dc, ui::rect(x, y, size, size), size / 2, 0, dot, dot);
                    });
                }
                Row::Choice { options, selected, .. } => {
                    // Segmented control; the highlight slides to the chosen option.
                    // Shapes smoothed like the switch; the labels go on after, sharp.
                    let each = (c.right - c.left) / options.len().max(1) as i32;
                    let (band, stroke, accent) = (fade(p.band), fade(p.stroke), fade(p.accent));
                    let (radius, line, gap) = (d(6.), d(1.), d(3.));
                    ui::smooth(dc, c, |dc, r, k| {
                        let (radius, line, gap, each) = (radius * k, line * k, gap * k, each * k);
                        ui::rounded(dc, r, radius, 0, stroke, stroke);
                        let inner = RECT { left: r.left + line, top: r.top + line, right: r.right - line, bottom: r.bottom - line };
                        ui::rounded(dc, inner, radius - line, 0, band, band);
                        let x = r.left + (knob * each as f64).round() as i32 + gap;
                        let pill = ui::rect(x, r.top + gap, each - 2 * gap, r.bottom - r.top - 2 * gap);
                        ui::rounded(dc, pill, radius - gap, 0, accent, accent);
                    });
                    for (k, option) in options.iter().enumerate() {
                        let near = 1. - (knob - k as f64).abs().min(1.);
                        let ink = if t.dark { ui::rgb(0x16181c) } else { ui::rgb(0xffffff) };
                        t.text(
                            dc,
                            option,
                            ui::rect(c.left + each * k as i32, c.top, each, c.bottom - c.top),
                            13.,
                            if k == *selected { 600 } else { 400 },
                            fade(ui::mix(p.text, ink, near)),
                            DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                        );
                    }
                }
                Row::Status { ok, .. } => {
                    t.icon(
                        dc,
                        if *ok { "\u{e73e}" } else { "\u{e7ba}" },
                        c,
                        16.,
                        fade(if *ok { p.ok } else { p.warn }),
                    );
                }
                Row::Folder { label, .. } => {
                    let mut chip = self.chip(i);
                    chip.top += rise;
                    chip.bottom += rise;
                    ui::rounded(dc, chip, d(6.), d(1.), fade(p.band), fade(p.stroke));
                    let hue = p.hue(self.page);
                    t.icon(dc, "\u{e8b7}", ui::rect(chip.left + d(8.), chip.top, d(24.), chip.bottom - chip.top), 15., fade(hue));
                    t.text(
                        dc,
                        label,
                        ui::rect(chip.left + d(38.), chip.top, chip.right - chip.left - d(48.), chip.bottom - chip.top),
                        13.,
                        400,
                        fade(p.text),
                        DT_SINGLELINE | DT_VCENTER | DT_PATH_ELLIPSIS,
                    );
                    for (k, (word, left, width)) in [("Change\u{2026}", 0., CHANGE), ("Open", CHANGE + 8., OPEN)].into_iter().enumerate() {
                        let b = ui::rect(c.left + d(left), c.top, d(width), c.bottom - c.top);
                        // Change… is the row's one accent action; Open stays quiet.
                        let lit = live && (focus && k == self.key_segment || self.hover_segment == Some((pages + i, k)));
                        let fill = if lit { ui::mix(p.card, p.accent, 0.14) } else { p.band };
                        ui::rounded(dc, b, d(6.), d(1.), fade(fill), fade(p.stroke));
                        t.text(dc, word, b, 13., 500, fade(p.text), DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                    }
                }
                Row::Device { .. } => {
                    for (k, mut b, word) in self.device_buttons(i) {
                        b.top += rise;
                        b.bottom += rise;
                        let lit = focus && k == self.device_segment(i, Some(self.key_segment))
                            || self.hover_segment == Some((pages + i, k));
                        let fill = if lit { ui::mix(p.card, p.accent, 0.14) } else { p.band };
                        ui::rounded(dc, b, d(6.), d(1.), fade(fill), fade(p.stroke));
                        if k == MORE {
                            t.icon(dc, word, b, 14., fade(p.text));
                        } else {
                            t.text(dc, word, b, 13., 500, fade(p.text), DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                        }
                    }
                }
                Row::Field { value, placeholder, .. } => {
                    let (mut field, mut b) = self.field_parts(i);
                    for r in [&mut field, &mut b] {
                        r.top += rise;
                        r.bottom += rise;
                    }
                    if !renaming {
                        ui::rounded(dc, field, d(6.), d(1.), fade(p.band), fade(p.stroke));
                        let (words, ink) = if value.is_empty() { (*placeholder, p.muted) } else { (value.as_str(), p.text) };
                        if !words.is_empty() {
                            t.text(
                                dc,
                                words,
                                ui::rect(field.left + d(10.), field.top, field.right - field.left - d(20.), field.bottom - field.top),
                                13.,
                                400,
                                fade(ink),
                                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                            );
                        }
                    }
                    let lit = live && (focus || self.hover == Some(pages + i));
                    let fill = if lit { ui::mix(p.card, p.accent, 0.14) } else { p.band };
                    ui::rounded(dc, b, d(6.), d(1.), fade(fill), fade(p.stroke));
                    t.text(dc, "Change\u{2026}", b, 13., 500, fade(p.text), DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                }
                Row::Action { button, confirm, .. } => {
                    let danger = confirm.is_some();
                    let fill = if hot || focus {
                        ui::mix(p.card, if danger { p.error } else { p.accent }, 0.14)
                    } else {
                        p.band
                    };
                    ui::rounded(dc, c, d(6.), d(1.), fade(fill), fade(if danger { ui::mix(p.stroke, p.error, 0.5) } else { p.stroke }));
                    t.text(
                        dc,
                        button,
                        c,
                        13.,
                        500,
                        fade(if danger { p.error } else { p.text }),
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                }
            }
        }
        // A thin bar at the right edge says there is more, and where in it the page is.
        let max = self.max_scroll();
        if max > 0 {
            let track = h - self.rows_top() - d(16.);
            let length = (track as f64 * f64::from(h) / f64::from(h + max)) as i32;
            let top = self.rows_top() + d(8.) + ((track - length) as f64 * f64::from(self.scroll) / f64::from(max)) as i32;
            let bar = ui::rect(w - d(10.), top, d(4.), length);
            ui::rounded(dc, bar, d(4.), 0, ui::mix(p.bg, p.text, 0.25), ui::mix(p.bg, p.text, 0.25));
        }
        unsafe {
            let _ = RestoreDC(dc, saved);
        }
    }
}

/// The folder picker, starting at `start`; `None` when cancelled.
fn pick_folder(owner: HWND, start: &std::path::Path) -> Option<std::path::PathBuf> {
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::*;
    use windows::core::HSTRING;
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().ok()?;
        dialog.SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST).ok()?;
        let _ = dialog.SetTitle(&HSTRING::from("Choose where Palmdesk saves files from devices"));
        let _ = dialog.SetOkButtonLabel(&HSTRING::from("Use this folder"));
        let existing = start.ancestors().find(|p| p.is_dir())?;
        if let Ok(item) = SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(existing), None) {
            let _ = dialog.SetFolder(&item);
        }
        dialog.Show(Some(owner)).ok()?;
        let name = dialog.GetResult().ok()?.GetDisplayName(SIGDN_FILESYSPATH).ok()?;
        let path = name.to_string().ok().map(std::path::PathBuf::from);
        CoTaskMemFree(Some(name.0 as _));
        path
    }
}

/// Opens a folder in File Explorer, making it first if it is not there yet.
fn open_folder(path: &std::path::Path) -> Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    std::fs::create_dir_all(path)?;
    let wide = super::wide(&path.to_string_lossy());
    let done = unsafe { ShellExecuteW(None, w!("open"), PCWSTR(wide.as_ptr()), None, None, SW_SHOWNORMAL) };
    anyhow::ensure!(done.0 as isize > 32, "File Explorer didn't open that folder");
    Ok(())
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let point = || (l.0 as i16 as i32, (l.0 >> 16) as i16 as i32);
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => unsafe {
            let paint = ui::Paint::begin(hwnd);
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            let memory = CreateCompatibleDC(Some(paint.dc));
            let bitmap = CreateCompatibleBitmap(paint.dc, r.right.max(1), r.bottom.max(1));
            let previous = SelectObject(memory, bitmap.into());
            // Skipped while a confirmation box is up: the last frame stays on screen.
            if with(|s| s.paint(memory)).is_some() {
                let _ = BitBlt(paint.dc, 0, 0, r.right, r.bottom, Some(memory), 0, 0, SRCCOPY);
            }
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            return LRESULT(0);
        },
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|s| {
                let hit = s.hit(x, y);
                let hover = hit.map(|(t, _)| t);
                let segment = hit.and_then(|(t, k)| k.map(|k| (t, k)));
                if hover != s.hover || segment != s.hover_segment {
                    s.hover = hover;
                    s.hover_segment = segment;
                    s.invalidate();
                }
                if !s.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    s.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
                }
                unsafe {
                    let _ = SetCursor(Some(LoadCursorW(None, if hover.is_some() { IDC_HAND } else { IDC_ARROW }).unwrap_or_default()));
                }
            });
            return LRESULT(0);
        }
        WM_SETCURSOR if (l.0 & 0xffff) as u32 == HTCLIENT => return LRESULT(1),
        WM_MOUSELEAVE => {
            with(|s| {
                s.tracking = false;
                s.hover_segment = None;
                if s.hover.take().is_some() {
                    s.invalidate();
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            with(|s| {
                if let Some((target, segment)) = s.hit(x, y) {
                    s.focus = None;
                    s.activate(target, segment);
                }
            });
            return LRESULT(0);
        }
        WM_KEYDOWN => {
            if with(|s| s.key(VIRTUAL_KEY(w.0 as u16))) == Some(true) {
                return LRESULT(0);
            }
        }
        // The rename field: saved when it loses focus; drawn in the card's colours.
        WM_COMMAND if (w.0 & 0xffff) as i32 == RENAME && ((w.0 >> 16) & 0xffff) as u32 == EN_KILLFOCUS => {
            with(|s| s.finish_rename(true));
            return LRESULT(0);
        }
        WM_COMMAND if (w.0 & 0xffff) as i32 == FIELD && ((w.0 >> 16) & 0xffff) as u32 == EN_KILLFOCUS => {
            with(|s| s.finish_rename(false));
            return LRESULT(0);
        }
        WM_CTLCOLOREDIT => {
            if let Some(brush) = with(|s| unsafe {
                let dc = HDC(w.0 as *mut _);
                SetTextColor(dc, s.theme.palette.text);
                SetBkColor(dc, s.theme.palette.card);
                s.theme.field
            }) {
                return LRESULT(brush.0 as isize);
            }
        }
        WM_MOUSEWHEEL => {
            let delta = i32::from((w.0 >> 16) as u16 as i16);
            with(|s| {
                let step = s.d(56.) * delta / 120;
                s.scroll_to(s.scroll - step);
                // The pointer now rests on another row.
                s.hover = None;
                s.hover_segment = None;
            });
            return LRESULT(0);
        }
        WM_TIMER => {
            with(|s| s.tick());
            return LRESULT(0);
        }
        WM_DPICHANGED => {
            with(|s| {
                let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
                s.theme = Theme::new(s.theme.dark, dpi);
                s.bar = -1.;
                let r = unsafe { &*(l.0 as *const RECT) };
                unsafe {
                    let _ = SetWindowPos(hwnd, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                }
            });
            return LRESULT(0);
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}
