//! The stream window's source picker: the host's Desktop and open windows as
//! thumbnails, grouped by app, with the shown one ringed, a filter field and
//! the keys of `crate::source_picker`. It is two windows owned by the stream
//! window: a dark scrim over its client area (a click closes) and the card,
//! with a real EDIT for the filter and an owner-drawn grid. The Mac viewer's
//! `SourcePicker.swift` is the same design.
//!
//! Everything here lives on the UI thread in thread-locals, so the stream
//! window only calls in (open, update, close, the library) and hears back by a
//! posted `PICKER_PICK` command; nothing here borrows the App.
use super::ui::{self, Theme};
use super::*;
use crate::desktop::Displays;
use crate::source_picker::{App as HostApp, Item, Model, Move, Window as HostWindow};
use std::collections::HashMap;

/// Posted to the stream window when the person picks; `take_pick` says what.
pub(super) const PICKER_PICK: usize = 240;

pub(super) enum Pick {
    Source(StreamSource),
    Launch(String),
    NextDisplay,
}

/// What the picker lists, from the host's latest window list.
#[derive(Clone, Default)]
pub(super) struct Content {
    pub host: String,
    pub windows: Vec<HostWindow>,
    pub active: StreamSource,
    pub displays: Option<Displays>,
    pub locked: bool,
}

// Sizes in DIPs.
const CARD_MAX: f64 = 920.;
const PAD: f64 = 16.;
const SEARCH: f64 = 36.;
const TOP: f64 = PAD + SEARCH + 12.;
const HEADER: f64 = 30.;
const LABEL: f64 = 26.;
const GAP: f64 = 12.;
const SECTION_GAP: f64 = 10.;
const MIN_TILE: f64 = 168.;
const ALL_APPS: f64 = 96.;
const RADIUS: f64 = 14.;
const EDIT_ID: i32 = 401;
const CARD_COLOR: u32 = 0x23262c;
const FIELD_COLOR: u32 = 0x2e3138;
const OPEN_MS: f64 = 180.;
const CLOSE_MS: f64 = 150.;

/// A decoded picture, scaled and premultiplied once per drawn size.
struct Picture {
    rgba: image::RgbaImage,
    scaled: RefCell<Option<(i32, i32, HBITMAP)>>,
}
impl Picture {
    fn decode(bytes: &[u8], format: image::ImageFormat) -> Option<Self> {
        let rgba = image::load_from_memory_with_format(bytes, format)
            .ok()?
            .to_rgba8();
        (rgba.width() > 0 && rgba.height() > 0 && rgba.width() <= 2048 && rgba.height() <= 2048)
            .then(|| Self {
                rgba,
                scaled: RefCell::new(None),
            })
    }
    /// The picture's rect when fitted, whole, in the middle of `r`.
    fn fit(&self, r: RECT) -> RECT {
        let (w, h) = (
            (r.right - r.left).max(1) as f64,
            (r.bottom - r.top).max(1) as f64,
        );
        let (pw, ph) = (self.rgba.width() as f64, self.rgba.height() as f64);
        let s = (w / pw).min(h / ph);
        let (dw, dh) = (
            (pw * s).round().max(1.) as i32,
            (ph * s).round().max(1.) as i32,
        );
        let x = r.left + (r.right - r.left - dw) / 2;
        let y = r.top + (r.bottom - r.top - dh) / 2;
        RECT {
            left: x,
            top: y,
            right: x + dw,
            bottom: y + dh,
        }
    }
    fn draw(&self, dc: HDC, r: RECT) {
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        if w <= 0 || h <= 0 {
            return;
        }
        let mut scaled = self.scaled.borrow_mut();
        if scaled
            .as_ref()
            .is_none_or(|(sw, sh, _)| (*sw, *sh) != (w, h))
        {
            if let Some((_, _, old)) = scaled.take() {
                unsafe {
                    let _ = DeleteObject(old.into());
                }
            }
            *scaled = dib(&image::imageops::resize(
                &self.rgba,
                w as u32,
                h as u32,
                image::imageops::FilterType::Triangle,
            ))
            .map(|b| (w, h, b));
        }
        let Some((_, _, bitmap)) = *scaled else {
            return;
        };
        unsafe {
            let src = CreateCompatibleDC(Some(dc));
            let old = SelectObject(src, bitmap.into());
            let _ = GdiAlphaBlend(
                dc,
                r.left,
                r.top,
                w,
                h,
                src,
                0,
                0,
                w,
                h,
                BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                },
            );
            SelectObject(src, old);
            let _ = DeleteDC(src);
        }
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        if let Some((_, _, b)) = self.scaled.borrow_mut().take() {
            unsafe {
                let _ = DeleteObject(b.into());
            }
        }
    }
}
/// How wide `s` is in the theme's face.
fn text_width(dc: HDC, t: &Theme, s: &str, size: f64, weight: i32) -> i32 {
    let s: Vec<u16> = s.encode_utf16().collect();
    let mut extent = SIZE::default();
    unsafe {
        let font = ui::font(t.dpi, size, weight, &t.face);
        let old = SelectObject(dc, font.into());
        let _ = GetTextExtentPoint32W(dc, &s, &mut extent);
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
    }
    extent.cx
}
/// A rounded rectangle's edge alone; `ui::rounded` also fills it.
fn outline(dc: HDC, r: RECT, radius: i32, width: i32, color: COLORREF) {
    unsafe {
        let pen = CreatePen(PS_SOLID, width, color);
        let old_pen = SelectObject(dc, pen.into());
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, radius * 2, radius * 2);
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        let _ = DeleteObject(pen.into());
    }
}
/// A top-down premultiplied BGRA DIB, as AlphaBlend wants it.
fn dib(rgba: &image::RgbaImage) -> Option<HBITMAP> {
    let (w, h) = (rgba.width(), rgba.height());
    unsafe {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        if bits.is_null() {
            let _ = DeleteObject(bitmap.into());
            return None;
        }
        let out = std::slice::from_raw_parts_mut(bits.cast::<u8>(), w as usize * h as usize * 4);
        for (o, p) in out.chunks_exact_mut(4).zip(rgba.pixels()) {
            let [r, g, b, a] = p.0;
            let m = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
            o.copy_from_slice(&[m(b), m(g), m(r), a]);
        }
        Some(bitmap)
    }
}

/// The host's pictures and apps, kept while the picker is closed so it opens
/// with them.
#[derive(Default)]
struct Library {
    thumbnails: HashMap<u32, Picture>,
    icons: HashMap<String, Picture>,
    apps: Vec<HostApp>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Tile(usize),
    NextDisplay,
    AllApps,
}
struct Layout {
    /// Each item with its picture's rect and its label's rect, in content coordinates (before scrolling).
    tiles: Vec<(Item, RECT, RECT)>,
    /// Each section's header rect, by section index.
    headers: Vec<RECT>,
    next_display: Option<RECT>,
    height: i32,
}

struct Panel {
    owner: HWND,
    scrim: HWND,
    card: HWND,
    edit: HWND,
    field: HBRUSH,
    theme: Theme,
    content: Content,
    filter: String,
    show_all: bool,
    model: Model,
    focused: Option<Item>,
    hover: Option<Target>,
    /// Where the left button went down; a click picks only where it went up too.
    pressed: Option<Target>,
    tracking: bool,
    scroll: i32,
    /// The owner's client area in screen coordinates.
    area: RECT,
    /// 0..1 while opening, then 1; falls to 0 while closing.
    shown: f64,
    began: Instant,
    closing: bool,
    /// Give the stream window back the keyboard once closed.
    refocus: bool,
}

thread_local! {
    static LIBRARY: RefCell<Library> = RefCell::new(Library::default());
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
    static PICK: RefCell<Option<Pick>> = const { RefCell::new(None) };
}
fn with<T>(f: impl FnOnce(&mut Panel) -> T) -> Option<T> {
    PANEL.with(|p| p.try_borrow_mut().ok().and_then(|mut p| p.as_mut().map(f)))
}

pub(super) fn thumbnail(id: u32, jpeg: &[u8]) {
    if let Some(p) = Picture::decode(jpeg, image::ImageFormat::Jpeg) {
        LIBRARY.with(|l| l.borrow_mut().thumbnails.insert(id, p));
        repaint();
    }
}
pub(super) fn app_icon(bundle: String, png: &[u8]) {
    if let Some(p) = Picture::decode(png, image::ImageFormat::Png) {
        LIBRARY.with(|l| l.borrow_mut().icons.insert(bundle, p));
        repaint();
    }
}
pub(super) fn apps(apps: Vec<HostApp>) {
    LIBRARY.with(|l| l.borrow_mut().apps = apps);
    refresh();
}
/// A new connection starts with nothing.
pub(super) fn forget() {
    close(false);
    LIBRARY.with(|l| *l.borrow_mut() = Library::default());
}
pub(super) fn is_open() -> bool {
    PANEL.with(|p| {
        p.try_borrow()
            .map(|p| p.as_ref().is_some_and(|p| !p.closing))
            .unwrap_or(true)
    })
}
pub(super) fn take_pick() -> Option<Pick> {
    PICK.with(|p| p.borrow_mut().take())
}
/// The host's window list changed: windows that went keep no thumbnail, and an
/// open picker lists what is there now.
pub(super) fn update(content: Content) {
    LIBRARY.with(|l| {
        l.borrow_mut()
            .thumbnails
            .retain(|id, _| content.windows.iter().any(|w| w.id == *id))
    });
    with(|p| p.content = content);
    refresh();
}
fn repaint() {
    with(|p| unsafe {
        let _ = InvalidateRect(Some(p.card), None, false);
    });
}
fn refresh() {
    let size = with(|p| {
        p.rebuild(false);
        p.card_rect()
    });
    if let Some((card, r)) = size {
        unsafe {
            let _ = SetWindowPos(
                card,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        layout_card();
        repaint();
    }
}

/// Opens the picker over `owner`'s client area, below its toolbar. Call it
/// deferred: activating the card deactivates the stream window.
pub(super) fn open(owner: HWND, content: Content) -> Result<()> {
    // Still fading out: end that now so the new one opens.
    let fading = with(|p| {
        p.closing.then(|| {
            p.refocus = false;
            p.scrim
        })
    })
    .flatten();
    if let Some(scrim) = fading {
        unsafe {
            let _ = DestroyWindow(scrim);
        }
    }
    if PANEL.with(|p| p.borrow().is_some()) {
        return Ok(());
    }
    unsafe {
        let instance = GetModuleHandleW(None)?;
        for (name, proc) in [
            (
                w!("PalmdeskPickerScrim"),
                Some(scrim_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            ),
            (
                w!("PalmdeskPicker"),
                Some(card_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            ),
        ] {
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: proc,
                hInstance: instance.into(),
                lpszClassName: name,
                hCursor: LoadCursorW(None, IDC_ARROW)?,
                ..Default::default()
            });
        }
        let mut area = RECT::default();
        GetClientRect(owner, &mut area)?;
        let mut origin = POINT::default();
        let _ = ClientToScreen(owner, &mut origin);
        let _ = OffsetRect(&mut area, origin.x, origin.y);
        let theme = Theme::new(true, GetDpiForWindow(owner).max(96));
        let animate = ui::animations();
        let scrim = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("PalmdeskPickerScrim"),
            w!(""),
            WS_POPUP,
            area.left,
            area.top,
            area.right - area.left,
            area.bottom - area.top,
            Some(owner),
            None,
            Some(instance.into()),
            None,
        )?;
        // The card and its field; on failure the scrim (owning anything made) goes too.
        let made = (|| -> Result<(HWND, HWND)> {
            let card = CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW,
                w!("PalmdeskPicker"),
                w!("Choose what to show"),
                WS_POPUP | WS_CLIPCHILDREN,
                area.left,
                area.top,
                1,
                1,
                Some(scrim),
                None,
                Some(instance.into()),
                None,
            )?;
            let edit = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                1,
                1,
                Some(card),
                Some(HMENU(EDIT_ID as usize as *mut _)),
                Some(instance.into()),
                None,
            )?;
            Ok((card, edit))
        })();
        let (card, edit) = match made {
            Ok(made) => made,
            Err(e) => {
                let _ = DestroyWindow(scrim);
                return Err(e);
            }
        };
        SendMessageW(
            edit,
            WM_SETFONT,
            Some(WPARAM(theme.body.0 as usize)),
            Some(LPARAM(1)),
        );
        SendMessageW(
            edit,
            EM_SETCUEBANNER,
            Some(WPARAM(1)),
            Some(LPARAM(w!("Filter windows and apps").0 as isize)),
        );
        SendMessageW(edit, EM_SETLIMITTEXT, Some(WPARAM(100)), Some(LPARAM(0)));
        let mut panel = Panel {
            owner,
            scrim,
            card,
            edit,
            field: CreateSolidBrush(ui::rgb(FIELD_COLOR)),
            theme,
            content,
            filter: String::new(),
            show_all: false,
            model: Model::default(),
            focused: None,
            hover: None,
            pressed: None,
            tracking: false,
            scroll: 0,
            area,
            shown: if animate { 0. } else { 1. },
            began: Instant::now(),
            closing: false,
            refocus: false,
        };
        panel.rebuild(true);
        let (_, r) = panel.card_rect();
        panel.fade();
        PANEL.with(|p| *p.borrow_mut() = Some(panel));
        let _ = SetWindowPos(
            card,
            None,
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            SWP_NOZORDER | SWP_NOACTIVATE,
        );
        layout_card();
        ui::chrome(card, true);
        if animate {
            SetTimer(Some(card), 1, 16, None);
        }
        let _ = ShowWindow(scrim, SW_SHOWNOACTIVATE);
        let _ = ShowWindow(card, SW_SHOW);
        let _ = SetForegroundWindow(card);
        let _ = SetFocus(Some(edit));
    }
    Ok(())
}

/// Closes the picker, fading when animations are on. `refocus` hands the
/// keyboard back to the stream window.
pub(super) fn close(refocus: bool) {
    let now = with(|p| {
        if p.closing {
            return None;
        }
        p.closing = true;
        p.refocus = refocus;
        if ui::animations() && p.shown > 0. {
            p.began = Instant::now();
            unsafe {
                SetTimer(Some(p.card), 1, 16, None);
            }
            None
        } else {
            Some(p.scrim)
        }
    })
    .flatten();
    if let Some(scrim) = now {
        unsafe {
            let _ = DestroyWindow(scrim);
        }
    }
}
fn pick(pick: Pick) {
    PICK.with(|p| *p.borrow_mut() = Some(pick));
    let owner = with(|p| p.owner);
    close(true);
    if let Some(owner) = owner {
        unsafe {
            let _ = PostMessageW(Some(owner), WM_COMMAND, WPARAM(PICKER_PICK), LPARAM(0));
        }
    }
}
fn layout_card() {
    let placement = with(|p| {
        let d = |n| p.theme.d(n);
        let (w, _) = p.size();
        let field = p.field_rect(w);
        (
            p.edit,
            field.left + d(36.),
            field.top + (field.bottom - field.top - d(20.)) / 2,
            field.right - field.left - d(48.),
            d(20.),
        )
    });
    if let Some((edit, x, y, w, h)) = placement {
        unsafe {
            let _ = SetWindowPos(edit, None, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        }
    }
}

/// The picker's own keys, read from the stream window's message loop before
/// translation: arrows, Home and End move (left, right, Home and End only while
/// the filter is empty, where they would move the caret), Return picks, Esc
/// clears the filter and then closes, Page Up and Down scroll.
pub(super) fn key(msg: &MSG) -> bool {
    if msg.message != WM_KEYDOWN {
        return false;
    }
    let Some(closing) =
        with(|p| (msg.hwnd == p.card || msg.hwnd == p.edit).then_some(p.closing)).flatten()
    else {
        return false;
    };
    if closing {
        // Fading out after a pick or Esc: a second Return must not pick again.
        return true;
    }
    let vk = VIRTUAL_KEY(msg.wParam.0 as u16);
    let ctrl = unsafe { GetKeyState(VK_CONTROL.0 as i32) } < 0;
    let empty = with(|p| p.filter.is_empty()).unwrap_or(true);
    let by = match vk {
        VK_UP => Some(Move::Up),
        VK_DOWN => Some(Move::Down),
        VK_LEFT if empty => Some(Move::Left),
        VK_RIGHT if empty => Some(Move::Right),
        VK_HOME if empty || ctrl => Some(Move::First),
        VK_END if empty || ctrl => Some(Move::Last),
        _ => None,
    };
    if let Some(by) = by {
        with(|p| p.step(by));
        repaint();
        return true;
    }
    match vk {
        VK_RETURN => {
            if msg.lParam.0 & (1 << 30) == 0 {
                let chosen = with(|p| {
                    p.focused
                        .clone()
                        .or_else(|| p.model.items().first().map(|i| (*i).clone()))
                })
                .flatten();
                if let Some(item) = chosen {
                    choose(item);
                }
            }
            true
        }
        VK_ESCAPE => {
            let edit = with(|p| (!p.filter.is_empty()).then_some(p.edit)).flatten();
            match edit {
                // EN_CHANGE rebuilds the list.
                Some(edit) => unsafe {
                    let _ = SetWindowTextW(edit, w!(""));
                },
                None => close(true),
            }
            true
        }
        VK_PRIOR | VK_NEXT => {
            with(|p| {
                let page = p.viewport() - p.theme.d(40.);
                p.scroll_by(if vk == VK_PRIOR { -page } else { page });
            });
            repaint();
            true
        }
        VK_TAB => true,
        _ => false,
    }
}
fn choose(item: Item) {
    pick(match item {
        Item::Desktop => Pick::Source(StreamSource::Desktop {}),
        Item::Window(id) => Pick::Source(StreamSource::Window { id }),
        Item::App(bundle) => Pick::Launch(bundle),
    });
}

impl Panel {
    fn d(&self, n: f64) -> i32 {
        self.theme.d(n)
    }
    fn rebuild(&mut self, opening: bool) {
        let apps = LIBRARY.with(|l| l.borrow().apps.clone());
        self.model = Model::new(
            &self.content.windows,
            &apps,
            self.content.active,
            &self.filter,
            self.show_all,
            self.content.locked,
        );
        let listed = |i: &Item| self.model.items().contains(&i);
        if opening {
            self.focused = self.model.start(self.content.active);
        } else if !self.focused.as_ref().is_some_and(listed) {
            self.focused = self.model.items().first().map(|i| (*i).clone());
        }
        // A shorter list (Hide Apps, a window gone) must not leave the view past its end.
        self.scroll_by(0);
    }
    /// The card's width and height in pixels.
    fn size(&self) -> (i32, i32) {
        let dpi = self.theme.dpi as f64 / 96.;
        let (aw, ah) = (
            (self.area.right - self.area.left) as f64 / dpi,
            (self.area.bottom - self.area.top) as f64 / dpi,
        );
        let w = CARD_MAX.min((520f64.min(aw - 24.)).max(aw - 48.)).max(200.);
        let w = self.d(w);
        let wanted = self.d(TOP) + self.layout(w).height + self.d(PAD);
        let most = self.d((ah - self.top() - 12.).max(160.));
        (w, wanted.min(most))
    }
    /// The card's top below the stream window's toolbar, in DIPs from the client top.
    fn top(&self) -> f64 {
        8. + 44. + 8.
    }
    fn card_rect(&self) -> (HWND, RECT) {
        let (w, h) = self.size();
        let x = self.area.left + (self.area.right - self.area.left - w) / 2;
        let y = self.area.top + self.d(self.top());
        (self.card, ui::rect(x, y, w, h))
    }
    fn field_rect(&self, w: i32) -> RECT {
        let d = |n| self.d(n);
        ui::rect(
            d(PAD),
            d(PAD),
            w - d(2. * PAD) - d(ALL_APPS) - d(8.),
            d(SEARCH),
        )
    }
    fn all_apps_rect(&self, w: i32) -> RECT {
        let d = |n| self.d(n);
        ui::rect(w - d(PAD) - d(ALL_APPS), d(PAD), d(ALL_APPS), d(SEARCH))
    }
    fn viewport(&self) -> i32 {
        self.size().1 - self.d(TOP) - self.d(PAD)
    }
    fn layout(&self, w: i32) -> Layout {
        let d = |n| self.d(n);
        let dpi = self.theme.dpi as f64 / 96.;
        let inner = w - d(2. * PAD);
        let columns = crate::source_picker::columns(inner as f64 / dpi, MIN_TILE, GAP);
        let tile = (inner - d(GAP) * (columns as i32 - 1)) / columns as i32;
        let mut tiles = Vec::new();
        let mut headers = Vec::new();
        let mut next_display = None;
        let mut y = 0;
        for section in &self.model.sections {
            let header = ui::rect(0, y, inner, d(HEADER));
            if section.id == crate::source_picker::DESKTOP_ID
                && self.content.displays.is_some()
                && !self.content.locked
            {
                next_display = Some(ui::rect(inner - d(128.), y, d(128.), d(HEADER)));
            }
            headers.push(header);
            y += d(HEADER) + d(4.);
            for row in section.items.chunks(columns) {
                for (c, item) in row.iter().enumerate() {
                    let aspect = if matches!(item, Item::Window(_)) {
                        1.6
                    } else {
                        2.4
                    };
                    let x = c as i32 * (tile + d(GAP));
                    let image = ui::rect(x, y, tile, (tile as f64 / aspect).round() as i32);
                    let label = ui::rect(x, image.bottom + d(4.), tile, d(LABEL - 4.));
                    tiles.push((item.clone(), image, label));
                }
                let tallest = row
                    .iter()
                    .map(|i| {
                        if matches!(i, Item::Window(_)) {
                            1.6
                        } else {
                            2.4
                        }
                    })
                    .map(|a| (tile as f64 / a).round() as i32)
                    .max()
                    .unwrap_or(0);
                y += tallest + d(LABEL) + d(GAP);
            }
            y += d(SECTION_GAP);
        }
        if self.message().is_some() {
            y += d(40.);
        }
        Layout {
            tiles,
            headers,
            next_display,
            height: (y - d(GAP) - d(SECTION_GAP)).max(d(40.)),
        }
    }
    /// The line under the list when it has nothing else to say.
    fn message(&self) -> Option<String> {
        let only_desktop = self.model.items().iter().all(|i| **i == Item::Desktop);
        if self.content.locked {
            Some(format!(
                "{} is locked. Only the Desktop can be shown.",
                self.content.host
            ))
        } else if self.model.sections.is_empty() {
            Some(format!(
                "No match for \u{201c}{}\u{201d}",
                self.filter.trim()
            ))
        } else if only_desktop && self.filter.trim().is_empty() {
            Some("No open windows".into())
        } else {
            None
        }
    }
    fn scroll_by(&mut self, by: i32) {
        let (w, _) = self.size();
        let most = (self.layout(w).height - self.viewport()).max(0);
        self.scroll = (self.scroll + by).clamp(0, most);
    }
    fn step(&mut self, by: Move) {
        let (w, _) = self.size();
        let dpi = self.theme.dpi as f64 / 96.;
        let columns =
            crate::source_picker::columns((w - self.d(2. * PAD)) as f64 / dpi, MIN_TILE, GAP);
        self.focused = self.model.step(self.focused.as_ref(), by, columns);
        // Keep the focused tile in view, with its section's header when it is the first row.
        let layout = self.layout(w);
        if let Some((_, image, label)) = layout
            .tiles
            .iter()
            .find(|(i, _, _)| Some(i) == self.focused.as_ref())
        {
            let top = image.top - self.d(HEADER + 8.);
            let bottom = label.bottom + self.d(4.);
            let view = self.viewport();
            if top < self.scroll {
                self.scroll = top.max(0);
            } else if bottom > self.scroll + view {
                self.scroll = bottom - view;
            }
            self.scroll_by(0);
        }
    }
    fn hit(&self, x: i32, y: i32) -> Option<Target> {
        let d = |n| self.d(n);
        let (w, h) = self.size();
        let inside =
            |r: RECT, x: i32, y: i32| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if inside(self.all_apps_rect(w), x, y) && !self.content.locked {
            return Some(Target::AllApps);
        }
        if y < d(TOP) || y >= h - d(PAD) / 2 {
            return None;
        }
        let (cx, cy) = (x - d(PAD), y - d(TOP) + self.scroll);
        let layout = self.layout(w);
        if layout.next_display.is_some_and(|r| inside(r, cx, cy)) {
            return Some(Target::NextDisplay);
        }
        layout
            .tiles
            .iter()
            .position(|(_, image, label)| {
                inside(
                    ui::rect(
                        image.left,
                        image.top,
                        image.right - image.left,
                        label.bottom - image.top,
                    ),
                    cx,
                    cy,
                )
            })
            .map(Target::Tile)
    }
    fn fade(&self) {
        let e = crate::design::ease_out(self.shown);
        unsafe {
            let _ = SetLayeredWindowAttributes(
                self.scrim,
                COLORREF(0),
                (e * 0.35 * 255.) as u8,
                LWA_ALPHA,
            );
            let _ = SetLayeredWindowAttributes(self.card, COLORREF(0), (e * 255.) as u8, LWA_ALPHA);
        }
    }
    /// One animation tick; true when the close has finished.
    fn tick(&mut self) -> bool {
        let t = self.began.elapsed().as_secs_f64() * 1000.;
        if self.closing {
            self.shown = (1. - t / CLOSE_MS).max(0.);
        } else {
            self.shown = (t / OPEN_MS).min(1.);
        }
        self.fade();
        if !self.closing {
            // Rise 8 DIPs into place as it fades in.
            let (_, r) = self.card_rect();
            let rise = ((1. - crate::design::ease_out(self.shown)) * self.d(8.) as f64) as i32;
            unsafe {
                let _ = SetWindowPos(
                    self.card,
                    None,
                    r.left,
                    r.top + rise,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                );
                if self.shown >= 1. {
                    let _ = KillTimer(Some(self.card), 1);
                }
            }
        }
        self.closing && self.shown <= 0.
    }
    fn paint(&self, dc: HDC) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| self.d(n);
        let (w, h) = self.size();
        let card = ui::rgb(CARD_COLOR);
        ui::fill(dc, ui::rect(0, 0, w, h), card);
        // Filter field, with the All Apps switch beside it.
        let field = self.field_rect(w);
        let stroke = ui::mix(card, p.text, 0.12);
        ui::rounded(dc, field, d(8.), d(1.), ui::rgb(FIELD_COLOR), stroke);
        if self.edit.is_invalid() {
            // A preview has no EDIT: draw what it would show.
            let (line, color) = if self.filter.is_empty() {
                ("Filter windows and apps", p.muted)
            } else {
                (self.filter.as_str(), p.text)
            };
            let r = ui::rect(
                field.left + d(36.),
                field.top,
                field.right - field.left - d(48.),
                field.bottom - field.top,
            );
            t.text(dc, line, r, 14., 400, color, DT_SINGLELINE | DT_VCENTER);
        }
        t.icon(
            dc,
            "\u{e721}",
            ui::rect(
                field.left + d(8.),
                field.top,
                d(20.),
                field.bottom - field.top,
            ),
            13.,
            p.muted,
        );
        let all = self.all_apps_rect(w);
        if !self.content.locked {
            let hot = self.hover == Some(Target::AllApps);
            if hot {
                ui::rounded(
                    dc,
                    all,
                    d(8.),
                    0,
                    ui::mix(card, p.text, 0.06),
                    ui::mix(card, p.text, 0.06),
                );
            }
            let (glyph, label) = if self.show_all {
                ("\u{e8bb}", "Hide Apps")
            } else {
                ("\u{e71d}", "All Apps")
            };
            t.icon(
                dc,
                glyph,
                ui::rect(all.left + d(6.), all.top, d(20.), all.bottom - all.top),
                12.,
                p.accent,
            );
            t.text(
                dc,
                label,
                ui::rect(
                    all.left + d(28.),
                    all.top,
                    all.right - all.left - d(28.),
                    all.bottom - all.top,
                ),
                13.,
                600,
                p.accent,
                DT_SINGLELINE | DT_VCENTER,
            );
        }
        // The grid, clipped below the field and scrolled.
        let view = ui::rect(0, d(TOP), w, h - d(TOP) - d(PAD) / 2);
        unsafe {
            let clip = CreateRectRgn(view.left, view.top, view.right, view.bottom);
            SelectClipRgn(dc, Some(clip));
            let _ = DeleteObject(clip.into());
        }
        let layout = self.layout(w);
        let (ox, oy) = (d(PAD), d(TOP) - self.scroll);
        let at = |r: RECT| ui::rect(r.left + ox, r.top + oy, r.right - r.left, r.bottom - r.top);
        LIBRARY.with(|library| {
            let library = library.borrow();
            for (section, header) in self.model.sections.iter().zip(&layout.headers) {
                let r = at(*header);
                let mut x = r.left;
                let icon = library.icons.get(&section.id);
                if let Some(icon) = icon {
                    icon.draw(
                        dc,
                        icon.fit(ui::rect(
                            x,
                            r.top + (r.bottom - r.top - d(18.)) / 2,
                            d(18.),
                            d(18.),
                        )),
                    );
                    x += d(26.);
                } else if section.id == crate::source_picker::APPS_ID {
                    t.icon(
                        dc,
                        "\u{e71d}",
                        ui::rect(x, r.top, d(18.), r.bottom - r.top),
                        13.,
                        p.muted,
                    );
                    x += d(26.);
                }
                let title_w = r.right - x - d(140.);
                t.text(
                    dc,
                    &section.title,
                    ui::rect(x, r.top, title_w, r.bottom - r.top),
                    14.,
                    600,
                    p.text,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                );
                let windows = section
                    .items
                    .iter()
                    .filter(|i| matches!(i, Item::Window(_)))
                    .count();
                if windows > 1 {
                    let cx = x + text_width(dc, t, &section.title, 14., 600).min(title_w) + d(8.);
                    t.text(
                        dc,
                        &windows.to_string(),
                        ui::rect(cx, r.top, d(40.), r.bottom - r.top),
                        14.,
                        600,
                        p.muted,
                        DT_SINGLELINE | DT_VCENTER,
                    );
                }
            }
            if let Some(nd) = layout.next_display {
                // Right-aligned with the grid, the icon just before the words.
                let r = at(nd);
                let label = "Next Display";
                let tw = text_width(dc, t, label, 13., 400);
                let icon_left = r.right - d(8.) - tw - d(24.);
                if self.hover == Some(Target::NextDisplay) {
                    let fill = ui::mix(card, p.text, 0.06);
                    let hot = ui::rect(
                        icon_left - d(8.),
                        r.top,
                        r.right - icon_left + d(8.),
                        r.bottom - r.top,
                    );
                    ui::rounded(dc, hot, d(6.), 0, fill, fill);
                }
                t.icon(
                    dc,
                    "\u{e8ab}",
                    ui::rect(icon_left, r.top, d(18.), r.bottom - r.top),
                    12.,
                    p.muted,
                );
                t.text(
                    dc,
                    label,
                    ui::rect(r.right - d(8.) - tw, r.top, tw + d(2.), r.bottom - r.top),
                    13.,
                    400,
                    p.muted,
                    DT_SINGLELINE | DT_VCENTER,
                );
            }
            for (i, (item, image, label)) in layout.tiles.iter().enumerate() {
                let (image, label) = (at(*image), at(*label));
                if image.bottom < view.top || image.top > view.bottom + d(LABEL) {
                    continue;
                }
                let current = match (item, self.content.active) {
                    (Item::Desktop, StreamSource::Desktop {}) => true,
                    (Item::Window(id), StreamSource::Window { id: shown }) => *id == shown,
                    _ => false,
                };
                let focused = self.focused.as_ref() == Some(item);
                let hot = self.hover == Some(Target::Tile(i));
                let inflate = |r: RECT, n: i32| {
                    ui::rect(
                        r.left - n,
                        r.top - n,
                        r.right - r.left + 2 * n,
                        r.bottom - r.top + 2 * n,
                    )
                };
                // Ring: accent for what is showing, light for the keyboard's tile.
                if current || focused {
                    let ring = if current {
                        p.accent
                    } else {
                        ui::mix(card, p.text, 0.85)
                    };
                    ui::rounded(dc, inflate(image, d(5.)), d(13.), 0, ring, ring);
                    ui::rounded(dc, inflate(image, d(3.)), d(11.), 0, card, card);
                    if current && focused {
                        let light = ui::mix(card, p.text, 0.85);
                        ui::rounded(dc, inflate(image, d(6.)), d(14.), d(1.), card, light);
                        ui::rounded(dc, inflate(image, d(5.)), d(13.), 0, ring, ring);
                        ui::rounded(dc, inflate(image, d(3.)), d(11.), 0, card, card);
                    }
                }
                let base = ui::mix(card, p.text, if hot { 0.10 } else { 0.04 });
                ui::rounded(dc, image, d(8.), 0, base, base);
                let picture = match item {
                    Item::Window(id) => library.thumbnails.get(id),
                    _ => None,
                };
                let bundle = match item {
                    Item::Window(id) => self
                        .content
                        .windows
                        .iter()
                        .find(|w| w.id == *id)
                        .map(|w| w.bundle_id.as_str()),
                    Item::App(b) => Some(b.as_str()),
                    Item::Desktop => None,
                };
                match (picture, bundle.and_then(|b| library.icons.get(b))) {
                    (Some(thumb), _) => thumb.draw(dc, thumb.fit(inflate(image, -d(4.)))),
                    (None, Some(icon)) => {
                        let s = d(40.).min(image.bottom - image.top - d(12.));
                        let c = ui::rect(
                            image.left + (image.right - image.left - s) / 2,
                            image.top + (image.bottom - image.top - s) / 2,
                            s,
                            s,
                        );
                        icon.draw(dc, icon.fit(c));
                    }
                    (None, None) => {
                        let glyph = if *item == Item::Desktop {
                            "\u{e7f4}"
                        } else {
                            "\u{e737}"
                        };
                        t.icon(dc, glyph, image, 22., p.muted);
                    }
                }
                let name = self.tile_name(item);
                let color = if current { p.accent } else { p.text };
                let mut text = label;
                if current {
                    t.icon(
                        dc,
                        "\u{e73e}",
                        ui::rect(
                            label.left + d(2.),
                            label.top,
                            d(16.),
                            label.bottom - label.top,
                        ),
                        11.,
                        p.accent,
                    );
                    text.left += d(20.);
                } else {
                    text.left += d(4.);
                }
                t.text(
                    dc,
                    &name,
                    text,
                    13.,
                    if current { 600 } else { 400 },
                    color,
                    DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
                );
            }
        });
        if let Some(line) = self.message() {
            let y = oy + layout.height - d(40.);
            let icon = if self.content.locked {
                "\u{e72e}"
            } else if self.model.sections.is_empty() {
                "\u{e721}"
            } else {
                "\u{e737}"
            };
            t.icon(dc, icon, ui::rect(d(PAD), y, d(20.), d(40.)), 13., p.muted);
            t.text(
                dc,
                &line,
                ui::rect(d(PAD) + d(28.), y, w - d(2. * PAD) - d(28.), d(40.)),
                13.,
                400,
                p.muted,
                DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS,
            );
        }
        unsafe {
            SelectClipRgn(dc, None);
        }
        // A thin scroll thumb when the list runs past the card.
        let view_h = self.viewport();
        if layout.height > view_h && view_h > 0 {
            let track = view_h - d(8.);
            let thumb =
                (track as f64 * view_h as f64 / layout.height as f64).max(d(24.) as f64) as i32;
            let y = d(TOP)
                + d(4.)
                + ((track - thumb) as f64 * self.scroll as f64 / (layout.height - view_h) as f64)
                    as i32;
            let r = ui::rect(w - d(7.), y, d(4.), thumb);
            ui::rounded(
                dc,
                r,
                d(4.),
                0,
                ui::mix(card, p.text, 0.3),
                ui::mix(card, p.text, 0.3),
            );
        }
        // The card's edge.
        outline(
            dc,
            ui::rect(0, 0, w, h),
            d(RADIUS),
            d(1.),
            ui::mix(card, p.text, 0.14),
        );
    }
    fn tile_name(&self, item: &Item) -> String {
        match item {
            Item::Desktop => match &self.content.displays {
                Some(d) => format!("Display {} of {}", d.current, d.count),
                None => "Desktop".into(),
            },
            Item::Window(id) => self
                .content
                .windows
                .iter()
                .find(|w| w.id == *id)
                .map(|w| {
                    if w.title.is_empty() {
                        w.app_name.clone()
                    } else {
                        w.title.clone()
                    }
                })
                .unwrap_or_default(),
            Item::App(bundle) => LIBRARY.with(|l| {
                l.borrow()
                    .apps
                    .iter()
                    .find(|a| &a.bundle_id == bundle)
                    .map(|a| a.name.clone())
                    .unwrap_or_default()
            }),
        }
    }
}

unsafe extern "system" fn scrim_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => unsafe {
            let mut r = RECT::default();
            let _ = GetClientRect(hwnd, &mut r);
            ui::fill(HDC(w.0 as *mut _), r, COLORREF(0));
            return LRESULT(1);
        },
        WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
            close(true);
            return LRESULT(0);
        }
        WM_DESTROY => {
            let done = PANEL.with(|p| p.borrow_mut().take());
            if let Some(p) = done {
                unsafe {
                    let _ = DeleteObject(p.field.into());
                }
                let (owner, refocus) = (p.owner, p.refocus);
                drop(p);
                if refocus {
                    unsafe {
                        if IsWindow(Some(owner)).as_bool() {
                            let _ = SetForegroundWindow(owner);
                            let _ = SetFocus(Some(owner));
                        }
                    }
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

unsafe extern "system" fn card_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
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
            if with(|p| p.paint(memory)).is_some() {
                let _ = BitBlt(
                    paint.dc,
                    0,
                    0,
                    r.right,
                    r.bottom,
                    Some(memory),
                    0,
                    0,
                    SRCCOPY,
                );
            }
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            return LRESULT(0);
        },
        WM_SIZE => unsafe {
            let (cw, ch) = ((l.0 & 0xffff) as i32, ((l.0 >> 16) & 0xffff) as i32);
            let r = with(|p| p.d(RADIUS * 2.)).unwrap_or(28);
            let region = CreateRoundRectRgn(0, 0, cw + 1, ch + 1, r, r);
            if SetWindowRgn(hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
        },
        WM_CTLCOLOREDIT => unsafe {
            let dc = HDC(w.0 as *mut _);
            let brush = with(|p| {
                SetTextColor(dc, p.theme.palette.text);
                SetBkColor(dc, ui::rgb(FIELD_COLOR));
                p.field
            });
            if let Some(brush) = brush {
                return LRESULT(brush.0 as isize);
            }
        },
        WM_COMMAND if (w.0 & 0xffff) as i32 == EDIT_ID && (w.0 >> 16) as u32 == EN_CHANGE => {
            let edit = with(|p| p.edit);
            if let Some(edit) = edit {
                let mut buffer = [0u16; 128];
                let n = unsafe { GetWindowTextW(edit, &mut buffer) }.max(0) as usize;
                let text = String::from_utf16_lossy(&buffer[..n]);
                with(|p| {
                    p.filter = text;
                    p.scroll = 0;
                    p.rebuild(false);
                    if !p.filter.trim().is_empty() {
                        p.focused = p.model.items().first().map(|i| (*i).clone());
                    }
                });
                refresh();
            }
            return LRESULT(0);
        }
        WM_MOUSEWHEEL => {
            let delta = (w.0 >> 16) as i16 as i32;
            with(|p| p.scroll_by(-delta * p.d(48.) / 120));
            repaint();
            return LRESULT(0);
        }
        WM_MOUSEMOVE => {
            let (x, y) = point();
            with(|p| {
                let hover = p.hit(x, y);
                if hover != p.hover {
                    p.hover = hover;
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
                if !p.tracking {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                        dwFlags: TME_LEAVE,
                        hwndTrack: hwnd,
                        dwHoverTime: 0,
                    };
                    p.tracking = unsafe { TrackMouseEvent(&mut track) }.is_ok();
                }
            });
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            with(|p| {
                p.tracking = false;
                if p.hover.take().is_some() {
                    unsafe {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                    }
                }
            });
            return LRESULT(0);
        }
        WM_LBUTTONDOWN => {
            let (x, y) = point();
            with(|p| p.pressed = if p.closing { None } else { p.hit(x, y) });
            unsafe {
                SetCapture(hwnd);
            }
            return LRESULT(0);
        }
        WM_LBUTTONUP => {
            let (x, y) = point();
            unsafe {
                let _ = ReleaseCapture();
            }
            let target = with(|p| {
                let pressed = p.pressed.take();
                let target = p.hit(x, y)?;
                if p.closing || pressed != Some(target) {
                    return None;
                }
                Some(match target {
                    Target::Tile(i) => {
                        let (w, _) = p.size();
                        Some(p.layout(w).tiles.get(i)?.0.clone()).map(Ok)
                    }
                    other => Some(Err(other)),
                })
            })
            .flatten()
            .flatten();
            match target {
                Some(Ok(item)) => choose(item),
                Some(Err(Target::NextDisplay)) => pick(Pick::NextDisplay),
                Some(Err(Target::AllApps)) => {
                    with(|p| {
                        p.show_all = !p.show_all;
                        p.rebuild(false);
                    });
                    refresh();
                }
                _ => {}
            }
            return LRESULT(0);
        }
        WM_ACTIVATE if (w.0 & 0xffff) as u32 == WA_INACTIVE => {
            // Another app took the keyboard: close without taking it back.
            let to = HWND(l.0 as *mut _);
            let ours = with(|p| to == p.card || to == p.scrim).unwrap_or(true);
            if !ours {
                close(false);
            }
        }
        WM_TIMER => {
            let done = with(|p| p.tick().then_some(p.scrim)).flatten();
            if let Some(scrim) = done {
                // The scrim's WM_DESTROY drops the state and gives the keyboard back.
                unsafe {
                    let _ = DestroyWindow(scrim);
                }
            }
            return LRESULT(0);
        }
        _ => {}
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

impl super::App {
    /// What the picker lists, from the host's last window list.
    fn picker_content(&self) -> Content {
        let catalog = &self.picker_catalog;
        Content {
            host: self
                .host
                .as_ref()
                .map(|h| h.name.clone())
                .unwrap_or_else(|| "The device".into()),
            windows: crate::source_picker::windows(catalog),
            active: crate::source_picker::active(catalog),
            displays: self.displays.clone(),
            locked: catalog["locked"].as_bool().unwrap_or(false),
        }
    }
    /// The toolbar's Source button, Choose Source… and Ctrl+O.
    pub(super) fn toggle_picker(&mut self) {
        if is_open() {
            close(true);
            return;
        }
        if !self.is_stream || self.commands.is_none() {
            return;
        }
        self.release();
        let (owner, content) = (self.hwnd, self.picker_content());
        effects::defer(move || {
            if let Err(e) = open(owner, content) {
                tracing::warn!("source picker: {e:#}");
            }
        });
    }
    /// The host's window list changed.
    pub(super) fn picker_catalog_changed(&mut self, catalog: &serde_json::Value) {
        self.picker_catalog = catalog.clone();
        update(self.picker_content());
    }
    /// What the person picked in the picker.
    pub(super) fn picked(&mut self) {
        match take_pick() {
            Some(Pick::Source(StreamSource::Window { id })) => {
                let title = self
                    .sources
                    .iter()
                    .find(|(w, _)| *w == id)
                    .map(|(_, t)| t.clone())
                    .unwrap_or_else(|| "Untitled".into());
                self.options.source = Some(format!("window:{title}"));
                self.source = title;
                self.ime_at = None;
                self.send(Command::Source(StreamSource::Window { id }));
                self.title();
            }
            Some(Pick::Source(_)) => {
                self.options.source = Some("desktop".into());
                self.source = "Desktop".into();
                self.ime_at = None;
                self.send(Command::Source(StreamSource::Desktop {}));
                self.title();
            }
            Some(Pick::Launch(bundle)) => self.send(Command::Launch(bundle)),
            Some(Pick::NextDisplay) => self.next_display(),
            None => {}
        }
    }
}

/// TEST ONLY (`examples/source_picker_preview.rs`): paints the picker with
/// made-up windows over a made-up stream, as the stream window shows it, into
/// `out` as a PNG. The same `Panel::paint` as the live picker; no window is
/// made and nothing reaches a host.
pub fn render_preview(state: &str, out: &std::path::Path) -> Result<()> {
    let dpi = 144u32;
    let px = |n: f64| (n * dpi as f64 / 96.).round() as i32;
    let (aw, ah) = if state == "small-window" {
        (760., 480.)
    } else {
        (1280., 800.)
    };
    let area = ui::rect(0, 0, px(aw), px(ah));
    let (content, library) = sample(state);
    LIBRARY.with(|l| *l.borrow_mut() = library);
    let mut panel = Panel {
        owner: HWND::default(),
        scrim: HWND::default(),
        card: HWND::default(),
        edit: HWND::default(),
        field: HBRUSH::default(),
        theme: Theme::new(true, dpi),
        content,
        filter: match state {
            "filter" => "notes".into(),
            "no-match" => "zzq".into(),
            _ => String::new(),
        },
        show_all: state == "all-apps",
        model: Model::default(),
        focused: None,
        hover: None,
        pressed: None,
        tracking: false,
        scroll: 0,
        area,
        shown: 1.,
        began: Instant::now(),
        closing: false,
        refocus: false,
    };
    panel.rebuild(true);
    if !panel.filter.is_empty() {
        panel.focused = panel.model.items().first().map(|i| (*i).clone());
    }
    if state == "all-apps-end" {
        panel.show_all = true;
        panel.rebuild(true);
        panel.scroll_by(i32::MAX / 2);
    }
    if state == "hide-apps" {
        // Scrolled to the end of All Apps, then Hide Apps: the list must not stay scrolled past its end.
        panel.show_all = true;
        panel.rebuild(true);
        panel.scroll_by(i32::MAX / 2);
        panel.show_all = false;
        panel.rebuild(false);
    }
    if state == "focus-moved" {
        panel.step(Move::Down);
        panel.step(Move::Right);
    }
    let (_, card) = panel.card_rect();
    let (w, h) = (area.right, area.bottom);
    // The stream behind, under the scrim's 35% black.
    let mut stream = image::imageops::resize(
        &window_image(1600, 1000, [0x3b, 0x4a, 0x63], [0x8f, 0xa8, 0xd8]),
        w as u32,
        h as u32,
        image::imageops::FilterType::Triangle,
    );
    for p in stream.pixels_mut() {
        for c in &mut p.0[..3] {
            *c = (*c as f32 * 0.65) as u8;
        }
    }
    unsafe {
        let screen = GetDC(None);
        let dc = CreateCompatibleDC(Some(screen));
        let back = dib(&stream).context("stream bitmap")?;
        let old = SelectObject(dc, back.into());
        let (cw, ch) = (card.right - card.left, card.bottom - card.top);
        let cdc = CreateCompatibleDC(Some(screen));
        let cbmp = CreateCompatibleBitmap(screen, cw, ch);
        let cold = SelectObject(cdc, cbmp.into());
        panel.paint(cdc);
        let r = panel.d(RADIUS * 2.);
        let region = CreateRoundRectRgn(card.left, card.top, card.right + 1, card.bottom + 1, r, r);
        SelectClipRgn(dc, Some(region));
        let _ = BitBlt(dc, card.left, card.top, cw, ch, Some(cdc), 0, 0, SRCCOPY);
        SelectClipRgn(dc, None);
        let _ = DeleteObject(region.into());
        SelectObject(cdc, cold);
        let _ = DeleteObject(cbmp.into());
        let _ = DeleteDC(cdc);
        SelectObject(dc, old);
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = vec![0u8; (w * h * 4) as usize];
        let lines = GetDIBits(
            dc,
            back,
            0,
            h as u32,
            Some(bits.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(back.into());
        let _ = DeleteDC(dc);
        ReleaseDC(None, screen);
        anyhow::ensure!(lines == h, "GetDIBits read {lines} of {h} lines");
        for p in bits.chunks_exact_mut(4) {
            p.swap(0, 2);
            p[3] = 255;
        }
        image::RgbaImage::from_raw(w as u32, h as u32, bits)
            .context("preview image")?
            .save(out)?;
    }
    Ok(())
}
/// A made-up window: a title bar, a sidebar and lines of "text".
fn window_image(w: u32, h: u32, base: [u8; 3], accent: [u8; 3]) -> image::RgbaImage {
    let mix = |a: [u8; 3], b: [u8; 3], t: f32| {
        let c = |i: usize| (a[i] as f32 + (b[i] as f32 - a[i] as f32) * t) as u8;
        image::Rgba([c(0), c(1), c(2), 255])
    };
    let bar = h / 12;
    let side = w / 5;
    image::RgbaImage::from_fn(w, h, |x, y| {
        if y < bar {
            let dot = (0..3).any(|i| {
                let (cx, cy) = (bar / 2 + i * bar * 2 / 3, bar / 2);
                let (dx, dy) = (x as i64 - cx as i64, y as i64 - cy as i64);
                dx * dx + dy * dy < (bar as i64 / 5).pow(2)
            });
            if dot {
                mix(accent, [255; 3], 0.3)
            } else {
                mix(base, [0; 3], 0.25)
            }
        } else if x < side {
            mix(base, accent, 0.18)
        } else {
            let row = (y - bar) / (h / 16);
            let in_line =
                (y - bar) % (h / 16) > h / 64 && (y - bar) % (h / 16) < h / 32 && x > side + w / 20;
            let end = side + w / 20 + (w - side) * (5 + (row * 7) % 5) as u32 / 12;
            if in_line && x < end && row > 0 {
                mix(base, [255; 3], 0.55)
            } else {
                mix(base, [255; 3], 0.88)
            }
        }
    })
}
/// A made-up app icon: a rounded square with a circle.
fn icon_image(color: [u8; 3]) -> image::RgbaImage {
    let n = 128i64;
    image::RgbaImage::from_fn(n as u32, n as u32, |x, y| {
        let (x, y) = (x as i64, y as i64);
        let r = 28;
        let (qx, qy) = (
            (x - r).min(0).abs().max((x - (n - 1 - r)).max(0)),
            (y - r).min(0).abs().max((y - (n - 1 - r)).max(0)),
        );
        if qx * qx + qy * qy > r * r {
            return image::Rgba([0, 0, 0, 0]);
        }
        let (dx, dy) = (x - n / 2, y - n / 2);
        if dx * dx + dy * dy < 30 * 30 {
            image::Rgba([255, 255, 255, 255])
        } else {
            image::Rgba([color[0], color[1], color[2], 255])
        }
    })
}
fn sample(state: &str) -> (Content, Library) {
    let apps = [
        ("Safari", "com.example.browser", [0x2f, 0x7c, 0xf6]),
        ("Code Editor", "com.example.editor", [0x6e, 0x4b, 0xd8]),
        ("Notes", "com.example.notes", [0xf2, 0xb7, 0x29]),
        ("Music", "com.example.music", [0xf2, 0x3b, 0x5a]),
        ("Maps", "com.example.maps", [0x3c, 0xb3, 0x71]),
        ("Calendar", "com.example.calendar", [0xe0, 0x4f, 0x3a]),
        ("Photos", "com.example.photos", [0xe8, 0x8a, 0x2c]),
    ];
    let titles: &[(u32, &str, usize)] = if state == "no-windows" {
        &[]
    } else {
        &[
            (11, "Release notes — Palmdesk", 0),
            (12, "Getting started", 0),
            (21, "SourcePicker.rs", 1),
            (31, "Shopping list", 2),
            (32, "Meeting notes", 2),
            (41, "Up Next", 3),
        ]
    };
    let mut library = Library::default();
    for (_, bundle, color) in &apps {
        library
            .icons
            .insert((*bundle).into(), picture(icon_image(*color)));
    }
    let windows = titles
        .iter()
        .map(|(id, title, app)| {
            let (name, bundle, color) = apps[*app];
            if *id != 32 {
                let base = if *app == 1 {
                    [0x26, 0x28, 0x30]
                } else {
                    [0xf4, 0xf5, 0xf7]
                };
                library
                    .thumbnails
                    .insert(*id, picture(window_image(832, 528, base, color)));
            }
            HostWindow {
                id: *id,
                title: (*title).into(),
                app_name: name.into(),
                bundle_id: bundle.into(),
            }
        })
        .collect::<Vec<_>>();
    library.apps = apps
        .iter()
        .map(|(n, b, _)| HostApp {
            name: (*n).into(),
            bundle_id: (*b).into(),
        })
        .collect();
    let locked = state == "locked";
    let content = Content {
        host: "MacBook Pro".into(),
        active: if windows.is_empty() || locked {
            StreamSource::Desktop {}
        } else {
            StreamSource::Window { id: 21 }
        },
        windows,
        displays: Some(Displays {
            current: 1,
            count: 2,
            name: None,
        }),
        locked,
    };
    (content, library)
}
fn picture(rgba: image::RgbaImage) -> Picture {
    Picture {
        rgba,
        scaled: RefCell::new(None),
    }
}
