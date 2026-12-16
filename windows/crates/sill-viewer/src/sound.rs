//! The host's sound (kind 43), as the phones and the Mac viewer read it: type 1 is the JSON
//! format, type 2 the codec packets of one epoch. AAC-ELD, 48 kHz stereo, is the only codec.
use base64::{Engine, engine::general_purpose::STANDARD};

/// What the hello offers. A host sends kind 43 only to a device that lists a codec it makes.
pub const CODECS: &[&str] = &["aac-eld"];
pub const MAX_FORMAT_PAYLOAD: usize = 4096;
pub const MAX_PACKETS_PAYLOAD: usize = 16384;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Format {
    pub codec: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames_per_packet: usize,
    pub priming: usize,
    pub epoch: u16,
    pub cookie: Vec<u8>,
}
impl Format {
    /// AAC-ELD at 48 kHz stereo with a cookie: what this viewer plays.
    pub fn playable(&self) -> bool {
        self.codec == CODECS[0]
            && self.sample_rate == 48_000
            && self.channels == 2
            && matches!(self.frames_per_packet, 480 | 512)
            && !self.cookie.is_empty()
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Packets {
    pub epoch: u16,
    pub seq: u32,
    pub segment_start: bool,
    pub packets: Vec<Vec<u8>>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Audio {
    Format(Format),
    Packets(Packets),
}
/// Nil for an empty payload, an unknown type, a payload over its cap, a header cut short, a
/// count of 0, a length past the end or bytes left over. Never panics.
pub fn parse(payload: &[u8]) -> Option<Audio> {
    match *payload.first()? {
        1 => {
            if payload.len() > MAX_FORMAT_PAYLOAD {
                return None;
            }
            let v: serde_json::Value = serde_json::from_slice(&payload[1..]).ok()?;
            let int = |k: &str, d: u64| v[k].as_u64().unwrap_or(d);
            Some(Audio::Format(Format {
                codec: v["codec"].as_str().unwrap_or("").into(),
                sample_rate: int("sampleRate", 48_000) as u32,
                channels: int("channels", 2) as u16,
                frames_per_packet: int("framesPerPacket", 480) as usize,
                priming: int("primingFrames", 0) as usize,
                epoch: (int("epoch", 0) & 0xffff) as u16,
                cookie: v["cookie"]
                    .as_str()
                    .and_then(|s| STANDARD.decode(s).ok())
                    .unwrap_or_default(),
            }))
        }
        2 => {
            if payload.len() > MAX_PACKETS_PAYLOAD || payload.len() < 9 {
                return None;
            }
            let epoch = u16::from_be_bytes([payload[1], payload[2]]);
            let seq = u32::from_be_bytes(payload[3..7].try_into().ok()?);
            let segment_start = payload[7] & 1 == 1;
            let count = payload[8] as usize;
            if count == 0 {
                return None;
            }
            let mut packets = Vec::with_capacity(count);
            let mut at = 9;
            for _ in 0..count {
                let n = u16::from_be_bytes(payload.get(at..at + 2)?.try_into().ok()?) as usize;
                at += 2;
                packets.push(payload.get(at..at + n)?.to_vec());
                at += n;
            }
            (at == payload.len()).then_some(Audio::Packets(Packets {
                epoch,
                seq,
                segment_start,
                packets,
            }))
        }
        _ => None,
    }
}

/// What the host says about its sound, for the toolbar's speaker.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HostSound {
    /// No word yet, or a host without sound: no speaker.
    #[default]
    None,
    /// Send Audio is on: the speaker mutes and unmutes this host.
    Sending,
    /// Send Audio is off on the host: the speaker says so and can turn it on.
    Off,
}
impl HostSound {
    /// From a kind 16: a host with sound carries `settings.sendAudio`, on or off.
    pub fn from_settings(v: &serde_json::Value) -> Self {
        match v["settings"]["sendAudio"].as_bool() {
            Some(true) => Self::Sending,
            Some(false) => Self::Off,
            None => Self::None,
        }
    }
}
/// The speaker as the toolbar draws it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Speaker {
    Hidden,
    On,
    Muted,
    Unavailable,
}
pub fn speaker(sound: HostSound, muted: bool) -> Speaker {
    match sound {
        HostSound::None => Speaker::Hidden,
        HostSound::Off => Speaker::Unavailable,
        HostSound::Sending if muted => Speaker::Muted,
        HostSound::Sending => Speaker::On,
    }
}
pub fn tooltip(speaker: Speaker, host: &str) -> String {
    match speaker {
        Speaker::Hidden => String::new(),
        Speaker::On => format!("Mute {host} (Ctrl+Shift+M)"),
        Speaker::Muted => format!("Unmute {host} (Ctrl+Shift+M)"),
        Speaker::Unavailable => format!("{host} isn’t sending sound. Click to turn on Send Audio"),
    }
}

/// The AudioSpecificConfig a decoder takes. A Mac host's cookie is Apple's: an MPEG-4 ES
/// descriptor whose DecoderSpecificInfo is the config. A Windows host sends the config itself.
pub fn audio_specific_config(cookie: &[u8]) -> &[u8] {
    fn descriptor(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
        let (&tag, mut rest) = b.split_first()?;
        let mut len = 0usize;
        for _ in 0..4 {
            let (&byte, r) = rest.split_first()?;
            rest = r;
            len = len << 7 | (byte & 0x7f) as usize;
            if byte & 0x80 == 0 {
                break;
            }
        }
        (rest.len() >= len).then(|| (tag, &rest[..len], &rest[len..]))
    }
    fn find(mut b: &[u8], want: u8) -> Option<&[u8]> {
        while let Some((tag, body, rest)) = descriptor(b) {
            if tag == want {
                return Some(body);
            }
            b = rest;
        }
        None
    }
    let unwrap = || {
        let es = find(cookie, 0x03)?;
        let flags = *es.get(2)?;
        let mut skip = 3;
        if flags & 0x80 != 0 {
            skip += 2;
        }
        if flags & 0x40 != 0 {
            skip += 1 + *es.get(skip)? as usize;
        }
        if flags & 0x20 != 0 {
            skip += 2;
        }
        let config = find(es.get(skip..)?, 0x04)?;
        find(config.get(13..)?, 0x05)
    };
    if cookie.first() == Some(&0x03) {
        unwrap().unwrap_or(cookie)
    } else {
        cookie
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn packets(epoch: u16, seq: u32, flags: u8, packets: &[&[u8]]) -> Vec<u8> {
        let mut p = vec![2];
        p.extend(epoch.to_be_bytes());
        p.extend(seq.to_be_bytes());
        p.extend([flags, packets.len() as u8]);
        for b in packets {
            p.extend((b.len() as u16).to_be_bytes());
            p.extend(*b);
        }
        p
    }
    #[test]
    fn reads_the_hosts_format_and_packets() {
        // The Windows host's own format line (src/audio.rs `format`) and a Mac host's cookie.
        let mut f = vec![1];
        f.extend(br#"{"codec":"aac-eld","sampleRate":48000,"channels":2,"framesPerPacket":480,"primingFrames":240,"bitrate":128000,"epoch":7,"cookie":"+OZQAA==","source":"desktop","later":true}"#);
        let Some(Audio::Format(format)) = parse(&f) else { panic!() };
        assert_eq!(format.cookie, [0xf8, 0xe6, 0x50, 0]);
        assert_eq!((format.epoch, format.priming, format.frames_per_packet), (7, 240, 480));
        assert!(format.playable());
        assert!(!Format { codec: "opus".into(), ..format.clone() }.playable());
        assert_eq!(
            parse(&packets(7, 9, 1, &[b"ab", b"c"])),
            Some(Audio::Packets(Packets {
                epoch: 7,
                seq: 9,
                segment_start: true,
                packets: vec![b"ab".to_vec(), b"c".to_vec()],
            }))
        );
        // Flags bits 1-7 are ignored.
        assert!(matches!(parse(&packets(1, 0, 0xfe, &[b"x"])), Some(Audio::Packets(p)) if !p.segment_start));
    }
    #[test]
    fn rejects_malformed_audio() {
        assert_eq!(parse(&[]), None);
        assert_eq!(parse(&[3, 0]), None);
        assert_eq!(parse(&packets(1, 0, 0, &[])), None);
        let mut cut = packets(1, 0, 0, &[b"abcd"]);
        cut.pop();
        assert_eq!(parse(&cut), None);
        let mut extra = packets(1, 0, 0, &[b"abcd"]);
        extra.push(0);
        assert_eq!(parse(&extra), None);
        assert_eq!(parse(&[2, 0, 0, 0]), None);
        let big = vec![0u8; MAX_PACKETS_PAYLOAD];
        assert_eq!(parse(&packets(1, 0, 0, &[&big])), None);
        let mut long = vec![1];
        long.extend(vec![b' '; MAX_FORMAT_PAYLOAD]);
        assert_eq!(parse(&long), None);
    }
    #[test]
    fn speaker_follows_send_audio_and_mute() {
        let s = |v| HostSound::from_settings(&v);
        assert_eq!(s(serde_json::json!({"settings":{"sendAudio":true}})), HostSound::Sending);
        assert_eq!(s(serde_json::json!({"settings":{"sendAudio":false}})), HostSound::Off);
        assert_eq!(s(serde_json::json!({"settings":{}})), HostSound::None);
        assert_eq!(speaker(HostSound::None, true), Speaker::Hidden);
        assert_eq!(speaker(HostSound::Sending, false), Speaker::On);
        assert_eq!(speaker(HostSound::Sending, true), Speaker::Muted);
        assert_eq!(speaker(HostSound::Off, true), Speaker::Unavailable);
        assert_eq!(tooltip(Speaker::On, "Studio"), "Mute Studio (Ctrl+Shift+M)");
    }
    #[test]
    fn apple_cookie_unwraps() {
        // AudioConverter's AAC-ELD cookie on macOS (48 kHz stereo, 480 frames).
        let apple = hex("0380808024000000048080801640140018000001f4000001f4000580808004f8e65000068080800102");
        assert_eq!(audio_specific_config(&apple), &[0xf8, 0xe6, 0x50, 0x00]);
        assert_eq!(audio_specific_config(&[0xf8, 0xe6, 0x50, 0x00]), &[0xf8, 0xe6, 0x50, 0x00]);
        assert_eq!(audio_specific_config(&[0x03, 0x80]), &[0x03, 0x80]);
    }
    fn hex(s: &str) -> Vec<u8> {
        (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
    }
}
