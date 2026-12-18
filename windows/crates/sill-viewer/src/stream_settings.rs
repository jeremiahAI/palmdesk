//! Stream settings from the viewer: the host's settings a phone's Settings panel
//! changes (quality, resolution, frame rate, encoding speed, virtual display,
//! send audio), set from the stream window's toolbar the phones' way. Nothing
//! new on the wire: kind 16 tells, kind 17 changes one field as an absolute
//! value with a token, and the host answers that token with a kind 16.
//!
//! Kind 16 is read leniently, field by field, because both hosts send it: a Mac
//! sends optional fields a Windows host leaves out, and a field this viewer
//! does not know is ignored. A field the host did not report (an older host)
//! is never sent, as the phones' ledger rule 9.
//!
//! `Ledger` is the phones' `SettingsLedger` (Sources/SillClientCore/
//! HostSettingsLedger.swift): a pick shows at once and waits for its answer,
//! the same pick twice sends nothing, and an answer that keeps the old value is
//! a refusal. `View` decides what each row of the panel shows.
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A Mac host's quality presets, per 60 fps, as its menu lists them (QualityPreset).
pub const MAC_QUALITIES: [(u64, &str); 7] = [
    (4_000_000, "Low"),
    (8_000_000, "Efficient"),
    (15_000_000, "Balanced"),
    (25_000_000, "High"),
    (40_000_000, "Pro"),
    (80_000_000, "Ultra"),
    (150_000_000, "Extreme"),
];
/// A Mac host's resolutions and frame rates (SettingsChoices); a Windows host's are
/// the ones its own Settings window offers (`crate::design`).
pub const MAC_SCALES: [(&str, f64); 2] = [("Retina", 2.), ("Standard", 1.)];
pub const MAC_RATES: [u64; 2] = [60, 120];
/// The choices one host offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Choices {
    pub qualities: Vec<(u64, String)>,
    pub scales: Vec<(String, f64)>,
    pub rates: Vec<u64>,
}
impl Choices {
    pub fn for_os(os: Option<&str>) -> Self {
        if os == Some("windows") {
            let d = crate::design::QUALITIES.iter().map(|(n, b)| (u64::from(*b), (*n).to_owned()));
            Self {
                qualities: d.collect(),
                scales: crate::design::SCALES.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect(),
                rates: crate::design::FRAME_RATES.iter().map(|r| u64::from(*r)).collect(),
            }
        } else {
            Self {
                qualities: MAC_QUALITIES.iter().map(|(b, n)| (*b, (*n).to_owned())).collect(),
                scales: MAC_SCALES.iter().map(|(n, s)| ((*n).to_owned(), *s)).collect(),
                rates: MAC_RATES.to_vec(),
            }
        }
    }
}
const TOKEN_BASE: u64 = 1 << 40;
/// How long a pick waits for its answer before the panel shows the host's value again.
pub const TIMEOUT_SECS: f64 = 5.;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Field {
    Bitrate,
    CaptureScale,
    MaxFps,
    PrioritizeSpeed,
    VirtualDisplay,
    SendAudio,
}
impl Field {
    pub const ALL: [Field; 6] = [
        Field::Bitrate,
        Field::CaptureScale,
        Field::MaxFps,
        Field::PrioritizeSpeed,
        Field::VirtualDisplay,
        Field::SendAudio,
    ];
    /// The JSON key, the same in kinds 16 and 17.
    pub fn key(self) -> &'static str {
        match self {
            Field::Bitrate => "bitrate",
            Field::CaptureScale => "captureScale",
            Field::MaxFps => "maxFPS",
            Field::PrioritizeSpeed => "prioritizeSpeed",
            Field::VirtualDisplay => "virtualDisplay",
            Field::SendAudio => "sendAudio",
        }
    }
    pub fn index(self) -> usize {
        Field::ALL.iter().position(|f| *f == self).unwrap()
    }
    pub fn from_index(i: usize) -> Option<Field> {
        Field::ALL.get(i).copied()
    }
}

/// One field's value: numbers as f64 (a bitrate, a scale, a rate), switches as bools.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value1 {
    Number(f64),
    Switch(bool),
}
impl Value1 {
    fn from_json(v: &Value) -> Option<Self> {
        v.as_bool().map(Value1::Switch).or_else(|| v.as_f64().map(Value1::Number))
    }
    fn to_json(self, field: Field) -> Value {
        match self {
            Value1::Switch(b) => json!(b),
            // Whole numbers go as integers: the hosts decode maxFPS and bitrate as integers.
            Value1::Number(n) if field != Field::CaptureScale => json!(n.round() as u64),
            Value1::Number(n) => json!(n),
        }
    }
    pub fn number(self) -> f64 {
        match self {
            Value1::Number(n) => n,
            Value1::Switch(b) => f64::from(u8::from(b)),
        }
    }
    pub fn on(self) -> bool {
        matches!(self, Value1::Switch(true))
    }
    /// For the GUI's window message: a field's value as one integer (a scale in hundredths).
    pub fn encode(self, field: Field) -> i64 {
        match (self, field) {
            (Value1::Number(n), Field::CaptureScale) => (n * 100.).round() as i64,
            (v, _) => v.number().round() as i64,
        }
    }
    pub fn decode(field: Field, raw: i64) -> Self {
        match field {
            Field::CaptureScale => Value1::Number(raw as f64 / 100.),
            Field::Bitrate | Field::MaxFps => Value1::Number(raw as f64),
            _ => Value1::Switch(raw != 0),
        }
    }
}

/// What a host's kind 16 says, the parts the panel shows.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct HostState {
    /// "macos" or "windows".
    pub os: Option<String>,
    /// The settings the host reported; a field it left out is absent.
    pub values: BTreeMap<Field, Value1>,
    pub persistent: bool,
    pub virtual_display_available: bool,
    pub virtual_display_note: Option<String>,
    pub software_encoder: bool,
    pub audio_note: Option<String>,
    /// What runs: "1512×948 · 60 fps · 15 Mbps".
    pub running: Option<String>,
    pub answering: Option<u64>,
    /// The host's away and home qualities, and its word on the link (`crate::link_status`).
    pub away: Option<crate::link_status::Away>,
    pub link: Option<crate::link_status::Link>,
    /// Whether this session's key is the host's own: only then do keys reach a locked screen.
    pub session_paired: Option<bool>,
    /// Whether the running stream is on the Mac's virtual display (`stream.onVirtualDisplay`), for Aa's Off.
    pub on_virtual_display: Option<bool>,
}
impl HostState {
    pub fn parse(v: &Value) -> Option<Self> {
        let s = v.get("settings")?;
        let mut values = BTreeMap::new();
        for f in Field::ALL {
            if let Some(x) = s.get(f.key()).and_then(Value1::from_json) {
                values.insert(f, x);
            }
        }
        // The three every host sends; without them it is not a settings state this viewer reads.
        if ![Field::Bitrate, Field::CaptureScale, Field::MaxFps].iter().all(|f| values.contains_key(f)) {
            return None;
        }
        let text = |k: &str| v.get(k).and_then(Value::as_str).filter(|s| !s.is_empty()).map(str::to_owned);
        let running = v.get("stream").filter(|s| s.is_object()).map(|s| {
            format!(
                "{}×{} · {} fps · {} Mbps",
                s["width"].as_u64().unwrap_or(0),
                s["height"].as_u64().unwrap_or(0),
                s["fps"].as_u64().unwrap_or(0),
                s["mbps"].as_u64().unwrap_or(0)
            )
        });
        Some(Self {
            os: text("os"),
            values,
            persistent: v["persistent"].as_bool().unwrap_or(true),
            virtual_display_available: v["virtualDisplayAvailable"].as_bool().unwrap_or(false),
            virtual_display_note: text("virtualDisplayNote"),
            software_encoder: v["softwareEncoder"].as_bool().unwrap_or(false),
            audio_note: text("audioNote"),
            running,
            answering: v["answering"].as_u64(),
            away: crate::link_status::Away::parse(v),
            link: crate::link_status::Link::parse(v),
            session_paired: v["sessionPaired"].as_bool(),
            on_virtual_display: v["stream"]["onVirtualDisplay"].as_bool(),
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Entry {
    value: Value1,
    token: u64,
    sent_at: f64,
}

/// The phones' ledger: the host's last state and this viewer's unanswered picks.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ledger {
    pub host: Option<HostState>,
    pending: BTreeMap<Field, Entry>,
    next_token: u64,
}
impl Ledger {
    /// The host's values with every unanswered pick laid over them.
    pub fn displayed(&self) -> Option<BTreeMap<Field, Value1>> {
        let mut v = self.host.as_ref()?.values.clone();
        for (f, e) in &self.pending {
            v.insert(*f, e.value);
        }
        Some(v)
    }
    pub fn pending(&self, field: Field) -> bool {
        self.pending.contains_key(&field)
    }
    /// A control set `field` to `value`. Returns kind 17's JSON to send, or nothing:
    /// no state yet, a field the host did not report, or the value already shown.
    pub fn pick(&mut self, field: Field, value: Value1, now: f64) -> Option<Value> {
        let shown = self.displayed()?;
        let current = shown.get(&field)?;
        if *current == value {
            return None;
        }
        self.next_token += 1;
        // The session's own kind 17 (the speaker's Send Audio) counts from 1; picks
        // count from 2^40, so an answer to one is never taken for the other's.
        let token = TOKEN_BASE + self.next_token;
        self.pending.insert(field, Entry { value, token, sent_at: now });
        let mut out = json!({ "token": token });
        out[field.key()] = value.to_json(field);
        Some(out)
    }
    /// A kind 16 arrived. Returns the fields this answer refused (empty for a broadcast).
    pub fn receive(&mut self, mut state: HostState) -> Vec<Field> {
        let answering = state.answering.take();
        let values = state.values.clone();
        self.host = Some(state);
        let Some(token) = answering else { return vec![] };
        let mut refused = vec![];
        self.pending.retain(|f, e| {
            if e.token != token {
                return true;
            }
            if values.get(f) != Some(&e.value) {
                refused.push(*f);
            }
            false
        });
        refused
    }
    /// Drops picks older than the timeout; true if any went.
    pub fn expire(&mut self, now: f64) -> bool {
        let before = self.pending.len();
        self.pending.retain(|_, e| now - e.sent_at <= TIMEOUT_SECS);
        self.pending.len() != before
    }
    pub fn reset(&mut self) {
        self.host = None;
        self.pending.clear();
    }
}

/// One switch row.
#[derive(Clone, Debug, PartialEq)]
pub struct Switch {
    pub on: bool,
    pub enabled: bool,
    pub pending: bool,
    pub caption: String,
    pub warning: bool,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Loading,
    /// Connected a while with no kind 16: a host too old to take settings from here.
    Older,
    Ready,
}
/// What the panel shows, from the ledger alone.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub phase: Phase,
    pub host_name: String,
    pub bitrate: u64,
    /// "High", or "12 Mbps" for a bitrate set by hand on the host.
    pub quality: String,
    /// The Quality menu: every preset, and a hand-set bitrate after them (shown, never offered by a host's menu).
    pub qualities: Vec<(u64, String)>,
    pub capture_scale: f64,
    /// Resolution's segments, and the one nearest the value shown.
    pub scales: Vec<(String, f64)>,
    pub scale_index: usize,
    pub max_fps: u64,
    pub rates: Vec<u64>,
    pub rate_index: usize,
    pub pending: Vec<Field>,
    pub prioritize_speed: Switch,
    /// None: a Mac host that cannot make one while it is off. Its only remedy is a command-line
    /// flag, nothing this viewer's user can do, so there is no row; a Windows host's reason
    /// (install the display driver) is one they can act on, so its row stays.
    pub virtual_display: Option<Switch>,
    /// None: a host without sound.
    pub send_audio: Option<Switch>,
    pub callouts: Vec<String>,
    pub footer: String,
    pub running: Option<String>,
    /// "Away: Low · Standard" under the title, while the host counts this connection as away.
    pub away_line: Option<String>,
    /// The link's callout while it is behind, with its suggestion's button.
    pub link_callout: Option<crate::link_status::Callout>,
    /// Under the footer, away from home.
    pub away_note: Option<String>,
}
pub fn quality_name(choices: &Choices, bitrate: u64) -> String {
    choices
        .qualities
        .iter()
        .find(|(b, _)| *b == bitrate)
        .map(|(_, n)| n.clone())
        .unwrap_or_else(|| format!("{} Mbps", (bitrate as f64 / 1e6).round()))
}
impl View {
    pub fn new(ledger: &Ledger, host_name: &str, waited_long: bool, problem: Option<&str>) -> Self {
        let footer = format!("Applies to every device streaming from {host_name}. The stream restarts for a moment.");
        let off = |caption: String| Switch { on: false, enabled: false, pending: false, caption, warning: false };
        let mut view = View {
            phase: if waited_long { Phase::Older } else { Phase::Loading },
            host_name: host_name.to_owned(),
            bitrate: 0,
            quality: String::new(),
            qualities: vec![],
            capture_scale: 1.,
            scales: vec![],
            scale_index: 0,
            max_fps: 60,
            rates: vec![],
            rate_index: 0,
            pending: vec![],
            prioritize_speed: off(String::new()),
            virtual_display: None,
            send_audio: None,
            callouts: vec![],
            footer,
            running: None,
            away_line: None,
            link_callout: None,
            away_note: None,
        };
        let (Some(host), Some(shown)) = (ledger.host.as_ref(), ledger.displayed()) else { return view };
        let num = |f| shown.get(&f).map(|v: &Value1| v.number()).unwrap_or(0.);
        let on = |f| shown.get(&f).is_some_and(|v: &Value1| v.on());
        let pending = |f| ledger.pending(f);
        let choices = Choices::for_os(host.os.as_deref());
        view.phase = Phase::Ready;
        view.bitrate = num(Field::Bitrate) as u64;
        view.quality = quality_name(&choices, view.bitrate);
        view.qualities = choices.qualities.iter().map(|(b, n)| (*b, format!("{n} — {} Mbps", b / 1_000_000))).collect();
        if !choices.qualities.iter().any(|(b, _)| *b == view.bitrate) {
            view.qualities.push((view.bitrate, format!("Custom — {}", quality_name(&choices, view.bitrate))));
        }
        view.capture_scale = num(Field::CaptureScale);
        let scales: Vec<f64> = choices.scales.iter().map(|s| s.1).collect();
        view.scale_index = crate::design::nearest(&scales, view.capture_scale);
        view.scales = choices.scales;
        view.max_fps = num(Field::MaxFps) as u64;
        let rates: Vec<f64> = choices.rates.iter().map(|r| *r as f64).collect();
        view.rate_index = crate::design::nearest(&rates, view.max_fps as f64);
        view.rates = choices.rates;
        view.pending = Field::ALL.into_iter().filter(|f| pending(*f)).collect();
        if host.software_encoder {
            view.callouts.push(format!(
                "{host_name}’s hardware encoder is busy or not responding, so for now streams run at up to 60 fps."
            ));
        }
        if let Some(p) = problem {
            view.callouts.push(p.to_owned());
        }
        view.prioritize_speed = Switch {
            on: on(Field::PrioritizeSpeed),
            enabled: shown.contains_key(&Field::PrioritizeSpeed),
            pending: pending(Field::PrioritizeSpeed),
            caption: format!("Lower latency when {host_name} is busy, at a softer picture."),
            warning: false,
        };
        // Off and impossible on this host: disabled, the reason under it, or no row from a Mac. On, it
        // can always be turned off.
        let vd = on(Field::VirtualDisplay);
        let hidden = !host.virtual_display_available && !vd && host.os.as_deref() != Some("windows");
        view.virtual_display = (!hidden).then(|| Switch {
            on: vd,
            enabled: host.virtual_display_available || vd,
            pending: pending(Field::VirtualDisplay),
            caption: host.virtual_display_note.clone().unwrap_or_else(|| {
                format!("The window you pick moves onto an invisible display on {host_name} while it streams, so it keeps updating when covered.")
            }),
            warning: host.virtual_display_note.is_some(),
        });
        if let Some(send) = shown.get(&Field::SendAudio).map(|v| v.on()) {
            let (caption, warning) = match (send, &host.audio_note) {
                (true, Some(note)) => (note.clone(), true),
                (true, None) => (format!("Every connected device hears what streams, and {host_name} keeps playing it too."), false),
                (false, _) => (format!("Hear what streams on every connected device; {host_name} keeps playing it too."), false),
            };
            view.send_audio = Some(Switch { on: send, enabled: true, pending: pending(Field::SendAudio), caption, warning });
        }
        if !host.persistent {
            view.footer.push_str(" The host keeps these until it quits.");
        }
        view.running = host.running.clone();
        let flavor = crate::link_status::Host::for_os(host.os.as_deref());
        view.away_line = crate::link_status::header_line(host.away.as_ref(), flavor);
        view.link_callout = crate::link_status::callout(host.link.as_ref(), host.away.as_ref(), host_name, flavor);
        view.away_note = crate::link_status::footnote(host.away.as_ref(), host_name, flavor);
        view
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mac_state() -> Value {
        // A Mac host's kind 16, with the fields a Windows host leaves out.
        json!({"os":"macos","settings":{"maxFPS":60,"bitrate":15000000,"captureScale":2,"prioritizeSpeed":false,
            "virtualDisplay":false,"directWireless":true,"sendAudio":true,"virtualDesktop":false,"virtualDesktopApps":true},
            "persistent":true,"virtualDisplayAvailable":true,"softwareEncoder":false,"sessionPaired":true,
            "stream":{"width":1512,"height":948,"fps":60,"mbps":15,"onVirtualDisplay":false}})
    }
    fn windows_state() -> Value {
        json!({"os":"windows","settings":{"maxFPS":60,"bitrate":15000000,"captureScale":1.0,"prioritizeSpeed":false,
            "virtualDisplay":false,"sendAudio":false},"persistent":true,"virtualDisplayAvailable":false,
            "virtualDisplayNote":"Install the Palmdesk display driver to use it.","softwareEncoder":false,"sessionPaired":true,
            "away":{"homeBitrate":15000000,"homeCaptureScale":1.0,"awayBitrate":4000000,"awayCaptureScale":1.0,
            "thisConnectionAway":false,"awayRunning":false}})
    }
    fn ready(v: Value) -> Ledger {
        let mut l = Ledger::default();
        l.receive(HostState::parse(&v).unwrap());
        l
    }

    #[test]
    fn reads_both_hosts_kind_16() {
        let mac = HostState::parse(&mac_state()).unwrap();
        assert_eq!(mac.values[&Field::CaptureScale], Value1::Number(2.));
        assert_eq!(mac.running.as_deref(), Some("1512×948 · 60 fps · 15 Mbps"));
        let win = HostState::parse(&windows_state()).unwrap();
        assert_eq!(win.values[&Field::SendAudio], Value1::Switch(false));
        assert_eq!(win.virtual_display_note.as_deref(), Some("Install the Palmdesk display driver to use it."));
        assert!(HostState::parse(&json!({"os":"macos"})).is_none(), "an os-only state is not a settings state");
    }

    #[test]
    fn a_pick_sends_one_field_shows_at_once_and_waits() {
        let mut l = ready(mac_state());
        let out = l.pick(Field::MaxFps, Value1::Number(120.), 0.).unwrap();
        assert_eq!(out, json!({"token":TOKEN_BASE + 1,"maxFPS":120}), "that field alone, as an absolute value, with a token");
        assert!(l.pending(Field::MaxFps));
        assert_eq!(View::new(&l, "Studio", false, None).max_fps, 120, "shown at once");
        assert!(l.pick(Field::MaxFps, Value1::Number(120.), 0.).is_none(), "the same pick twice sends nothing");
        let mut answer = mac_state();
        answer["settings"]["maxFPS"] = json!(120);
        answer["answering"] = json!(TOKEN_BASE + 1);
        assert!(l.receive(HostState::parse(&answer).unwrap()).is_empty());
        assert!(!l.pending(Field::MaxFps));
    }

    #[test]
    fn an_answer_that_keeps_the_old_value_is_a_refusal() {
        let mut l = ready(mac_state());
        l.pick(Field::Bitrate, Value1::Number(40e6), 0.).unwrap();
        let mut answer = mac_state();
        answer["answering"] = json!(TOKEN_BASE + 1);
        assert_eq!(l.receive(HostState::parse(&answer).unwrap()), vec![Field::Bitrate]);
        assert_eq!(View::new(&l, "Studio", false, None).bitrate, 15_000_000, "the host's value again");
    }

    #[test]
    fn scale_goes_as_a_number_and_rates_as_integers() {
        let mut l = ready(mac_state());
        assert_eq!(l.pick(Field::CaptureScale, Value1::Number(1.), 0.).unwrap(), json!({"token":TOKEN_BASE + 1,"captureScale":1.0}));
        assert_eq!(l.pick(Field::Bitrate, Value1::Number(25e6), 0.).unwrap(), json!({"token":TOKEN_BASE + 2,"bitrate":25000000}));
        assert_eq!(l.pick(Field::SendAudio, Value1::Switch(false), 0.).unwrap(), json!({"token":TOKEN_BASE + 3,"sendAudio":false}));
    }

    #[test]
    fn a_field_the_host_did_not_report_is_never_sent() {
        let mut v = windows_state();
        v["settings"].as_object_mut().unwrap().remove("sendAudio");
        let mut l = ready(v);
        assert!(l.pick(Field::SendAudio, Value1::Switch(true), 0.).is_none());
        assert!(View::new(&l, "PC", false, None).send_audio.is_none(), "no sound row");
    }

    #[test]
    fn unanswered_picks_expire() {
        let mut l = ready(mac_state());
        l.pick(Field::MaxFps, Value1::Number(120.), 0.).unwrap();
        assert!(!l.expire(TIMEOUT_SECS - 1.));
        assert!(l.expire(TIMEOUT_SECS + 1.));
        assert_eq!(View::new(&l, "Studio", false, None).max_fps, 60);
    }

    #[test]
    fn rows() {
        assert_eq!(View::new(&Ledger::default(), "PC", false, None).phase, Phase::Loading);
        assert_eq!(View::new(&Ledger::default(), "PC", true, None).phase, Phase::Older);
        let win = View::new(&ready(windows_state()), "PC", false, None);
        assert_eq!(win.phase, Phase::Ready);
        assert_eq!(win.quality, "Standard");
        let vd = win.virtual_display.as_ref().unwrap();
        assert!(!vd.enabled, "off and unavailable: disabled, the driver note under it");
        assert!(vd.warning);
        let mut cli = mac_state();
        cli["virtualDisplayAvailable"] = json!(false);
        cli["virtualDisplayNote"] = json!("Start SillHost with --virtual-display to use it.");
        assert!(View::new(&ready(cli), "Studio", false, None).virtual_display.is_none(), "a Mac's command-line remedy is no row");
        assert_eq!(win.send_audio.as_ref().map(|s| s.on), Some(false));
        let mut on = windows_state();
        on["settings"]["virtualDisplay"] = json!(true);
        assert!(View::new(&ready(on), "PC", false, None).virtual_display.unwrap().enabled, "on can always be turned off");
        let mut custom = mac_state();
        custom["settings"]["bitrate"] = json!(12_000_000);
        let v = View::new(&ready(custom), "Studio", false, None);
        assert_eq!(v.quality, "12 Mbps");
        assert_eq!(v.qualities.len(), MAC_QUALITIES.len() + 1);
        assert_eq!(v.scales[v.scale_index].0, "Retina");
        assert_eq!(win.rates, vec![30, 60, 120], "a Windows host's own choices");
        assert_eq!(win.scales[win.scale_index].0, "Full");
    }

    #[test]
    fn values_cross_the_window_message() {
        for (f, v) in [(Field::CaptureScale, Value1::Number(2.)), (Field::Bitrate, Value1::Number(150e6)), (Field::SendAudio, Value1::Switch(true))] {
            assert_eq!(Value1::decode(f, v.encode(f)), v);
        }
    }
}
