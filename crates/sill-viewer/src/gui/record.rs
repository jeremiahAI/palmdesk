//! The toolbar's Record button, as the phones' and the Mac's: a menu to start (with or without
//! the host's sound), the 3-2-1 count, the light with the time and size while it runs, and the
//! note when it's saved (the files chip, with Show in folder). The recording itself is
//! `crate::recording`, on the session's thread; this draws its `Shown` and sends the choices.
use super::*;
use crate::recording::{Control, Ending, Outcome, Phase, Shown};

pub(super) const RECORD: usize = 280;
pub(super) const RECORD_START: usize = 281;
pub(super) const RECORD_SOUND: usize = 282;
pub(super) const RECORD_SHOW: usize = 283;
/// The files chip's id while it shows a recording's note: a session's end keeps it.
pub(super) const CHIP_ID: u64 = u64::MAX;

pub(super) struct Record {
    pub shown: Shown,
    /// Record Sound, as last chosen (on until turned off).
    pub sound: bool,
    /// `SILL_TEST_RECORD`'s steps, from the first frame: open the menu, Start, and Stop after so long.
    test_menu: Option<Instant>,
    test_start: Option<Instant>,
    test_stop_after: Option<f64>,
}
impl Record {
    pub fn new() -> Self {
        Self { shown: Shown::IDLE, sound: true, test_menu: None, test_start: None, test_stop_after: None }
    }
}

/// TEST ONLY: `SILL_TEST_RECORD=<at>,<for>` presses Start `at` s after the first frame and Stop once
/// the light has run `for` s; `SILL_TEST_RECORD=menu` opens the Record menu 4 s after it, for a photo.
enum TestHook {
    Menu,
    Record { at: f64, seconds: f64 },
}
fn test_hook() -> Option<&'static TestHook> {
    static HOOK: std::sync::OnceLock<Option<TestHook>> = std::sync::OnceLock::new();
    HOOK.get_or_init(|| {
        let v = std::env::var("SILL_TEST_RECORD").ok()?;
        if v == "menu" {
            return Some(TestHook::Menu);
        }
        let (at, seconds) = v.split_once(',')?;
        Some(TestHook::Record { at: at.parse().ok()?, seconds: seconds.parse().ok()? })
    })
    .as_ref()
}
impl App {
    /// The first frame of a session: the test hook's steps are timed from here.
    pub(super) fn record_first_frame(&mut self) {
        let now = Instant::now();
        match test_hook() {
            Some(TestHook::Menu) => self.record.test_menu = Some(now + Duration::from_secs(4)),
            Some(TestHook::Record { at, seconds }) if self.record.test_stop_after.is_none() => {
                self.record.test_start = Some(now + Duration::from_secs_f64(*at));
                self.record.test_stop_after = Some(*seconds);
            }
            _ => {}
        }
    }
    /// Every timer tick while streaming: the test hook's steps, when due.
    pub(super) fn record_tick(&mut self) -> Result<()> {
        let now = Instant::now();
        if self.record.test_menu.is_some_and(|at| now >= at) {
            self.record.test_menu = None;
            self.record_menu()?;
        }
        if self.record.test_start.is_some_and(|at| now >= at) {
            self.record.test_start = None;
            tracing::info!("recording: test hook presses Start");
            self.record_command(RECORD_START);
        }
        if let Some(seconds) = self.record.test_stop_after
            && self.record.test_start.is_none()
            && self.record.shown.seconds.is_some_and(|t| t >= seconds)
        {
            self.record.test_stop_after = Some(f64::INFINITY);
            tracing::info!("recording: test hook presses Stop");
            self.send(Command::Record(Control::End(Ending::Stop)));
        }
        Ok(())
    }
    pub(super) fn recording(&self) -> bool {
        self.record.shown.phase != Phase::Idle
    }
    /// The button's width in dip: a square while idle or counting, the light's words while it runs.
    pub(super) fn record_width(&self) -> i32 {
        match self.record.shown.phase {
            Phase::Idle | Phase::Counting(_) => 28,
            Phase::Starting | Phase::Recording => unsafe {
                let dc = GetDC(Some(self.hwnd));
                let font = ui::font(self.theme.dpi, 12., 600, &self.theme.face);
                let old = SelectObject(dc, font.into());
                let mut r = RECT::default();
                // The widest the light gets at this length, so its width holds still as it counts.
                let text: String = self.record.shown.light().chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
                DrawTextW(dc, &mut text.encode_utf16().collect::<Vec<_>>(), &mut r, DT_CALCRECT | DT_SINGLELINE | DT_NOPREFIX);
                SelectObject(dc, old);
                let _ = DeleteObject(font.into());
                ReleaseDC(Some(self.hwnd), dc);
                let px = r.right - r.left;
                (px as f64 * 96. / self.theme.dpi as f64).ceil() as i32 + 32
            },
        }
    }
    pub(super) fn record_event(&mut self, shown: Shown) -> Result<()> {
        let before = self.record_width();
        if shown.phase != self.record.shown.phase {
            tracing::info!(phase = ?shown.phase, light = %shown.light(), "recording");
        }
        self.record.shown = shown;
        if self.record_width() != before {
            self.layout_toolbar(self.toolbar_visible)?;
        }
        self.invalidate_toolbar_button(RECORD);
        self.record_tooltip();
        Ok(())
    }
    pub(super) fn recorded_event(&mut self, outcome: Outcome) {
        tracing::info!(note = ?outcome.note, movies = outcome.movies.len(), "recording ended");
        let Some(note) = outcome.note else { return };
        let saved = !outcome.movies.is_empty();
        self.show_chip(crate::transfer::Chip {
            id: CHIP_ID,
            title: note,
            detail: None,
            fraction: None,
            waiting: false,
            warns: !saved,
            done: saved,
            buttons: if saved { vec![crate::transfer::Button::ShowInFolder] } else { vec![] },
            kept: outcome.movies,
        });
    }
    /// A click on the button: the menu while idle, Cancel while counting or starting, Stop while it runs.
    pub(super) fn record_click(&mut self) -> Result<()> {
        match self.record.shown.phase {
            Phase::Idle => self.record_menu()?,
            Phase::Counting(_) | Phase::Starting => self.send(Command::Record(Control::End(Ending::Cancel))),
            Phase::Recording => self.send(Command::Record(Control::End(Ending::Stop))),
        }
        Ok(())
    }
    fn record_why(&self) -> Option<&'static str> {
        (self.commands.is_none() || self.frame == [0, 0]).then_some("Recording starts once the picture shows.")
    }
    fn record_menu(&mut self) -> Result<()> {
        let Some(button) = self.toolbar_button(RECORD) else { return Ok(()) };
        let speaker = self.sync.speaker();
        unsafe {
            let cleanup = PopupMenu(CreatePopupMenu()?);
            let menu = cleanup.0;
            let grey = |on: bool| if on { MF_STRING } else { MF_STRING | MF_GRAYED };
            AppendMenuW(menu, grey(self.record_why().is_none()), RECORD_START, w!("Start Recording"))?;
            if let Some(why) = self.record_why() {
                AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(wide(why).as_ptr()))?;
            }
            let has_sound = speaker != crate::sound::Speaker::Hidden && speaker != crate::sound::Speaker::Unavailable;
            let check = if has_sound && self.record.sound { MF_CHECKED } else { MENU_ITEM_FLAGS(0) };
            AppendMenuW(menu, grey(has_sound) | check, RECORD_SOUND, w!("Record Sound"))?;
            if speaker == crate::sound::Speaker::Unavailable {
                let line = format!("Turn on Send Audio on {} to record its sound.", self.host_name());
                AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, PCWSTR(wide(&line).as_ptr()))?;
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, None)?;
            AppendMenuW(menu, MF_STRING, RECORD_SHOW, w!("Show Recordings in File Explorer"))?;
            let mut r = RECT::default();
            GetWindowRect(button, &mut r)?;
            self.release();
            self.menu_open = true;
            let hwnd = self.hwnd;
            let point = POINT { x: r.left, y: r.bottom + self.theme.d(4.) };
            effects::defer(move || {
                popup(hwnd, cleanup.0, Some(point));
                drop(cleanup);
            });
        }
        Ok(())
    }
    pub(super) fn record_command(&mut self, id: usize) {
        match id {
            RECORD_START => {
                let speaker = self.sync.speaker();
                let sound = self.record.sound
                    && speaker != crate::sound::Speaker::Hidden
                    && speaker != crate::sound::Speaker::Unavailable;
                self.send(Command::Record(Control::Start { sound }));
            }
            RECORD_SOUND => self.record.sound = !self.record.sound,
            RECORD_SHOW => {
                let folder = crate::recording::folder();
                let _ = std::fs::create_dir_all(&folder);
                if let Err(e) = std::process::Command::new("explorer.exe").arg(&folder).spawn() {
                    tracing::warn!("recording: could not open Explorer: {e}");
                }
            }
            _ => {}
        }
    }
    /// This PC is going to sleep: the movie is closed now, while it still can be.
    pub(super) fn record_suspend(&mut self) {
        if self.recording() {
            self.send(Command::Record(Control::End(Ending::Sleep)));
        }
    }
    fn record_tooltip(&self) {
        let Some(h) = self.toolbar_button(RECORD) else { return };
        let tip = match self.record.shown.phase {
            Phase::Idle => "Record".to_string(),
            Phase::Counting(_) | Phase::Starting => "Cancel recording".into(),
            Phase::Recording => "Stop recording".into(),
        };
        let mut tip = wide(&tip);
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
    /// Idle: a red dot in a ring. Counting: the number. Running: a red chip with a dot and the light.
    pub(super) fn draw_record(&self, dc: HDC, r: RECT, bg: COLORREF) {
        let t = &self.theme;
        let p = t.palette;
        let d = |n| t.d(n);
        let red = ui::rgb(0xff453a);
        let dot = |dc: HDC, cx: i32, cy: i32, radius: i32, fill: COLORREF| {
            ui::rounded(dc, ui::rect(cx - radius, cy - radius, radius * 2, radius * 2), radius, 0, fill, fill);
        };
        let cy = (r.top + r.bottom) / 2;
        match self.record.shown.phase {
            Phase::Idle => {
                let ring = d(7.);
                ui::rounded(dc, ui::rect(r.right / 2 - ring, cy - ring, ring * 2, ring * 2), ring, d(1.5), bg, p.text);
                dot(dc, r.right / 2, cy, d(4.), if self.record_why().is_some() { p.muted } else { red });
            }
            Phase::Counting(n) => {
                ui::rounded(dc, r, d(5.), 0, ui::mix(bg, red, 0.3), bg);
                t.text(dc, &n.to_string(), r, 13., 700, p.text, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
            Phase::Starting | Phase::Recording => {
                let low = self.record.shown.minutes_left.is_some();
                let fill = if low { ui::mix(bg, p.warn, 0.35) } else { ui::mix(bg, red, 0.3) };
                ui::rounded(dc, r, d(5.), 0, fill, bg);
                let live = self.record.shown.phase == Phase::Recording;
                dot(dc, d(12.), cy, d(4.), if live { red } else { p.muted });
                t.text(
                    dc,
                    &self.record.shown.light(),
                    ui::rect(d(22.), 0, r.right - d(26.), r.bottom),
                    12.,
                    600,
                    p.text,
                    DT_LEFT | DT_VCENTER | DT_SINGLELINE,
                );
            }
        }
    }
}
