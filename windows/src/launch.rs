//! Sill for Windows as a full app: what a launch does, and the one app setting
//! the host keeps beside its wire settings (`app.json`, never `settings.json`,
//! which devices read). A Start-menu or Explorer launch (no arguments) opens
//! Connect, starting the host first unless one already runs in this session;
//! the login start (`run --login`, the installer's Run value) only hosts, in
//! the tray, unless "Start minimized to tray" is off.
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, PartialEq, Eq)]
pub enum Launch {
    /// Start the host; then open Connect too when `open_connect`.
    Host { open_connect: bool },
    /// A host already runs in this session: bring its Connect window forward.
    FocusConnect,
    /// The login start found a host already running: nothing to do.
    Exit,
    /// Any other command line: the existing commands, unchanged.
    Command,
}

/// `host_running`: another process of this session holds the host mutex.
pub fn decide(args: &[String], host_running: bool, settings: &AppSettings) -> Launch {
    match args {
        [] => {
            if host_running {
                Launch::FocusConnect
            } else {
                Launch::Host { open_connect: true }
            }
        }
        [run, login] if run == "run" && login == "--login" => {
            if host_running {
                Launch::Exit
            } else {
                Launch::Host {
                    open_connect: !settings.start_minimized,
                }
            }
        }
        _ => Launch::Command,
    }
}

/// An app launch (no arguments, or the login start) lets go of the console
/// window Windows made for it, so only the tray and Connect show. A process
/// started from a terminal shares that console (more than one process on it)
/// and keeps it, so its log still prints there.
pub fn frees_console(args: &[String], console_processes: u32) -> bool {
    let app_launch = args.is_empty() || matches!(args, [r, l] if r == "run" && l == "--login");
    app_launch && console_processes == 1
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    /// On by default: the login start shows only the tray icon.
    pub start_minimized: bool,
    /// On by default, like the Mac: devices send files here, and Get Files picks from here.
    pub share_files: bool,
    /// Where files from devices are kept; unset means `Downloads\Sill`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub files_folder: Option<std::path::PathBuf>,
    /// Settings › Screen & Lock.
    pub privacy: crate::privacy::Config,
    /// The quality while every connected device is away from home (the home one is in settings.json).
    pub away_bitrate: u32,
    pub away_capture_scale: f64,
    /// Settings › Privacy & Security and Remote Access (`door::Config`). Unset in a file from before them: the host
    /// sets it once at start (`door_or_migrate`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub door: Option<crate::door::Config>,
    /// Settings › General › Check for updates automatically.
    pub check_updates: bool,
}
impl Default for AppSettings {
    fn default() -> Self {
        Self {
            start_minimized: true,
            share_files: true,
            files_folder: None,
            privacy: crate::privacy::Config::default(),
            away_bitrate: 8_000_000,
            away_capture_scale: 0.75,
            door: None,
            check_updates: true,
        }
    }
}
pub const FILE: &str = "app.json";
impl AppSettings {
    /// Missing or unreadable means the defaults; a bad file is never fatal to a launch.
    pub fn load(directory: &Path) -> Self {
        std::fs::read(directory.join(FILE))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }
    pub fn save(&self, directory: &Path) -> anyhow::Result<()> {
        crate::identity::atomic_write(&directory.join(FILE), &serde_json::to_vec_pretty(self)?)
    }
    /// The door's settings, within bounds.
    pub fn door(&self) -> crate::door::Config {
        self.door.clone().unwrap_or_default().clamped()
    }
    /// The door's settings, set once for a host from before them: one that already had paired devices kept every
    /// device reaching it through Tailscale, so Remote access starts on there; a new host starts as the Mac does.
    pub fn door_or_migrate(&mut self, had_paired_devices: bool) -> (crate::door::Config, bool) {
        let migrated = self.door.is_none();
        if migrated {
            self.door = Some(crate::door::Config { remote_access: had_paired_devices, ..Default::default() });
        }
        (self.door(), migrated)
    }
}

#[cfg(windows)]
mod platform {
    use windows::{
        Win32::{Foundation::*, System::Console::*, System::Threading::CreateMutexW},
        core::w,
    };
    /// Held for the host's life; per session (`Local\`), like the tray.
    pub struct HostMutex(HANDLE);
    impl Drop for HostMutex {
        fn drop(&mut self) {
            unsafe {
                let _ = CloseHandle(self.0);
            }
        }
    }
    /// The mutex, and whether another host of this session already held it.
    pub fn host_mutex() -> anyhow::Result<(HostMutex, bool)> {
        unsafe {
            let handle = CreateMutexW(None, false, w!("Local\\PalmdeskWindows.Host.v1"))?;
            let existed = GetLastError() == ERROR_ALREADY_EXISTS;
            Ok((HostMutex(handle), existed))
        }
    }
    pub fn console_processes() -> u32 {
        let mut list = [0u32; 4];
        unsafe { GetConsoleProcessList(&mut list) }
    }
    /// Also points stdin, stdout and stderr at nothing: their old console handles are dead, and the next file
    /// opened (`host.log`) can get the same handle value, so a stray print would land in the log.
    pub fn free_console() {
        unsafe {
            let _ = FreeConsole();
            for which in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
                let _ = SetStdHandle(which, HANDLE::default());
            }
        }
    }
}
#[cfg(windows)]
pub use platform::*;

#[cfg(test)]
mod tests {
    use super::*;
    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }
    #[test]
    fn start_menu_launch_opens_connect_or_focuses_the_running_one() {
        let s = AppSettings::default();
        assert_eq!(decide(&[], false, &s), Launch::Host { open_connect: true });
        assert_eq!(decide(&[], true, &s), Launch::FocusConnect);
    }
    #[test]
    fn login_start_honours_start_minimized() {
        let login = args(&["run", "--login"]);
        let minimized = AppSettings::default();
        let shown = AppSettings {
            start_minimized: false,
            ..Default::default()
        };
        assert_eq!(
            decide(&login, false, &minimized),
            Launch::Host {
                open_connect: false
            }
        );
        assert_eq!(
            decide(&login, false, &shown),
            Launch::Host { open_connect: true }
        );
        assert_eq!(decide(&login, true, &shown), Launch::Exit);
    }
    #[test]
    fn every_other_command_line_is_unchanged() {
        let s = AppSettings::default();
        for a in [
            args(&["run"]),
            args(&["run", "--no-tray"]),
            args(&["--pair"]),
            args(&["view"]),
            args(&["run", "--login", "--no-tray"]),
            args(&["install"]),
        ] {
            assert_eq!(decide(&a, false, &s), Launch::Command, "{a:?}");
            assert_eq!(decide(&a, true, &s), Launch::Command, "{a:?}");
        }
    }
    #[test]
    fn only_an_app_launch_alone_on_its_console_frees_it() {
        assert!(frees_console(&[], 1));
        assert!(frees_console(&args(&["run", "--login"]), 1));
        assert!(!frees_console(&[], 2)); // from a terminal
        assert!(!frees_console(&args(&["run"]), 1));
        assert!(!frees_console(&args(&["view"]), 1));
    }
    #[test]
    fn settings_default_to_minimized_and_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(AppSettings::load(dir.path()), AppSettings::default());
        assert!(AppSettings::default().start_minimized);
        std::fs::write(dir.path().join(FILE), b"not json").unwrap();
        assert!(AppSettings::load(dir.path()).start_minimized);
        std::fs::write(dir.path().join(FILE), b"{}").unwrap();
        assert!(AppSettings::load(dir.path()).start_minimized);
        let off = AppSettings {
            start_minimized: false,
            ..Default::default()
        };
        off.save(dir.path()).unwrap();
        assert_eq!(AppSettings::load(dir.path()), off);
        assert_eq!(
            std::fs::read_to_string(dir.path().join(FILE))
                .unwrap()
                .contains("\"startMinimized\": false"),
            true
        );
    }
    #[test]
    fn the_door_starts_as_the_mac_except_remote_access_for_a_host_with_devices() {
        let mut fresh = AppSettings::default();
        let (door, migrated) = fresh.door_or_migrate(false);
        assert!(migrated && !door.remote_access && door.require_pairing && door.remote_port == 7455);
        let mut old: AppSettings = serde_json::from_str(r#"{"startMinimized":true}"#).unwrap();
        let (door, migrated) = old.door_or_migrate(true);
        assert!(migrated && door.remote_access && !door.internet_access);
        let saved: AppSettings = serde_json::from_str(&serde_json::to_string(&old).unwrap()).unwrap();
        let mut saved = saved;
        assert_eq!(saved.door_or_migrate(false), (door, false), "set once, then kept");
    }
}
