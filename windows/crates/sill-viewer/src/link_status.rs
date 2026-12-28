//! Away from home, the link, and a locked host, as the phones say them: the words and rules of the
//! Mac app's `AwayCopy`, `LinkLine` and `LockedMac` (sill: Sources/SillClientCore/AwayCopy.swift and
//! Sources/StreamProtocol/Switcher.swift), so a host at home, away or locked reads the same on every
//! device. Values come only from the host's own state on this connection (`away` and `link` in its
//! kind 16, `locked`/`offConsole`/`offConsoleView` in its window list). Pure: tested on any OS.

use serde_json::Value;

/// The host's away and home qualities (kind 16 `away`).
#[derive(Clone, Debug, PartialEq)]
pub struct Away {
    pub home_bitrate: u64,
    pub home_capture_scale: f64,
    pub away_bitrate: u64,
    pub away_capture_scale: f64,
    pub this_connection_away: bool,
    pub away_running: bool,
}
impl Away {
    pub fn parse(v: &Value) -> Option<Self> {
        let v = v.get("away").filter(|a| a.is_object())?;
        Some(Self {
            home_bitrate: v["homeBitrate"].as_u64()?,
            home_capture_scale: v["homeCaptureScale"].as_f64()?,
            away_bitrate: v["awayBitrate"].as_u64()?,
            away_capture_scale: v["awayCaptureScale"].as_f64()?,
            this_connection_away: v["thisConnectionAway"].as_bool().unwrap_or(false),
            away_running: v["awayRunning"].as_bool().unwrap_or(false),
        })
    }
}

/// The host's word on the link (kind 16 `link`): "behind" while it withholds frames.
#[derive(Clone, Debug, PartialEq)]
pub struct Link {
    pub state: String,
    pub bitrate: u64,
    pub suggested_bitrate: Option<u64>,
    pub suggested_capture_scale: Option<f64>,
}
impl Link {
    pub fn parse(v: &Value) -> Option<Self> {
        let v = v.get("link").filter(|l| l.is_object())?;
        Some(Self {
            state: v["state"].as_str()?.to_owned(),
            bitrate: v["bitrate"].as_u64()?,
            suggested_bitrate: v["suggestedBitrate"].as_u64(),
            suggested_capture_scale: v["suggestedCaptureScale"].as_f64(),
        })
    }
    /// "stalled" is the host's alone: its report queues behind the backlog it describes, so it can
    /// only arrive once the path is back, when it is no longer true.
    pub fn is_behind(&self) -> bool {
        self.state == "behind"
    }
}

/// Which host's names: a Mac's presets ("Balanced · Retina") or a PC's ("Standard · Full").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Host {
    Mac,
    Pc,
}
impl Host {
    pub fn for_os(os: Option<&str>) -> Self {
        if os == Some("windows") { Host::Pc } else { Host::Mac }
    }
    /// "Low", "Balanced", or "12 Mbps" for a bitrate set by hand.
    pub fn quality(self, bitrate: u64) -> String {
        let named = match self {
            Host::Mac => crate::stream_settings::MAC_QUALITIES.iter().find(|q| q.0 == bitrate).map(|q| q.1),
            Host::Pc => crate::design::QUALITIES.iter().find(|q| u64::from(q.1) == bitrate).map(|q| q.0),
        };
        named.map(str::to_owned).unwrap_or_else(|| format!("{} Mbps", (bitrate as f64 / 1e6).round()))
    }
    pub fn scale(self, scale: f64) -> String {
        match self {
            Host::Mac => if scale >= 1.5 { "Retina" } else { "Standard" }.to_owned(),
            Host::Pc => {
                let s = crate::design::SCALES;
                let i = crate::design::nearest(&s.iter().map(|x| x.1).collect::<Vec<_>>(), scale);
                s[i].0.to_owned()
            }
        }
    }
    /// "Low · Standard".
    pub fn title(self, bitrate: u64, scale: f64) -> String {
        format!("{} · {}", self.quality(bitrate), self.scale(scale))
    }
    /// "this Mac" / "this PC", in the lock words.
    fn this(self) -> &'static str {
        match self {
            Host::Mac => "this Mac",
            Host::Pc => "this PC",
        }
    }
}

/// A title kept whole on its line: no-break spaces, so a wrap never starts a line with "· Standard".
pub fn whole(text: &str) -> String {
    text.replace(' ', "\u{a0}")
}

/// The panel's line under its title, while the host counts this connection as away: "Away: Low ·
/// Standard" while the away quality runs, else "Home quality: … (a device at home is connected)".
pub fn header_line(away: Option<&Away>, host: Host) -> Option<String> {
    let a = away.filter(|a| a.this_connection_away)?;
    Some(if a.away_running {
        format!("Away: {}", whole(&host.title(a.away_bitrate, a.away_capture_scale)))
    } else {
        format!(
            "Home quality: {} (a device at home is connected)",
            whole(&host.title(a.home_bitrate, a.home_capture_scale))
        )
    })
}

/// Under the panel's footer: away and running; away while a device at home is connected; nothing at
/// home (the viewer has no Remote Access state of the host to say more).
pub fn footnote(away: Option<&Away>, name: &str, host: Host) -> Option<String> {
    let a = away?;
    let home = whole(&host.title(a.home_bitrate, a.home_capture_scale));
    if a.this_connection_away && a.away_running {
        return Some(format!(
            "Away from home, {name} streams at what you choose here and keeps it for next time. At home it goes back to {home}."
        ));
    }
    if a.this_connection_away {
        return Some(format!(
            "A device at home is connected, so {name} streams at its home quality, {home}. What you choose here applies once every device is away."
        ));
    }
    None
}

/// The callout while the link is behind, and its button's pick (bitrate, and resolution if it changes).
#[derive(Clone, Debug, PartialEq)]
pub struct Callout {
    pub text: String,
    pub button: Option<(String, u64, Option<f64>)>,
}

pub fn callout(link: Option<&Link>, away: Option<&Away>, name: &str, host: Host) -> Option<Callout> {
    let link = link.filter(|l| l.is_behind())?;
    let quality = host.quality(link.bitrate);
    if away.is_some_and(|a| a.this_connection_away && !a.away_running) {
        return Some(Callout {
            text: format!("The link can’t carry {quality}, which {name} keeps while a device at home is connected."),
            button: None,
        });
    }
    if let Some(b) = link.suggested_bitrate {
        let title = match link.suggested_capture_scale {
            Some(s) => host.title(b, s),
            None => host.quality(b),
        };
        return Some(Callout {
            text: format!("The link can’t carry {quality}. {} is recommended.", whole(&title)),
            button: Some((format!("Use {}", whole(&title)), b, link.suggested_capture_scale)),
        });
    }
    Some(Callout { text: format!("The link to {name} is too slow for a steady picture, even at Low."), button: None })
}

/// The line under the toolbar while the link is behind.
pub fn stream_line(link: Option<&Link>, away: Option<&Away>, name: &str, host: Host) -> Option<String> {
    let c = callout(link, away, name, host)?;
    let link = link?;
    Some(if c.button.is_some() {
        format!("The link can’t keep up with {}. Lower it in Settings.", host.quality(link.bitrate))
    } else {
        format!("The link to {name} can’t keep up.")
    })
}

/// The line over time: shows as soon as a report of behind arrives while nothing is open over the
/// stream (`allowed`); goes 2 s after the report clears; at once if something covers it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LinkLine {
    pub text: Option<String>,
    pub visible: bool,
    cleared_at: Option<f64>,
}
impl LinkLine {
    pub const LINGER: f64 = 2.;
    pub fn update(&mut self, report: Option<String>, allowed: bool, now: f64) {
        if let Some(r) = report {
            self.text = Some(r);
            self.cleared_at = None;
        } else if self.text.is_some() {
            let since = *self.cleared_at.get_or_insert(now);
            if now >= since + Self::LINGER || !allowed {
                self.text = None;
                self.cleared_at = None;
            }
        }
        self.visible = self.text.is_some() && allowed;
    }
    /// When to look again: the linger's end, while the line lingers.
    pub fn recheck_at(&self) -> Option<f64> {
        self.cleared_at.map(|t| t + Self::LINGER)
    }
}

/// Why a host's window list says locked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    ScreenLocked,
    OtherUser,
}
/// What covers the stream: the host switched to another user, then "Unlocking…" until its picture is back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shade {
    Locked(Why),
    Unlocking,
}
/// How long "Unlocking…" waits for the picture at most.
pub const UNLOCKING_TIMEOUT: f64 = 4.;

pub fn why(list: &Value) -> Option<Why> {
    if list["locked"].as_bool() != Some(true) {
        return None;
    }
    Some(if list["offConsole"].as_bool() == Some(true) { Why::OtherUser } else { Why::ScreenLocked })
}
/// Whether a list is the off-console view's: this session's own desktop, live, to look at.
pub fn off_console_view(list: &Value) -> bool {
    why(list) == Some(Why::OtherUser) && list["offConsoleView"].as_bool() == Some(true)
}

/// The cover after a window list: another user covers (unless the off-console view shows a live
/// picture); a plain screen lock shows none, since the host streams its lock screen; after a cover,
/// "Unlocking…" until the next keyframe.
pub fn shade_after_list(was: Option<Shade>, why: Option<Why>, view: bool) -> Option<Shade> {
    if view && why == Some(Why::OtherUser) {
        return None;
    }
    if why == Some(Why::OtherUser) {
        return Some(Shade::Locked(Why::OtherUser));
    }
    was.map(|_| Shade::Unlocking)
}
/// The cover after a frame: a keyframe ends "Unlocking…".
pub fn shade_after_frame(was: Option<Shade>, keyframe: bool) -> Option<Shade> {
    if was == Some(Shade::Unlocking) && keyframe { None } else { was }
}

/// The cover's title: Noah's words for another user (2026-11-02), with the host's own word for itself.
pub fn shade_title(shade: Shade, name: &str, host: Host) -> String {
    let name = if name.is_empty() { "The host" } else { name };
    match shade {
        Shade::Locked(Why::ScreenLocked) => format!("{name} is locked"),
        Shade::Locked(Why::OtherUser) => format!("Another user started controlling {}.", host.this()),
        Shade::Unlocking => "Unlocking…".to_owned(),
    }
}
pub fn shade_detail(shade: Shade, paired: Option<bool>) -> Option<&'static str> {
    match shade {
        Shade::Locked(Why::ScreenLocked) => Some(if paired == Some(true) {
            "To unlock it from here, type its password and press Return. Its windows come back once it is unlocked."
        } else {
            "Its windows come back once it is unlocked."
        }),
        Shade::Locked(Why::OtherUser) => Some("Log in to your account to reactivate screen sharing with Palmstation."),
        Shade::Unlocking => None,
    }
}
/// The line under the toolbar while the off-console view lasts (where the link's line goes).
pub fn view_line(host: Host) -> String {
    format!(
        "Your account’s own desktop, not {}’s screen. Taps and keys reach it once your account is back on the screen.",
        host.this()
    )
}

/// Whether an Annex-B access unit holds an HEVC IRAP picture (NAL types 16–23): a keyframe.
/// The shown line moves when the clipboard's note came or went since it was laid out (it sits under the note).
pub fn line_moves(visible: bool, laid_under_note: bool, note_shows: bool) -> bool {
    visible && laid_under_note != note_shows
}

pub fn annex_b_keyframe(au: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 < au.len() {
        if au[i] == 0 && au[i + 1] == 0 && au[i + 2] == 1 {
            if (16..=23).contains(&((au[i + 3] >> 1) & 0x3f)) {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_moves_with_the_clipboard_note() {
        assert!(line_moves(true, false, true), "a note came: the line goes under it");
        assert!(line_moves(true, true, false), "the note went: the line moves up");
        assert!(!line_moves(true, true, true));
        assert!(!line_moves(false, false, true), "a hidden line stays put");
    }
    use serde_json::json;

    fn away(away_running: bool) -> Away {
        Away {
            home_bitrate: 40_000_000,
            home_capture_scale: 2.,
            away_bitrate: 4_000_000,
            away_capture_scale: 1.,
            this_connection_away: true,
            away_running,
        }
    }
    fn behind(suggest: Option<(u64, Option<f64>)>) -> Link {
        Link {
            state: "behind".into(),
            bitrate: 15_000_000,
            suggested_bitrate: suggest.map(|s| s.0),
            suggested_capture_scale: suggest.and_then(|s| s.1),
        }
    }

    #[test]
    fn parses_the_hosts_away_and_link() {
        let v = json!({"away":{"homeBitrate":15000000,"homeCaptureScale":1.0,"awayBitrate":8000000,"awayCaptureScale":0.5,
            "thisConnectionAway":true,"awayRunning":true},
            "link":{"state":"behind","withheldPerSecond":12,"bitrate":15000000,"suggestedBitrate":8000000}});
        let a = Away::parse(&v).unwrap();
        assert_eq!(header_line(Some(&a), Host::Pc).unwrap(), "Away: Low\u{a0}·\u{a0}Half");
        let l = Link::parse(&v).unwrap();
        assert!(l.is_behind());
        assert_eq!(l.suggested_capture_scale, None);
        assert_eq!(Away::parse(&json!({})), None, "an older host sends no away");
    }

    #[test]
    fn away_words_match_the_phones() {
        assert_eq!(header_line(Some(&away(true)), Host::Mac).unwrap(), format!("Away: {}", whole("Low · Standard")));
        assert_eq!(
            header_line(Some(&away(false)), Host::Mac).unwrap(),
            format!("Home quality: {} (a device at home is connected)", whole("Pro · Retina"))
        );
        let home = Away { this_connection_away: false, ..away(true) };
        assert_eq!(header_line(Some(&home), Host::Mac), None);
        assert_eq!(footnote(Some(&home), "Mini", Host::Mac), None);
        assert!(footnote(Some(&away(true)), "Mini", Host::Mac).unwrap().starts_with("Away from home, Mini streams"));
        assert!(footnote(Some(&away(false)), "Mini", Host::Mac).unwrap().starts_with("A device at home is connected"));
    }

    #[test]
    fn link_callout_and_line() {
        let l = behind(Some((4_000_000, Some(1.))));
        let c = callout(Some(&l), None, "Mini", Host::Mac).unwrap();
        assert_eq!(c.text, format!("The link can’t carry Balanced. {} is recommended.", whole("Low · Standard")));
        assert_eq!(c.button, Some((format!("Use {}", whole("Low · Standard")), 4_000_000, Some(1.))));
        assert_eq!(
            stream_line(Some(&l), None, "Mini", Host::Mac).unwrap(),
            "The link can’t keep up with Balanced. Lower it in Settings."
        );
        let held = callout(Some(&l), Some(&away(false)), "Mini", Host::Mac).unwrap();
        assert_eq!(held.button, None);
        assert_eq!(stream_line(Some(&l), Some(&away(false)), "Mini", Host::Mac).unwrap(), "The link to Mini can’t keep up.");
        let lowest = callout(Some(&behind(None)), None, "Mini", Host::Mac).unwrap();
        assert_eq!(lowest.text, "The link to Mini is too slow for a steady picture, even at Low.");
        let stalled = Link { state: "stalled".into(), ..l.clone() };
        assert_eq!(callout(Some(&stalled), None, "Mini", Host::Mac), None, "stalled is never shown");
        let pc = callout(Some(&behind(Some((8_000_000, None)))), None, "Desk", Host::Pc).unwrap();
        assert_eq!(pc.text, "The link can’t carry Standard. Low is recommended.");
    }

    #[test]
    fn link_line_lingers_and_hides() {
        let mut l = LinkLine::default();
        l.update(Some("x".into()), true, 0.);
        assert!(l.visible);
        l.update(None, true, 1.);
        assert!(l.visible, "lingers");
        assert_eq!(l.recheck_at(), Some(3.));
        l.update(None, true, 3.);
        assert!(!l.visible && l.text.is_none());
        l.update(Some("x".into()), false, 4.);
        assert!(!l.visible, "hidden while something is open over the stream");
        l.update(None, false, 4.5);
        assert!(l.text.is_none(), "a covered line ends at once");
    }

    #[test]
    fn finds_keyframes() {
        assert!(annex_b_keyframe(&[0, 0, 0, 1, 0x40, 1, 0, 0, 1, 0x26, 1, 0xaf]), "VPS then IDR");
        assert!(!annex_b_keyframe(&[0, 0, 0, 1, 0x02, 1, 0xd0]), "a trailing picture");
        assert!(!annex_b_keyframe(&[]));
    }

    #[test]
    fn lock_cover_rules() {
        let other = json!({"locked":true,"offConsole":true});
        let locked = json!({"locked":true});
        assert_eq!(why(&other), Some(Why::OtherUser));
        assert_eq!(why(&locked), Some(Why::ScreenLocked));
        assert_eq!(why(&json!({})), None);
        assert!(off_console_view(&json!({"locked":true,"offConsole":true,"offConsoleView":true})));
        let s = shade_after_list(None, Some(Why::OtherUser), false);
        assert_eq!(s, Some(Shade::Locked(Why::OtherUser)));
        assert_eq!(shade_after_list(None, Some(Why::ScreenLocked), false), None, "the lock screen streams");
        assert_eq!(shade_after_list(None, Some(Why::OtherUser), true), None, "the view's picture is live");
        let u = shade_after_list(s, None, false);
        assert_eq!(u, Some(Shade::Unlocking));
        assert_eq!(shade_after_frame(u, false), u);
        assert_eq!(shade_after_frame(u, true), None);
        assert_eq!(shade_after_frame(s, true), s, "a keyframe does not lift the other user's cover");
        assert_eq!(shade_title(Shade::Locked(Why::OtherUser), "Desk", Host::Pc), "Another user started controlling this PC.");
        assert_eq!(shade_title(Shade::Locked(Why::OtherUser), "Mini", Host::Mac), "Another user started controlling this Mac.");
        assert_eq!(shade_title(Shade::Unlocking, "Mini", Host::Mac), "Unlocking…");
        assert_eq!(shade_detail(Shade::Locked(Why::OtherUser), None), Some("Log in to your account to reactivate screen sharing with Palmstation."));
    }
}
