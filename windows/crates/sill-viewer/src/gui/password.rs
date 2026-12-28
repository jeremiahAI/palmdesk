//! The Mac's password sheets (kinds 64–66): a banner while one is up, the toolbar's key while
//! one is up or a password field has the keyboard, and the Password dialog (Ctrl+Shift+P) that
//! sends a password as kind 66, once, to a host that has sent a kind 65 on this connection.
use crate::design::colors;
use super::*;
use crate::clipboard::Note;
use sill_core::payloads::{
    PromptAction, PromptKind, PromptResult, SecretText, SystemPrompt, TextFocus,
};
use zeroize::Zeroizing;

pub(super) const PASSWORD: usize = 290;
pub(super) const BANNER: usize = 291;
pub(super) const SEND_NO_RETURN: usize = 292;
const REMEMBER: usize = 293;
pub(super) const BANNER_TYPE: usize = 294;
pub(super) const FORGET: usize = 295;
const EM_SET_PASSWORD_CHAR: u32 = 0xCC;
const BM_GET_CHECK: u32 = 0xF0;
const BM_SET_CHECK: u32 = 0xF1;
const BS_AUTO_CHECKBOX: u32 = 3;
const SS_NOTIFY_CLICKS: u32 = 0x100;

struct PendingSave {
    host: String,
    prompt: SystemPrompt,
    sealed: Vec<u8>,
    sent: std::time::Instant,
    answer: u64,
    typed: bool,
}

#[derive(Default)]
pub(super) struct State {
    /// A kind 65 came on this connection: the host takes kind 66.
    heard: bool,
    /// The sheet up on the Mac.
    prompt: Option<SystemPrompt>,
    /// A password field has the Mac's keyboard (kind 64's `secure`).
    secure: bool,
    pub banner: HWND,
    type_button: HWND,
    dismissed: bool,
    pending: Option<PendingSave>,
    sends: u64,
    answers: u64,
    forget: HWND,
    saved_attempt: Option<(SystemPrompt, std::time::Instant)>,
    /// The dialog's Remember on this PC.
    remember: HWND,
    dialog_prompt: Option<SystemPrompt>,
    dialog_host: Option<String>,
}

fn note(result: PromptResult) -> Note {
    let (text, warning) = match result {
        PromptResult::Typed => ("Typed on the Mac.", false),
        PromptResult::NotPasswordField => ("Nothing on the Mac was asking for a password.", true),
        PromptResult::Invalid => (
            "The Mac took nothing: the password was empty or too long.",
            true,
        ),
        PromptResult::TooSoon => ("Wait a second, then send it again.", true),
        PromptResult::Locked => ("The Mac is locked, and this PC may not type there.", true),
    };
    Note {
        text: text.into(),
        warning,
    }
}
/// The edit's text, its buffer zeroed, and the edit emptied.
fn take_text(edit: HWND) -> Zeroizing<String> {
    unsafe {
        let mut b = Zeroizing::new(vec![0u16; GetWindowTextLengthW(edit).max(0) as usize + 1]);
        let n = GetWindowTextW(edit, &mut b);
        let text = Zeroizing::new(String::from_utf16_lossy(&b[..n as usize]));
        set_text(edit, "");
        text
    }
}
#[allow(clippy::too_many_arguments)]
fn add(
    dialog: HWND,
    class: PCWSTR,
    label: &str,
    id: usize,
    style: WINDOW_STYLE,
    (x, y, width, height): (i32, i32, i32, i32),
    dpi: u32,
) -> Result<HWND> {
    let px = |n: i32| crate::design::px(n as f64, dpi);
    let child = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class,
            PCWSTR(wide(label).as_ptr()),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | style,
            px(x),
            px(y),
            px(width),
            px(height),
            Some(dialog),
            Some(HMENU(id as *mut _)),
            Some(GetModuleHandleW(None)?.into()),
            None,
        )?
    };
    ui::with_surface(dialog, |s| {
        s.placements
            .push((child, ui::RectPlacement(x, y, width, height)))
    });
    Ok(child)
}

impl App {
    /// A new connection, or none: nothing heard yet.
    pub(super) fn password_reset(&mut self) {
        self.password.heard = false;
        self.password.prompt = None;
        self.password.secure = false;
        self.password.dismissed = false;
        self.password.pending = None;
        self.password.sends = 0;
        self.password.answers = 0;
        self.password.saved_attempt = None;
        self.password.dialog_prompt = None;
        self.password.dialog_host = None;
        unsafe {
            let _ = effects::show(self.password.type_button, SW_HIDE);
        }
        if !self.password.banner.is_invalid() {
            unsafe {
                let _ = effects::show(self.password.banner, SW_HIDE);
            }
        }
        if self.dialog.as_ref().is_some_and(|d| d.password) {
            self.close_dialog();
        }
    }
    pub(super) fn password_button_shows(&self) -> bool {
        self.commands.is_some()
            && (self.password.secure || self.password.prompt.as_ref().is_some_and(SystemPrompt::takes_password))
    }
    pub(super) fn text_focus_event(&mut self, focus: TextFocus) -> Result<()> {
        let secure = focus.editable && focus.secure == Some(true);
        if secure != self.password.secure {
            self.password.secure = secure;
            self.layout_toolbar(self.toolbar_visible)?;
        }
        Ok(())
    }
    pub(super) fn system_prompt_event(&mut self, mut prompt: SystemPrompt) -> Result<()> {
        self.password.heard = true;
        let result = prompt.known_result();
        if let Some(result) = result {
            self.show_note(note(result));
        }
        prompt.result = None;
        let next = prompt.up.then_some(prompt);
        if next != self.password.prompt {
            self.password.dismissed = false;
            self.password.saved_attempt = None;
        }
        self.password.prompt = next;
        if result.is_some() {
            self.password.answers += 1;
        }
        if let Some(mut pending) = self.password.pending.take() {
            let matching_answer = result.is_some() && self.password.answers == pending.answer;
            let rejected = matching_answer && result != Some(PromptResult::Typed);
            if matching_answer {
                pending.typed = !rejected;
            }
            if pending.prompt.accepted(
                self.password.prompt.as_ref(),
                pending.typed,
                pending.sent.elapsed(),
            ) {
                if self.paired_password_host().as_deref() == Some(pending.host.as_str()) {
                    let replaced = crate::secrets::remembered(&self.directory, &pending.host);
                    if crate::secrets::commit(&self.directory, &pending.host, &pending.sealed)
                        .is_ok()
                    {
                        self.show_note(Note {
                            text: if replaced {
                                "Saved password updated"
                            } else {
                                "Password saved"
                            }
                            .into(),
                            warning: false,
                        });
                    }
                }
            } else if !rejected && pending.sent.elapsed().as_secs_f64() <= 6.0 {
                self.password.pending = Some(pending);
            }
        }
        if self.password.prompt.is_some() && self.password.banner.is_invalid() {
            self.password.banner = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    None,
                    WS_CHILD | WS_CLIPSIBLINGS | WINDOW_STYLE(SS_OWNERDRAW | SS_NOTIFY_CLICKS),
                    0,
                    0,
                    1,
                    1,
                    Some(self.hwnd),
                    Some(HMENU(BANNER as *mut _)),
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?
            };
        }
        if self.password.type_button.is_invalid() && !self.password.banner.is_invalid() {
            self.password.type_button = unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("BUTTON"),
                    w!("Type"),
                    WS_CHILD | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    Some(self.hwnd),
                    Some(HMENU(BANNER_TYPE as *mut _)),
                    Some(GetModuleHandleW(None)?.into()),
                    None,
                )?
            };
        }
        self.layout_toolbar(self.toolbar_visible)
    }
    fn paired_password_host(&self) -> Option<String> {
        let host = self.host.as_ref()?;
        if self.ledger.host.as_ref().and_then(|h| h.session_paired) == Some(false) {
            return None;
        }
        self.store()
            .load()
            .ok()?
            .iter()
            .any(|h| h.id == host.id)
            .then(|| host.id.clone())
    }
    fn saved_for_prompt(&self) -> bool {
        self.password
            .prompt
            .as_ref()
            .and_then(SystemPrompt::known_kind)
            == Some(PromptKind::Password)
            && self
                .paired_password_host()
                .is_some_and(|id| crate::secrets::remembered(&self.directory, &id))
    }
    fn banner_text(&self) -> Option<String> {
        let p = self
            .password
            .prompt
            .as_ref()
            .filter(|_| !self.password.dismissed)?;
        let mac = self.host_name();
        Some(match p.known_kind() {
            Some(PromptKind::TouchId) => format!("{mac} wants Touch ID"),
            Some(PromptKind::Passkey) => format!("A passkey is needed on {mac}"),
            Some(PromptKind::Field) => format!(
                "Password field in {}{}",
                p.app.as_deref().unwrap_or(&mac),
                p.site
                    .as_ref()
                    .map(|s| format!(" · {s}"))
                    .unwrap_or_default()
            ),
            _ if p.lock_screen == Some(true) => format!("{mac} is locked"),
            _ => p
                .app
                .as_ref()
                .map(|app| format!("{app} wants your Mac password"))
                .unwrap_or_else(|| format!("{mac} is asking for a password")),
        })
    }
    fn banner_action(&self) -> &'static str {
        match self
            .password
            .prompt
            .as_ref()
            .and_then(SystemPrompt::known_kind)
        {
            Some(PromptKind::TouchId) => "Use password",
            Some(PromptKind::Passkey) => "OK",
            Some(PromptKind::Password) if self.saved_for_prompt() => {
                if self.password.prompt.as_ref().and_then(|p| p.lock_screen) == Some(true) {
                    "Unlock"
                } else {
                    "Fill"
                }
            }
            _ => "Type",
        }
    }

    pub(super) fn password_banner_clicked(&mut self) -> Result<()> {
        let Some(prompt) = self.password.prompt.clone() else {
            return Ok(());
        };
        match prompt.known_kind() {
            Some(PromptKind::TouchId) => self.send(Command::PromptAction(PromptAction {
                action: Some("usePassword".into()),
            })),
            Some(PromptKind::Passkey) => {
                self.password.dismissed = true;
                self.layout_password_banner();
            }
            Some(PromptKind::Password) if self.saved_for_prompt() => {
                self.password.pending = None;
                self.password.saved_attempt = None;
                let Some(host) = self.paired_password_host() else {
                    return Ok(());
                };
                let generation = self.generation;
                if crate::secrets::verify_user(
                    self.hwnd.0 as isize,
                    &format!("Send the saved password for {}", self.host_name()),
                )? {
                    self.drain()?;
                    if generation != self.generation
                        || self.commands.is_none()
                        || self.password.prompt.as_ref() != Some(&prompt)
                        || self.paired_password_host().as_deref() != Some(host.as_str())
                    {
                        return Ok(());
                    }
                    if let Some(secret) = crate::secrets::recall(&self.directory, &host)? {
                        self.password.sends += 1;
                        self.send(Command::SecretText(
                            SecretText::new(secret.as_str().to_owned(), true).bound("password"),
                        ));
                        self.password.saved_attempt = Some((prompt, std::time::Instant::now()));
                    }
                }
            }
            _ => self.open_password()?,
        }
        Ok(())
    }

    pub(super) fn password_tick(&mut self) -> Result<()> {
        if self
            .password
            .pending
            .as_ref()
            .is_some_and(|p| p.sent.elapsed().as_secs_f64() > 6.0)
        {
            self.password.pending = None;
        }
        if self
            .password
            .saved_attempt
            .as_ref()
            .is_some_and(|p| p.1.elapsed().as_secs_f64() >= 4.0)
        {
            self.password.saved_attempt = None;
            self.show_note(Note {
                text: "The saved password didn't work".into(),
                warning: true,
            });
            self.open_password()?;
        }
        Ok(())
    }
    pub(super) fn layout_password_banner(&self) {
        let banner = self.password.banner;
        if banner.is_invalid() {
            return;
        }
        if self.banner_text().is_none() || self.commands.is_none() {
            unsafe {
                let _ = effects::show(banner, SW_HIDE);
                let _ = effects::show(self.password.type_button, SW_HIDE);
            }
            return;
        }
        let d = |n| self.theme.d(n);
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        let width = d(500.).min(client.right - d(32.)).max(d(120.));
        let height = d(if self.saved_for_prompt() { 52. } else { 40. });
        unsafe {
            let x = (client.right - width) / 2;
            let y = (client.bottom - height - d(12.)).max(0);
            let _ = effects::move_window(banner, x, y, width, height, true);
            if self.saved_for_prompt() {
                let _ = effects::move_window(
                    self.password.type_button,
                    x + width - d(64.),
                    y + d(8.),
                    d(56.),
                    height - d(16.),
                    true,
                );
                let _ = effects::show(self.password.type_button, SW_SHOWNOACTIVATE);
            } else {
                let _ = effects::show(self.password.type_button, SW_HIDE);
            }
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, height, height);
            if SetWindowRgn(banner, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
            let _ = effects::position(
                banner,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            let _ = effects::show(banner, SW_SHOWNOACTIVATE);
            if self.saved_for_prompt() {
                let _ = effects::position(
                    self.password.type_button,
                    Some(HWND_TOP),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
                );
            }
            let _ = InvalidateRect(Some(banner), None, false);
        }
    }
    pub(super) fn paint_password_banner(&self, dc: HDC, r: RECT) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let bg = ui::rgb(colors::COAL);
        ui::fill(dc, r, bg);
        ui::rounded(dc, r, r.bottom / 2, d(1.), bg, p.stroke);
        t.icon(
            dc,
            "\u{e8d7}",
            ui::rect(d(12.), 0, d(16.), r.bottom),
            12.,
            p.text,
        );
        if let Some(text) = self.banner_text() {
            t.text(
                dc,
                &text,
                ui::rect(
                    d(34.),
                    0,
                    r.right - d(160.),
                    if self.saved_for_prompt() {
                        r.bottom / 2
                    } else {
                        r.bottom
                    },
                ),
                12.,
                400,
                p.text,
                DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_LEFT,
            );
        }
        let inset = if self.saved_for_prompt() { 76. } else { 8. };
        t.text(
            dc,
            self.banner_action(),
            ui::rect(r.right - d(inset + 90.), 0, d(88.), r.bottom),
            12.,
            600,
            p.text,
            DT_VCENTER | DT_SINGLELINE | DT_LEFT,
        );
        if self.saved_for_prompt() {
            t.text(
                dc,
                "Saved password ready",
                ui::rect(d(34.), r.bottom / 2, r.right - d(160.), r.bottom / 2),
                11.,
                400,
                p.text,
                DT_SINGLELINE | DT_LEFT,
            );
        }
    }
    /// The Password dialog: the Send keys sheet with a masked field, Send without Return and
    /// Remember on this PC.
    pub(super) fn open_password(&mut self) -> Result<()> {
        if self.commands.is_none() {
            return Ok(());
        }
        if !self.password.heard {
            self.show_note(Note {
                text: "This Mac can’t take a password from here. Update Palmstation on the Mac."
                    .into(),
                warning: true,
            });
            return Ok(());
        }
        if self.dialog.is_some() {
            // Brings the open sheet forward.
            return self.make_dialog(None, false);
        }
        self.make_dialog(None, false)?;
        let host = self.host.as_ref().map(|h| h.id.clone()).unwrap_or_default();
        let remembered = self.paired_password_host().is_some()
            && crate::secrets::remembered(&self.directory, &host);
        self.password.dialog_prompt = self.password.prompt.clone();
        self.password.dialog_host = Some(host.clone());
        // Saved only from the lock screen: another sheet may ask for a different password.
        let can_save = self
            .password
            .prompt
            .as_ref()
            .is_some_and(SystemPrompt::saves_password)
            && self.paired_password_host().is_some();
        let dpi = self.theme.dpi;
        let Some(d) = self.dialog.as_mut() else {
            return Ok(());
        };
        d.password = true;
        set_text(d.hwnd, "Password");
        set_text(
            d.title,
            if can_save {
                "Type the Mac’s password"
            } else {
                "Type password"
            },
        );
        set_text(d.connect, "Send");
        unsafe {
            smsg(d.edit, EM_SET_PASSWORD_CHAR, WPARAM(0x25CF), LPARAM(0));
            smsg(
                d.edit,
                EM_SETLIMITTEXT,
                WPARAM(SecretText::MAX_CHARACTERS),
                LPARAM(0),
            );
            smsg(
                d.edit,
                EM_SETCUEBANNER,
                WPARAM(1),
                LPARAM(w!("Password").0 as isize),
            );
        }
        let dialog = d.hwnd;
        let remember = add(
            dialog,
            w!("BUTTON"),
            if remembered {
                "Replace saved password"
            } else {
                "Save for Windows Hello unlock"
            },
            REMEMBER,
            WINDOW_STYLE(BS_AUTO_CHECKBOX),
            (24, 96, 260, 24),
            dpi,
        )?;
        let without = add(
            dialog,
            w!("BUTTON"),
            "Send without Return",
            SEND_NO_RETURN,
            WINDOW_STYLE(BS_OWNERDRAW as u32),
            (124, 138, 144, 32),
            dpi,
        )?;
        unsafe {
            let _ = SetWindowSubclass(without, Some(ui::single_click_button), 2, 0);
            smsg(
                remember,
                BM_SET_CHECK,
                WPARAM((can_save && !remembered) as usize),
                LPARAM(0),
            );
            if !can_save {
                let _ = effects::show(remember, SW_HIDE);
            }
        }
        let forget = add(
            dialog,
            w!("BUTTON"),
            "Forget saved password",
            FORGET,
            WINDOW_STYLE(BS_OWNERDRAW as u32),
            (24, 174, 220, 28),
            dpi,
        )?;
        unsafe {
            let _ = SetWindowSubclass(forget, Some(ui::single_click_button), 2, 0);
            if !remembered {
                let _ = effects::show(forget, SW_HIDE);
            }
            if remembered {
                let mut frame = RECT::default();
                GetWindowRect(dialog, &mut frame)?;
                effects::position(
                    dialog,
                    None,
                    0,
                    0,
                    frame.right - frame.left,
                    frame.bottom - frame.top + crate::design::px(32., dpi),
                    SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE,
                )?;
            }
        }
        ui::with_surface(dialog, |s| s.layout());
        self.password.remember = remember;
        self.password.forget = forget;
        Ok(())
    }
    pub(super) fn password_forget(&mut self) -> Result<()> {
        let Some(host) = self.paired_password_host() else {
            return Ok(());
        };
        if self.password.dialog_host.as_deref() != Some(host.as_str()) {
            return Ok(());
        }
        crate::secrets::forget(&self.directory, &host)?;
        self.password.pending = None;
        unsafe {
            let _ = effects::show(self.password.forget, SW_HIDE);
            smsg(self.password.remember, BM_SET_CHECK, WPARAM(0), LPARAM(0));
        }
        set_text(self.password.remember, "Save for Windows Hello unlock");
        if let Some(d) = &self.dialog {
            set_text(d.title, "Saved password removed");
        }
        self.show_note(Note {
            text: "Saved password removed".into(),
            warning: false,
        });
        self.layout_toolbar(self.toolbar_visible)
    }

    /// Send (Enter) or Send without Return.
    pub(super) fn password_send(&mut self, enter: bool) -> Result<()> {
        let Some(d) = &self.dialog else {
            return Ok(());
        };
        if !d.password {
            return Ok(());
        }
        let (dialog, edit, title) = (d.hwnd, d.edit, d.title);
        let typed = take_text(edit);
        if self.password.dialog_prompt != self.password.prompt
            || self.password.dialog_host.as_ref() != self.host.as_ref().map(|h| &h.id)
        {
            self.close_dialog();
            return Ok(());
        }
        let keep =
            unsafe { smsg(self.password.remember, BM_GET_CHECK, WPARAM(0), LPARAM(0)).0 == 1 };
        let Some(host) = self.host.as_ref().map(|h| h.id.clone()) else {
            self.close_dialog();
            return Ok(());
        };
        if typed.is_empty() {
            return Ok(());
        }
        if typed.chars().count() > SecretText::MAX_CHARACTERS {
            set_text(title, "That’s longer than a Mac password can be.");
            return Ok(());
        }
        self.password.pending = None;
        self.password.saved_attempt = None;
        let original = self.password.dialog_prompt.clone();
        let generation = self.generation;
        let mut staged = None;
        if keep && self.paired_password_host().as_deref() == Some(host.as_str()) {
            if let Some(prompt) = original
                .clone()
                .filter(|p| p.known_kind() == Some(PromptKind::Password))
            {
                if crate::secrets::verify_user(dialog.0 as isize, "Save the password for this Mac")?
                {
                    staged = crate::secrets::stage(&typed)
                        .ok()
                        .map(|sealed| (prompt, sealed));
                }
                self.drain()?;
            }
        }
        if generation != self.generation
            || self.commands.is_none()
            || !self.password.heard
            || self.dialog.as_ref().map(|d| d.hwnd) != Some(dialog)
            || self.password.prompt != original
            || self.host.as_ref().map(|h| h.id.as_str()) != Some(host.as_str())
        {
            if self.dialog.as_ref().map(|d| d.hwnd) == Some(dialog) {
                self.close_dialog();
            }
            return Ok(());
        }
        self.close_dialog();
        self.password.sends += 1;
        if let Some((prompt, sealed)) = staged {
            if self.paired_password_host().as_deref() == Some(host.as_str()) {
                self.password.pending = Some(PendingSave {
                    host,
                    prompt,
                    sealed,
                    sent: std::time::Instant::now(),
                    answer: self.password.sends,
                    typed: false,
                });
            }
        }
        let binding = original
            .as_ref()
            .and_then(|p| p.kind.as_deref())
            .unwrap_or("field");
        self.send(Command::SecretText(
            SecretText::new(typed.as_str().to_owned(), enter).bound(binding),
        ));
        Ok(())
    }
}
