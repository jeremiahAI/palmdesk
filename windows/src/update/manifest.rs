//! Update manifest parsing, canonical formatting, and Ed25519 signature verification.
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use ring::signature::{ED25519, Ed25519KeyPair, KeyPair, UnparsedPublicKey};
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use std::fmt;

pub const HEADER: &str = "Sill Windows update 1";
pub const ASSET_NAME: &str = "Palmdesk-Windows.zip";
pub const MANIFEST_ASSET_NAME: &str = "Palmdesk-Windows.zip.manifest";
pub const REQUIRED_EXE: &str = "sill-windows.exe";
pub const MAX_MANIFEST_BYTES: usize = 16 * 1024;
pub const MAX_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

/// Trusted release signing public keys (base64-encoded raw 32-byte Ed25519 keys).
/// Empty until a release signing key is created.
pub const RELEASE_KEYS: &[&str] = &["zfaM5A2clZOmItp3dKXYlTf8JJ53Y6FEj4iFw6W+oac="];

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct SemVer {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
}

impl SemVer {
    pub fn parse(s: &str) -> Option<Self> {
        let mut parts = s.split('.');
        let major = parse_canonical_u32(parts.next()?)?;
        let minor = parse_canonical_u32(parts.next()?)?;
        let patch = parse_canonical_u32(parts.next()?)?;
        if parts.next().is_some() {
            return None;
        }
        Some(Self {
            major,
            minor,
            patch,
        })
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ReleaseVersion {
    pub version: SemVer,
    pub build: u32,
}

impl ReleaseVersion {
    pub fn is_newer_than(self, running: Self) -> bool {
        self > running
    }
}

impl fmt::Display for ReleaseVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.version, self.build)
    }
}

fn parse_canonical_u32(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    s.parse().ok()
}

fn parse_canonical_positive_u64(s: &str) -> Option<u64> {
    if s.is_empty() || s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

/// Build number: 1..=9 ASCII digits (canonical integer).
pub fn parse_build(s: &str) -> Option<u32> {
    if !(1..=9).contains(&s.len()) || !s.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    if s.len() > 1 && s.starts_with('0') {
        return None;
    }
    s.parse().ok()
}

/// The running binary's SemVer from CARGO_PKG_VERSION.
pub fn running_version() -> SemVer {
    SemVer::parse(env!("CARGO_PKG_VERSION")).expect("CARGO_PKG_VERSION must be valid major.minor.patch")
}

/// The running binary's build number from `SILL_BUILD` at compile time, or `None` for dev builds.
pub fn running_build() -> Option<u32> {
    option_env!("SILL_BUILD").and_then(parse_build)
}

/// The running binary's release identity, or `None` for a dev build (no `SILL_BUILD`).
pub fn running_release() -> Option<ReleaseVersion> {
    running_build().map(|build| ReleaseVersion {
        version: running_version(),
        build,
    })
}

/// Display label for the running binary (e.g. `0.1.0 (12)` or `0.1.0`).
pub fn running_label() -> String {
    match running_release() {
        Some(r) => r.to_string(),
        None => running_version().to_string(),
    }
}

/// Payload file name rule: `[A-Za-z0-9._-]{1,64}`, no leading dot.
pub fn valid_payload_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    (1..=64).contains(&bytes.len())
        && bytes[0] != b'.'
        && bytes
            .iter()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

pub fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0f) as usize] as char);
    }
    out
}

/// First 8 lowercase hex characters of SHA-256 of the raw 32-byte public key.
pub fn key_id(pubkey: &[u8; 32]) -> String {
    let digest = Sha256::digest(pubkey);
    hex_encode(&digest[..4])
}

/// Decode a base64 raw 32-byte Ed25519 public key strictly.
pub fn decode_pubkey(b64: &str) -> Option<[u8; 32]> {
    let bytes = BASE64.decode(b64).ok()?;
    let key: [u8; 32] = bytes.try_into().ok()?;
    if BASE64.encode(key) != b64 {
        return None;
    }
    Some(key)
}

/// Returns all trusted public keys compiled into this binary: `RELEASE_KEYS` plus
/// `SILL_UPDATE_TEST_KEY` when set at build time.
pub fn trusted_keys() -> Vec<[u8; 32]> {
    let mut keys = Vec::new();
    for k in RELEASE_KEYS {
        if let Some(decoded) = decode_pubkey(k) {
            keys.push(decoded);
        }
    }
    if let Some(test_key) = option_env!("SILL_UPDATE_TEST_KEY")
        && let Some(decoded) = decode_pubkey(test_key)
    {
        keys.push(decoded);
    }
    keys
}

/// Strict RFC 3339 UTC timestamp (`YYYY-MM-DDTHH:MM:SSZ`).
pub fn valid_rfc3339_utc(s: &str) -> bool {
    let b = s.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return false;
    }
    let digits = |r: std::ops::Range<usize>| -> Option<u32> {
        let slice = &s[r];
        if slice.bytes().all(|c| c.is_ascii_digit()) {
            slice.parse().ok()
        } else {
            None
        }
    };
    let (Some(year), Some(month), Some(day), Some(hour), Some(min), Some(sec)) = (
        digits(0..4),
        digits(5..7),
        digits(8..10),
        digits(11..13),
        digits(14..16),
        digits(17..19),
    ) else {
        return false;
    };
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || hour > 23
        || min > 59
        || sec > 59
    {
        return false;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || (year % 400 == 0);
    let max_day = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    (1..=max_day).contains(&day)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Problem {
    TooLarge,
    NotPlainText,
    BadField(&'static str),
    NoTrustedKeys,
    UnknownKey(String),
    InvalidSignature,
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLarge => f.write_str("it is larger than 16 KB"),
            Self::NotPlainText => f.write_str("it is not plain text"),
            Self::BadField(field) => write!(f, "its {field} line is not as the format says"),
            Self::NoTrustedKeys => f.write_str("this Palmstation has no key to check it with"),
            Self::UnknownKey(id) => {
                write!(f, "it is signed with a key this Palmstation doesn\u{2019}t have ({id})")
            }
            Self::InvalidSignature => f.write_str("its signature is not valid"),
        }
    }
}

impl std::error::Error for Problem {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManifestFile {
    pub sha256: String,
    pub size: u64,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub tag: String,
    pub version: SemVer,
    pub build: u32,
    pub asset: String,
    pub size: u64,
    pub sha256: String,
    pub files: Vec<ManifestFile>,
    pub signed: String,
    pub key_id: String,
    pub signature: [u8; 64],
    pub signed_bytes: Vec<u8>,
}

impl Manifest {
    pub fn release_version(&self) -> ReleaseVersion {
        ReleaseVersion {
            version: self.version,
            build: self.build,
        }
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, Problem> {
        if bytes.len() > MAX_MANIFEST_BYTES {
            return Err(Problem::TooLarge);
        }
        if bytes.is_empty() {
            return Err(Problem::NotPlainText);
        }
        // Only printable ASCII (0x20..=0x7e) and LF (0x0a). Rejects CR, TAB, NUL, non-ASCII.
        if !bytes
            .iter()
            .all(|&b| b == b'\n' || (0x20..=0x7e).contains(&b))
        {
            return Err(Problem::NotPlainText);
        }
        if !bytes.ends_with(b"\n") {
            return Err(Problem::BadField("signature"));
        }
        let text = std::str::from_utf8(bytes).map_err(|_| Problem::NotPlainText)?;
        let lines: Vec<&str> = text[..text.len() - 1].split('\n').collect();
        // Reject leading/trailing/repeated spaces or empty lines anywhere.
        for (idx, line) in lines.iter().enumerate() {
            if line.is_empty()
                || line.starts_with(' ')
                || line.ends_with(' ')
                || line.contains("  ")
            {
                let field = match idx {
                    0 => "header",
                    1 => "tag",
                    2 => "version",
                    3 => "build",
                    4 => "asset",
                    5 => "size",
                    6 => "sha256",
                    _ => {
                        if line.starts_with("signed") {
                            "signed"
                        } else if line.starts_with("key") {
                            "key"
                        } else if line.starts_with("signature") {
                            "signature"
                        } else {
                            "file"
                        }
                    }
                };
                return Err(Problem::BadField(field));
            }
        }
        let mut i = 0usize;

        let line = *lines.get(i).ok_or(Problem::BadField("header"))?;
        if line != HEADER {
            return Err(Problem::BadField("header"));
        }
        i += 1;

        let tag_line = *lines.get(i).ok_or(Problem::BadField("tag"))?;
        let tag_val = tag_line
            .strip_prefix("tag ")
            .ok_or(Problem::BadField("tag"))?;
        if tag_val.contains(' ') {
            return Err(Problem::BadField("tag"));
        }
        let tag_semver = version_from_tag(tag_val).ok_or(Problem::BadField("tag"))?;
        i += 1;

        let version_line = *lines.get(i).ok_or(Problem::BadField("version"))?;
        let version_val = version_line
            .strip_prefix("version ")
            .ok_or(Problem::BadField("version"))?;
        if version_val.contains(' ') {
            return Err(Problem::BadField("version"));
        }
        let version = SemVer::parse(version_val).ok_or(Problem::BadField("version"))?;
        if version != tag_semver {
            return Err(Problem::BadField("version"));
        }
        i += 1;

        let build_line = *lines.get(i).ok_or(Problem::BadField("build"))?;
        let build_val = build_line
            .strip_prefix("build ")
            .ok_or(Problem::BadField("build"))?;
        if build_val.contains(' ') {
            return Err(Problem::BadField("build"));
        }
        let build = parse_build(build_val).ok_or(Problem::BadField("build"))?;
        i += 1;

        let asset_line = *lines.get(i).ok_or(Problem::BadField("asset"))?;
        let asset_val = asset_line
            .strip_prefix("asset ")
            .ok_or(Problem::BadField("asset"))?;
        if asset_val != ASSET_NAME {
            return Err(Problem::BadField("asset"));
        }
        i += 1;

        let size_line = *lines.get(i).ok_or(Problem::BadField("size"))?;
        let size_val = size_line
            .strip_prefix("size ")
            .ok_or(Problem::BadField("size"))?;
        let size = parse_canonical_positive_u64(size_val)
            .filter(|&s| s <= MAX_ARCHIVE_BYTES)
            .ok_or(Problem::BadField("size"))?;
        i += 1;

        let sha_line = *lines.get(i).ok_or(Problem::BadField("sha256"))?;
        let sha_val = sha_line
            .strip_prefix("sha256 ")
            .ok_or(Problem::BadField("sha256"))?;
        if !is_lower_hex(sha_val, 64) {
            return Err(Problem::BadField("sha256"));
        }
        i += 1;

        let mut files = Vec::new();
        let mut seen_lower = HashSet::new();
        let mut total_payload: u64 = 0;
        let mut has_exe = false;
        while let Some(&l) = lines.get(i) {
            if !l.starts_with("file ") {
                break;
            }
            let parts: Vec<&str> = l.split(' ').collect();
            if parts.len() != 4 || parts[0] != "file" {
                return Err(Problem::BadField("file"));
            }
            let f_sha = parts[1];
            let f_size = parse_canonical_positive_u64(parts[2])
                .filter(|&s| s <= MAX_ARCHIVE_BYTES)
                .ok_or(Problem::BadField("file"))?;
            let f_name = parts[3];
            if !is_lower_hex(f_sha, 64) || !valid_payload_name(f_name) {
                return Err(Problem::BadField("file"));
            }
            if let Some(prev) = files.last()
                && f_name <= ManifestFile::name_str(prev)
            {
                // Unsorted or duplicate name.
                return Err(Problem::BadField("file"));
            }
            if !seen_lower.insert(f_name.to_ascii_lowercase()) {
                // Case-insensitive collision on Windows filesystems.
                return Err(Problem::BadField("file"));
            }
            total_payload = total_payload
                .checked_add(f_size)
                .filter(|&t| t <= MAX_ARCHIVE_BYTES)
                .ok_or(Problem::BadField("file"))?;
            if f_name == REQUIRED_EXE {
                has_exe = true;
            }
            files.push(ManifestFile {
                sha256: f_sha.to_owned(),
                size: f_size,
                name: f_name.to_owned(),
            });
            i += 1;
        }
        if files.is_empty() || !has_exe {
            return Err(Problem::BadField("file"));
        }

        let signed_line = *lines.get(i).ok_or(Problem::BadField("signed"))?;
        let signed_val = signed_line
            .strip_prefix("signed ")
            .ok_or(Problem::BadField("signed"))?;
        if !valid_rfc3339_utc(signed_val) {
            return Err(Problem::BadField("signed"));
        }
        i += 1;

        let key_line = *lines.get(i).ok_or(Problem::BadField("key"))?;
        let key_val = key_line
            .strip_prefix("key ")
            .ok_or(Problem::BadField("key"))?;
        if !is_lower_hex(key_val, 8) {
            return Err(Problem::BadField("key"));
        }
        i += 1;

        let sig_line = *lines.get(i).ok_or(Problem::BadField("signature"))?;
        let sig_val = sig_line
            .strip_prefix("signature ")
            .ok_or(Problem::BadField("signature"))?;
        if sig_val.contains(' ') {
            return Err(Problem::BadField("signature"));
        }
        let sig_raw = BASE64
            .decode(sig_val)
            .map_err(|_| Problem::BadField("signature"))?;
        let signature: [u8; 64] = sig_raw
            .try_into()
            .map_err(|_| Problem::BadField("signature"))?;
        if BASE64.encode(signature) != sig_val {
            return Err(Problem::BadField("signature"));
        }
        i += 1;

        if i != lines.len() {
            return Err(Problem::BadField("signature"));
        }

        // Signed bytes are every byte before the `signature ` line.
        let sig_prefix_offset = bytes.len() - (sig_line.len() + 1);
        let signed_bytes = bytes[..sig_prefix_offset].to_vec();

        Ok(Self {
            tag: tag_val.to_owned(),
            version,
            build,
            asset: asset_val.to_owned(),
            size,
            sha256: sha_val.to_owned(),
            files,
            signed: signed_val.to_owned(),
            key_id: key_val.to_owned(),
            signature,
            signed_bytes,
        })
    }

    pub fn verify(&self, trusted: &[[u8; 32]]) -> Result<(), Problem> {
        if trusted.is_empty() {
            return Err(Problem::NoTrustedKeys);
        }
        let matching = trusted
            .iter()
            .find(|k| key_id(k) == self.key_id)
            .ok_or_else(|| Problem::UnknownKey(self.key_id.clone()))?;
        UnparsedPublicKey::new(&ED25519, matching.as_slice())
            .verify(&self.signed_bytes, &self.signature)
            .map_err(|_| Problem::InvalidSignature)
    }

    pub fn verify_trusted(&self) -> Result<(), Problem> {
        self.verify(&trusted_keys())
    }
}

impl ManifestFile {
    fn name_str(&self) -> &str {
        &self.name
    }
}

pub(crate) fn version_from_tag(tag: &str) -> Option<SemVer> {
    tag.strip_prefix("windows-v")
        .or_else(|| tag.strip_prefix('v'))
        .and_then(SemVer::parse)
}

/// Format and sign a manifest from its fields and a 32-byte Ed25519 seed.
pub fn build_and_sign(
    seed: &[u8; 32],
    tag: &str,
    build: u32,
    zip_size: u64,
    zip_sha256: &str,
    files: &[ManifestFile],
    signed_utc: &str,
) -> anyhow::Result<Vec<u8>> {
    let version = version_from_tag(tag)
        .ok_or_else(|| anyhow::anyhow!("tag must be windows-v<major>.<minor>.<patch> or v<major>.<minor>.<patch>"))?;
    anyhow::ensure!(
        parse_build(&build.to_string()).is_some(),
        "build must be 1..=9 digits"
    );
    anyhow::ensure!(
        zip_size > 0 && zip_size <= MAX_ARCHIVE_BYTES,
        "zip size out of range"
    );
    anyhow::ensure!(is_lower_hex(zip_sha256, 64), "invalid zip sha256");
    anyhow::ensure!(valid_rfc3339_utc(signed_utc), "invalid UTC timestamp");

    let mut sorted = files.to_vec();
    sorted.sort_by(|a, b| a.name.cmp(&b.name));

    let pair = Ed25519KeyPair::from_seed_unchecked(seed)
        .map_err(|_| anyhow::anyhow!("invalid Ed25519 seed"))?;
    let pubkey: [u8; 32] = pair
        .public_key()
        .as_ref()
        .try_into()
        .map_err(|_| anyhow::anyhow!("unexpected public key length"))?;
    let kid = key_id(&pubkey);

    let mut body = String::new();
    body.push_str(HEADER);
    body.push('\n');
    body.push_str(&format!("tag {tag}\n"));
    body.push_str(&format!("version {version}\n"));
    body.push_str(&format!("build {build}\n"));
    body.push_str(&format!("asset {ASSET_NAME}\n"));
    body.push_str(&format!("size {zip_size}\n"));
    body.push_str(&format!("sha256 {zip_sha256}\n"));
    for f in &sorted {
        body.push_str(&format!("file {} {} {}\n", f.sha256, f.size, f.name));
    }
    body.push_str(&format!("signed {signed_utc}\n"));
    body.push_str(&format!("key {kid}\n"));

    let sig = pair.sign(body.as_bytes());
    let sig_b64 = BASE64.encode(sig.as_ref());
    body.push_str(&format!("signature {sig_b64}\n"));

    let bytes = body.into_bytes();
    // Self-check that our output always passes the strict parser and verifier.
    let parsed = Manifest::parse(&bytes)?;
    parsed.verify(&[pubkey])?;
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: [u8; 32] = [0x42; 32];
    const OTHER_SEED: [u8; 32] = [0x99; 32];

    fn pubkey_for(seed: &[u8; 32]) -> [u8; 32] {
        let pair = Ed25519KeyPair::from_seed_unchecked(seed).unwrap();
        pair.public_key().as_ref().try_into().unwrap()
    }

    fn sample_files() -> Vec<ManifestFile> {
        vec![
            ManifestFile {
                sha256: "a".repeat(64),
                size: 1234,
                name: "avcodec-62.dll".into(),
            },
            ManifestFile {
                sha256: "b".repeat(64),
                size: 5678,
                name: "sill-windows.exe".into(),
            },
        ]
    }

    fn sample_manifest() -> Vec<u8> {
        build_and_sign(
            &SEED,
            "v0.2.0",
            12,
            5_920_002,
            &"c".repeat(64),
            &sample_files(),
            "2026-11-12T03:00:00Z",
        )
        .unwrap()
    }

    fn resign_raw(unsigned: &str, seed: &[u8; 32]) -> Vec<u8> {
        let pair = Ed25519KeyPair::from_seed_unchecked(seed).unwrap();
        let sig = BASE64.encode(pair.sign(unsigned.as_bytes()).as_ref());
        format!("{unsigned}signature {sig}\n").into_bytes()
    }

    #[test]
    fn good_manifest_parses_and_verifies() {
        let bytes = sample_manifest();
        let m = Manifest::parse(&bytes).unwrap();
        let pk = pubkey_for(&SEED);
        m.verify(&[pk]).unwrap();
        assert_eq!(m.tag, "v0.2.0");
        assert_eq!(m.version, SemVer { major: 0, minor: 2, patch: 0 });
        assert_eq!(m.build, 12);
        assert_eq!(m.size, 5_920_002);
        assert_eq!(m.files.len(), 2);
        assert_eq!(m.key_id, key_id(&pk));
    }

    #[test]
    fn version_and_build_ordering() {
        let v = |major, minor, patch, build| ReleaseVersion {
            version: SemVer { major, minor, patch },
            build,
        };
        assert!(v(0, 2, 0, 1).is_newer_than(v(0, 1, 9, 999)));
        assert!(v(0, 1, 0, 12).is_newer_than(v(0, 1, 0, 11)));
        assert!(!v(0, 1, 0, 12).is_newer_than(v(0, 1, 0, 12)));
        assert!(!v(0, 1, 0, 11).is_newer_than(v(0, 1, 0, 12)));
        assert!(v(1, 0, 0, 1).is_newer_than(v(0, 99, 99, 999_999_999)));
        assert_eq!(parse_build("12"), Some(12));
        assert_eq!(parse_build("123456789"), Some(123_456_789));
        assert_eq!(parse_build("1234567890"), None);
        assert_eq!(parse_build(""), None);
        assert_eq!(parse_build("01"), None);
        assert_eq!(parse_build("1a"), None);
    }

    #[test]
    fn rejects_oversized_and_non_plain_text_and_crlf() {
        let mut big = sample_manifest();
        big.resize(MAX_MANIFEST_BYTES + 1, b'\n');
        let err = Manifest::parse(&big).unwrap_err();
        assert_eq!(err, Problem::TooLarge);
        assert_eq!(err.to_string(), "it is larger than 16 KB");

        let crlf = String::from_utf8(sample_manifest())
            .unwrap()
            .replace('\n', "\r\n");
        assert_eq!(Manifest::parse(crlf.as_bytes()).unwrap_err(), Problem::NotPlainText);

        let mut non_ascii = sample_manifest();
        non_ascii[0] = 0x80;
        assert_eq!(Manifest::parse(&non_ascii).unwrap_err(), Problem::NotPlainText);

        let tab = String::from_utf8(sample_manifest())
            .unwrap()
            .replace("tag v0.2.0", "tag\tv0.2.0");
        assert_eq!(Manifest::parse(tab.as_bytes()).unwrap_err(), Problem::NotPlainText);

        assert_eq!(Manifest::parse(b"").unwrap_err(), Problem::NotPlainText);
    }

    #[test]
    fn rejects_trailing_whitespace_and_extra_or_missing_lines() {
        let base = String::from_utf8(sample_manifest()).unwrap();
        let lines: Vec<&str> = base.trim_end_matches('\n').split('\n').collect();

        // Trailing space on every line
        for idx in 0..lines.len() {
            let mut mutated = lines.clone();
            let with_space = format!("{} ", mutated[idx]);
            mutated[idx] = &with_space;
            let raw = format!("{}\n", mutated.join("\n"));
            assert!(Manifest::parse(raw.as_bytes()).is_err(), "line {idx}");
        }

        // Missing any single line
        for idx in 0..lines.len() {
            let mut mutated = lines.clone();
            mutated.remove(idx);
            let raw = format!("{}\n", mutated.join("\n"));
            // Removing the optional non-exe file line still leaves valid syntax if resigned,
            // so test all required lines (skip index 7 which is avcodec-62.dll).
            if idx == 7 {
                continue;
            }
            assert!(Manifest::parse(raw.as_bytes()).is_err(), "removed line {idx}");
        }

        // Extra line after signature
        let extra = format!("{base}extra line\n");
        assert!(Manifest::parse(extra.as_bytes()).is_err());

        // Missing final newline
        assert!(Manifest::parse(&base.as_bytes()[..base.len() - 1]).is_err());

        // Blank line inserted
        let blank = base.replacen('\n', "\n\n", 1);
        assert!(Manifest::parse(blank.as_bytes()).is_err());
    }

    #[test]
    fn rejects_reordered_or_mutated_fields() {
        let base = String::from_utf8(sample_manifest()).unwrap();
        let pk = pubkey_for(&SEED);
        let kid = key_id(&pk);

        // Reordered fields (swap tag and version)
        let reordered = base.replace("tag v0.2.0\nversion 0.2.0\n", "version 0.2.0\ntag v0.2.0\n");
        assert!(Manifest::parse(reordered.as_bytes()).is_err());

        // Swap signed and key
        let reordered2 = base.replace(
            &format!("signed 2026-11-12T03:00:00Z\nkey {kid}\n"),
            &format!("key {kid}\nsigned 2026-11-12T03:00:00Z\n"),
        );
        assert!(Manifest::parse(reordered2.as_bytes()).is_err());

        // Single-field mutations (syntax & invariants)
        let bad_cases = [
            base.replace("Sill Windows update 1", "Sill Windows update 2"),
            base.replace("tag v0.2.0", "tag 0.2.0"),
            base.replace("version 0.2.0", "version 0.2.1"), // version != tag
            base.replace("build 12", "build 012"),
            base.replace("build 12", "build 1234567890"),
            base.replace("asset Palmdesk-Windows.zip", "asset Other.zip"),
            base.replace("size 5920002", "size 0"),
            base.replace(&"c".repeat(64), &"C".repeat(64)), // uppercase hex
            base.replace(&"c".repeat(64), &"c".repeat(63)),
            base.replace("sill-windows.exe", "other.exe"), // missing sill-windows.exe
            base.replace("avcodec-62.dll", ".hidden.dll"), // leading dot
            base.replace("avcodec-62.dll", "dir/file.dll"), // slash
            base.replace("avcodec-62.dll", "z-unsorted.dll"), // unsorted (after sill-windows.exe)
            base.replace("avcodec-62.dll", "sill-windows.exe"), // duplicate
            base.replace("avcodec-62.dll", "SILL-WINDOWS.EXE"), // case-insensitive duplicate
            base.replace("signed 2026-11-12T03:00:00Z", "signed 2026-02-30T03:00:00Z"),
            base.replace(&format!("key {kid}"), "key ABCD1234"),
        ];
        for (idx, bad) in bad_cases.iter().enumerate() {
            assert!(Manifest::parse(bad.as_bytes()).is_err(), "bad case {idx}: {bad}");
        }

        // Unsorted files even when freshly signed
        let unsigned_unsorted = format!(
            "{HEADER}\ntag v0.2.0\nversion 0.2.0\nbuild 12\nasset {ASSET_NAME}\nsize 100\nsha256 {}\nfile {} 10 sill-windows.exe\nfile {} 10 avcodec-62.dll\nsigned 2026-11-12T03:00:00Z\nkey {kid}\n",
            "c".repeat(64),
            "b".repeat(64),
            "a".repeat(64),
        );
        assert!(Manifest::parse(&resign_raw(&unsigned_unsorted, &SEED)).is_err());
    }

    #[test]
    fn rejects_wrong_key_no_keys_and_flipped_signature_byte() {
        let bytes = sample_manifest();
        let m = Manifest::parse(&bytes).unwrap();
        let pk = pubkey_for(&SEED);
        let other_pk = pubkey_for(&OTHER_SEED);

        // No trusted keys
        let err = m.verify(&[]).unwrap_err();
        assert_eq!(err, Problem::NoTrustedKeys);
        assert_eq!(err.to_string(), "this Palmstation has no key to check it with");

        // Wrong key id
        let err = m.verify(&[other_pk]).unwrap_err();
        assert_eq!(err, Problem::UnknownKey(key_id(&pk)));
        assert_eq!(
            err.to_string(),
            format!("it is signed with a key this Palmstation doesn\u{2019}t have ({})", key_id(&pk))
        );

        // Flipped signature byte
        let mut flipped = m.clone();
        flipped.signature[0] ^= 0x01;
        let err = flipped.verify(&[pk]).unwrap_err();
        assert_eq!(err, Problem::InvalidSignature);
        assert_eq!(err.to_string(), "its signature is not valid");

        // Tampered payload byte after signing
        let mut tampered = bytes.clone();
        let pos = String::from_utf8_lossy(&tampered).find("build 12").unwrap();
        tampered[pos + 7] = b'3';
        let parsed = Manifest::parse(&tampered).unwrap();
        assert_eq!(parsed.verify(&[pk]).unwrap_err(), Problem::InvalidSignature);
    }
}
