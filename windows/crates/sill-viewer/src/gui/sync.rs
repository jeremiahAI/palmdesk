//! The stream window's sound and clipboard: the toolbar's speaker, a host's Mute, the clipboard
//! both ways and the note under the toolbar. The rules are `crate::sound` and `crate::clipboard`.
use crate::design::colors;
use super::*;
use windows::Win32::System::DataExchange::AddClipboardFormatListener;
use crate::{
    clipboard::{self as rules, Note, Send, Switches},
    sound::{HostSound, Speaker},
};

pub(super) const SPEAKER: usize = 228;
pub(super) const NOTE_SURFACE: usize = 229;
pub(super) const MUTE_MENU: usize = 230;
pub(super) const SHARE_CLIPBOARD: usize = 231;
pub(super) const CLIPBOARD_IMAGES: usize = 232;
/// How long the host has to turn Send Audio on after the speaker asks.
const ASKING: Duration = Duration::from_secs(5);
const FLASH: f64 = 0.25;
const NOTE_ENTER: f64 = 0.18;

struct Receipt {
    bytes: [u8; rules::RECEIPT_LEN],
    sent: Instant,
    wait: f64,
}
pub(super) struct Sync {
    /// Shared with the sound's thread: muted, it decodes nothing and holds no device.
    pub muted: Arc<AtomicBool>,
    pub sound: HostSound,
    asking: Option<Instant>,
    flash: Option<Instant>,
    /// The window list's `clipboard`.
    generation: Option<u64>,
    switches: Switches,
    /// Subscribed, and whether for images too.
    subscribed: Option<bool>,
    /// The clipboard sequence last sent or written from the host.
    dealt: Option<u32>,
    left_front: Option<Instant>,
    receipt: Option<Receipt>,
    receipts: u64,
    /// The worst round trip this session, for a receipt's wait.
    worst_rtt: i64,
    /// The host's copy on this PC's clipboard and when it goes.
    expiry: Option<(u32, Instant)>,
    pub note: Option<(Note, Instant)>,
    pub surface: HWND,
}
impl Sync {
    pub fn new(directory: &std::path::Path) -> Self {
        Self {
            muted: Arc::new(AtomicBool::new(false)),
            sound: HostSound::None,
            asking: None,
            flash: None,
            generation: None,
            switches: Switches::load(directory),
            subscribed: None,
            dealt: None,
            left_front: None,
            receipt: None,
            receipts: 0,
            worst_rtt: 0,
            expiry: None,
            note: None,
            surface: HWND::default(),
        }
    }
    pub fn speaker(&self) -> Speaker {
        crate::sound::speaker(self.sound, self.muted.load(Ordering::Acquire))
    }
}
impl App {
    pub(super) fn host_name(&self) -> String {
        self.host.as_ref().map(|h| h.name.clone()).unwrap_or_else(|| "the device".into())
    }
    pub(super) fn in_front(&self) -> bool {
        (unsafe { GetForegroundWindow() }) == self.hwnd
    }
    /// A session starts: this host's Mute, and the clipboard's listener.
    pub(super) fn sync_start(&mut self, host: &SavedHost) -> Result<()> {
        let s = &mut self.sync;
        s.muted.store(host.muted, Ordering::Release);
        s.sound = HostSound::None;
        s.generation = None;
        s.subscribed = None;
        s.receipt = None;
        s.asking = None;
        s.worst_rtt = 0;
        if s.surface.is_invalid() {
            s.surface = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    None,
                    WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(SS_OWNERDRAW),
                    0,
                    0,
                    1,
                    1,
                    Some(self.hwnd),
                    Some(HMENU(NOTE_SURFACE as *mut _)),
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?
            };
            unsafe {
                let _ = AddClipboardFormatListener(self.hwnd);
            }
        }
        self.hide_note();
        Ok(())
    }
    /// A session ended: nothing more goes or comes until the next one.
    pub(super) fn sync_end(&mut self) {
        let s = &mut self.sync;
        s.subscribed = None;
        s.generation = None;
        s.receipt = None;
        s.asking = None;
        s.sound = HostSound::None;
        self.hide_note();
    }
    pub(super) fn sync_event(&mut self, event: Event) -> Result<()> {
        match event {
            Event::Sound(sound) => {
                let was = self.sync.sound;
                self.sync.sound = sound;
                if self.sync.asking.is_some() && sound == HostSound::Sending {
                    self.sync.asking = None;
                    self.sync.flash = ui::animations().then(Instant::now);
                }
                if was != sound {
                    tracing::info!(?sound, "host sound");
                    self.layout_toolbar(self.toolbar_visible)?;
                    self.speaker_changed();
                }
            }
            Event::Clipboard(payload) => self.host_copied(&payload),
            Event::Receipt(bytes) if self.sync.receipt.as_ref().is_some_and(|r| r.bytes == bytes) => {
                self.sync.receipt = None;
                let mac = self.host.as_ref().is_some_and(|h| h.os == crate::keymap::HostOs::Mac);
                self.show_note(Note::sent(&self.host_name(), mac));
            }
            _ => {}
        }
        Ok(())
    }
    /// The window list's word on the clipboard.
    pub(super) fn sync_catalog(&mut self, catalog: &serde_json::Value) {
        let generation = catalog["clipboard"].as_u64();
        let took = rules::host_takes(self.sync.generation);
        self.sync.generation = generation;
        self.update_subscription();
        if !took && rules::host_takes(generation) && self.in_front() {
            self.send_local();
        }
    }
    fn update_subscription(&mut self) {
        let s = &self.sync;
        let want = (s.switches.share && rules::host_takes(s.generation))
            .then(|| s.switches.images && rules::host_takes_images(s.generation));
        if want == s.subscribed {
            return;
        }
        match want {
            Some(images) => self.send(Command::Clipboard(rules::subscription(images), None)),
            None => self.send(Command::Clipboard(rules::stop(), None)),
        }
        tracing::info!(?want, "clipboard subscription");
        self.sync.subscribed = want;
    }
    /// The stream window came forward or went behind.
    pub(super) fn sync_activated(&mut self, active: bool) {
        if active {
            self.sync.left_front = None;
            self.send_local();
        } else {
            self.sync.left_front = Some(Instant::now());
        }
    }
    /// WM_CLIPBOARDUPDATE.
    pub(super) fn sync_clipboard_changed(&mut self) {
        if self.in_front() {
            self.send_local();
        }
    }
    /// This PC's copy to the host, once, with a receipt.
    fn send_local(&mut self) {
        let s = &self.sync;
        let sequence = clip::sequence();
        if !rules::sends(
            sequence,
            s.dealt,
            s.switches.share,
            s.generation,
            self.commands.is_some() && s.subscribed.is_some(),
            false,
        ) {
            return;
        }
        let images = s.subscribed == Some(true);
        let local = match clip::read(self.hwnd, images) {
            Ok(local) => local,
            Err(e) => {
                tracing::info!("clipboard read: {e:#}");
                return;
            }
        };
        self.sync.dealt = Some(sequence);
        if local.private || local.own {
            return;
        }
        let send = match (&local.text, &local.png) {
            (Some(text), _) => rules::text(text),
            (None, Some(png)) => rules::image(png),
            _ => Send::Nothing,
        };
        let host = self.host_name();
        match send {
            Send::Payload(payload) => {
                self.sync.receipts += 1;
                let mut bytes = [0; rules::RECEIPT_LEN];
                bytes[..8].copy_from_slice(&self.sync.receipts.to_be_bytes());
                bytes[8..].copy_from_slice(&(sequence as u64).to_be_bytes());
                self.sync.receipt = Some(Receipt {
                    bytes,
                    sent: Instant::now(),
                    wait: rules::receipt_wait(self.sync.worst_rtt, payload.len()),
                });
                tracing::info!(bytes = payload.len(), "clipboard: sent to host");
                self.send(Command::Clipboard(payload, Some(bytes)));
            }
            Send::TooLong => self.show_note(Note::too_long(&host)),
            Send::TooBig => self.show_note(Note::too_big(&host)),
            Send::Nothing => {}
        }
    }
    /// A host's copy: written only while this window is in front, or just after.
    fn host_copied(&mut self, payload: &[u8]) {
        let Some(copy) = rules::from_host(payload, self.sync.subscribed == Some(true)) else {
            return;
        };
        let left = self.sync.left_front.map(|t| -t.elapsed().as_secs_f64());
        if !rules::writes(self.in_front(), left, 0.) {
            tracing::info!("clipboard: host copy dropped, window behind");
            return;
        }
        match clip::write(self.hwnd, &copy) {
            Ok(sequence) => {
                self.sync.dealt = Some(sequence);
                self.sync.expiry =
                    Some((sequence, Instant::now() + Duration::from_secs_f64(rules::EXPIRY)));
                tracing::info!("clipboard: copied from host");
                self.show_note(Note::copied(&self.host_name()));
            }
            Err(e) => tracing::warn!("clipboard write: {e:#}"),
        }
    }
    /// The speaker's click: mute and unmute, or ask the host for its sound.
    pub(super) fn speaker_click(&mut self) {
        match self.sync.speaker() {
            Speaker::On | Speaker::Muted => self.toggle_mute(),
            Speaker::Unavailable if self.sync.asking.is_none() => {
                self.sync.asking = Some(Instant::now());
                self.send(Command::SendAudio);
                self.speaker_changed();
            }
            _ => {}
        }
    }
    pub(super) fn toggle_mute(&mut self) {
        if self.sync.sound != HostSound::Sending {
            return;
        }
        let muted = !self.sync.muted.load(Ordering::Acquire);
        self.sync.muted.store(muted, Ordering::Release);
        if let Some(h) = self.host.as_mut() {
            h.muted = muted;
        }
        self.send(Command::Mute(muted));
        tracing::info!(muted, "mute");
        self.speaker_changed();
        if !self.toolbar_visible {
            self.show_note(Note::muted(&self.host_name(), muted));
        }
    }
    pub(super) fn toggle_switch(&mut self, id: usize) {
        let s = &mut self.sync.switches;
        if id == SHARE_CLIPBOARD {
            s.share = !s.share;
        } else {
            s.images = !s.images;
        }
        if let Err(e) = self.sync.switches.save(&self.directory) {
            tracing::warn!("clipboard switches: {e:#}");
        }
        self.update_subscription();
        self.sync_menu();
    }
    /// The Source menu's sound and clipboard items, after its display items.
    pub(super) fn sync_menu_items(&self) -> Result<()> {
        unsafe {
            AppendMenuW(self.source_menu, MF_SEPARATOR, 0, None)?;
        }
        append(self.source_menu, MUTE_MENU, &format!("Mute {}\tCtrl+Shift+M", self.host_name().replace('&', "&&")))?;
        append(self.source_menu, SHARE_CLIPBOARD, "Share clipboard")?;
        append(self.source_menu, CLIPBOARD_IMAGES, "Include images")?;
        self.sync_menu();
        Ok(())
    }
    fn sync_menu(&self) {
        let s = &self.sync;
        let check = |id: usize, on: bool| unsafe {
            CheckMenuItem(self.source_menu, id as u32, (MF_BYCOMMAND | if on { MF_CHECKED } else { MF_UNCHECKED }).0);
        };
        check(MUTE_MENU, s.muted.load(Ordering::Acquire));
        check(SHARE_CLIPBOARD, s.switches.share);
        check(CLIPBOARD_IMAGES, s.switches.images);
        let enable = |id: usize, on: bool| unsafe {
            let _ = EnableMenuItem(self.source_menu, id as u32, MF_BYCOMMAND | if on { MF_ENABLED } else { MF_GRAYED });
        };
        enable(MUTE_MENU, s.sound == HostSound::Sending);
        unsafe {
            let _ = EnableMenuItem(
                self.source_menu,
                CLIPBOARD_IMAGES as u32,
                MF_BYCOMMAND
                    | if s.switches.share && rules::host_takes_images(s.generation) {
                        MF_ENABLED
                    } else {
                        MF_GRAYED
                    },
            );
        }
    }
    pub(super) fn speaker_changed(&self) {
        self.invalidate_toolbar_button(SPEAKER);
        self.sync_menu();
        let Some(h) = self.toolbar_button(SPEAKER) else { return };
        let host = self.host_name();
        let text = if self.sync.asking.is_some() {
            format!("Asking {host} to send audio…")
        } else {
            crate::sound::tooltip(self.sync.speaker(), &host)
        };
        let mut tip = wide(&text);
        let tool = TTTOOLINFOW {
            cbSize: std::mem::size_of::<TTTOOLINFOW>() as u32,
            hwnd: self.toolbar_panel,
            uId: h.0 as usize,
            lpszText: windows::core::PWSTR(tip.as_mut_ptr()),
            ..Default::default()
        };
        unsafe {
            smsg(self.tooltip, TTM_UPDATETIPTEXTW, WPARAM(0), LPARAM((&tool as *const TTTOOLINFOW) as isize));
        }
    }
    /// Every timer tick while streaming.
    pub(super) fn sync_tick(&mut self) {
        let host = self.host_name();
        if let Some(rtt) = self.stats["rtt_ms"].as_i64() {
            self.sync.worst_rtt = self.sync.worst_rtt.max(rtt);
        }
        if let Some((age, lifetime)) =
            self.sync.note.as_ref().map(|(n, at)| (at.elapsed().as_secs_f64(), n.seconds()))
        {
            if age >= lifetime {
                self.hide_note();
            } else if age < NOTE_ENTER + 0.05 && ui::animations() {
                self.layout_note();
            }
        }
        if let Some(r) = &self.sync.receipt
            && r.sent.elapsed().as_secs_f64() > r.wait
        {
            self.sync.receipt = None;
            if self.reconnecting.is_none() {
                self.show_note(Note::not_sent(&host));
            }
        }
        if self.sync.asking.is_some_and(|t| t.elapsed() > ASKING) {
            self.sync.asking = None;
            self.speaker_changed();
            self.show_note(Note::send_audio_refused(&host));
        }
        if let Some(t) = self.sync.flash {
            self.invalidate_toolbar_button(SPEAKER);
            if t.elapsed().as_secs_f64() > FLASH {
                self.sync.flash = None;
            }
        }
        if let Some((sequence, at)) = self.sync.expiry
            && Instant::now() >= at
        {
            self.sync.expiry = None;
            if let Err(e) = clip::clear(self.hwnd, sequence) {
                tracing::info!("clipboard expiry: {e:#}");
            }
        }
    }
    /// The stream window closes: a host's copy still on the clipboard goes now, not later.
    pub(super) fn sync_close(&mut self) {
        if let Some((sequence, _)) = self.sync.expiry.take()
            && let Err(e) = clip::clear(self.hwnd, sequence)
        {
            tracing::info!("clipboard expiry: {e:#}");
        }
    }
    pub(super) fn show_note(&mut self, note: Note) {
        if self.reconnecting.is_some() || self.dialog.is_some() || self.sync.surface.is_invalid() {
            return;
        }
        // A new note replaces the one showing, in place.
        let replacing = self.sync.note.as_ref().is_some_and(|(_, at)| at.elapsed().as_secs_f64() > NOTE_ENTER);
        let at = if replacing {
            Instant::now() - Duration::from_secs_f64(NOTE_ENTER)
        } else {
            Instant::now()
        };
        self.sync.note = Some((note, at));
        self.layout_note();
        unsafe {
            let _ = effects::position(self.sync.surface, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = effects::show(self.sync.surface, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(self.sync.surface), None, false);
        }
    }
    pub(super) fn hide_note(&mut self) {
        self.sync.note = None;
        if !self.sync.surface.is_invalid() {
            unsafe {
                let _ = effects::show(self.sync.surface, SW_HIDE);
            }
        }
    }
    /// The note's pill: centred 8 dip under the toolbar, as wide as its words.
    pub(super) fn layout_note(&self) {
        let Some((note, at)) = &self.sync.note else { return };
        let d = |n| self.theme.d(n);
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        let glyph = if note.warning { d(20.) } else { 0 };
        let width = (self.note_text_width(&note.text) + glyph + d(24.))
            .min(d(460.))
            .min(client.right - d(32.))
            .max(d(80.));
        let enter = if ui::animations() {
            crate::design::ease_out((at.elapsed().as_secs_f64() / NOTE_ENTER).min(1.))
        } else {
            1.
        };
        let y = d(60.) - (d(6.) as f64 * (1. - enter)).round() as i32;
        let height = d(28.);
        unsafe {
            let _ = effects::move_window(self.sync.surface, (client.right - width) / 2, y, width, height, true);
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, height, height);
            if SetWindowRgn(self.sync.surface, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
        }
    }
    fn note_text_width(&self, text: &str) -> i32 {
        unsafe {
            let dc = GetDC(Some(self.hwnd));
            let font = ui::font(self.theme.dpi, 12., 400, &self.theme.face);
            let old = SelectObject(dc, font.into());
            let mut r = RECT::default();
            DrawTextW(dc, &mut text.encode_utf16().collect::<Vec<_>>(), &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
            SelectObject(dc, old);
            let _ = DeleteObject(font.into());
            ReleaseDC(Some(self.hwnd), dc);
            r.right - r.left
        }
    }
    pub(super) fn paint_note(&self, dc: HDC, r: RECT) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let bg = ui::rgb(colors::COAL);
        ui::fill(dc, r, bg);
        let Some((note, _)) = &self.sync.note else { return };
        let mut left = d(12.);
        if note.warning {
            ui::rounded(dc, r, r.bottom / 2, d(1.), bg, ui::mix(bg, p.warn, 0.35));
            t.icon(dc, "\u{e7ba}", ui::rect(d(10.), 0, d(16.), r.bottom), 12., p.warn);
            left = d(30.);
        }
        t.text(
            dc,
            &note.text,
            ui::rect(left, 0, r.right - left - d(12.), r.bottom),
            12.,
            400,
            p.text,
            DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | if note.warning { DT_LEFT } else { DT_CENTER },
        );
    }
    /// The speaker in the toolbar: on, muted (a neutral chip), or dimmed with a warn dot while
    /// the host sends no sound.
    pub(super) fn draw_speaker(&self, dc: HDC, r: RECT, bg: COLORREF) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let flash = self.sync.flash.map_or(0., |at| {
            1. - crate::design::ease_out((at.elapsed().as_secs_f64() / FLASH).min(1.))
        });
        if flash > 0. {
            ui::rounded(dc, r, d(5.), 0, ui::mix(bg, p.stroke, flash), bg);
        }
        let dim = ui::mix(bg, p.muted, 0.6);
        match self.sync.speaker() {
            Speaker::Hidden => {}
            Speaker::On => t.icon(dc, "\u{e767}", r, 14., p.text),
            Speaker::Muted => {
                ui::rounded(dc, r, d(5.), d(1.), ui::rgb(colors::ASH), bg);
                t.icon(dc, "\u{e74f}", r, 14., p.text);
            }
            Speaker::Unavailable => {
                t.icon(dc, "\u{e767}", r, 14., dim);
                if self.sync.asking.is_none() {
                    let (cx, cy, rr) = (r.left + d(21.), r.top + d(7.), d(3.));
                    ui::rounded(dc, ui::rect(cx - rr - d(1.), cy - rr - d(1.), 2 * rr + d(2.), 2 * rr + d(2.)), rr + d(1.), 0, bg, bg);
                    ui::rounded(dc, ui::rect(cx - rr, cy - rr, 2 * rr, 2 * rr), rr, 0, p.warn, p.warn);
                }
            }
        }
    }
}
