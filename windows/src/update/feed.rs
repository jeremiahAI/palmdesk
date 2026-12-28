//! Release feed URL policy, GitHub release JSON parsing, schedule timing, and update.json/result.json state.
use crate::update::manifest::{
    version_from_tag, SemVer, ASSET_NAME, MANIFEST_ASSET_NAME, MAX_ARCHIVE_BYTES,
    MAX_MANIFEST_BYTES,
};
use anyhow::{bail, ensure, Result};
use serde::{Deserialize, Serialize};
use std::net::Ipv4Addr;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const RELEASE_FEED_URL: &str =
    "https://api.github.com/repos/jeremiahAI/palmdesk/releases?per_page=30";
const RELEASES_PATH: &str = "/jeremiahAI/palmdesk/releases/";
pub const MAX_FEED_PAGES: u8 = 5;
pub const MAX_FEED_BYTES: usize = 1024 * 1024;
pub const MAX_REDIRECTS: usize = 5;

pub const INITIAL_DELAY: Duration = Duration::from_secs(120);
pub const CHECK_INTERVAL_SECS: u64 = 24 * 60 * 60;
pub const CHECK_JITTER_MAX_SECS: u64 = 30 * 60;
pub const RETRY_INTERVAL_SECS: u64 = 60 * 60;

pub const STATE_FILE: &str = "update.json";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParsedUrl {
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub path_and_query: String,
}

impl ParsedUrl {
    pub fn is_https(&self) -> bool {
        self.scheme == "https"
    }

    pub fn parse(raw: &str) -> Option<Self> {
        if raw.is_empty()
            || raw.len() > 4096
            || raw.bytes().any(|b| b <= 0x20 || b >= 0x7f || b == b'\\')
        {
            return None;
        }
        // Strip fragment if any? Better: reject fragments in update URLs.
        if raw.contains('#') {
            return None;
        }
        let (scheme_raw, rest) = raw.split_once("://")?;
        let scheme = scheme_raw.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let default_port = if scheme == "https" { 443 } else { 80 };

        let (authority, path_and_query) = match rest.find(['/', '?']) {
            Some(idx) => {
                let auth = &rest[..idx];
                let pq = &rest[idx..];
                let pq = if pq.starts_with('?') {
                    format!("/{pq}")
                } else {
                    pq.to_owned()
                };
                (auth, pq)
            }
            None => (rest, "/".to_owned()),
        };

        // Never allow userinfo (credentials) in URLs.
        if authority.is_empty() || authority.contains('@') {
            return None;
        }

        let (host, port) = if let Some(after_open) = authority.strip_prefix('[') {
            let (v6, tail) = after_open.split_once(']')?;
            let v6_lower = v6.to_ascii_lowercase();
            if v6_lower.is_empty() {
                return None;
            }
            let port = if tail.is_empty() {
                default_port
            } else {
                let p = tail.strip_prefix(':')?;
                let port: u16 = p.parse().ok()?;
                if port == 0 {
                    return None;
                }
                port
            };
            (format!("[{v6_lower}]"), port)
        } else {
            match authority.rsplit_once(':') {
                Some((h, p)) if !h.contains(':') => {
                    let port: u16 = p.parse().ok()?;
                    if port == 0 || h.is_empty() {
                        return None;
                    }
                    (h.to_ascii_lowercase(), port)
                }
                _ => (authority.to_ascii_lowercase(), default_port),
            }
        };

        if host.is_empty() || host.contains('/') {
            return None;
        }

        Some(Self {
            scheme,
            host,
            port,
            path_and_query,
        })
    }

    pub fn host_for_connect(&self) -> &str {
        self.host
            .strip_prefix('[')
            .and_then(|s| s.strip_suffix(']'))
            .unwrap_or(&self.host)
    }

    pub fn resolve_redirect(&self, location: &str) -> Option<Self> {
        let loc = location.trim();
        if loc.is_empty() {
            return None;
        }
        if loc.contains("://") {
            return Self::parse(loc);
        }
        if loc.starts_with("//") {
            return Self::parse(&format!("{}:{loc}", self.scheme));
        }
        let default_port = if self.scheme == "https" { 443 } else { 80 };
        let authority = if self.port == default_port {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        };
        if loc.starts_with('/') {
            Self::parse(&format!("{}://{authority}{loc}", self.scheme))
        } else {
            let base_path = self.path_and_query.split('?').next().unwrap_or("/");
            let dir = match base_path.rfind('/') {
                Some(idx) => &base_path[..=idx],
                None => "/",
            };
            Self::parse(&format!("{}://{authority}{dir}{loc}", self.scheme))
        }
    }
}

/// Allowed test-feed hosts: `127.0.0.1`, `localhost`, `[::1]`, or `100.x.y.z`.
pub fn is_allowed_test_host(host: &str) -> bool {
    let h = host.to_ascii_lowercase();
    if h == "127.0.0.1" || h == "localhost" || h == "[::1]" || h == "::1" {
        return true;
    }
    h.parse::<Ipv4Addr>().is_ok_and(|ip| ip.octets()[0] == 100)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RequestKind {
    Feed,
    Asset,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UrlPolicy {
    pub feed_url: String,
    pub test_host: Option<String>,
}

impl UrlPolicy {
    pub fn for_compile_env() -> Self {
        Self::from_test_feed(option_env!("SILL_UPDATE_TEST_FEED"))
    }

    pub fn from_test_feed(test_feed: Option<&str>) -> Self {
        if let Some(raw) = test_feed
            && let Some(parsed) = ParsedUrl::parse(raw)
            && is_allowed_test_host(&parsed.host)
        {
            return Self {
                feed_url: raw.to_owned(),
                test_host: Some(parsed.host),
            };
        }
        Self {
            feed_url: RELEASE_FEED_URL.to_owned(),
            test_host: None,
        }
    }

    pub fn feed_url_for_page(&self, page: u8) -> String {
        if page == 1 {
            self.feed_url.clone()
        } else {
            format!("{RELEASE_FEED_URL}&page={page}")
        }
    }

    pub fn validate_initial(&self, url: &ParsedUrl, kind: RequestKind) -> Result<()> {
        if let Some(ref test_host) = self.test_host {
            ensure!(
                (url.scheme == "http" || url.scheme == "https")
                    && url.host == *test_host
                    && is_allowed_test_host(&url.host),
                "disallowed test URL host"
            );
            return Ok(());
        }
        ensure!(
            url.is_https() && url.port == 443,
            "update URL must use HTTPS on port 443"
        );
        match kind {
            RequestKind::Feed => ensure!(
                url.host == "api.github.com"
                    && (1..=MAX_FEED_PAGES).any(|page| {
                        self.feed_url_for_page(page)
                            .strip_prefix("https://api.github.com")
                            == Some(url.path_and_query.as_str())
                    }),
                "disallowed feed URL"
            ),
            RequestKind::Asset => ensure!(
                url.host == "github.com"
                    && fork_release_path(&url.path_and_query)
                        .and_then(|path| path.strip_prefix("download/"))
                        .and_then(|path| path.split_once('/'))
                        .is_some_and(|(tag, asset)| version_from_tag(tag).is_some()
                            && matches!(asset, ASSET_NAME | MANIFEST_ASSET_NAME)),
                "disallowed asset URL"
            ),
        }
        Ok(())
    }

    pub fn validate_redirect(&self, url: &ParsedUrl, kind: RequestKind) -> Result<()> {
        if let Some(ref test_host) = self.test_host {
            ensure!(
                (url.scheme == "http" || url.scheme == "https")
                    && url.host == *test_host
                    && is_allowed_test_host(&url.host),
                "disallowed test redirect host"
            );
            return Ok(());
        }
        ensure!(
            url.is_https() && url.port == 443,
            "redirect must stay on HTTPS on port 443"
        );
        match kind {
            RequestKind::Feed => self.validate_initial(url, kind)?,
            RequestKind::Asset if url.host == "github.com" => self.validate_initial(url, kind)?,
            RequestKind::Asset => ensure!(
                matches!(
                    url.host.as_str(),
                    "objects.githubusercontent.com" | "release-assets.githubusercontent.com"
                ),
                "disallowed asset redirect host"
            ),
        }
        Ok(())
    }

    /// Validate `html_url` before opening it in the user's browser via ShellExecuteW.
    pub fn validate_release_page(&self, raw: &str) -> Result<ParsedUrl> {
        let url =
            ParsedUrl::parse(raw).ok_or_else(|| anyhow::anyhow!("invalid release page URL"))?;
        if let Some(ref test_host) = self.test_host
            && url.host == *test_host
            && is_allowed_test_host(&url.host)
        {
            return Ok(url);
        }
        ensure!(
            url.is_https()
                && url.port == 443
                && url.host == "github.com"
                && fork_release_path(&url.path_and_query)
                    .and_then(|path| path.strip_prefix("tag/"))
                    .and_then(version_from_tag)
                    .is_some(),
            "release page URL must point to a Palmdesk release"
        );
        Ok(url)
    }
}

fn fork_release_path(path: &str) -> Option<&str> {
    let (prefix, rest) = path.split_at_checked(RELEASES_PATH.len())?;
    prefix.eq_ignore_ascii_case(RELEASES_PATH).then_some(rest)
}

#[derive(Deserialize)]
struct GitHubRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    html_url: String,
    assets: Vec<GitHubAsset>,
}

#[derive(Deserialize)]
struct GitHubAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FeedRelease {
    pub tag: String,
    pub version: SemVer,
    pub html_url: String,
    pub zip_url: String,
    pub zip_size: u64,
    pub manifest_url: String,
    pub manifest_size: u64,
}

pub const CHECK_ERR_NO_RELEASE: &str =
    "Couldn\u{2019}t check: GitHub has no release of Palmstation for Windows yet.";
pub const CHECK_ERR_RATE_LIMIT: &str =
    "Couldn\u{2019}t check: GitHub is limiting requests from this network. Try again later.";
pub const CHECK_ERR_NO_CONNECTION: &str = "Couldn\u{2019}t check: no connection.";
pub const CHECK_ERR_BAD_ANSWER: &str =
    "Couldn\u{2019}t check: the answer is not a published release.";
pub const STATUS_UP_TO_DATE: &str = "Palmstation is up to date.";
pub const STATUS_DEV_BUILD: &str = "This build of Palmstation doesn't check for updates.";

pub fn check_error_for_status(status: u16) -> String {
    match status {
        404 => CHECK_ERR_NO_RELEASE.to_owned(),
        403 | 429 => CHECK_ERR_RATE_LIMIT.to_owned(),
        _ => format!("Couldn\u{2019}t check: GitHub returned HTTP {status}."),
    }
}

pub fn available_line(label: &str) -> String {
    format!("Palmstation {label} is available.")
}

/// Names a release by its version, adding the build number when the version matches `running`.
pub fn release_label(version: SemVer, build: u32, running: SemVer) -> String {
    if version == running {
        format!("{version} ({build})")
    } else {
        version.to_string()
    }
}

pub fn parse_release_json(bytes: &[u8], policy: &UrlPolicy) -> Result<FeedRelease, &'static str> {
    if bytes.len() > MAX_FEED_BYTES {
        return Err(CHECK_ERR_BAD_ANSWER);
    }
    let release = if policy.test_host.is_some() {
        serde_json::from_slice(bytes).map_err(|_| CHECK_ERR_BAD_ANSWER)?
    } else {
        let releases: Vec<GitHubRelease> =
            serde_json::from_slice(bytes).map_err(|_| CHECK_ERR_BAD_ANSWER)?;
        releases
            .into_iter()
            .filter(|release| !release.draft && !release.prerelease)
            .filter_map(|release| {
                let version = SemVer::parse(release.tag_name.strip_prefix("windows-v")?)?;
                Some((version, release))
            })
            .max_by_key(|(version, _)| *version)
            .map(|(_, release)| release)
            .ok_or(CHECK_ERR_NO_RELEASE)?
    };
    parse_release(release, policy)
}

fn parse_release(release: GitHubRelease, policy: &UrlPolicy) -> Result<FeedRelease, &'static str> {
    if release.draft || release.prerelease {
        return Err(CHECK_ERR_BAD_ANSWER);
    }
    let version = version_from_tag(&release.tag_name).ok_or(CHECK_ERR_BAD_ANSWER)?;
    policy
        .validate_release_page(&release.html_url)
        .map_err(|_| CHECK_ERR_BAD_ANSWER)?;

    let zip = release
        .assets
        .iter()
        .find(|a| a.name == ASSET_NAME)
        .ok_or(CHECK_ERR_BAD_ANSWER)?;
    let manifest = release
        .assets
        .iter()
        .find(|a| a.name == MANIFEST_ASSET_NAME)
        .ok_or(CHECK_ERR_BAD_ANSWER)?;

    if zip.size == 0
        || zip.size > MAX_ARCHIVE_BYTES
        || manifest.size == 0
        || manifest.size > MAX_MANIFEST_BYTES as u64
    {
        return Err(CHECK_ERR_BAD_ANSWER);
    }

    let zip_parsed = ParsedUrl::parse(&zip.browser_download_url).ok_or(CHECK_ERR_BAD_ANSWER)?;
    let manifest_parsed =
        ParsedUrl::parse(&manifest.browser_download_url).ok_or(CHECK_ERR_BAD_ANSWER)?;
    policy
        .validate_initial(&zip_parsed, RequestKind::Asset)
        .map_err(|_| CHECK_ERR_BAD_ANSWER)?;
    policy
        .validate_initial(&manifest_parsed, RequestKind::Asset)
        .map_err(|_| CHECK_ERR_BAD_ANSWER)?;

    Ok(FeedRelease {
        tag: release.tag_name,
        version,
        html_url: release.html_url,
        zip_url: zip.browser_download_url.clone(),
        zip_size: zip.size,
        manifest_url: manifest.browser_download_url.clone(),
        manifest_size: manifest.size,
    })
}

/// Persisted updater state in `%LOCALAPPDATA%\PalmdeskWindows\update.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SavedState {
    pub last_check_at: Option<u64>,
    pub last_check_ok: bool,
    pub next_check_at: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_tag: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_build: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_result_token: Option<String>,
}

impl SavedState {
    pub fn load(directory: &Path) -> Self {
        std::fs::read(directory.join(STATE_FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, directory: &Path) -> Result<()> {
        crate::identity::atomic_write(
            &directory.join(STATE_FILE),
            &serde_json::to_vec_pretty(self)?,
        )
    }
}

pub fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

pub fn next_check_after_success(now: u64, jitter_secs: u64) -> u64 {
    now.saturating_add(CHECK_INTERVAL_SECS)
        .saturating_add(jitter_secs.min(CHECK_JITTER_MAX_SECS))
}

pub fn next_check_after_failure(now: u64) -> u64 {
    now.saturating_add(RETRY_INTERVAL_SECS)
}

/// How long to wait after host startup before the first automatic check.
/// Always waits at least 2 minutes after start; if the next scheduled check is
/// further in the future, waits until then.
pub fn initial_wait(now: u64, saved: &SavedState) -> Duration {
    match saved.next_check_at {
        Some(next) if next > now => Duration::from_secs(next - now).max(INITIAL_DELAY),
        _ => INITIAL_DELAY,
    }
}

/// Written by `update-apply` to `%ProgramFiles%\PalmdeskWindows\update\result.json`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApplyResult {
    pub from: String,
    pub to: String,
    pub outcome: String,
    pub why: String,
    pub at: u64,
    pub token: String,
}

impl ApplyResult {
    /// Extract version part from `"0.2.0 (12)"` -> `"0.2.0"`.
    pub fn version_part(label: &str) -> &str {
        label.split(' ').next().unwrap_or(label)
    }

    /// Whether this result is about the build now running: the new one if it was installed,
    /// the old one if it came back. A failed rollback is shown whichever build is running.
    pub fn concerns(&self, running_label: &str) -> bool {
        match self.outcome.as_str() {
            "installed" => self.to == running_label,
            "rolled_back" => self.from == running_label,
            _ => true,
        }
    }

    /// Returns `(caption, ok)` for Settings › General › Update.
    pub fn status_line(&self) -> (String, bool) {
        // Name builds only when the versions match ("0.1.0 (3) didn't start, so 0.1.0 (2) is back").
        let (to_ver, from_ver) = if Self::version_part(&self.to) == Self::version_part(&self.from) {
            (self.to.as_str(), self.from.as_str())
        } else {
            (Self::version_part(&self.to), Self::version_part(&self.from))
        };
        match self.outcome.as_str() {
            "installed" => (
                format!("Palmstation {to_ver} was installed successfully."),
                true,
            ),
            "rolled_back" => (
                format!("Palmstation {to_ver} didn\u{2019}t start, so {from_ver} is back."),
                false,
            ),
            _ => {
                let why = if self.why.is_empty() {
                    "installation failed"
                } else {
                    self.why.as_str()
                };
                (
                    format!("Couldn\u{2019}t update: {why}. Palmstation {from_ver} is unchanged."),
                    false,
                )
            }
        }
    }
}

/// Format a unix timestamp (seconds) as RFC 3339 UTC `YYYY-MM-DDTHH:MM:SSZ`.
pub fn format_unix_rfc3339(secs: u64) -> Result<String> {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;
    // Howard Hinnant's civil_from_days algorithm (days since 1970-01-01).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let mut year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    if !(1970..=9999).contains(&year) {
        bail!("timestamp year out of range");
    }
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{min:02}:{sec:02}Z"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_url_policy_enforces_https_and_github_hosts() {
        let p = UrlPolicy::from_test_feed(None);
        assert_eq!(p.feed_url, RELEASE_FEED_URL);
        assert!(p.test_host.is_none());

        let feed = ParsedUrl::parse(RELEASE_FEED_URL).unwrap();
        p.validate_initial(&feed, RequestKind::Feed).unwrap();

        let good_asset = ParsedUrl::parse(
            "https://github.com/jeremiahAI/palmdesk/releases/download/v0.2.0/Palmdesk-Windows.zip",
        )
        .unwrap();
        p.validate_initial(&good_asset, RequestKind::Asset).unwrap();

        let http_asset = ParsedUrl::parse(
            "http://github.com/jeremiahAI/palmdesk/releases/download/v0.2.0/Palmdesk-Windows.zip",
        )
        .unwrap();
        assert!(p.validate_initial(&http_asset, RequestKind::Asset).is_err());

        let evil_asset = ParsedUrl::parse("https://evil.example/Palmdesk-Windows.zip").unwrap();
        assert!(p.validate_initial(&evil_asset, RequestKind::Asset).is_err());

        for host in [
            "objects.githubusercontent.com",
            "release-assets.githubusercontent.com",
        ] {
            let u = ParsedUrl::parse(&format!("https://{host}/a/b")).unwrap();
            p.validate_redirect(&u, RequestKind::Asset).unwrap();
            let http_u = ParsedUrl::parse(&format!("http://{host}/a/b")).unwrap();
            assert!(p.validate_redirect(&http_u, RequestKind::Asset).is_err());
        }
        let upstream = ParsedUrl::parse(
            "https://github.com/Saffsanity/sill/releases/download/v0.2.0/Palmdesk-Windows.zip",
        )
        .unwrap();
        assert!(p.validate_initial(&upstream, RequestKind::Asset).is_err());
        assert!(p.validate_redirect(&upstream, RequestKind::Asset).is_err());
        let bad_redir = ParsedUrl::parse("https://cdn.example.com/Palmdesk-Windows.zip").unwrap();
        assert!(p.validate_redirect(&bad_redir, RequestKind::Asset).is_err());
    }

    #[test]
    fn production_feed_allows_only_the_fork_and_bounded_pages() {
        let policy = UrlPolicy::from_test_feed(None);
        for page in 1..=MAX_FEED_PAGES {
            let url = ParsedUrl::parse(&policy.feed_url_for_page(page)).unwrap();
            policy.validate_initial(&url, RequestKind::Feed).unwrap();
        }

        let beyond_limit = ParsedUrl::parse(&policy.feed_url_for_page(MAX_FEED_PAGES + 1)).unwrap();
        assert!(policy
            .validate_initial(&beyond_limit, RequestKind::Feed)
            .is_err());
        let upstream = ParsedUrl::parse(
            "https://api.github.com/repos/Saffsanity/sill/releases?per_page=30&page=2",
        )
        .unwrap();
        assert!(policy
            .validate_initial(&upstream, RequestKind::Feed)
            .is_err());
        assert!(policy
            .validate_redirect(&upstream, RequestKind::Feed)
            .is_err());
    }

    #[test]
    fn test_feed_policy_allows_only_loopback_and_100_range() {
        for good in [
            "http://127.0.0.1:8080/releases/latest",
            "http://localhost:9000/releases/latest",
            "http://[::1]:8080/releases/latest",
            "http://100.64.0.1:8080/releases/latest",
            "https://100.120.5.9/releases/latest",
        ] {
            let p = UrlPolicy::from_test_feed(Some(good));
            assert!(p.test_host.is_some(), "should accept {good}");
            let parsed = ParsedUrl::parse(good).unwrap();
            p.validate_initial(&parsed, RequestKind::Feed).unwrap();
            p.validate_initial(&parsed, RequestKind::Asset).unwrap();
            p.validate_redirect(&parsed, RequestKind::Asset).unwrap();
        }
        // Disallowed test feed hosts fall back to production release policy
        for bad in [
            "http://192.168.1.5:8080/releases/latest",
            "http://example.com/releases/latest",
            "http://10.0.0.1/releases/latest",
            "http://user:pass@127.0.0.1:8080/releases/latest",
        ] {
            let p = UrlPolicy::from_test_feed(Some(bad));
            assert!(p.test_host.is_none(), "should reject {bad}");
            assert_eq!(p.feed_url, RELEASE_FEED_URL);
        }
    }

    #[test]
    fn parses_github_release_json_and_rejects_draft_prerelease_or_bad_assets() {
        let p = UrlPolicy::from_test_feed(None);
        let good = r#"[{
            "tag_name": "windows-v0.2.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://github.com/jeremiahAI/palmdesk/releases/tag/windows-v0.2.0",
            "assets": [
                {"name": "Palmdesk-Windows.zip", "browser_download_url": "https://github.com/jeremiahAI/palmdesk/releases/download/windows-v0.2.0/Palmdesk-Windows.zip", "size": 5000},
                {"name": "Palmdesk-Windows.zip.manifest", "browser_download_url": "https://github.com/jeremiahAI/palmdesk/releases/download/windows-v0.2.0/Palmdesk-Windows.zip.manifest", "size": 600}
            ]
        }]"#;
        let rel = parse_release_json(good.as_bytes(), &p).unwrap();
        assert_eq!(rel.tag, "windows-v0.2.0");
        assert_eq!(
            rel.version,
            SemVer {
                major: 0,
                minor: 2,
                patch: 0
            }
        );
        assert_eq!(rel.zip_size, 5000);

        // Draft refused
        assert_eq!(
            parse_release_json(
                good.replace("\"draft\": false", "\"draft\": true")
                    .as_bytes(),
                &p
            ),
            Err(CHECK_ERR_NO_RELEASE)
        );
        // Prerelease refused
        assert_eq!(
            parse_release_json(
                good.replace("\"prerelease\": false", "\"prerelease\": true")
                    .as_bytes(),
                &p
            ),
            Err(CHECK_ERR_NO_RELEASE)
        );
        // Missing manifest asset refused
        assert_eq!(
            parse_release_json(
                good.replace("Palmdesk-Windows.zip.manifest", "other.txt")
                    .as_bytes(),
                &p
            ),
            Err(CHECK_ERR_BAD_ANSWER)
        );
        // Non-github asset URL refused
        assert_eq!(
            parse_release_json(
                good.replace("https://github.com/", "https://evil.com/")
                    .as_bytes(),
                &p
            ),
            Err(CHECK_ERR_BAD_ANSWER)
        );
        // Bad status lines
        assert_eq!(check_error_for_status(404), CHECK_ERR_NO_RELEASE);
        assert_eq!(check_error_for_status(403), CHECK_ERR_RATE_LIMIT);
        assert_eq!(check_error_for_status(429), CHECK_ERR_RATE_LIMIT);
    }

    #[test]
    fn schedule_and_result_lines_and_state_roundtrip() {
        let now = 1_700_000_000;
        let fresh = SavedState::default();
        assert_eq!(initial_wait(now, &fresh), Duration::from_secs(120));

        let future = SavedState {
            next_check_at: Some(now + 10_000),
            ..Default::default()
        };
        assert_eq!(initial_wait(now, &future), Duration::from_secs(10_000));

        let soon = SavedState {
            next_check_at: Some(now + 30),
            ..Default::default()
        };
        assert_eq!(initial_wait(now, &soon), Duration::from_secs(120));

        assert_eq!(next_check_after_success(now, 0), now + 86_400);
        assert_eq!(next_check_after_success(now, 9999), now + 86_400 + 1800);
        assert_eq!(next_check_after_failure(now), now + 3600);

        let dir = tempfile::tempdir().unwrap();
        let state = SavedState {
            last_check_at: Some(now),
            last_check_ok: true,
            next_check_at: Some(now + 86_400),
            latest_tag: Some("v0.2.0".into()),
            latest_build: Some(12),
            latest_url: Some("https://github.com/jeremiahAI/palmdesk/releases/tag/v0.2.0".into()),
            seen_result_token: Some("abc".into()),
        };
        state.save(dir.path()).unwrap();
        assert_eq!(SavedState::load(dir.path()), state);

        let ok = ApplyResult {
            from: "0.1.0 (11)".into(),
            to: "0.2.0 (12)".into(),
            outcome: "installed".into(),
            why: String::new(),
            at: now,
            token: "t".into(),
        };
        assert_eq!(
            ok.status_line(),
            ("Palmstation 0.2.0 was installed successfully.".into(), true)
        );
        assert!(ok.concerns("0.2.0 (12)"));
        assert!(!ok.concerns("0.1.0 (11)"));
        let rb = ApplyResult {
            outcome: "rolled_back".into(),
            why: "host exited".into(),
            ..ok
        };
        assert_eq!(
            rb.status_line(),
            (
                "Palmstation 0.2.0 didn\u{2019}t start, so 0.1.0 is back.".into(),
                false
            )
        );
        assert!(rb.concerns("0.1.0 (11)"));
        assert!(!rb.concerns("0.2.0 (12)"));
        let failed = ApplyResult {
            outcome: "failed".into(),
            from: "unknown".into(),
            ..rb.clone()
        };
        assert!(failed.concerns("0.2.0 (12)"));
        let same = ApplyResult {
            from: "0.1.0 (1)".into(),
            to: "0.1.0 (3)".into(),
            ..rb
        };
        assert_eq!(
            same.status_line(),
            (
                "Palmstation 0.1.0 (3) didn\u{2019}t start, so 0.1.0 (1) is back.".into(),
                false
            )
        );
        assert_eq!(
            release_label(
                SemVer::parse("0.1.0").unwrap(),
                2,
                SemVer::parse("0.1.0").unwrap()
            ),
            "0.1.0 (2)"
        );
        assert_eq!(
            release_label(
                SemVer::parse("0.2.0").unwrap(),
                2,
                SemVer::parse("0.1.0").unwrap()
            ),
            "0.2.0"
        );

        assert_eq!(
            format_unix_rfc3339(1_794_452_400).unwrap(),
            "2026-11-12T03:00:00Z"
        );
    }

    #[test]
    fn relative_and_absolute_redirect_resolution() {
        let base = ParsedUrl::parse("https://github.com/a/b/c?x=1").unwrap();
        assert_eq!(
            base.resolve_redirect("/other/path").unwrap(),
            ParsedUrl::parse("https://github.com/other/path").unwrap()
        );
        assert_eq!(
            base.resolve_redirect("https://objects.githubusercontent.com/file.zip")
                .unwrap(),
            ParsedUrl::parse("https://objects.githubusercontent.com/file.zip").unwrap()
        );
    }
}
