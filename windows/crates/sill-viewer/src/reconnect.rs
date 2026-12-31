//! When a stream session ends by itself, whether this viewer dials the host
//! again, when, and what it says meanwhile. The phones' rules: Android's
//! `ReconnectClock` and `DiscoveryPolicy` (a nearby host is dialed again at
//! once; a remote one after 2, 4, 8, then every 10 s; no new dial 120 s after
//! the loss) and the iOS and Mac `GoodbyePolicy` (the host's goodbye reason
//! decides whether to come back at all). Pure: the GUI asks it at every loss
//! and failed dial, and at the time it said to look again.

/// How the session ended, as the session worker saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ending {
    /// This viewer ended it: Disconnect, Close, or the window going away.
    Deliberate,
    /// The host said goodbye (kind 22) with a reason.
    Goodbye {
        reason: String,
        message: Option<String>,
        reconnect: bool,
    },
    /// The connection just stopped: silence, a reset, a closed socket.
    Dropped,
    /// The host answered a dial, but the window being streamed is gone.
    SourceGone,
}

/// What the viewer does about an ending.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outcome {
    /// Dial the host again by itself.
    pub reconnect: bool,
    /// Those dials may go to a remote (not nearby) address.
    pub remote_allowed: bool,
    /// The line under the heading, on the overlay or the ended screen.
    pub line: String,
}

/// The longest host message shown, in characters.
pub const MESSAGE_LIMIT: usize = 300;

/// The host's own words, one line, without control or bidirectional
/// characters; `None` when nothing printable is left.
pub fn clean_message(message: &str) -> Option<String> {
    let bidi = |c: char| matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let text: String = message
        .chars()
        .map(|c| if c.is_whitespace() { ' ' } else { c })
        .filter(|c| !c.is_control() && !bidi(*c))
        .collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let text: String = text.chars().take(MESSAGE_LIMIT).collect();
    (!text.is_empty()).then_some(text)
}

pub fn outcome(ending: &Ending, host: &str) -> Outcome {
    let o = |reconnect, remote_allowed, line: String| Outcome {
        reconnect,
        remote_allowed,
        line,
    };
    match ending {
        Ending::Deliberate => o(false, false, format!("Disconnected from {host}.")),
        Ending::Dropped => o(true, true, "The connection dropped.".into()),
        Ending::SourceGone => o(
            false,
            false,
            format!("The window this stream showed is no longer open on {host}."),
        ),
        Ending::Goodbye {
            reason,
            message,
            reconnect,
        } => {
            let theirs = message.as_deref().and_then(clean_message);
            match reason.as_str() {
                "quit" => o(true, true, format!("{host} quit Palmstation.")),
                "removed" | "pairing" | "unpaired" => o(
                    false,
                    false,
                    format!("{host} removed this PC. To use it again, pair it again."),
                ),
                "pairingRequired" => o(
                    false,
                    false,
                    format!("{host} now asks devices to pair. Pair this PC to connect."),
                ),
                "remoteOff" => o(true, false, format!("{host} turned off Remote Access.")),
                "internetOff" => o(
                    true,
                    false,
                    format!("{host} stopped accepting connections from the internet."),
                ),
                "busy" => o(
                    true,
                    true,
                    format!("{host} is serving as many devices as it allows."),
                ),
                // Dialing again meets the same version check, whatever the host says.
                "update" => o(
                    false,
                    false,
                    theirs
                        .unwrap_or_else(|| format!("Update Palmstation on this PC to keep using {host}.")),
                ),
                _ => o(
                    *reconnect,
                    true,
                    theirs.unwrap_or_else(|| format!("{host} closed the connection.")),
                ),
            }
        }
    }
}

/// An address on this network: private IPv4, link-local, IPv6 unique-local or
/// link-local, or a `.local` name. A tunnel (100.64.0.0/10), a public address
/// or any other name is remote.
pub fn nearby(address: &str) -> bool {
    let bare = address
        .trim_start_matches('[')
        .split(']')
        .next()
        .unwrap_or("");
    let bare = bare.split('%').next().unwrap_or("");
    match bare.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(v4)) => v4.is_private() || v4.is_link_local(),
        Ok(std::net::IpAddr::V6(v6)) => {
            let first = v6.segments()[0];
            first & 0xffc0 == 0xfe80 || first & 0xfe00 == 0xfc00
        }
        Err(_) => bare
            .to_ascii_lowercase()
            .trim_end_matches('.')
            .ends_with(".local"),
    }
}

/// No automatic dial starts this long after the loss.
pub const WINDOW: f64 = 120.;
/// A nearby host's failed dial is tried again after this long.
pub const NEARBY_RETRY: f64 = 1.;
/// A remote host is dialed after 2, 4, 8, then every 10 s.
pub const REMOTE_RETRY: [f64; 4] = [2., 4., 8., 10.];
/// After this many failed dials the line says the host may be asleep.
pub const QUIET_AFTER: u32 = 3;

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Dial now.
    Dial,
    /// Nothing now: look again at this time.
    Wait(f64),
    /// Stop: show the ended screen.
    Stop,
}

/// The automatic reconnect of one lost session. Times are seconds on any
/// monotonic clock the caller keeps.
#[derive(Debug, Clone)]
pub struct Clock {
    lost_at: f64,
    remote_allowed: bool,
    failures: u32,
    failed_at: f64,
}
impl Clock {
    pub fn new(lost_at: f64, remote_allowed: bool) -> Self {
        Self {
            lost_at,
            remote_allowed,
            failures: 0,
            failed_at: lost_at,
        }
    }
    /// The dial `next` asked for did not connect.
    pub fn failed(&mut self, now: f64) {
        self.failures += 1;
        self.failed_at = now;
    }
    pub fn failures(&self) -> u32 {
        self.failures
    }
    pub fn quiet(&self) -> bool {
        self.failures >= QUIET_AFTER
    }
    /// `nearby`: the host's address is on this network now.
    pub fn next(&self, nearby: bool, now: f64) -> Step {
        let end = self.lost_at + WINDOW;
        if (!nearby && !self.remote_allowed) || now >= end {
            return Step::Stop;
        }
        let delay = match (nearby, self.failures) {
            (true, 0) => 0.,
            (true, _) => NEARBY_RETRY,
            (false, n) => REMOTE_RETRY[(n as usize).min(REMOTE_RETRY.len() - 1)],
        };
        let due = self.failed_at + delay;
        if now >= due {
            Step::Dial
        } else if due >= end {
            Step::Wait(end)
        } else {
            Step::Wait(due)
        }
    }
    /// The overlay's line while reconnecting: the reason first, then, once
    /// dials keep failing, that the host may be asleep.
    pub fn line(&self, host: &str, reason: &str) -> String {
        if self.quiet() {
            format!("{host} isn’t answering. It may be asleep or off the network.")
        } else {
            reason.into()
        }
    }
}

/// The ended screen's line after the reconnect gave up: why it was lost,
/// then that it stopped.
pub fn stopped_line(host: &str, reason: &str) -> String {
    format!("{reason} Stopped trying to reach {host}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn goodbye(reason: &str, message: Option<&str>, reconnect: bool) -> Ending {
        Ending::Goodbye {
            reason: reason.into(),
            message: message.map(Into::into),
            reconnect,
        }
    }

    #[test]
    fn deliberate_removed_pairing_and_update_never_come_back() {
        for ending in [
            Ending::Deliberate,
            goodbye("removed", None, false),
            goodbye("unpaired", None, true),
            goodbye("pairingRequired", None, false),
            goodbye("update", Some("Update to 0.7"), false),
            goodbye("update", None, true),
            Ending::SourceGone,
            goodbye("somethingNew", None, false),
        ] {
            assert!(!outcome(&ending, "Studio").reconnect, "{ending:?}");
        }
    }

    #[test]
    fn drops_quits_and_busy_come_back_anywhere() {
        for ending in [
            Ending::Dropped,
            goodbye("quit", None, true),
            goodbye("busy", None, false),
        ] {
            let o = outcome(&ending, "Studio");
            assert!(o.reconnect && o.remote_allowed, "{ending:?}");
        }
        assert_eq!(
            outcome(&goodbye("quit", None, true), "Studio").line,
            "Studio quit Palmstation."
        );
    }

    #[test]
    fn remote_off_comes_back_only_nearby() {
        let o = outcome(&goodbye("remoteOff", None, true), "Studio");
        assert!(o.reconnect && !o.remote_allowed);
        let clock = Clock::new(0., o.remote_allowed);
        assert_eq!(clock.next(false, 0.), Step::Stop);
        assert_eq!(clock.next(true, 0.), Step::Dial);
    }

    #[test]
    fn unknown_reason_shows_the_hosts_words_and_follows_its_reconnect() {
        let o = outcome(
            &goodbye("maintenance", Some("Back\nin\u{202e} 5\u{7} min"), true),
            "Studio",
        );
        assert_eq!(o.line, "Back in 5 min");
        assert!(o.reconnect);
        let o = outcome(&goodbye("maintenance", Some("  \n"), false), "Studio");
        assert_eq!(o.line, "Studio closed the connection.");
        assert!(!o.reconnect);
        assert_eq!(
            clean_message(&"x".repeat(400)).unwrap().len(),
            MESSAGE_LIMIT
        );
    }

    #[test]
    fn nearby_redials_at_once_then_every_second() {
        let mut c = Clock::new(10., true);
        assert_eq!(c.next(true, 10.), Step::Dial);
        c.failed(10.5);
        assert_eq!(c.next(true, 10.6), Step::Wait(11.5));
        assert_eq!(c.next(true, 11.5), Step::Dial);
    }

    #[test]
    fn remote_backs_off_2_4_8_10_10() {
        let mut c = Clock::new(0., true);
        let mut now = 0.;
        for delay in [2., 4., 8., 10., 10.] {
            assert_eq!(c.next(false, now), Step::Wait(now + delay));
            now += delay;
            assert_eq!(c.next(false, now), Step::Dial);
            c.failed(now);
        }
        assert!(c.quiet());
    }

    #[test]
    fn stops_120_seconds_after_the_loss() {
        let mut c = Clock::new(0., true);
        c.failed(117.);
        assert_eq!(c.next(false, 118.), Step::Wait(WINDOW));
        assert_eq!(c.next(false, WINDOW), Step::Stop);
        assert_eq!(c.next(true, WINDOW + 1.), Step::Stop);
    }

    #[test]
    fn stopped_line_keeps_the_reason() {
        assert_eq!(
            stopped_line("Studio", "Studio quit Palmstation."),
            "Studio quit Palmstation. Stopped trying to reach Studio."
        );
    }

    #[test]
    fn line_turns_quiet_after_three_failures() {
        let mut c = Clock::new(0., true);
        assert_eq!(
            c.line("Studio", "The connection dropped."),
            "The connection dropped."
        );
        for t in 1..=3 {
            c.failed(t as f64);
        }
        assert!(c.line("Studio", "x").contains("isn’t answering"));
    }

    #[test]
    fn nearby_addresses() {
        for a in [
            "192.168.1.20",
            "10.0.0.3",
            "172.20.1.1",
            "169.254.3.4",
            "[fe80::1%12]",
            "fd12::4",
            "studio.local",
            "Studio.local.",
        ] {
            assert!(nearby(a), "{a}");
        }
        for a in [
            "100.64.0.1",
            "8.8.8.8",
            "2001:db8::1",
            "studio.example.com",
            "",
        ] {
            assert!(!nearby(a), "{a}");
        }
    }
}
