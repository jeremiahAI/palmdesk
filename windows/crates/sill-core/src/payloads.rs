use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum StreamSource {
    Window {
        #[serde(rename = "_0")]
        id: u32,
    },
    Desktop {},
    None {},
}
impl Default for StreamSource {
    fn default() -> Self {
        Self::None {}
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowInfo {
    pub id: u32,
    pub title: String,
    pub app_name: String,
    #[serde(rename = "bundleID")]
    pub bundle_id: String,
    pub width: i32,
    pub height: i32,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WindowList {
    pub mac_name: String,
    pub windows: Vec<WindowInfo>,
    pub active: StreamSource,
    pub protocol: u32,
    pub host_version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub clipboard: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop_displays: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop_display: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub desktop_display_names: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub locked: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub off_console: Option<bool>,
    /// 0 off, 1 takes files from devices, 2 also gives them (Get Files).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
    /// 1: this host shows when a device records the stream (`ClientStats.recording`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recordings: Option<u32>,
    /// 1: this host takes kind 28's six trackpad gestures (`TrackpadGesture::NAMES`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gestures: Option<u32>,
    /// 1: this host takes `InputEvent::Magnify` and `InputEvent::Rotate`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pinch: Option<u32>,
    /// 1: this host takes kind 45's pen (`PenInput`) with pressure and tilt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pencil: Option<u32>,
}
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Hello {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub app_version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub protocol: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub audio: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub off_console_view: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_focus: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub platform: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keys: Option<String>,
    /// 1: the device takes files from the host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files: Option<u32>,
    /// 1: the device shows the Mac's password sheets (kind 65) and sends a password as kind 66.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secrets: Option<u32>,
}
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Viewport {
    pub width: f64,
    pub height: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scale: Option<f64>,
    pub fps: Option<u32>,
    pub local_cursor: Option<bool>,
}
impl Default for Viewport {
    fn default() -> Self {
        Self {
            width: 1280.,
            height: 800.,
            scale: None,
            fps: Some(60),
            local_cursor: Some(true),
        }
    }
}
impl Viewport {
    pub fn valid(&self) -> bool {
        (1. ..=16384.).contains(&self.width)
            && (1. ..=16384.).contains(&self.height)
            && self.scale.is_none_or(|s| (0.25..=4.).contains(&s))
    }
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PointerAction {
    Move,
    LeftDown,
    LeftUp,
    RightDown,
    RightUp,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScrollPhase {
    Began,
    Ended,
    MomentumBegan,
    MomentumEnded,
}
/// Where a two-finger pinch or turn is (`InputEvent::Magnify`, `InputEvent::Rotate`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PinchPhase {
    Began,
    Changed,
    Ended,
}
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum InputEvent {
    Pointer {
        #[serde(rename = "_0")]
        action: PointerAction,
        x: f64,
        y: f64,
    },
    Scroll {
        x: f64,
        y: f64,
        dx: f64,
        dy: f64,
    },
    ScrollGesture {
        #[serde(rename = "_0")]
        phase: ScrollPhase,
        x: f64,
        y: f64,
    },
    Text {
        #[serde(rename = "_0")]
        text: String,
    },
    Key {
        #[serde(rename = "hidUsage")]
        hid_usage: u16,
        down: bool,
        modifiers: u64,
    },
    /// A two-finger pinch at one place: `amount` is the change since the last event as a fraction
    /// of the size (+0.05 spreads the content 5 % larger), NSEvent.magnification's unit.
    Magnify {
        #[serde(rename = "_0")]
        phase: PinchPhase,
        x: f64,
        y: f64,
        amount: f64,
    },
    /// Two fingers turning at one place: `degrees` since the last event, counterclockwise
    /// positive as the Mac shows it.
    Rotate {
        #[serde(rename = "_0")]
        phase: PinchPhase,
        x: f64,
        y: f64,
        degrees: f64,
    },
}

/// Kind 28: a three- or four-finger gesture the device recognized.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
pub struct TrackpadGesture {
    pub gesture: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fingers: Option<u32>,
}
impl TrackpadGesture {
    pub const SWIPE_UP: &str = "swipeUp";
    pub const SWIPE_DOWN: &str = "swipeDown";
    pub const SWIPE_LEFT: &str = "swipeLeft";
    pub const SWIPE_RIGHT: &str = "swipeRight";
    pub const PINCH: &str = "pinch";
    pub const SPREAD: &str = "spread";
    pub const NAMES: [&str; 6] = [
        Self::SWIPE_UP,
        Self::SWIPE_DOWN,
        Self::SWIPE_LEFT,
        Self::SWIPE_RIGHT,
        Self::PINCH,
        Self::SPREAD,
    ];
    pub const GENERATION: u32 = 1;
}

/// Kind 45: one phase of a pen stroke with its samples (the Mac's Pen.swift).
#[derive(Debug, Clone, PartialEq, Deserialize, Serialize)]
pub struct PenInput {
    pub phase: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub samples: Option<Vec<PenSample>>,
}
/// One pen reading: position as a fraction of the frame, pressure 0…1, altitude and azimuth in
/// radians, `t` milliseconds since the stroke's down.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize, Serialize)]
pub struct PenSample {
    pub x: f64,
    pub y: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub az: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub t: Option<f64>,
}
impl PenInput {
    pub const HOVER: &str = "hover";
    pub const DOWN: &str = "down";
    pub const MOVE: &str = "move";
    pub const UP: &str = "up";
    pub const CANCEL: &str = "cancel";
    pub const LEAVE: &str = "leave";
    pub const PHASES: [&str; 6] = [
        Self::HOVER,
        Self::DOWN,
        Self::MOVE,
        Self::UP,
        Self::CANCEL,
        Self::LEAVE,
    ];
    pub const MAX_SAMPLES: usize = 32;
    pub const GENERATION: u32 = 1;
    /// The message as a host acts on it, or None for one it skips (Pen.swift's `checked`).
    pub fn checked(&self) -> Option<PenInput> {
        if !Self::PHASES.contains(&self.phase.as_str()) {
            return None;
        }
        let given = self.samples.as_deref().unwrap_or_default();
        if given.len() > Self::MAX_SAMPLES {
            return None;
        }
        if self.phase == Self::LEAVE {
            return Some(PenInput {
                phase: self.phase.clone(),
                samples: None,
            });
        }
        let cleaned = given
            .iter()
            .map(PenSample::checked)
            .collect::<Option<Vec<_>>>()?;
        let fits = match self.phase.as_str() {
            Self::MOVE => !cleaned.is_empty(),
            Self::CANCEL => cleaned.len() <= 1,
            _ => cleaned.len() == 1,
        };
        fits.then(|| PenInput {
            phase: self.phase.clone(),
            samples: (!cleaned.is_empty()).then_some(cleaned),
        })
    }
}
impl PenSample {
    /// None when a value is not finite; pressure clamped to 0…1, altitude to 0…π/2, time ≥ 0.
    pub fn checked(&self) -> Option<PenSample> {
        let finite = |v: Option<f64>| v.is_none_or(f64::is_finite);
        if !self.x.is_finite()
            || !self.y.is_finite()
            || ![self.p, self.alt, self.az, self.t].into_iter().all(finite)
        {
            return None;
        }
        Some(PenSample {
            p: self.p.map(|v| v.clamp(0., 1.)),
            alt: self.alt.map(|v| v.clamp(0., std::f64::consts::FRAC_PI_2)),
            t: self.t.map(|v| v.max(0.)),
            ..*self
        })
    }
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(rename = "maxFPS")]
    pub max_fps: u32,
    pub bitrate: u32,
    pub capture_scale: f64,
    pub prioritize_speed: bool,
    pub virtual_display: bool,
    #[serde(default)]
    pub send_audio: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            max_fps: 60,
            bitrate: 15_000_000,
            capture_scale: 1.,
            prioritize_speed: false,
            virtual_display: false,
            send_audio: false,
        }
    }
}
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeSettings {
    pub token: u64,
    #[serde(rename = "maxFPS")]
    pub max_fps: Option<u32>,
    pub bitrate: Option<u32>,
    pub capture_scale: Option<f64>,
    pub prioritize_speed: Option<bool>,
    pub virtual_display: Option<bool>,
    pub direct_wireless: Option<bool>,
    pub send_audio: Option<bool>,
    pub virtual_desktop: Option<bool>,
    pub virtual_desktop_apps: Option<bool>,
}
impl Settings {
    pub fn valid(&self) -> bool {
        (24..=120).contains(&self.max_fps)
            && (500_000..=150_000_000).contains(&self.bitrate)
            && (0.5..=2.).contains(&self.capture_scale)
    }
    pub fn apply(&mut self, c: &ChangeSettings) {
        if let Some(v) = c.max_fps {
            self.max_fps = v.clamp(24, 120);
        }
        if let Some(v) = c.bitrate {
            self.bitrate = v.clamp(500_000, 150_000_000);
        }
        if let Some(v) = c.capture_scale.filter(|v| (0.5..=2.).contains(v)) {
            self.capture_scale = v;
        }
        if let Some(v) = c.virtual_display {
            self.virtual_display = v;
        }
        if let Some(v) = c.send_audio {
            self.send_audio = v;
        }
        if let Some(v) = c.prioritize_speed {
            self.prioritize_speed = v;
        }
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HostSettings {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub os: Option<String>,
    pub settings: Settings,
    pub persistent: bool,
    pub virtual_display_available: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub virtual_display_note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stream: Option<RunningStream>,
    pub software_encoder: bool,
    pub session_paired: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub answering: Option<u64>,
    pub away: Away,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio_note: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningStream {
    pub width: u32,
    pub height: u32,
    pub fps: u32,
    pub mbps: u32,
    pub on_virtual_display: bool,
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Away {
    pub home_bitrate: u32,
    pub home_capture_scale: f64,
    pub away_bitrate: u32,
    pub away_capture_scale: f64,
    pub this_connection_away: bool,
    pub away_running: bool,
}
impl HostSettings {
    pub fn new(settings: Settings, answering: Option<u64>) -> Self {
        let away = Away {
            home_bitrate: settings.bitrate,
            home_capture_scale: settings.capture_scale,
            away_bitrate: settings.bitrate,
            away_capture_scale: settings.capture_scale,
            this_connection_away: false,
            away_running: false,
        };
        Self {
            os: Some("windows".into()),
            settings,
            persistent: true,
            virtual_display_available: false,
            virtual_display_note: Some("Virtual Display requires the Palmstation for Windows service and driver. Run sill-windows install as Administrator.".into()),
            stream: None,
            software_encoder: false,
            session_paired: true,
            answering,
            away,
            audio_note: None,
        }
    }
}
#[derive(Debug, Deserialize, Serialize)]
pub struct PairRequest {
    pub v: u32,
    pub method: String,
    pub proof: String,
    pub name: String,
    pub model: Option<String>,
}
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PairResult {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
    #[serde(rename = "macID", skip_serializing_if = "Option::is_none")]
    pub mac_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recognition_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tries_left: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub retry_after: Option<f64>,
}
impl PairResult {
    pub fn failure(reason: &str) -> Self {
        Self {
            reason: Some(reason.into()),
            ..Self::default()
        }
    }
}
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Goodbye {
    pub reason: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    pub reconnect: bool,
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClientStats {
    pub fps: i32,
    pub frame_age_ms: i32,
    pub rtt_ms: i32,
    pub device: String,
    pub frame_age_max_ms: Option<i32>,
    pub rtt_max_ms: Option<i32>,
    pub audio_behind_ms: Option<i32>,
    pub audio_late: Option<i32>,
    /// True while this device records the stream; left out otherwise. Display only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<bool>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json, to_value};
    #[test]
    fn swift_sources() {
        for (v, s) in [
            (
                json!({"window":{"_0":4294967295u32}}),
                StreamSource::Window { id: u32::MAX },
            ),
            (json!({"desktop":{}}), StreamSource::Desktop {}),
            (json!({"none":{}}), StreamSource::None {}),
        ] {
            assert_eq!(from_value::<StreamSource>(v.clone()).unwrap(), s);
            assert_eq!(to_value(s).unwrap(), v);
        }
        assert!(from_value::<StreamSource>(json!({"window":{"_0":4294967296u64}})).is_err());
    }
    #[test]
    fn kotlin_input_shapes() {
        for v in [
            json!({"pointer":{"_0":"leftDown","x":0.5,"y":0.25}}),
            json!({"scroll":{"x":0.5,"y":0.5,"dx":0.01,"dy":-0.02}}),
            json!({"scrollGesture":{"_0":"began","x":0.1,"y":0.2}}),
            json!({"text":{"_0":"hi\n\u{8}"}}),
            json!({"key":{"hidUsage":44,"down":true,"modifiers":1048576}}),
            json!({"magnify":{"_0":"began","x":0.5,"y":0.5,"amount":0.0}}),
            json!({"magnify":{"_0":"changed","x":0.5,"y":0.5,"amount":-0.05}}),
            json!({"rotate":{"_0":"ended","x":0.25,"y":0.75,"degrees":12.5}}),
        ] {
            assert_eq!(
                to_value(from_value::<InputEvent>(v.clone()).unwrap()).unwrap(),
                v
            );
        }
    }
    #[test]
    fn swift_pen_and_gesture_shapes() {
        let v = json!({"phase":"move","samples":[{"x":0.5,"y":0.25,"p":0.75,"alt":1.2,"az":0.3,"t":16.6},{"x":0.51,"y":0.25,"p":0.8}]});
        let pen: PenInput = from_value(v.clone()).unwrap();
        assert_eq!(to_value(&pen).unwrap(), v);
        assert_eq!(pen.checked(), Some(pen.clone()));
        let leave: PenInput = from_value(json!({"phase":"leave"})).unwrap();
        assert_eq!(
            to_value(leave.checked().unwrap()).unwrap(),
            json!({"phase":"leave"})
        );
        for bad in [
            json!({"phase":"tap","samples":[{"x":0,"y":0}]}),
            json!({"phase":"down"}),
            json!({"phase":"down","samples":[{"x":0,"y":0},{"x":0,"y":0}]}),
            json!({"phase":"move","samples":[]}),
            json!({"phase":"cancel","samples":[{"x":0,"y":0},{"x":0,"y":0}]}),
        ] {
            assert_eq!(from_value::<PenInput>(bad).unwrap().checked(), None);
        }
        let many = PenInput {
            phase: "move".into(),
            samples: Some(vec![
                PenSample {
                    x: 0.,
                    y: 0.,
                    p: None,
                    alt: None,
                    az: None,
                    t: None
                };
                33
            ]),
        };
        assert_eq!(many.checked(), None);
        let clamped = PenInput {
            phase: "down".into(),
            samples: Some(vec![PenSample {
                x: 2.,
                y: -1.,
                p: Some(3.),
                alt: Some(9.),
                az: Some(1.),
                t: Some(-4.),
            }]),
        }
        .checked()
        .unwrap();
        let s = clamped.samples.unwrap()[0];
        assert_eq!((s.x, s.y, s.p, s.t), (2., -1., Some(1.), Some(0.)));
        assert_eq!(s.alt, Some(std::f64::consts::FRAC_PI_2));
        let nan = PenInput {
            phase: "hover".into(),
            samples: Some(vec![PenSample {
                x: f64::NAN,
                y: 0.,
                p: None,
                alt: None,
                az: None,
                t: None,
            }]),
        };
        assert_eq!(nan.checked(), None);
        let g = json!({"gesture":"swipeLeft","fingers":3});
        assert_eq!(
            to_value(from_value::<TrackpadGesture>(g.clone()).unwrap()).unwrap(),
            g
        );
        assert!(from_value::<TrackpadGesture>(json!({"gesture":"spread"})).is_ok());
    }
    #[test]
    fn required_settings_and_tokens() {
        let mut s = Settings::default();
        let c: ChangeSettings = from_value(
            json!({"token":3,"maxFPS":120,"bitrate":8000000,"captureScale":2,"unknown":1}),
        )
        .unwrap();
        s.apply(&c);
        let v = to_value(HostSettings::new(s, Some(c.token))).unwrap();
        for key in [
            "maxFPS",
            "bitrate",
            "captureScale",
            "prioritizeSpeed",
            "virtualDisplay",
        ] {
            assert!(!v["settings"][key].is_null());
        }
        assert_eq!(v["answering"], 3);
        assert_eq!(v["settings"]["maxFPS"], 120);
        assert_eq!(v["settings"]["bitrate"], 8000000);
        assert_eq!(v["settings"]["captureScale"], 2.);
        assert_eq!(v["settings"]["sendAudio"], false);
    }
    #[test]
    fn kotlin_hello_viewport_unknowns() {
        let h: Hello = from_value(json!({"appVersion":"0.6.2","build":"8","protocol":1,"device":"Pixel Tablet (tangorpro)","audio":["aac-eld"],"offConsoleView":1,"textFocus":1,"future":true})).unwrap();
        assert_eq!(h.text_focus, Some(1));
        assert!(from_value::<Hello>(json!({})).is_ok());
        let mut v: Viewport =
            from_value(json!({"width":1133,"height":744,"fps":60,"localCursor":true})).unwrap();
        assert!(v.valid());
        assert_eq!(v.scale, None);
        v.scale = Some(0.1);
        assert!(!v.valid());
        v.scale = None;
        v.width = f64::NAN;
        assert!(!v.valid());
    }
}

/// Only an explicit, case-sensitive opt-in changes legacy Command aliases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeyMode {
    #[default]
    Alias,
    Exact,
}
impl Hello {
    pub fn key_mode(&self) -> KeyMode {
        if self.keys.as_deref() == Some("exact") {
            KeyMode::Exact
        } else {
            KeyMode::Alias
        }
    }
}
#[derive(Debug, Serialize, Deserialize)]
pub struct TextFocus {
    pub editable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub secure: Option<bool>,
}

/// Kind 65, host → device: a password sheet on the Mac came up or went, or the answer to a kind 66.
/// The host sends one with `up` false right after a hello with `secrets` 1; a device sends kind 66
/// only to a host it has heard a kind 65 from. No text crosses in it.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SystemPrompt {
    pub up: bool,
    /// One of `PromptKind`'s names while `up`; kept as sent so a newer one survives a round trip.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The display the sheet is on (CGDirectDisplayID), while `up`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<u32>,
    /// The answer to the device's last kind 66. Absent on a sheet's change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub site: Option<String>,
    #[serde(
        default,
        rename = "lockScreen",
        skip_serializing_if = "Option::is_none"
    )]
    pub lock_screen: Option<bool>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptKind {
    /// An administrator's name and password, or a keychain's.
    Password,
    /// Touch ID, or the login password in its place.
    TouchId,
    Passkey,
    Field,
    Other,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptResult {
    Typed,
    /// Nothing on the Mac took a password: no password field had the keyboard and no sheet was up.
    NotPasswordField,
    /// Empty, or longer than `SecretText::MAX_CHARACTERS`.
    Invalid,
    /// Another came less than `SecretText::MIN_INTERVAL` seconds before.
    TooSoon,
    /// The Mac is locked and this device may not type there.
    Locked,
}
impl SystemPrompt {
    pub fn accepted(
        &self,
        current: Option<&Self>,
        typed: bool,
        elapsed: std::time::Duration,
    ) -> bool {
        typed
            && elapsed <= std::time::Duration::from_secs(6)
            && current.is_none_or(|p| !p.up || self.kind != p.kind)
    }

    /// What asks, while `up`; a kind this viewer predates is `Other`.
    pub fn known_kind(&self) -> Option<PromptKind> {
        if !self.up {
            return None;
        }
        self.kind.as_deref().map(|k| match k {
            "password" => PromptKind::Password,
            "touchID" => PromptKind::TouchId,
            "passkey" => PromptKind::Passkey,
            "field" => PromptKind::Field,
            _ => PromptKind::Other,
        })
    }
    /// A password typed from the device can answer it: the Mac's password or a password field.
    pub fn takes_password(&self) -> bool {
        matches!(self.known_kind(), Some(PromptKind::Password | PromptKind::Field))
    }
    /// The device may keep the password it types here: only the lock screen's, the login password.
    pub fn saves_password(&self) -> bool {
        self.known_kind() == Some(PromptKind::Password) && self.lock_screen == Some(true)
    }
    pub fn known_result(&self) -> Option<PromptResult> {
        Some(match self.result.as_deref()? {
            "typed" => PromptResult::Typed,
            "notPasswordField" => PromptResult::NotPasswordField,
            "invalid" => PromptResult::Invalid,
            "tooSoon" => PromptResult::TooSoon,
            "locked" => PromptResult::Locked,
            _ => return None,
        })
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptAction {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<String>,
}
/// Kind 66, device → host: a password, sent once, typed only where a password goes.
#[derive(Serialize, Deserialize)]
pub struct SecretText {
    pub text: String,
    /// Press Return after it. Absent means true, so true is never sent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enter: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt: Option<String>,
}
impl SecretText {
    pub const MAX_CHARACTERS: usize = 256;
    /// The least time in seconds between two, per connection.
    pub const MIN_INTERVAL: f64 = 1.;
    pub fn new(text: String, enter: bool) -> Self {
        Self {
            text,
            enter: (!enter).then_some(false),
            prompt: None,
        }
    }
    pub fn bound(mut self, prompt: &str) -> Self {
        self.prompt = Some(prompt.into());
        self
    }
    pub fn presses_return(&self) -> bool {
        self.enter.unwrap_or(true)
    }
}
impl std::fmt::Debug for SecretText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretText")
            .field("text", &"<redacted>")
            .field("enter", &self.enter)
            .finish()
    }
}

/// Kind 14: four big-endian f32 values followed by the RGBA PNG.
#[derive(Debug)]
pub struct CursorShape {
    pub hot_x: f32,
    pub hot_y: f32,
    pub width: f32,
    pub height: f32,
    pub png: Vec<u8>,
}
impl CursorShape {
    pub fn encode(&self) -> anyhow::Result<Vec<u8>> {
        anyhow::ensure!(
            [self.hot_x, self.hot_y, self.width, self.height]
                .iter()
                .all(|v| v.is_finite())
                && self.width > 0.
                && self.height > 0.,
            "invalid cursor dimensions"
        );
        anyhow::ensure!(
            !self.png.is_empty() && self.png.len() <= (1 << 20) - 16,
            "cursor PNG size"
        );
        let mut bytes = Vec::with_capacity(16 + self.png.len());
        for v in [self.hot_x, self.hot_y, self.width, self.height] {
            bytes.extend(v.to_be_bytes());
        }
        bytes.extend_from_slice(&self.png);
        Ok(bytes)
    }
    pub fn decode(bytes: &[u8]) -> anyhow::Result<Self> {
        anyhow::ensure!(bytes.len() > 16, "truncated cursor");
        let f = |i| f32::from_be_bytes(bytes[i..i + 4].try_into().unwrap());
        let shape = Self {
            hot_x: f(0),
            hot_y: f(4),
            width: f(8),
            height: f(12),
            png: bytes[16..].to_vec(),
        };
        shape.encode()?;
        Ok(shape)
    }
}
