//! Software updates: signed manifests, strict zip verification, GitHub release feed,
//! and (on Windows) WinHTTP downloads, service staging, and self-rolling-back `update-apply`.
pub mod archive;
pub mod feed;
pub mod manifest;

#[cfg(windows)]
pub mod apply;
#[cfg(windows)]
pub mod http;
#[cfg(windows)]
pub mod service_side;

pub use manifest::{
    running_build, running_label, running_release, running_version, ReleaseVersion, SemVer,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Offer {
    pub tag: String,
    pub version: SemVer,
    pub build: u32,
    pub html_url: String,
    pub zip_url: String,
    pub manifest_url: String,
    pub zip_size: u64,
}

impl Offer {
    /// "0.2.0", or "0.1.0 (12)" when only the build number differs from the running build.
    pub fn label(&self) -> String {
        feed::release_label(self.version, self.build, running_version())
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum State {
    Idle,
    UpToDate,
    Checking,
    Available(Offer),
    Downloading {
        offer: Offer,
        received: u64,
        total: u64,
    },
    Verifying(Offer),
    Installing(Offer),
    Restarting(Offer),
    Failed {
        line: String,
        offer: Option<Offer>,
    },
    Installed(String),
}

impl State {
    pub fn offer(&self) -> Option<&Offer> {
        match self {
            Self::Available(o)
            | Self::Downloading { offer: o, .. }
            | Self::Verifying(o)
            | Self::Installing(o)
            | Self::Restarting(o) => Some(o),
            Self::Failed { offer, .. } => offer.as_ref(),
            Self::Idle | Self::UpToDate | Self::Checking | Self::Installed(_) => None,
        }
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking
                | Self::Downloading { .. }
                | Self::Verifying(_)
                | Self::Installing(_)
                | Self::Restarting(_)
        )
    }

    /// Returns `(caption, ok)` for Settings › General › Update.
    pub fn status_display(&self, is_dev_build: bool) -> (String, bool) {
        if is_dev_build {
            return (feed::STATUS_DEV_BUILD.to_owned(), true);
        }
        match self {
            Self::Idle => ("Not checked yet.".to_owned(), true),
            Self::UpToDate => (feed::STATUS_UP_TO_DATE.to_owned(), true),
            Self::Checking => ("Checking for updates\u{2026}".to_owned(), true),
            Self::Available(o) => (feed::available_line(&o.label()), true),
            Self::Downloading {
                received, total, ..
            } => {
                let pct = if *total == 0 {
                    0
                } else {
                    ((*received).saturating_mul(100) / *total).min(100)
                };
                (format!("Downloading, {pct}%"), true)
            }
            Self::Verifying(o) => (format!("Checking Palmstation {}\u{2026}", o.label()), true),
            Self::Installing(o) => (format!("Installing Palmstation {}\u{2026}", o.label()), true),
            Self::Restarting(_) => ("Restarting Palmstation\u{2026}".to_owned(), true),
            Self::Failed { line, .. } => (line.clone(), false),
            Self::Installed(line) => (line.clone(), true),
        }
    }
}

/// `running` is named the way the offer was: with its build when the versions match.
pub fn update_failed_line(why: &str, running: ReleaseVersion, offer: SemVer) -> String {
    let running = feed::release_label(running.version, running.build, offer);
    format!("Couldn\u{2019}t update: {why}. Palmstation {running} is unchanged.")
}

#[cfg(windows)]
mod host_worker {
    use super::*;
    use crate::service::Request;
    use crate::session::Host;
    use crate::update::feed::{
        check_error_for_status, initial_wait, next_check_after_failure, next_check_after_success,
        now_unix, parse_release_json, ApplyResult, RequestKind, SavedState, UrlPolicy,
        CHECK_ERR_BAD_ANSWER, CHECK_ERR_NO_CONNECTION, MAX_FEED_BYTES,
    };
    use crate::update::http::{self, HttpError};
    use crate::update::manifest::{
        trusted_keys, Manifest, ASSET_NAME, MANIFEST_ASSET_NAME, MAX_MANIFEST_BYTES,
    };
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::{
            atomic::Ordering,
            mpsc::{self, RecvTimeoutError, Sender},
            Arc, Mutex,
        },
        time::{Duration, Instant},
    };

    enum Command {
        CheckNow,
        StartUpdate,
        SettingsChanged,
    }

    pub struct Updater {
        state: Mutex<State>,
        tx: Sender<Command>,
    }

    impl Updater {
        pub fn state(&self) -> State {
            self.state.lock().unwrap().clone()
        }

        pub fn available_offer(&self) -> Option<Offer> {
            self.state.lock().unwrap().offer().cloned()
        }

        pub fn check_now(&self) {
            let _ = self.tx.send(Command::CheckNow);
        }

        pub fn start_update(&self) {
            let _ = self.tx.send(Command::StartUpdate);
        }

        pub fn settings_changed(&self) {
            let _ = self.tx.send(Command::SettingsChanged);
        }

        fn set_state(&self, next: State) {
            *self.state.lock().unwrap() = next;
        }
    }

    const RESULT_WATCH: Duration = Duration::from_secs(180);

    fn read_apply_result_once(data_dir: &Path, saved: &mut SavedState) -> Option<State> {
        let result_path = crate::install::root()
            .ok()?
            .join("update")
            .join("result.json");
        let bytes = fs::read(&result_path).ok()?;
        let res: ApplyResult = serde_json::from_slice(&bytes).ok()?;
        if saved.seen_result_token.as_deref() == Some(res.token.as_str()) {
            return None;
        }
        // The service copied the download before installing it, so the user-side copy is spent.
        let _ = fs::remove_dir_all(data_dir.join("update"));
        if !res.concerns(&running_label()) {
            // Not about this build: a host that is about to be replaced (a rollback in progress),
            // or a reinstall since. Leave it unseen for the build it is about.
            return None;
        }
        saved.seen_result_token = Some(res.token.clone());
        let _ = saved.save(data_dir);
        let (line, ok) = res.status_line();
        if ok {
            Some(State::Installed(line))
        } else {
            Some(State::Failed { line, offer: None })
        }
    }

    fn fetch_release(policy: &UrlPolicy) -> Result<feed::FeedRelease, String> {
        let page_limit = if policy.test_host.is_some() {
            1
        } else {
            feed::MAX_FEED_PAGES
        };
        for page in 1..=page_limit {
            let bytes = http::get_bytes(
                &policy.feed_url_for_page(page),
                policy,
                RequestKind::Feed,
                MAX_FEED_BYTES,
                policy.test_host.is_none(),
            )
            .map_err(|error| match error {
                HttpError::Status(code) => check_error_for_status(code),
                _ => CHECK_ERR_NO_CONNECTION.to_owned(),
            })?;
            match parse_release_json(&bytes, policy) {
                Err(feed::CHECK_ERR_NO_RELEASE) => continue,
                result => return result.map_err(str::to_owned),
            }
        }
        Err(feed::CHECK_ERR_NO_RELEASE.to_owned())
    }

    fn run_check(
        updater: &Updater,
        data_dir: &Path,
        saved: &mut SavedState,
        running: ReleaseVersion,
        policy: &UrlPolicy,
    ) -> bool {
        updater.set_state(State::Checking);
        let now = now_unix();
        let release = match fetch_release(policy) {
            Ok(release) => release,
            Err(line) => {
                saved.last_check_at = Some(now);
                saved.last_check_ok = false;
                saved.next_check_at = Some(next_check_after_failure(now));
                let _ = saved.save(data_dir);
                updater.set_state(State::Failed { line, offer: None });
                return false;
            }
        };

        let jitter = rand::random::<u64>() % (feed::CHECK_JITTER_MAX_SECS + 1);

        // If the release SemVer is strictly older than running, no need to fetch manifest.
        if release.version < running.version {
            saved.last_check_at = Some(now);
            saved.last_check_ok = true;
            saved.next_check_at = Some(next_check_after_success(now, jitter));
            saved.latest_tag = Some(release.tag);
            saved.latest_build = None;
            saved.latest_url = Some(release.html_url);
            let _ = saved.save(data_dir);
            updater.set_state(State::UpToDate);
            return true;
        }

        // Fetch manifest (<= 16 KB) to learn exact build number and validate structure.
        // Signature verification runs in Update Now (and again in the service), so releases
        // are still surfaced when RELEASE_KEYS is empty or during --bad-signature tests.
        let manifest_bytes = match http::get_bytes(
            &release.manifest_url,
            policy,
            RequestKind::Asset,
            MAX_MANIFEST_BYTES,
            false,
        ) {
            Ok(b) => b,
            Err(HttpError::Status(_)) => {
                saved.last_check_at = Some(now);
                saved.last_check_ok = false;
                saved.next_check_at = Some(next_check_after_failure(now));
                let _ = saved.save(data_dir);
                updater.set_state(State::Failed {
                    line: CHECK_ERR_BAD_ANSWER.to_owned(),
                    offer: None,
                });
                return false;
            }
            Err(_) => {
                saved.last_check_at = Some(now);
                saved.last_check_ok = false;
                saved.next_check_at = Some(next_check_after_failure(now));
                let _ = saved.save(data_dir);
                updater.set_state(State::Failed {
                    line: CHECK_ERR_NO_CONNECTION.to_owned(),
                    offer: None,
                });
                return false;
            }
        };

        let manifest = match Manifest::parse(&manifest_bytes) {
            Ok(m) if m.tag == release.tag => m,
            _ => {
                saved.last_check_at = Some(now);
                saved.last_check_ok = false;
                saved.next_check_at = Some(next_check_after_failure(now));
                let _ = saved.save(data_dir);
                updater.set_state(State::Failed {
                    line: CHECK_ERR_BAD_ANSWER.to_owned(),
                    offer: None,
                });
                return false;
            }
        };

        saved.last_check_at = Some(now);
        saved.last_check_ok = true;
        saved.next_check_at = Some(next_check_after_success(now, jitter));
        saved.latest_tag = Some(release.tag.clone());
        saved.latest_build = Some(manifest.build);
        saved.latest_url = Some(release.html_url.clone());
        let _ = saved.save(data_dir);

        if manifest.release_version().is_newer_than(running) {
            updater.set_state(State::Available(Offer {
                tag: release.tag,
                version: manifest.version,
                build: manifest.build,
                html_url: release.html_url,
                zip_url: release.zip_url,
                manifest_url: release.manifest_url,
                zip_size: manifest.size,
            }));
        } else {
            updater.set_state(State::UpToDate);
        }
        true
    }

    fn run_update(
        updater: &Updater,
        data_dir: &Path,
        offer: Offer,
        running: ReleaseVersion,
        policy: &UrlPolicy,
    ) {
        let fail = |why: &str| {
            updater.set_state(State::Failed {
                line: update_failed_line(why, running, offer.version),
                offer: Some(offer.clone()),
            });
        };

        if trusted_keys().is_empty() {
            fail("this Palmstation has no key to check it with");
            return;
        }

        // 1. Download and cryptographically verify manifest BEFORE downloading the zip.
        updater.set_state(State::Verifying(offer.clone()));
        let manifest_bytes = match http::get_bytes(
            &offer.manifest_url,
            policy,
            RequestKind::Asset,
            MAX_MANIFEST_BYTES,
            false,
        ) {
            Ok(b) => b,
            Err(e) => {
                fail(&e.to_string());
                return;
            }
        };
        let manifest = match Manifest::parse(&manifest_bytes) {
            Ok(m) => m,
            Err(p) => {
                fail(&p.to_string());
                return;
            }
        };
        if let Err(p) = manifest.verify_trusted() {
            fail(&p.to_string());
            return;
        }
        if manifest.tag != offer.tag {
            fail("the manifest does not match the release");
            return;
        }
        if !manifest.release_version().is_newer_than(running) {
            fail("it is not newer than this Palmstation");
            return;
        }

        // 2. Prepare %LOCALAPPDATA%\PalmdeskWindows\update\<build>\
        let download_dir: PathBuf = data_dir.join("update").join(manifest.build.to_string());
        if download_dir.exists() {
            let _ = fs::remove_dir_all(&download_dir);
        }
        if let Err(e) = fs::create_dir_all(&download_dir) {
            fail(&format!("could not create update folder: {e}"));
            return;
        }
        if let Err(e) = fs::write(download_dir.join(MANIFEST_ASSET_NAME), &manifest_bytes) {
            let _ = fs::remove_dir_all(&download_dir);
            fail(&format!("could not save manifest: {e}"));
            return;
        }

        // 3. Download zip with progress and check exact size + sha256.
        let zip_path = download_dir.join(ASSET_NAME);
        let mut last_pct = u64::MAX;
        let downloaded_sha = match http::download_exact_to_file(
            &offer.zip_url,
            policy,
            &zip_path,
            manifest.size,
            |received, total| {
                let pct = if total == 0 {
                    0
                } else {
                    (received.saturating_mul(100) / total).min(100)
                };
                if pct != last_pct {
                    last_pct = pct;
                    updater.set_state(State::Downloading {
                        offer: offer.clone(),
                        received,
                        total,
                    });
                }
            },
        ) {
            Ok(sha) => sha,
            Err(e) => {
                let _ = fs::remove_dir_all(&download_dir);
                fail(&e.to_string());
                return;
            }
        };

        updater.set_state(State::Verifying(offer.clone()));
        if downloaded_sha != manifest.sha256 {
            let _ = fs::remove_dir_all(&download_dir);
            fail("the download did not match the manifest");
            return;
        }

        // 4. Ask the service to stage, re-verify, back up, and launch update-apply.
        updater.set_state(State::Installing(offer.clone()));
        let Some(path_str) = download_dir.to_str().map(str::to_owned) else {
            let _ = fs::remove_dir_all(&download_dir);
            fail("update folder path is not valid Unicode");
            return;
        };
        let rt = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(rt) => rt,
            Err(e) => {
                let _ = fs::remove_dir_all(&download_dir);
                fail(&format!("internal error: {e}"));
                return;
            }
        };
        if let Err(e) = rt.block_on(crate::service::exchange(&Request::Update {
            path: path_str,
        })) {
            let _ = fs::remove_dir_all(&download_dir);
            fail(&format!("{e:#}"));
            return;
        }

        updater.set_state(State::Restarting(offer));
    }

    pub fn start(host: Arc<Host>) -> (Arc<Updater>, std::thread::JoinHandle<()>) {
        let (tx, rx) = mpsc::channel();
        let data_dir = host.identity.lock().unwrap().directory.clone();
        let mut saved = SavedState::load(&data_dir);
        let initial_result = read_apply_result_once(&data_dir, &mut saved);
        // update-apply starts this host, then writes result.json once its health check passes
        // (20 s or more later), so keep looking for a while after startup.
        let mut result_watch_until = initial_result
            .is_none()
            .then(|| Instant::now() + RESULT_WATCH);
        let initial_state = initial_result.unwrap_or_else(|| {
            if saved.last_check_ok {
                State::UpToDate
            } else {
                State::Idle
            }
        });
        let updater = Arc::new(Updater {
            state: Mutex::new(initial_state),
            tx,
        });
        let worker_updater = updater.clone();

        let handle = std::thread::spawn(move || {
            let policy = UrlPolicy::for_compile_env();
            let running = running_release();
            let mut next_auto: Option<Instant> =
                running.map(|_| Instant::now() + initial_wait(now_unix(), &saved));

            while !host.shutdown.load(Ordering::Acquire) {
                if let Some(until) = result_watch_until {
                    if Instant::now() >= until {
                        result_watch_until = None;
                    } else if !worker_updater.state().is_busy()
                        && let Some(state) = read_apply_result_once(&data_dir, &mut saved)
                    {
                        worker_updater.set_state(state);
                        result_watch_until = None;
                    }
                }
                let auto_enabled =
                    running.is_some() && crate::launch::AppSettings::load(&data_dir).check_updates;
                let now_inst = Instant::now();

                if auto_enabled
                    && let Some(due) = next_auto
                    && now_inst >= due
                    && !worker_updater.state().is_busy()
                    && let Some(r) = running
                {
                    let ok = run_check(&worker_updater, &data_dir, &mut saved, r, &policy);
                    let wait = if ok {
                        Duration::from_secs(
                            saved
                                .next_check_at
                                .unwrap_or(now_unix() + feed::CHECK_INTERVAL_SECS)
                                .saturating_sub(now_unix()),
                        )
                    } else {
                        Duration::from_secs(feed::RETRY_INTERVAL_SECS)
                    };
                    next_auto = Some(Instant::now() + wait);
                }

                match rx.recv_timeout(Duration::from_millis(500)) {
                    Ok(Command::CheckNow) => {
                        if let Some(r) = running
                            && !worker_updater.state().is_busy()
                        {
                            let ok = run_check(&worker_updater, &data_dir, &mut saved, r, &policy);
                            let wait = if ok {
                                Duration::from_secs(
                                    saved
                                        .next_check_at
                                        .unwrap_or(now_unix() + feed::CHECK_INTERVAL_SECS)
                                        .saturating_sub(now_unix()),
                                )
                            } else {
                                Duration::from_secs(feed::RETRY_INTERVAL_SECS)
                            };
                            next_auto = Some(Instant::now() + wait);
                        }
                    }
                    Ok(Command::StartUpdate) => {
                        if let Some(r) = running {
                            let cur = worker_updater.state();
                            if !cur.is_busy()
                                && let Some(offer) = cur.offer().cloned()
                            {
                                run_update(&worker_updater, &data_dir, offer, r, &policy);
                            }
                        }
                    }
                    Ok(Command::SettingsChanged) => {
                        // Loop re-reads AppSettings.check_updates on next tick.
                    }
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
        });

        (updater, handle)
    }
}

#[cfg(windows)]
pub use host_worker::{start, Updater};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn state_display_matches_mac_wording() {
        let offer = Offer {
            tag: "v0.2.0".into(),
            version: SemVer { major: 0, minor: 2, patch: 0 },
            build: 12,
            html_url: "https://github.com/jeremiahAI/palmdesk/releases/tag/v0.2.0".into(),
            zip_url: "https://github.com/jeremiahAI/palmdesk/releases/download/v0.2.0/Palmdesk-Windows.zip".into(),
            manifest_url: "https://github.com/jeremiahAI/palmdesk/releases/download/v0.2.0/Palmdesk-Windows.zip.manifest".into(),
            zip_size: 1000,
        };
        assert_eq!(
            State::Idle.status_display(true),
            (
                "This build of Palmstation doesn't check for updates.".into(),
                true
            )
        );
        assert_eq!(
            State::UpToDate.status_display(false),
            ("Palmstation is up to date.".into(), true)
        );
        assert_eq!(
            State::Available(offer.clone()).status_display(false),
            ("Palmstation 0.2.0 is available.".into(), true)
        );
        assert_eq!(
            State::Downloading {
                offer: offer.clone(),
                received: 420,
                total: 1000
            }
            .status_display(false),
            ("Downloading, 42%".into(), true)
        );
        assert_eq!(
            State::Verifying(offer.clone()).status_display(false),
            ("Checking Palmstation 0.2.0\u{2026}".into(), true)
        );
        assert_eq!(
            State::Installing(offer.clone()).status_display(false),
            ("Installing Palmstation 0.2.0\u{2026}".into(), true)
        );
        assert_eq!(
            State::Restarting(offer.clone()).status_display(false),
            ("Restarting Palmstation\u{2026}".into(), true)
        );
        assert_eq!(
            update_failed_line(
                "its signature is not valid",
                ReleaseVersion {
                    version: SemVer {
                        major: 0,
                        minor: 1,
                        patch: 0
                    },
                    build: 1
                },
                SemVer {
                    major: 0,
                    minor: 2,
                    patch: 0
                },
            ),
            "Couldn\u{2019}t update: its signature is not valid. Palmstation 0.1.0 is unchanged."
        );
        assert_eq!(
            update_failed_line(
                "its signature is not valid",
                ReleaseVersion {
                    version: SemVer {
                        major: 0,
                        minor: 1,
                        patch: 0
                    },
                    build: 1
                },
                SemVer {
                    major: 0,
                    minor: 1,
                    patch: 0
                },
            ),
            "Couldn\u{2019}t update: its signature is not valid. Palmstation 0.1.0 (1) is unchanged."
        );
    }
}
