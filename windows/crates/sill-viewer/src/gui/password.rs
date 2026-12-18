//! The Mac's password sheets (kinds 64–66): a banner while one is up, the toolbar's key while
//! one is up or a password field has the keyboard, and the Password dialog (Ctrl+Shift+P) that
//! sends a password as kind 66, once, to a host that has sent a kind 65 on this connection.
use super::*;
use crate::clipboard::Note;
use sill_core::payloads::{PromptKind, PromptResult, SecretText, SystemPrompt, TextFocus};
use zeroize::Zeroizing;

pub(super) const PASSWORD: usize = 290;
pub(super) const BANNER: usize = 291;
pub(super) const SEND_NO_RETURN: usize = 292;
const REMEMBER: usize = 293;
const EM_SET_PASSWORD_CHAR: u32 = 0xCC;
const BM_GET_CHECK: u32 = 0xF0;
const BM_SET_CHECK: u32 = 0xF1;
const BS_AUTO_CHECKBOX: u32 = 3;
const SS_NOTIFY_CLICKS: u32 = 0x100;

#[derive(Default)]
pub(super) struct State {
    /// A kind 65 came on this connection: the host takes kind 66.
    heard: bool,
    /// The sheet up on the Mac.
    prompt: Option<SystemPrompt>,
    /// A password field has the Mac's keyboard (kind 64's `secure`).
    secure: bool,
    pub banner: HWND,
    /// The dialog's Remember on this PC.
    remember: HWND,
}

fn note(result: PromptResult) -> Note {
    let (text, warning) = match result {
        PromptResult::Typed => ("Typed on the Mac.", false),
        PromptResult::NotPasswordField => ("Nothing on the Mac was asking for a password.", true),
        PromptResult::Invalid => ("The Mac took nothing: the password was empty or too long.", true),
        PromptResult::TooSoon => ("Wait a second, then send it again.", true),
        PromptResult::Locked => ("The Mac is locked, and this PC may not type there.", true),
    };
    Note { text: text.into(), warning }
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
        self.commands.is_some() && (self.password.secure || self.password.prompt.is_some())
    }
    pub(super) fn text_focus_event(&mut self, focus: TextFocus) -> Result<()> {
        let secure = focus.editable && focus.secure == Some(true);
        if secure != self.password.secure {
            self.password.secure = secure;
            self.layout_toolbar(self.toolbar_visible)?;
        }
        Ok(())
    }
    pub(super) fn system_prompt_event(&mut self, prompt: SystemPrompt) -> Result<()> {
        self.password.heard = true;
        if let Some(result) = prompt.known_result() {
            self.show_note(note(result));
        }
        self.password.prompt = prompt.up.then_some(prompt);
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
        self.layout_toolbar(self.toolbar_visible)
    }
    fn banner_text(&self) -> Option<&'static str> {
        Some(match self.password.prompt.as_ref()?.known_kind() {
            Some(PromptKind::TouchId) => "Mac is asking for Touch ID. Click to type its password.",
            Some(PromptKind::Passkey) => "Mac is asking for a passkey.",
            _ => "Mac is asking for a password. Click to type it.",
        })
    }
    /// The banner: centred under the toolbar, below the note's place.
    pub(super) fn layout_password_banner(&self) {
        let banner = self.password.banner;
        if banner.is_invalid() {
            return;
        }
        if self.banner_text().is_none() || self.commands.is_none() {
            unsafe {
                let _ = effects::show(banner, SW_HIDE);
            }
            return;
        }
        let d = |n| self.theme.d(n);
        let mut client = RECT::default();
        unsafe {
            let _ = GetClientRect(self.hwnd, &mut client);
        }
        let width = d(360.).min(client.right - d(32.)).max(d(120.));
        let height = d(32.);
        unsafe {
            let _ = effects::move_window(banner, (client.right - width) / 2, d(96.), width, height, true);
            let region = CreateRoundRectRgn(0, 0, width + 1, height + 1, height, height);
            if SetWindowRgn(banner, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
            let _ = effects::position(banner, Some(HWND_TOP), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let _ = effects::show(banner, SW_SHOWNOACTIVATE);
            let _ = InvalidateRect(Some(banner), None, false);
        }
    }
    pub(super) fn paint_password_banner(&self, dc: HDC, r: RECT) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let bg = ui::rgb(0x292c32);
        ui::fill(dc, r, bg);
        ui::rounded(dc, r, r.bottom / 2, d(1.), bg, ui::mix(bg, p.accent, 0.5));
        t.icon(dc, "\u{e8d7}", ui::rect(d(12.), 0, d(16.), r.bottom), 12., p.accent);
        if let Some(text) = self.banner_text() {
            t.text(
                dc,
                text,
                ui::rect(d(34.), 0, r.right - d(46.), r.bottom),
                12.,
                400,
                p.text,
                DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_LEFT,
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
                text: "This Mac can’t take a password from here. Update Palmdesk on the Mac.".into(),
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
        let remembered = crate::secrets::remembered(&self.directory, &host);
        let dpi = self.theme.dpi;
        let Some(d) = self.dialog.as_mut() else {
            return Ok(());
        };
        d.password = true;
        set_text(d.hwnd, "Password");
        set_text(d.title, "Type the Mac’s password");
        set_text(d.connect, "Send");
        unsafe {
            smsg(d.edit, EM_SET_PASSWORD_CHAR, WPARAM(0x25CF), LPARAM(0));
            smsg(d.edit, EM_SETLIMITTEXT, WPARAM(SecretText::MAX_CHARACTERS), LPARAM(0));
            smsg(
                d.edit,
                EM_SETCUEBANNER,
                WPARAM(1),
                LPARAM(
                    if remembered {
                        w!("Leave empty to send the one this PC remembers")
                    } else {
                        w!("Password")
                    }
                    .0 as isize,
                ),
            );
        }
        let dialog = d.hwnd;
        let remember = add(
            dialog,
            w!("BUTTON"),
            "Remember on this PC",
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
            smsg(remember, BM_SET_CHECK, WPARAM(remembered as usize), LPARAM(0));
        }
        ui::with_surface(dialog, |s| s.layout());
        self.password.remember = remember;
        Ok(())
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
        let keep = unsafe { smsg(self.password.remember, BM_GET_CHECK, WPARAM(0), LPARAM(0)).0 == 1 };
        let Some(host) = self.host.as_ref().map(|h| h.id.clone()) else {
            self.close_dialog();
            return Ok(());
        };
        let secret = if typed.is_empty() {
            if !crate::secrets::remembered(&self.directory, &host) {
                return Ok(());
            }
            if !keep {
                crate::secrets::forget(&self.directory, &host)?;
                self.close_dialog();
                self.show_note(Note {
                    text: "This PC no longer remembers the Mac’s password.".into(),
                    warning: false,
                });
                return Ok(());
            }
            let asking = format!(
                "Palmdesk will send the password this PC remembers for {}.",
                self.host_name()
            );
            if !crate::secrets::verify_user(dialog.0 as isize, &asking)? {
                set_text(title, "Windows didn’t confirm it’s you.");
                return Ok(());
            }
            match crate::secrets::recall(&self.directory, &host)? {
                Some(secret) => secret,
                None => return Ok(()),
            }
        } else {
            if typed.chars().count() > SecretText::MAX_CHARACTERS {
                set_text(title, "That’s longer than a Mac password can be.");
                return Ok(());
            }
            let kept = if keep {
                crate::secrets::remember(&self.directory, &host, &typed)
            } else {
                crate::secrets::forget(&self.directory, &host)
            };
            if let Err(e) = kept {
                tracing::warn!("remembered password: {e:#}");
            }
            typed
        };
        self.close_dialog();
        if !self.password.heard {
            return Ok(());
        }
        // The session zeroes this copy once it has gone.
        self.send(Command::SecretText(SecretText::new(secret.as_str().to_owned(), enter)));
        Ok(())
    }
}
