//! Privacy on this PC, after the Mac host's (DarkenPolicy, PrivacyPolicy and AwayPolicy there): its screen covered
//! while a device uses it, the stream still seeing the desktop, and the PC locked when the last device leaves. Who
//! counts as away from home decides both, and the stream's quality too.
//!
//! The rules here are pure, events in and actions out, on the caller's clock. `curtain` draws the cover in its own
//! process, and `run` (Windows) ticks these rules against the host.
//!
//! - **Off unless turned on**: Darken this PC's screen and Lock this PC when the last device leaves both start off.
//! - **Which sessions darken**: with Only while a device is away from home, a session from away (`is_away`); without,
//!   every session.
//! - **Dark**: a session that darkens connected, or the wait after the last one left (Stay dark after the last device
//!   leaves, 5 or 30 s; 30 s after a dropped connection with Stay dark 30 seconds if a connection drops), or a lock
//!   under way after that departure, never longer than `HOLD` past it.
//! - **The lock**: when the last session of any kind leaves, after Wait before locking (5 or 30 s; 30 s after a drop
//!   whatever it says), unless a session connects again. With Only after a device away from home, only after a visit
//!   in which a device was away. It is never made at a lock screen, and not after the PC was unlocked here at it.
//! - **Someone at the PC**: while dark and unlocked, a key or click on this PC's own keyboard or mouse (never a
//!   device's input, which Windows marks injected) locks it with A key or click on this PC locks it on; with no
//!   device connected (the wait), it lights the screen at once instead, or locks if a lock is to follow.
//! - **Taken back**: an unlock while dark with no device's input at the lock screen in `REMOTE_UNLOCK` before it is
//!   the person at the PC: the screen stays lit until every device has left, and that visit does not lock the PC.
//! - **Never stuck**: the cover lives in its own process that drops when the host stops beating or dies (`curtain`).
use crate::lock_policy::Reading;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    net::IpAddr,
    time::{Duration, Instant},
};

/// A dropped connection's wait, for the lock always and for the dark with Stay dark 30 seconds if a connection drops.
pub const DROP_WAIT: Duration = Duration::from_secs(30);
/// The longest the dark holds after the last departure while a lock is under way.
pub const HOLD: Duration = Duration::from_secs(40);
/// A device's input at the lock screen this soon before an unlock makes the unlock the device's.
pub const REMOTE_UNLOCK: Duration = Duration::from_secs(15);
/// A key or click asks for a lock at most this often.
pub const LOCK_AGAIN: Duration = Duration::from_secs(5);

/// When this PC's screen is dark: never, while a device away from home is connected, or while any is.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Darken {
    #[default]
    Off,
    Away,
    Any,
}

/// The privacy switches, kept in app.json with the rest of this PC's own settings (never sent to devices).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub darken: Darken,
    pub darken_keys_lock: bool,
    /// Stay dark after the last device leaves, in seconds: 5 or 30.
    pub darken_wait: u32,
    pub darken_covers_drops: bool,
    pub lock_after_session: bool,
    pub lock_sleeps_display: bool,
    pub lock_only_after_away: bool,
    /// Wait before locking, in seconds: 5 or 30.
    pub lock_wait: u32,
}
impl Default for Config {
    fn default() -> Self {
        Self {
            darken: Darken::Off,
            darken_keys_lock: true,
            darken_wait: 5,
            darken_covers_drops: true,
            lock_after_session: false,
            lock_sleeps_display: true,
            lock_only_after_away: false,
            lock_wait: 30,
        }
    }
}
/// Settings' two waits.
pub const WAITS: [u32; 2] = [5, 30];
impl Config {
    fn darken_wait(&self, departure: Departure) -> Duration {
        let wait = Duration::from_secs(u64::from(self.darken_wait.clamp(1, 30)));
        if departure == Departure::Drop && self.darken_covers_drops { wait.max(DROP_WAIT) } else { wait }
    }
    fn lock_wait(&self, departure: Departure) -> Duration {
        let wait = Duration::from_secs(u64::from(self.lock_wait.clamp(1, 30)));
        if departure == Departure::Drop { wait.max(DROP_WAIT) } else { wait }
    }
}

/// How a session ended: the device ended it (`Leave`), or its connection failed or went quiet (`Drop`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Departure {
    Leave,
    Drop,
}
/// A key or click on this PC's own keyboard or mouse, or a movement of its mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Local {
    Key,
    Click,
    Move,
}
/// What the curtain says when someone at the PC touches it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hint {
    /// A device is connected and a key or click locks the PC.
    Locks,
    /// A device is connected; keys and clicks reach its apps.
    Shortcut,
    /// No device is connected: a key or click brings the screen back.
    Back,
    /// No device is connected and the PC locks in a moment.
    Locking,
}
impl Hint {
    pub fn word(self) -> &'static str {
        match self {
            Self::Locks => "locks",
            Self::Shortcut => "shortcut",
            Self::Back => "back",
            Self::Locking => "locking",
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Lock { sleep: bool },
    Say(String),
}

/// A device away from home: through Tailscale (100.64.0.0/10, fd7a:115c:a1e0::/48) or from a public address. Every
/// other address (this PC's LAN, link-local, loopback, unique-local) is at home.
pub fn is_away(ip: IpAddr) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    match ip {
        IpAddr::V4(a) => {
            let o = a.octets();
            let tailscale = o[0] == 100 && (o[1] & 0xc0) == 64;
            tailscale
                || !(a.is_private()
                    || a.is_loopback()
                    || a.is_link_local()
                    || a.is_unspecified()
                    || a.is_broadcast())
        }
        IpAddr::V6(a) => {
            let s = a.segments();
            let tailscale = s[0] == 0xfd7a && s[1] == 0x115c && s[2] == 0xa1e0;
            tailscale
                || !(a.is_loopback()
                    || a.is_unspecified()
                    || (s[0] & 0xfe00) == 0xfc00
                    || (s[0] & 0xffc0) == 0xfe80)
        }
    }
}
/// `is_away`, knowing this PC's own addresses: a global IPv6 address in the same /64 as one of them is a device on
/// this PC's own network (native IPv6 at home), so it is home.
pub fn is_away_from(ip: IpAddr, own: &[IpAddr]) -> bool {
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map_or(IpAddr::V6(v6), IpAddr::V4),
        v4 => v4,
    };
    if let IpAddr::V6(peer) = ip {
        let net = |a: &std::net::Ipv6Addr| a.segments()[..4].to_vec();
        if own.iter().any(|o| matches!(o, IpAddr::V6(o) if net(o) == net(&peer))) && is_away(ip) {
            let tailscale = peer.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0];
            return tailscale;
        }
    }
    is_away(ip)
}
/// Whether the away quality is the target: while every connected device is away; with none connected, as it was.
pub fn away_wanted(devices_away: &[bool], current: bool) -> bool {
    if devices_away.is_empty() { current } else { devices_away.iter().all(|a| *a) }
}

/// Who is connected, kept by the host: each session from its HELLO to its end, and whether it is away.
#[derive(Debug, Default)]
pub struct Presence {
    sessions: BTreeMap<usize, bool>,
    /// Bumped at every arrival and departure, so a reader sees a leave and a return between two looks.
    pub revision: u64,
    last_departure: Option<Departure>,
    secure_input: Option<Instant>,
}
impl Presence {
    pub fn arrive(&mut self, id: usize, away: bool) {
        self.sessions.insert(id, away);
        self.revision += 1;
    }
    pub fn depart(&mut self, id: usize, departure: Departure) {
        if self.sessions.remove(&id).is_some() {
            self.revision += 1;
            self.last_departure = Some(match (self.last_departure, departure) {
                (Some(Departure::Drop), _) | (_, Departure::Drop) => Departure::Drop,
                _ => Departure::Leave,
            });
        }
    }
    pub fn away(&self) -> Vec<bool> {
        self.sessions.values().copied().collect()
    }
    /// The departure since the last call, a drop winning.
    pub fn take_departure(&mut self) -> Option<Departure> {
        self.last_departure.take()
    }
    /// A device's input was posted at the lock screen or a secure desktop.
    pub fn secure_input(&mut self, now: Instant) {
        self.secure_input = Some(now);
    }
    pub fn secure_input_since(&self, now: Instant, within: Duration) -> bool {
        self.secure_input.is_some_and(|t| now.saturating_duration_since(t) <= within)
    }
}

#[derive(Debug)]
pub struct Policy {
    config: Config,
    sessions: usize,
    counting: usize,
    visit_away: bool,
    taken_back: bool,
    dark_until: Option<Instant>,
    lock_at: Option<Instant>,
    hold_until: Option<Instant>,
    last_lock: Option<Instant>,
    reading: Reading,
}
impl Policy {
    pub fn new(config: Config) -> Self {
        Self {
            config,
            sessions: 0,
            counting: 0,
            visit_away: false,
            taken_back: false,
            dark_until: None,
            lock_at: None,
            hold_until: None,
            last_lock: None,
            reading: Reading::Unlocked,
        }
    }
    pub fn config(&self) -> &Config {
        &self.config
    }
    fn darkens(&self, away: bool) -> bool {
        match self.config.darken {
            Darken::Off => false,
            Darken::Away => away,
            Darken::Any => true,
        }
    }
    /// A switch changed. A takeback ends: the next look starts fresh. Turning darkening off lifts it at once, and
    /// turning the lock off cancels a lock under way.
    pub fn configure(&mut self, config: Config) -> Vec<Action> {
        let mut say = vec![];
        if config == self.config {
            return say;
        }
        if config.darken == Darken::Off {
            self.dark_until = None;
        }
        if !config.lock_after_session && self.lock_at.take().is_some() {
            say.push(Action::Say("Privacy: Lock this PC when the last device leaves is off; this PC stays unlocked.".into()));
        }
        if config.darken != self.config.darken {
            self.taken_back = false;
        }
        self.config = config;
        say.push(Action::Say(Words::start_line(&self.config)));
        say
    }
    /// The sessions now (each one's away), and how the last one to leave since the last call left.
    pub fn sessions(&mut self, now: Instant, away: &[bool], departure: Option<Departure>) -> Vec<Action> {
        let mut say = vec![];
        let departure = departure.unwrap_or(Departure::Leave);
        let (before, counted) = (self.sessions, self.counting);
        self.sessions = away.len();
        self.counting = away.iter().filter(|a| self.darkens(**a)).count();
        if self.sessions > 0 && before == 0 {
            self.visit_away = false;
            if self.lock_at.take().is_some() {
                say.push(Action::Say("Privacy: a device connected again; this PC stays unlocked.".into()));
            }
            self.hold_until = None;
        }
        self.visit_away |= away.iter().any(|a| *a);
        if self.counting > 0 {
            self.dark_until = None;
        } else if counted > 0 && !self.taken_back {
            let wait = self.config.darken_wait(departure);
            self.dark_until = Some(now + wait);
            say.push(Action::Say(format!(
                "Privacy: the last device that darkens this PC left; its screen comes back in {} s unless one connects again.",
                wait.as_secs()
            )));
        }
        if self.sessions == 0 && before > 0 {
            if self.taken_back {
                self.taken_back = false;
                self.dark_until = None;
                if self.config.lock_after_session {
                    say.push(Action::Say("Privacy: the last device left; this PC was unlocked here meanwhile, so Palmstation leaves it unlocked.".into()));
                }
            } else if self.config.lock_after_session && (!self.config.lock_only_after_away || self.visit_away) {
                let wait = self.config.lock_wait(departure);
                self.lock_at = Some(now + wait);
                self.hold_until = Some(now + HOLD);
                say.push(Action::Say(format!(
                    "Privacy: the last device left; this PC locks in {} s unless one connects again.",
                    wait.as_secs()
                )));
            }
        }
        say
    }
    /// The console's reading changed. `remote`: a device's input reached the lock screen within `REMOTE_UNLOCK`.
    pub fn reading(&mut self, reading: Reading, remote: bool) -> Vec<Action> {
        let mut say = vec![];
        let was = self.reading;
        self.reading = reading;
        if reading != Reading::Unlocked || !was.locked() || remote {
            return say;
        }
        // Unlocked here, at the PC.
        if self.sessions > 0 {
            if self.config.darken != Darken::Off && !self.taken_back {
                self.taken_back = true;
                say.push(Action::Say("Privacy: this PC was unlocked here; its screen stays lit until every device has left, and Palmstation won't lock it then.".into()));
            }
        } else if self.dark_until.take().is_some() | self.lock_at.take().is_some() {
            self.hold_until = None;
            say.push(Action::Say("Privacy: this PC was unlocked here; its screen is lit and Palmstation won't lock it.".into()));
        }
        say
    }
    /// A key, click or movement on this PC's own keyboard or mouse, seen while the cover is up.
    pub fn local(&mut self, now: Instant, local: Local) -> Vec<Action> {
        let mut say = vec![];
        if self.reading != Reading::Unlocked || !self.dark(now) || local == Local::Move {
            return say;
        }
        if self.sessions > 0 {
            if self.config.darken_keys_lock && self.last_lock.is_none_or(|t| now.saturating_duration_since(t) >= LOCK_AGAIN) {
                self.last_lock = Some(now);
                say.push(Action::Say("Privacy: a key or click on this PC locked it.".into()));
                say.push(Action::Lock { sleep: false });
            }
        } else if self.lock_at.take().is_some() {
            self.last_lock = Some(now);
            say.push(Action::Say("Privacy: a key or click on this PC locked it before its wait ended.".into()));
            say.push(Action::Lock { sleep: self.config.lock_sleeps_display });
        } else if self.dark_until.take().is_some() {
            self.hold_until = None;
            say.push(Action::Say("Privacy: a key or click on this PC brought its screen back.".into()));
        }
        say
    }
    pub fn tick(&mut self, now: Instant) -> Vec<Action> {
        let mut say = vec![];
        if self.lock_at.is_some_and(|t| now >= t) {
            self.lock_at = None;
            if self.reading == Reading::Unlocked || self.reading == Reading::SecureDesktop {
                self.last_lock = Some(now);
                say.push(Action::Say(if self.config.lock_sleeps_display {
                    "Privacy: the last device left; Palmstation locked this PC and turned off its display.".into()
                } else {
                    "Privacy: the last device left; Palmstation locked this PC.".into()
                }));
                say.push(Action::Lock { sleep: self.config.lock_sleeps_display });
            } else {
                say.push(Action::Say("Privacy: the last device left; this PC was already locked.".into()));
            }
        }
        if self.dark_until.is_some_and(|t| now >= t) && !self.holding(now) {
            self.dark_until = None;
        }
        if self.hold_until.is_some_and(|t| now >= t) {
            self.hold_until = None;
        }
        say
    }
    /// The dark holds past its wait while a lock is under way, never past `hold_until`.
    fn holding(&self, now: Instant) -> bool {
        self.lock_at.is_some() && self.hold_until.is_some_and(|t| now < t)
    }
    /// Whether the cover is up now.
    pub fn dark(&self, now: Instant) -> bool {
        self.config.darken != Darken::Off
            && !self.taken_back
            && (self.counting > 0
                || self.dark_until.is_some_and(|t| now < t)
                || self.dark_until.is_some() && self.holding(now))
    }
    pub fn hint(&self) -> Hint {
        match (self.sessions > 0, self.config.darken_keys_lock, self.lock_at.is_some()) {
            (true, true, _) => Hint::Locks,
            (true, false, _) => Hint::Shortcut,
            (false, _, true) => Hint::Locking,
            (false, _, false) => Hint::Back,
        }
    }
}

/// Every word, in Settings and in host.log.
pub struct Words;
impl Words {
    pub const DARKEN: &str = "Darken this PC\u{2019}s screen";
    pub const DARKEN_AWAY: &str = "Only while a device is away from home";
    pub const DARKEN_KEYS: &str = "A key or click on this PC locks it";
    pub const DARKEN_WAIT: &str = "Stay dark after the last device leaves";
    pub const DARKEN_DROPS: &str = "Stay dark 30 seconds if a connection drops";
    pub const LOCK: &str = "Lock this PC when the last device leaves";
    pub const LOCK_SLEEPS: &str = "Turn off its display too";
    pub const LOCK_AWAY: &str = "Only after a device away from home";
    pub const LOCK_WAIT: &str = "Wait before locking";
    pub const WAIT_CHOICES: [&str; 2] = ["5 sec", "30 sec"];
    pub fn start_line(c: &Config) -> String {
        let darken = match c.darken {
            Darken::Off => "Privacy: Darken this PC\u{2019}s screen is off".to_string(),
            scope => format!(
                "Privacy: Darken this PC\u{2019}s screen is on: {} and for {} s after the last one leaves{}{}",
                if scope == Darken::Away { "while a device away from home is connected" } else { "while a device is connected" },
                c.darken_wait,
                if c.darken_covers_drops && c.darken_wait < 30 { " (30 s after a dropped connection)" } else { "" },
                if c.darken_keys_lock { "; a key or click on this PC locks it" } else { "; keys and clicks on this PC reach its apps" },
            ),
        };
        let lock = if c.lock_after_session {
            format!(
                "Lock this PC when the last device leaves is on: {} s after the last device leaves{}{}",
                c.lock_wait,
                if c.lock_only_after_away { ", when one connected from away from home," } else { "," },
                if c.lock_sleeps_display { " Palmstation locks this PC and turns off its display." } else { " Palmstation locks this PC." },
            )
        } else {
            "Lock this PC when the last device leaves is off.".into()
        };
        format!("{darken}. {lock}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(darken: Darken, lock: bool) -> Config {
        Config { darken, lock_after_session: lock, ..Config::default() }
    }
    fn locks(actions: &[Action]) -> Option<bool> {
        actions.iter().find_map(|a| match a {
            Action::Lock { sleep } => Some(*sleep),
            _ => None,
        })
    }
    const S: fn(u64) -> Duration = Duration::from_secs;

    #[test]
    fn away_is_tailscale_or_the_internet() {
        for home in ["192.168.1.20", "10.0.0.5", "172.16.3.4", "127.0.0.1", "169.254.1.1", "fe80::1", "fd12::1", "::1", "::ffff:192.168.1.2"] {
            assert!(!is_away(home.parse().unwrap()), "{home}");
        }
        for away in ["100.101.102.103", "100.64.0.1", "fd7a:115c:a1e0::1", "8.8.8.8", "2001:4860::8888", "::ffff:100.70.1.1"] {
            assert!(is_away(away.parse().unwrap()), "{away}");
        }
    }
    #[test]
    fn global_ipv6_on_this_pcs_own_network_is_home() {
        let own: Vec<IpAddr> = ["192.168.1.20", "2a02:8108:1:2:aaaa::1", "fe80::1"].iter().map(|a| a.parse().unwrap()).collect();
        assert!(!is_away_from("2a02:8108:1:2:bbbb::9".parse().unwrap(), &own));
        assert!(is_away_from("2a02:8108:1:3::9".parse().unwrap(), &own));
        assert!(is_away_from("2001:db8::1".parse().unwrap(), &own));
        assert!(!is_away_from("192.168.1.30".parse().unwrap(), &own));
        assert!(is_away_from("100.101.1.2".parse().unwrap(), &own));
        assert!(!is_away_from("::ffff:192.168.1.30".parse().unwrap(), &own));
    }
    #[test]
    fn away_quality_only_while_every_device_is_away() {
        assert!(away_wanted(&[true, true], false));
        assert!(!away_wanted(&[true, false], true));
        assert!(away_wanted(&[], true));
        assert!(!away_wanted(&[], false));
    }
    #[test]
    fn off_unless_turned_on() {
        let t = Instant::now();
        let mut p = Policy::new(Config::default());
        assert!(p.sessions(t, &[true], None).is_empty());
        assert!(!p.dark(t));
        let said = p.sessions(t, &[], Some(Departure::Leave));
        assert!(said.is_empty());
        assert!(p.tick(t + S(60)).is_empty());
    }
    #[test]
    fn dark_while_connected_then_its_wait() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, false));
        p.sessions(t, &[false], None);
        assert!(p.dark(t));
        p.sessions(t + S(10), &[], Some(Departure::Leave));
        assert!(p.dark(t + S(14)));
        p.tick(t + S(15));
        assert!(!p.dark(t + S(15)));
    }
    #[test]
    fn a_dropped_connection_stays_dark_thirty_seconds() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, false));
        p.sessions(t, &[false], None);
        p.sessions(t, &[], Some(Departure::Drop));
        p.tick(t + S(29));
        assert!(p.dark(t + S(29)));
        p.tick(t + S(30));
        assert!(!p.dark(t + S(30)));
    }
    #[test]
    fn only_away_sessions_darken_with_the_away_switch() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Away, false));
        p.sessions(t, &[false], None);
        assert!(!p.dark(t));
        p.sessions(t, &[false, true], None);
        assert!(p.dark(t));
    }
    #[test]
    fn coming_back_in_the_wait_cancels_the_lock_and_keeps_it_dark() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, true));
        p.sessions(t, &[true], None);
        p.sessions(t, &[], Some(Departure::Leave));
        p.sessions(t + S(3), &[true], None);
        assert!(p.dark(t + S(3)));
        assert_eq!(locks(&p.tick(t + S(60))), None);
    }
    #[test]
    fn locks_after_its_wait_and_holds_the_dark_until_then() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, true));
        p.sessions(t, &[false], None);
        p.sessions(t, &[], Some(Departure::Leave));
        p.tick(t + S(10));
        assert!(p.dark(t + S(10)), "the dark holds for the lock");
        assert_eq!(locks(&p.tick(t + S(30))), Some(true));
        p.reading(Reading::ScreenLocked, false);
        p.tick(t + S(31));
        assert!(!p.dark(t + S(31)));
    }
    #[test]
    fn the_dark_never_holds_past_its_cap() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, true));
        p.sessions(t, &[false], None);
        p.sessions(t, &[], Some(Departure::Leave));
        p.reading(Reading::ScreenLocked, false);
        p.tick(t + S(30));
        for s in 31..=HOLD.as_secs() + 1 {
            p.tick(t + S(s));
        }
        assert!(!p.dark(t + HOLD + S(1)));
    }
    #[test]
    fn only_after_away_skips_a_home_visit() {
        let t = Instant::now();
        let mut p = Policy::new(Config { lock_only_after_away: true, ..on(Darken::Off, true) });
        p.sessions(t, &[false], None);
        p.sessions(t, &[], Some(Departure::Leave));
        assert_eq!(locks(&p.tick(t + S(60))), None);
        p.sessions(t + S(70), &[true], None);
        p.sessions(t + S(71), &[], Some(Departure::Leave));
        assert_eq!(locks(&p.tick(t + S(101))), Some(true));
    }
    #[test]
    fn a_drop_waits_thirty_seconds_before_locking() {
        let t = Instant::now();
        let mut p = Policy::new(Config { lock_wait: 5, ..on(Darken::Off, true) });
        p.sessions(t, &[false], None);
        p.sessions(t, &[], Some(Departure::Drop));
        assert_eq!(locks(&p.tick(t + S(6))), None);
        assert_eq!(locks(&p.tick(t + S(30))), Some(true));
    }
    #[test]
    fn never_locks_at_a_lock_screen() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Off, true));
        p.sessions(t, &[false], None);
        p.reading(Reading::ScreenLocked, false);
        p.sessions(t, &[], Some(Departure::Leave));
        assert_eq!(locks(&p.tick(t + S(30))), None);
    }
    #[test]
    fn a_key_here_locks_while_a_device_is_connected() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, false));
        p.sessions(t, &[true], None);
        assert_eq!(locks(&p.local(t, Local::Move)), None);
        assert_eq!(locks(&p.local(t, Local::Key)), Some(false));
        assert_eq!(locks(&p.local(t + S(1), Local::Click)), None, "at most once in a while");
        p.configure(Config { darken_keys_lock: false, ..on(Darken::Any, false) });
        assert_eq!(locks(&p.local(t + S(10), Local::Key)), None);
        assert_eq!(p.hint(), Hint::Shortcut);
    }
    #[test]
    fn a_key_in_the_wait_lights_the_screen_or_locks_first() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, false));
        p.sessions(t, &[true], None);
        p.sessions(t, &[], Some(Departure::Leave));
        assert_eq!(p.hint(), Hint::Back);
        p.local(t + S(1), Local::Click);
        assert!(!p.dark(t + S(1)));
        let mut p = Policy::new(on(Darken::Any, true));
        p.sessions(t, &[true], None);
        p.sessions(t, &[], Some(Departure::Leave));
        assert_eq!(p.hint(), Hint::Locking);
        assert_eq!(locks(&p.local(t + S(1), Local::Key)), Some(true));
        assert_eq!(locks(&p.tick(t + S(31))), None, "locked once");
    }
    #[test]
    fn unlocked_here_lifts_the_dark_until_every_device_leaves() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, true));
        p.sessions(t, &[true], None);
        p.local(t, Local::Key);
        p.reading(Reading::ScreenLocked, false);
        assert!(p.dark(t));
        p.reading(Reading::Unlocked, false);
        assert!(!p.dark(t + S(1)));
        p.sessions(t + S(2), &[true, true], None);
        assert!(!p.dark(t + S(2)));
        p.sessions(t + S(3), &[], Some(Departure::Leave));
        assert!(!p.dark(t + S(4)));
        assert_eq!(locks(&p.tick(t + S(60))), None, "a visit unlocked here does not lock");
        p.sessions(t + S(70), &[true], None);
        assert!(p.dark(t + S(70)), "the next visit darkens as usual");
    }
    #[test]
    fn a_device_unlocking_keeps_it_dark() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, false));
        p.sessions(t, &[true], None);
        p.reading(Reading::ScreenLocked, false);
        p.reading(Reading::Unlocked, true);
        assert!(p.dark(t));
    }
    #[test]
    fn turning_darkening_off_lifts_it_at_once() {
        let t = Instant::now();
        let mut p = Policy::new(on(Darken::Any, false));
        p.sessions(t, &[true], None);
        p.configure(on(Darken::Off, false));
        assert!(!p.dark(t));
    }
    #[test]
    fn presence_keeps_the_worst_departure() {
        let mut presence = Presence::default();
        presence.arrive(1, true);
        presence.arrive(2, false);
        presence.depart(1, Departure::Drop);
        presence.depart(2, Departure::Leave);
        presence.depart(3, Departure::Leave);
        assert_eq!(presence.take_departure(), Some(Departure::Drop));
        assert_eq!(presence.take_departure(), None);
        assert_eq!(presence.revision, 4);
        let now = Instant::now();
        presence.secure_input(now);
        assert!(presence.secure_input_since(now + S(10), REMOTE_UNLOCK));
        assert!(!presence.secure_input_since(now + S(20), REMOTE_UNLOCK));
    }
    #[test]
    fn config_reads_old_and_partial_files() {
        let c: Config = serde_json::from_str(r#"{"darken":"away"}"#).unwrap();
        assert_eq!(c.darken, Darken::Away);
        assert_eq!(c.lock_wait, 30);
        assert!(Words::start_line(&c).contains("away from home"));
    }
}
