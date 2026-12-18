//! The clipboard both ways (kind 32), as the phones and the Mac viewer send it. Any kind 32 from
//! this viewer subscribes to the host's copies: `{}` for text, `{"accepts":2}` for images too;
//! `text` or `image` also sets the host's clipboard; `{"stop":true}` ends it. A copy counts as
//! sent once a 16-byte ping sent right after it comes back: the host echoes a ping only after
//! reading everything before it.
use base64::{Engine, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The most text either way: 256 KB of UTF-8.
pub const MAX_TEXT_BYTES: usize = 256 * 1024;
/// A device's message to a host keeps to 1 MiB of JSON.
pub const MAX_PAYLOAD: usize = 1 << 20;
/// The most image either way, PNG or JPEG.
pub const MAX_IMAGE_BYTES: usize = 8 << 20;
/// What this viewer sends of an image: the phones' cap away from home, so an image never holds
/// the picture back for long on any route.
pub const SEND_IMAGE_BYTES: usize = 2 << 20;
/// A host's kind 32 with an image can be up to 12 MiB of JSON.
pub const MAX_HOST_PAYLOAD: usize = 12 << 20;
pub const IMAGE_GENERATION: u64 = 2;
/// The ping payload length that marks a clipboard receipt (an ordinary ping's is 8).
pub const RECEIPT_LEN: usize = 16;
/// A host's copy is still written this long after the stream window left the front.
pub const FRONT_GRACE: f64 = 2.;
/// How long a host's copy stays on this PC's clipboard.
pub const EXPIRY: f64 = 600.;
pub const NOTE_SECONDS: f64 = 3.;
pub const WARNING_SECONDS: f64 = 5.;

#[derive(Default, Serialize, Deserialize, Debug, PartialEq)]
struct Clip {
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    stop: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    accepts: Option<u64>,
    /// With `text`: a password manager's copy, kept out of clipboard history.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    sensitive: Option<bool>,
}
fn json(clip: &Clip) -> Vec<u8> {
    serde_json::to_vec(clip).expect("clipboard JSON")
}

/// The window list's `clipboard`: 1 for text, 2 for images too, absent while the host shares none.
pub fn host_takes(generation: Option<u64>) -> bool {
    generation.is_some_and(|g| g >= 1)
}
pub fn host_takes_images(generation: Option<u64>) -> bool {
    generation.is_some_and(|g| g >= IMAGE_GENERATION)
}
pub fn subscription(images: bool) -> Vec<u8> {
    json(&Clip {
        accepts: images.then_some(IMAGE_GENERATION),
        ..Default::default()
    })
}
pub fn stop() -> Vec<u8> {
    json(&Clip {
        stop: Some(true),
        ..Default::default()
    })
}
#[derive(Debug, PartialEq)]
pub enum Send {
    Payload(Vec<u8>),
    TooLong,
    TooBig,
    Nothing,
}
/// This PC's text as a kind 32, or why not.
pub fn text(text: &str) -> Send {
    if text.is_empty() {
        return Send::Nothing;
    }
    if text.len() > MAX_TEXT_BYTES {
        return Send::TooLong;
    }
    let data = json(&Clip {
        text: Some(text.into()),
        ..Default::default()
    });
    if data.len() > MAX_PAYLOAD {
        Send::TooLong
    } else {
        Send::Payload(data)
    }
}
pub fn image_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpeg")
    } else {
        None
    }
}
/// This PC's PNG as a kind 32, or why not.
pub fn image(png: &[u8]) -> Send {
    if image_type(png).is_none() {
        return Send::Nothing;
    }
    if png.len() > SEND_IMAGE_BYTES {
        return Send::TooBig;
    }
    Send::Payload(json(&Clip {
        image: Some(STANDARD.encode(png)),
        ..Default::default()
    }))
}
#[derive(Debug, PartialEq)]
pub enum FromHost {
    Text(String),
    /// PNG or JPEG bytes.
    Image(Vec<u8>),
}
/// A host's kind 32: text first, then an image this viewer asked for; anything else is dropped.
pub fn from_host(payload: &[u8], images: bool) -> Option<FromHost> {
    if payload.len() > MAX_HOST_PAYLOAD {
        return None;
    }
    let clip: Clip = serde_json::from_slice(payload).ok()?;
    if let Some(text) = clip.text.filter(|t| !t.is_empty()) {
        return (text.len() <= MAX_TEXT_BYTES).then_some(FromHost::Text(text));
    }
    let bytes = STANDARD.decode(clip.image.filter(|_| images)?).ok()?;
    (bytes.len() <= MAX_IMAGE_BYTES && image_type(&bytes).is_some()).then_some(FromHost::Image(bytes))
}
/// Whether this PC's clipboard goes to the host now: a change not dealt with yet (sent, or
/// written from the host, so the host's own copy never goes back), not marked private.
pub fn sends(
    sequence: u32,
    dealt: Option<u32>,
    switch_on: bool,
    generation: Option<u64>,
    connected: bool,
    private: bool,
) -> bool {
    connected && switch_on && host_takes(generation) && dealt != Some(sequence) && !private
}
/// Whether a host's copy is written here: while the stream window is in front, or just after.
pub fn writes(in_front: bool, left_front: Option<f64>, now: f64) -> bool {
    in_front || left_front.is_some_and(|at| now - at <= FRONT_GRACE)
}
/// How long a copy waits for its receipt: four times the session's worst round trip, at least 4 s,
/// plus its bytes at 2 Mbit/s.
pub fn receipt_wait(worst_rtt_ms: i64, bytes: usize) -> f64 {
    (4. * worst_rtt_ms.max(0) as f64 / 1000.).max(4.) + bytes as f64 / 250_000.
}

#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    pub text: String,
    pub warning: bool,
}
impl Note {
    fn info(text: String) -> Self {
        Self { text, warning: false }
    }
    fn warn(text: String) -> Self {
        Self { text, warning: true }
    }
    pub fn seconds(&self) -> f64 {
        if self.warning { WARNING_SECONDS } else { NOTE_SECONDS }
    }
    pub fn sent(host: &str, mac: bool) -> Self {
        Self::info(format!(
            "Sent to {host}’s clipboard. Press {} there.",
            if mac { "⌘V" } else { "Ctrl+V" }
        ))
    }
    pub fn copied(host: &str) -> Self {
        Self::info(format!("Copied from {host}."))
    }
    pub fn too_long(host: &str) -> Self {
        Self::warn(format!("Too long to send: {host} takes up to 256 KB of text."))
    }
    pub fn too_big(host: &str) -> Self {
        Self::warn(format!("Too big to send: {host} takes images up to 2 MB."))
    }
    pub fn not_sent(host: &str) -> Self {
        Self::warn(format!("Didn’t reach {host}. Copy it again."))
    }
    pub fn muted(host: &str, muted: bool) -> Self {
        Self::info(format!("{} {host}.", if muted { "Muted" } else { "Unmuted" }))
    }
    pub fn send_audio_refused(host: &str) -> Self {
        Self::warn(format!("{host} didn’t turn on Send Audio."))
    }
    /// A host menu item the host didn't press: its own line ("Open the menus again.").
    pub fn menu_refused(note: &str) -> Self {
        Self::warn(note.into())
    }
}

/// This viewer's clipboard switches: Share Clipboard on and Include Images off unless changed,
/// as on the phones and the Mac viewer. Kept next to the saved hosts.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Switches {
    pub share: bool,
    pub images: bool,
}
impl Default for Switches {
    fn default() -> Self {
        Self { share: true, images: false }
    }
}
impl Switches {
    pub fn path(directory: &Path) -> PathBuf {
        directory.join("clipboard.json")
    }
    pub fn load(directory: &Path) -> Self {
        std::fs::read(Self::path(directory))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, directory: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(directory)?;
        std::fs::write(Self::path(directory), serde_json::to_vec(self)?)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wire_matches_the_phones() {
        assert_eq!(subscription(false), b"{}");
        assert_eq!(subscription(true), br#"{"accepts":2}"#);
        assert_eq!(stop(), br#"{"stop":true}"#);
        assert_eq!(text("hi"), Send::Payload(br#"{"text":"hi"}"#.to_vec()));
        assert_eq!(text(""), Send::Nothing);
        assert_ne!(text(&"a".repeat(MAX_TEXT_BYTES)), Send::TooLong);
        assert_eq!(text(&"a".repeat(MAX_TEXT_BYTES + 1)), Send::TooLong);
        // 256 KB of control characters is over 1 MiB of JSON.
        assert_eq!(text(&"\u{1}".repeat(MAX_TEXT_BYTES)), Send::TooLong);
        let png = b"\x89PNG\r\n\x1a\nrest";
        assert_eq!(
            image(png),
            Send::Payload(format!(r#"{{"image":"{}"}}"#, STANDARD.encode(png)).into_bytes())
        );
        assert_eq!(image(b"GIF89a"), Send::Nothing);
        let mut big = png.to_vec();
        big.resize(SEND_IMAGE_BYTES + 1, 0);
        assert_eq!(image(&big), Send::TooBig);
    }
    #[test]
    fn reads_only_what_was_asked_for() {
        assert_eq!(from_host(br#"{"text":"x","later":1}"#, false), Some(FromHost::Text("x".into())));
        assert_eq!(from_host(br#"{"text":""}"#, true), None);
        assert_eq!(from_host(b"nope", true), None);
        let jpeg = [0xff, 0xd8, 0xff, 0xe0];
        let msg = format!(r#"{{"image":"{}"}}"#, STANDARD.encode(jpeg));
        assert_eq!(from_host(msg.as_bytes(), false), None);
        assert_eq!(from_host(msg.as_bytes(), true), Some(FromHost::Image(jpeg.to_vec())));
        let gif = format!(r#"{{"image":"{}"}}"#, STANDARD.encode(b"GIF89a"));
        assert_eq!(from_host(gif.as_bytes(), true), None);
        let long = serde_json::to_vec(&serde_json::json!({"text":"a".repeat(MAX_TEXT_BYTES + 1)})).unwrap();
        assert_eq!(from_host(&long, false), None);
    }
    #[test]
    fn when_copies_go_and_come() {
        assert!(sends(5, Some(4), true, Some(1), true, false));
        assert!(!sends(5, Some(5), true, Some(1), true, false));
        assert!(!sends(5, None, false, Some(1), true, false));
        assert!(!sends(5, None, true, None, true, false));
        assert!(!sends(5, None, true, Some(1), false, false));
        assert!(!sends(5, None, true, Some(2), true, true));
        assert!(host_takes_images(Some(2)) && !host_takes_images(Some(1)));
        assert!(writes(true, None, 10.));
        assert!(writes(false, Some(8.5), 10.));
        assert!(!writes(false, Some(7.), 10.));
        assert!(!writes(false, None, 10.));
        assert_eq!(receipt_wait(-1, 0), 4.);
        assert_eq!(receipt_wait(2000, 500_000), 10.);
    }
    #[test]
    fn notes_and_switches() {
        assert_eq!(Note::sent("Studio", true).text, "Sent to Studio’s clipboard. Press ⌘V there.");
        assert_eq!(Note::sent("Den PC", false).text, "Sent to Den PC’s clipboard. Press Ctrl+V there.");
        assert!(Note::too_long("Studio").warning && Note::too_long("Studio").seconds() == 5.);
        assert_eq!(Note::copied("Studio").seconds(), 3.);
        let d = tempfile::tempdir().unwrap();
        assert_eq!(Switches::load(d.path()), Switches { share: true, images: false });
        Switches { share: false, images: true }.save(d.path()).unwrap();
        assert_eq!(Switches::load(d.path()), Switches { share: false, images: true });
        std::fs::write(Switches::path(d.path()), b"{\"images\":true}").unwrap();
        assert_eq!(Switches::load(d.path()), Switches { share: true, images: true });
    }
}
