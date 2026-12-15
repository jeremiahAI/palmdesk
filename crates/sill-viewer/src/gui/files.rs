//! The stream window's files: Send Files and Get Files in the Source menu, files dropped on the stream, and
//! the chip under the toolbar that follows a transfer either way. The transfer itself is `crate::transfer`,
//! on the session's thread; this draws what its `State` says and hands the person's choices back.
use super::*;
use crate::{
    clipboard::Note,
    transfer::{self, Button, Chip, State},
};
use windows::Win32::{
    System::Com::*,
    UI::Shell::*,
};

pub(super) const SEND_FILES: usize = 233;
pub(super) const GET_FILES: usize = 234;
pub(super) const CHIP_SURFACE: usize = 235;
const CHIP_ENTER: f64 = 0.18;
/// A static control that tells its parent of clicks (STN_CLICKED).
const SS_NOTIFY: u32 = 0x100;

pub(super) struct Files {
    pub state: Option<State>,
    /// The chip on screen, and since when (an ended transfer's chip goes after `RESULT_LIFETIME`).
    pub(super) shown: Option<(Chip, Instant)>,
    /// The Open dialog for Send Files is up (on a thread of its own).
    picking: Arc<AtomicBool>,
    /// Laid out under the clipboard's note, which was showing.
    under_note: bool,
    pub surface: HWND,
}
impl Files {
    pub fn new() -> Self {
        Self {
            state: None,
            shown: None,
            picking: Arc::new(AtomicBool::new(false)),
            under_note: false,
            surface: HWND::default(),
        }
    }
}
impl App {
    /// A session starts: the chip's surface, and the stream window takes dropped files.
    pub(super) fn files_start(&mut self) -> Result<()> {
        self.files.state = None;
        // An Open dialog left from the last session keeps its own flag: this one's Send Files isn't grayed.
        self.files.picking = Arc::new(AtomicBool::new(false));
        if self.files.surface.is_invalid() {
            self.files.surface = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    None,
                    WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(SS_OWNERDRAW | SS_NOTIFY),
                    0,
                    0,
                    1,
                    1,
                    Some(self.hwnd),
                    Some(HMENU(CHIP_SURFACE as *mut _)),
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?
            };
            unsafe {
                DragAcceptFiles(self.hwnd, true);
                // An elevated viewer still takes a drop from Explorer.
                for msg in [WM_DROPFILES, WM_COPYDATA, 0x0049] {
                    let _ = ChangeWindowMessageFilterEx(self.hwnd, msg, MSGFLT_ALLOW, None);
                }
            }
        }
        self.hide_chip();
        Ok(())
    }
    pub(super) fn files_end(&mut self) {
        self.files.state = None;
        // A recording's note, saved as the session ended, stays to be read.
        if self.files.shown.as_ref().is_none_or(|(c, _)| c.id != super::record::CHIP_ID) {
            self.hide_chip();
        }
    }
    pub(super) fn files_event(&mut self, state: State) -> Result<()> {
        let shown_before = self
            .files
            .state
            .as_ref()
            .map(|s| (s.send.shown(), s.get.shown()));
        let shown_now = (state.send.shown(), state.get.shown());
        let chip = state.chip.clone();
        self.files.state = Some(state);
        if shown_before != Some(shown_now) && !self.menu_open && !self.menu_exiting {
            // The Source menu is rebuilt with the items the host now offers.
            self.catalog(serde_json::Value::Null)?;
        } else {
            self.files_menu();
        }
        match chip {
            Some(c) => self.show_chip(c),
            None => self.hide_chip(),
        }
        Ok(())
    }
    /// The Source menu's files items, after the clipboard's.
    pub(super) fn files_menu_items(&self) -> Result<()> {
        let Some(s) = &self.files.state else {
            return Ok(());
        };
        if !s.send.shown() && !s.get.shown() {
            return Ok(());
        }
        unsafe {
            AppendMenuW(self.source_menu, MF_SEPARATOR, 0, None)?;
        }
        let host = self.host_name().replace('&', "&&");
        if s.send.shown() {
            append(
                self.source_menu,
                SEND_FILES,
                &format!("Send files to {host}\u{2026}"),
            )?;
        }
        if s.get.shown() {
            append(
                self.source_menu,
                GET_FILES,
                &format!("Get files from {host}\u{2026}"),
            )?;
        }
        self.files_menu();
        Ok(())
    }
    fn files_menu(&self) {
        let Some(s) = &self.files.state else { return };
        let picking = self.files.picking.load(Ordering::Acquire);
        for (id, on) in [
            (SEND_FILES, s.send.enabled() && !picking),
            (GET_FILES, s.get.enabled()),
        ] {
            unsafe {
                let _ = EnableMenuItem(
                    self.source_menu,
                    id as u32,
                    MF_BYCOMMAND | if on { MF_ENABLED } else { MF_GRAYED },
                );
            }
        }
    }
    /// Send files…: the Open dialog, many files at once; what is chosen goes to the session.
    pub(super) fn pick_files(&mut self) {
        if !self.files.state.as_ref().is_some_and(|s| s.send.enabled())
            || self.files.picking.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let (Some(commands), owner) = (self.commands.clone(), self.hwnd.0 as isize) else {
            self.files.picking.store(false, Ordering::Release);
            return;
        };
        let title = format!("Send files to {}", self.host_name());
        let picking = self.files.picking.clone();
        std::thread::spawn(move || {
            match open_dialog(HWND(owner as *mut _), &title) {
                Ok(paths) if !paths.is_empty() => {
                    tracing::info!(
                        "files: {} chosen to send",
                        sill_core::files::count(paths.len())
                    );
                    let _ = commands.send(Command::SendFiles(paths));
                }
                Ok(_) => {}
                Err(e) => tracing::warn!("files: the Open dialog failed: {e:#}"),
            }
            picking.store(false, Ordering::Release);
        });
    }
    pub(super) fn get_files(&mut self) {
        if self.files.state.as_ref().is_some_and(|s| s.get.enabled()) {
            self.send(Command::GetFiles);
        }
    }
    /// Files dropped on the stream window.
    pub(super) fn dropped(&mut self, drop: HDROP) {
        let mut paths = vec![];
        unsafe {
            let n = DragQueryFileW(drop, u32::MAX, None);
            for i in 0..n {
                let len = DragQueryFileW(drop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                let got = DragQueryFileW(drop, i, Some(&mut buf)) as usize;
                paths.push(PathBuf::from(String::from_utf16_lossy(
                    &buf[..got.min(len)],
                )));
            }
            DragFinish(drop);
        }
        if paths.is_empty() || !self.is_stream || self.commands.is_none() {
            return;
        }
        let host = self.host_name();
        let send = self
            .files
            .state
            .as_ref()
            .map_or(transfer::Offering::Hidden, |s| s.send);
        match transfer::unavailable(send, &host) {
            None => {
                tracing::info!(
                    "files: {} dropped on the stream",
                    sill_core::files::count(paths.len())
                );
                self.send(Command::SendFiles(paths));
            }
            Some(why) => self.show_note(Note {
                text: why,
                warning: true,
            }),
        }
    }

    // MARK: The chip

    pub(super) fn show_chip(&mut self, chip: Chip) {
        if self.files.surface.is_invalid() || self.reconnecting.is_some() {
            return;
        }
        let since = match &self.files.shown {
            // The same transfer moving on keeps its place; a new one enters.
            Some((old, at)) if old.id == chip.id && old.running() == chip.running() => *at,
            Some((old, _)) if old.id == chip.id => {
                Instant::now() - Duration::from_secs_f64(CHIP_ENTER)
            }
            _ => Instant::now(),
        };
        if self
            .files
            .shown
            .as_ref()
            .is_some_and(|(old, at)| old == &chip && *at == since)
        {
            return;
        }
        self.files.shown = Some((chip, since));
        self.layout_chip();
        unsafe {
            let _ = effects::position(
                self.files.surface,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = effects::show(self.files.surface, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(self.files.surface), None, false);
        }
    }
    pub(super) fn hide_chip(&mut self) {
        self.files.shown = None;
        if !self.files.surface.is_invalid() {
            unsafe {
                let _ = effects::show(self.files.surface, SW_HIDE);
            }
        }
    }
    /// Every timer tick while streaming: an ended transfer's chip goes, an entering one slides in, and it
    /// moves under the clipboard's note while one shows.
    pub(super) fn files_tick(&mut self) {
        let Some((chip, at)) = &self.files.shown else {
            return;
        };
        let age = at.elapsed().as_secs_f64();
        let under = self.sync.note.is_some();
        if !chip.running() && age >= transfer::RESULT_LIFETIME {
            self.hide_chip();
        } else if (age < CHIP_ENTER + 0.05 && ui::animations()) || under != self.files.under_note {
            self.layout_chip();
        }
    }
    /// As wide as its title and buttons need, from 320 to 560 points, and never wider than the window.
    fn chip_size(&self) -> (i32, i32) {
        let d = |n| self.theme.d(n);
        let mut client = RECT::default();
        let wanted = unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
            let Some((chip, _)) = &self.files.shown else { return (d(320.), d(58.)) };
            let dc = GetDC(Some(self.hwnd));
            let text = text_width(dc, &self.theme, &chip.title, 12., 600)
                .max(chip.detail.as_deref().map_or(0, |t| text_width(dc, &self.theme, t, 11., 400)));
            let buttons: i32 = chip.buttons.iter().map(|b| text_width(dc, &self.theme, b.label(), 12., 600) + d(26.)).sum();
            ReleaseDC(Some(self.hwnd), dc);
            d(40.) + text + d(12.) + buttons + d(10.)
        };
        (wanted.clamp(d(320.), d(560.)).min(client.right - d(32.)).max(d(200.)), d(58.))
    }
    pub(super) fn layout_chip(&mut self) {
        self.files.under_note = self.sync.note.is_some();
        let Some((_, at)) = &self.files.shown else {
            return;
        };
        let d = |n| self.theme.d(n);
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        let (width, height) = self.chip_size();
        let enter = if ui::animations() {
            crate::design::ease_out((at.elapsed().as_secs_f64() / CHIP_ENTER).min(1.))
        } else {
            1.
        };
        let below_note = if self.files.under_note { d(36.) } else { 0 };
        let y = d(60.) + below_note - (d(6.) as f64 * (1. - enter)).round() as i32;
        unsafe {
            let _ = effects::move_window(
                self.files.surface,
                (client.right - width) / 2,
                y,
                width,
                height,
                true,
            );
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, d(16.), d(16.));
            if SetWindowRgn(self.files.surface, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
        }
    }
    /// The chip's buttons, right to left from its right edge, as painted and as clicked.
    fn chip_buttons(&self, dc: HDC, chip: &Chip, width: i32, height: i32) -> Vec<(Button, RECT)> {
        let d = |n| self.theme.d(n);
        let mut right = width - d(10.);
        let mut out = vec![];
        for b in chip.buttons.iter().rev() {
            let w = text_width(dc, &self.theme, b.label(), 12., 600) + d(20.);
            let r = ui::rect(right - w, (height - d(28.)) / 2, w, d(28.));
            right -= w + d(6.);
            out.push((*b, r));
        }
        out
    }
    pub(super) fn paint_chip(&self, dc: HDC, r: RECT) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let bg = ui::rgb(0x292c32);
        ui::fill(dc, r, bg);
        let Some((chip, _)) = &self.files.shown else {
            return;
        };
        let edge = if chip.warns {
            ui::mix(bg, p.warn, 0.35)
        } else {
            ui::rgb(0x3e4148)
        };
        ui::rounded(dc, r, d(8.), d(1.), bg, edge);
        let (glyph, color) = if chip.warns {
            ("\u{e7ba}", p.warn)
        } else if chip.done {
            ("\u{e73e}", p.ok)
        } else if chip.waiting {
            ("\u{e916}", p.muted)
        } else if chip.title.starts_with("Sending") {
            ("\u{e898}", p.accent)
        } else {
            ("\u{e896}", p.accent)
        };
        t.icon(dc, glyph, ui::rect(d(12.), 0, d(20.), r.bottom), 14., color);
        let buttons = self.chip_buttons(dc, chip, r.right, r.bottom);
        let text_right = buttons
            .last()
            .map_or(r.right - d(12.), |(_, b)| b.left - d(8.));
        let left = d(40.);
        let width = text_right - left;
        let one_line = chip.detail.is_none();
        if one_line {
            t.text(
                dc,
                &chip.title,
                ui::rect(left, 0, width, r.bottom),
                12.,
                600,
                p.text,
                DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
            );
        } else {
            t.text(
                dc,
                &chip.title,
                ui::rect(left, d(11.), width, d(18.)),
                12.,
                600,
                p.text,
                DT_SINGLELINE | DT_END_ELLIPSIS,
            );
            if let Some(detail) = &chip.detail {
                t.text(
                    dc,
                    detail,
                    ui::rect(left, d(29.), width, d(16.)),
                    11.,
                    400,
                    p.muted,
                    DT_SINGLELINE | DT_END_ELLIPSIS,
                );
            }
        }
        if let Some(f) = chip.fraction {
            let track = ui::rect(left, r.bottom - d(9.), width, d(3.));
            ui::fill(dc, track, ui::rgb(0x3e4148));
            let filled = ((track.right - track.left) as f64 * f.clamp(0., 1.)).round() as i32;
            if filled > 0 {
                ui::fill(dc, ui::rect(track.left, track.top, filled, d(3.)), p.accent);
            }
        }
        for (b, br) in buttons {
            let primary = matches!(b, Button::Save | Button::ShowInFolder);
            let fill = if primary { p.accent } else { ui::rgb(0x3e4148) };
            ui::rounded(dc, br, d(5.), 0, fill, fill);
            // The flyout's ink on its accent button: the chip is always dark.
            let ink = if primary { ui::rgb(0x16181c) } else { p.text };
            t.text(
                dc,
                b.label(),
                br,
                12.,
                600,
                ink,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE,
            );
        }
    }
    /// A click on the chip: one of its buttons, by where the pointer is.
    pub(super) fn chip_clicked(&mut self) {
        let Some((chip, _)) = self.files.shown.clone() else {
            return;
        };
        let mut point = POINT::default();
        let mut r = RECT::default();
        let hit = unsafe {
            let _ = GetCursorPos(&mut point);
            let _ = ScreenToClient(self.files.surface, &mut point);
            let _ = GetClientRect(self.files.surface, &mut r);
            let dc = GetDC(Some(self.files.surface));
            let buttons = self.chip_buttons(dc, &chip, r.right, r.bottom);
            ReleaseDC(Some(self.files.surface), dc);
            buttons.into_iter().find(|(_, b)| {
                point.x >= b.left && point.x < b.right && point.y >= b.top && point.y < b.bottom
            })
        };
        match hit.map(|(b, _)| b) {
            Some(Button::ShowInFolder) => {
                show_in_folder(&chip.kept);
                self.hide_chip();
            }
            Some(b) => self.send(Command::Files(b)),
            // A click elsewhere on an ended chip puts it away.
            None if !chip.running() => self.hide_chip(),
            None => {}
        }
    }
}

fn text_width(dc: HDC, theme: &ui::Theme, text: &str, size: f64, weight: i32) -> i32 {
    unsafe {
        let font = ui::font(theme.dpi, size, weight, &theme.face);
        let old = SelectObject(dc, font.into());
        let mut r = RECT::default();
        DrawTextW(
            dc,
            &mut text.encode_utf16().collect::<Vec<_>>(),
            &mut r,
            DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX,
        );
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        r.right - r.left
    }
}

/// The Open dialog for many files, on this thread (its own apartment); nothing when the person cancels.
fn open_dialog(owner: HWND, title: &str) -> Result<Vec<PathBuf>> {
    unsafe {
        let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
        let result = (|| -> Result<Vec<PathBuf>> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            dialog.SetOptions(
                dialog.GetOptions()?
                    | FOS_ALLOWMULTISELECT
                    | FOS_FILEMUSTEXIST
                    | FOS_FORCEFILESYSTEM,
            )?;
            dialog.SetTitle(&windows::core::HSTRING::from(title))?;
            dialog.SetOkButtonLabel(w!("Send"))?;
            if dialog.Show(Some(owner)).is_err() {
                return Ok(vec![]);
            }
            let items = dialog.GetResults()?;
            let mut paths = vec![];
            for i in 0..items.GetCount()? {
                let name = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                paths.push(PathBuf::from(name.to_string()?));
                CoTaskMemFree(Some(name.0 as _));
            }
            Ok(paths)
        })();
        if com.is_ok() {
            CoUninitialize();
        }
        result
    }
}

/// Explorer, with the one kept file selected, or Downloads for several.
fn show_in_folder(kept: &[PathBuf]) {
    use std::os::windows::process::CommandExt;
    let mut explorer = std::process::Command::new("explorer.exe");
    match kept {
        [one] => explorer.raw_arg(format!("/select,\"{}\"", one.display())),
        // A recording's parts are side by side: their folder.
        [first, ..] if first.parent().is_some_and(|f| f == crate::recording::folder()) => {
            explorer.arg(crate::recording::folder())
        }
        _ => explorer.arg(transfer::downloads()),
    };
    if let Err(e) = explorer.spawn() {
        tracing::warn!("files: could not open Explorer: {e}");
    }
}
