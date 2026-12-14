//! A device recording the stream (the Mac host's RecordingNotice): what this host says it does
//! (`GENERATION`, the window list's `recordings`), the log's lines from the devices' reports
//! (`ClientStats.recording`, kind 12, once a second), and the words the tray and Settings show.
//!
//! A courtesy, never a control: the field is display only, so the host acts on nothing it says, keeps
//! nothing past the connection, and never refuses or changes a stream for it. The log is kept from a
//! device that flips the field: at most one line per connection every `LINE_SPACING`, the changes in
//! between counted in the next line. Pure.

/// `WindowList.recordings` from this host: 1, its tray and its log say that a device is recording.
pub const GENERATION: u32 = 1;
/// The least time between two of one connection's lines, but for the one as it closes.
pub const LINE_SPACING: f64 = 10.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    Started,
    Stopped,
    Left,
}

/// One line: the event, and how many of the device's changes since the line before it does not say.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    pub event: Event,
    pub held: u32,
}

/// One connection's lines.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lines {
    /// Whether the device's last report says it records.
    pub recording: bool,
    said: bool,
    last_line_at: Option<f64>,
    changes: u32,
}

impl Lines {
    /// One report, at `time` (seconds on one monotonic clock): the line to write, if any. A change is
    /// written at once when the last line is `LINE_SPACING` or more behind; otherwise it waits, counted,
    /// for the first report after that, which writes the state then.
    pub fn report(&mut self, recording: bool, time: f64) -> Option<Line> {
        if recording != self.recording {
            self.recording = recording;
            self.changes += 1;
        }
        if self.changes == 0 {
            return None;
        }
        if self
            .last_line_at
            .is_some_and(|last| time - last < LINE_SPACING)
        {
            return None;
        }
        self.last_line_at = Some(time);
        Some(self.line(if self.recording {
            Event::Started
        } else {
            Event::Stopped
        }))
    }

    /// The connection closed: that it left while recording; else the stop the log has not written yet;
    /// else nothing. A second call says nothing.
    pub fn closed(&mut self) -> Option<Line> {
        if self.recording {
            return Some(self.line(Event::Left));
        }
        (self.changes > 0).then(|| self.line(Event::Stopped))
    }

    fn line(&mut self, event: Event) -> Line {
        let says = event != Event::Stopped;
        let held = self.changes - u32::from(says != self.said);
        self.said = event == Event::Started;
        if event == Event::Left {
            self.recording = false;
        }
        self.changes = 0;
        Line { event, held }
    }
}

/// The log's words: "Recording: iPad started recording the stream.", "… stopped recording the stream.",
/// "… left while recording the stream.", and "(3 more changes since the last line)" after it.
pub fn text(line: Line, device: &str) -> String {
    let what = match line.event {
        Event::Started => "started recording the stream.",
        Event::Stopped => "stopped recording the stream.",
        Event::Left => "left while recording the stream.",
    };
    let more = match line.held {
        0 => String::new(),
        1 => " (1 more change since the last line)".into(),
        n => format!(" ({n} more changes since the last line)"),
    };
    format!("Recording: {device} {what}{more}")
}

/// The tray's and the flyout's notice while any device records: "‹iPad› is recording the stream." or
/// "‹n› devices are recording the stream.", else None.
pub fn notice(names: &[String]) -> Option<String> {
    match names {
        [] => None,
        [one] => Some(format!("{one} is recording the stream.")),
        many => Some(format!("{} devices are recording the stream.", many.len())),
    }
}

/// A device row's caption while it records: "Recording · " before what it says otherwise.
pub fn caption(recording: bool, caption: String) -> String {
    if recording {
        format!("Recording \u{b7} {caption}")
    } else {
        caption
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_start_and_a_stop_far_apart_are_each_a_line() {
        let mut l = Lines::default();
        assert_eq!(l.report(false, 0.), None);
        assert_eq!(
            l.report(true, 1.),
            Some(Line {
                event: Event::Started,
                held: 0
            })
        );
        assert_eq!(l.report(true, 2.), None);
        assert_eq!(
            l.report(false, 20.),
            Some(Line {
                event: Event::Stopped,
                held: 0
            })
        );
        assert_eq!(l.closed(), None);
    }

    #[test]
    fn a_flood_is_held_and_counted() {
        let mut l = Lines::default();
        assert_eq!(l.report(true, 0.).unwrap().event, Event::Started);
        assert_eq!(l.report(false, 1.), None);
        assert_eq!(l.report(true, 2.), None);
        assert_eq!(l.report(false, 3.), None);
        // At the spacing the state then is written, with the changes it does not say itself.
        assert_eq!(
            l.report(false, 10.),
            Some(Line {
                event: Event::Stopped,
                held: 2
            })
        );
        assert_eq!(l.report(false, 30.), None);
    }

    #[test]
    fn closing_while_recording_says_it_left_once() {
        let mut l = Lines::default();
        l.report(true, 0.);
        assert_eq!(
            l.closed(),
            Some(Line {
                event: Event::Left,
                held: 0
            })
        );
        assert_eq!(l.closed(), None);
        assert!(!l.recording);
        // A stop held back by the spacing is written as the connection closes.
        let mut l = Lines::default();
        l.report(true, 0.);
        assert_eq!(l.report(false, 1.), None);
        assert_eq!(
            l.closed(),
            Some(Line {
                event: Event::Stopped,
                held: 0
            })
        );
    }

    #[test]
    fn the_words_match_the_mac_host() {
        let line = |event, held| Line { event, held };
        assert_eq!(
            text(line(Event::Started, 0), "iPad"),
            "Recording: iPad started recording the stream."
        );
        assert_eq!(
            text(line(Event::Stopped, 1), "iPad"),
            "Recording: iPad stopped recording the stream. (1 more change since the last line)"
        );
        assert_eq!(
            text(line(Event::Left, 3), "iPad"),
            "Recording: iPad left while recording the stream. (3 more changes since the last line)"
        );
        assert_eq!(notice(&[]), None);
        assert_eq!(
            notice(&["iPad".into()]).unwrap(),
            "iPad is recording the stream."
        );
        assert_eq!(
            notice(&["iPad".into(), "Pixel".into()]).unwrap(),
            "2 devices are recording the stream."
        );
        assert_eq!(
            caption(true, "Watching Desktop".into()),
            "Recording \u{b7} Watching Desktop"
        );
        assert_eq!(
            caption(false, "Watching Desktop".into()),
            "Watching Desktop"
        );
    }
}
