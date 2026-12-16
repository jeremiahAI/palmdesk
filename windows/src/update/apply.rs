//! Hidden `update-apply` subcommand: installs from `update\staged`, starts the host in
//! the active console session, proves health, or rolls back to `update\previous`.
use crate::install;
use crate::service::Request;
use crate::update::{
    feed::{ApplyResult, format_unix_rfc3339, now_unix},
    manifest::{REQUIRED_EXE, running_label},
    service_side::{PendingUpdate, acquire_lock, remove_dir_safe, update_dir},
};
use crate::vdd::{self, wide};
use anyhow::{Context, Result, bail, ensure};
use std::{
    fs::{self, File, OpenOptions},
    io::Write,
    net::{SocketAddr, TcpStream},
    path::Path,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::*,
        Security::*,
        Storage::FileSystem::*,
        System::{
            Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock},
            RemoteDesktop::{WTSGetActiveConsoleSessionId, WTSQueryUserToken},
            Services::*,
            Threading::*,
        },
    },
    core::{PCWSTR, PWSTR, w},
};

struct ApplyLog {
    file: File,
}

impl ApplyLog {
    fn open(path: &Path) -> Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(path)?;
        vdd::secure_file(path)?;
        Ok(Self { file })
    }

    fn line(&mut self, msg: &str) {
        let ts = format_unix_rfc3339(now_unix()).unwrap_or_else(|_| now_unix().to_string());
        let _ = writeln!(self.file, "[{ts}] {msg}");
        let _ = self.file.flush();
    }
}

struct EnvBlock(*mut core::ffi::c_void);
impl Drop for EnvBlock {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = DestroyEnvironmentBlock(self.0.cast_const());
            }
        }
    }
}

struct Sc(SC_HANDLE);
impl Drop for Sc {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseServiceHandle(self.0);
        }
    }
}

fn token_user(token: HANDLE) -> Result<Vec<usize>> {
    unsafe {
        let mut n = 0;
        let _ = GetTokenInformation(token, TokenUser, None, 0, &mut n);
        ensure!(n > 0 && n < 65536, "token user size");
        let mut b = vec![0usize; (n as usize).div_ceil(size_of::<usize>())];
        GetTokenInformation(token, TokenUser, Some(b.as_mut_ptr().cast()), n, &mut n)?;
        Ok(b)
    }
}

fn require_system() -> Result<()> {
    unsafe {
        let mut t = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t)?;
        let t = crate::secure::Handle(t);
        let user = token_user(t.0)?;
        let user = &*(user.as_ptr().cast::<TOKEN_USER>());
        ensure!(
            IsWellKnownSid(user.User.Sid, WinLocalSystemSid).as_bool(),
            "update-apply requires LocalSystem"
        );
    }
    Ok(())
}

fn enable_privilege(token: HANDLE, name: PCWSTR) -> Result<()> {
    unsafe {
        let mut luid = LUID::default();
        LookupPrivilegeValueW(None, name, &mut luid)?;
        let p = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        SetLastError(ERROR_SUCCESS);
        AdjustTokenPrivileges(token, false, Some(&p), 0, None, None)?;
        ensure!(
            GetLastError() != ERROR_NOT_ALL_ASSIGNED,
            "missing privilege for update-apply"
        );
    }
    Ok(())
}

fn require_staged_exe(expected: &Path) -> Result<()> {
    let exe = std::env::current_exe()?;
    // Refuse reparse points on the executable and its staged parent.
    for p in [exe.as_path(), expected, expected.parent().context("staged parent")?] {
        let attrs = unsafe { GetFileAttributesW(PCWSTR(wide(p).as_ptr())) };
        ensure!(
            attrs != INVALID_FILE_ATTRIBUTES && attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "refusing reparse point on update-apply path"
        );
    }
    ensure!(
        install::same_path(&exe, expected),
        "update-apply must run from {}",
        expected.display()
    );
    Ok(())
}

/// Start `<root>\sill-windows.exe run --login` in the active console session as the
/// logged-in console user (unelevated). Returns `Ok(None)` if no user is signed in.
fn start_console_host(root: &Path, log: &mut ApplyLog) -> Result<Option<crate::secure::Handle>> {
    unsafe {
        let mut own = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES,
            &mut own,
        )?;
        let own = crate::secure::Handle(own);
        for priv_name in [
            SE_TCB_NAME,
            SE_ASSIGNPRIMARYTOKEN_NAME,
            SE_INCREASE_QUOTA_NAME,
        ] {
            enable_privilege(own.0, priv_name)?;
        }

        let session = WTSGetActiveConsoleSessionId();
        if session == 0 || session == u32::MAX {
            log.line("No active console session; skipping host start (Run key will start at sign-in).");
            return Ok(None);
        }

        let mut user_token = HANDLE::default();
        if let Err(e) = WTSQueryUserToken(session, &mut user_token) {
            if e.code() == ERROR_NO_TOKEN.to_hresult()
                || e.code() == ERROR_NOT_LOGGED_ON.to_hresult()
                || e.code() == ERROR_FILE_NOT_FOUND.to_hresult()
            {
                log.line("No user signed in on console; skipping host start.");
                return Ok(None);
            }
            return Err(e).context("WTSQueryUserToken");
        }
        let user_token = crate::secure::Handle(user_token);

        let mut primary = HANDLE::default();
        DuplicateTokenEx(
            user_token.0,
            TOKEN_ALL_ACCESS,
            None,
            SecurityIdentification,
            TokenPrimary,
            &mut primary,
        )?;
        let primary = crate::secure::Handle(primary);

        let mut env_ptr = std::ptr::null_mut();
        CreateEnvironmentBlock(&mut env_ptr, Some(primary.0), false)
            .context("CreateEnvironmentBlock")?;
        let env = EnvBlock(env_ptr);

        let exe = root.join(REQUIRED_EXE);
        let exe_w = wide(&exe);
        let mut cmd_w = wide(format!("\"{}\" run --login", exe.display()));
        let mut desktop_w = wide(r"winsta0\default");
        let dir_w = wide(root);

        let startup = STARTUPINFOW {
            cb: size_of::<STARTUPINFOW>() as u32,
            lpDesktop: PWSTR(desktop_w.as_mut_ptr()),
            ..Default::default()
        };
        let mut pi = PROCESS_INFORMATION::default();
        CreateProcessAsUserW(
            Some(primary.0),
            PCWSTR(exe_w.as_ptr()),
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            false,
            CREATE_UNICODE_ENVIRONMENT,
            Some(env.0.cast_const()),
            PCWSTR(dir_w.as_ptr()),
            &startup,
            &mut pi,
        )
        .context("CreateProcessAsUserW for console host")?;
        let _ = CloseHandle(pi.hThread);
        log.line(&format!(
            "Started console host in session {session} (pid {}).",
            pi.dwProcessId
        ));
        Ok(Some(crate::secure::Handle(pi.hProcess)))
    }
}

fn service_is_running() -> bool {
    unsafe {
        let Ok(mgr) = OpenSCManagerW(PCWSTR::null(), PCWSTR::null(), SC_MANAGER_CONNECT) else {
            return false;
        };
        let mgr = Sc(mgr);
        let Ok(svc) = OpenServiceW(mgr.0, w!("PalmdeskWindowsService"), SERVICE_QUERY_STATUS) else {
            return false;
        };
        let svc = Sc(svc);
        let mut status = SERVICE_STATUS::default();
        QueryServiceStatus(svc.0, &mut status).is_ok()
            && status.dwCurrentState == SERVICE_RUNNING
    }
}

fn handle_alive(proc: &crate::secure::Handle) -> bool {
    unsafe { WaitForSingleObject(proc.0, 0) == WAIT_TIMEOUT }
}

fn tcp_accepts(port: u16) -> bool {
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    TcpStream::connect_timeout(&addr, Duration::from_secs(2)).is_ok()
}

fn prove_health(
    host_proc: Option<&crate::secure::Handle>,
    host_started: Instant,
    ports: &[u16],
    log: &mut ApplyLog,
) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(60);
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("health check runtime")?;

    // 1. Service RUNNING + answers Request::Version on the pipe.
    loop {
        if service_is_running()
            && rt
                .block_on(crate::service::exchange(&Request::Version))
                .is_ok_and(|r| r.ok && r.version == 1)
        {
            log.line("Service is RUNNING and answered Request::Version.");
            break;
        }
        ensure!(
            Instant::now() < deadline,
            "service did not answer Request::Version within 60 seconds"
        );
        std::thread::sleep(Duration::from_millis(250));
    }

    // 2. If a console host was started, prove it stays alive for 20 s and listens on TCP.
    if let Some(proc) = host_proc {
        let soak_until = host_started + Duration::from_secs(20);
        while Instant::now() < soak_until {
            ensure!(handle_alive(proc), "new host exited within 20 seconds");
            ensure!(
                Instant::now() < deadline,
                "timed out waiting for host health"
            );
            std::thread::sleep(Duration::from_millis(250));
        }
        ensure!(handle_alive(proc), "new host exited after 20 seconds");

        loop {
            ensure!(handle_alive(proc), "new host exited before accepting TCP");
            if ports.iter().copied().any(tcp_accepts) {
                log.line("Host stayed alive past 20 s and accepted a local TCP connection.");
                break;
            }
            ensure!(
                Instant::now() < deadline,
                "new host did not accept TCP on 127.0.0.1 within 60 seconds"
            );
            std::thread::sleep(Duration::from_millis(250));
        }
    }

    Ok(())
}

fn write_result_atomic(upd: &Path, result: &ApplyResult) -> Result<()> {
    let tmp = upd.join("result.json.new");
    let dst = upd.join("result.json");
    if tmp.exists() {
        let _ = fs::remove_file(&tmp);
    }
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&tmp)?;
    f.write_all(&serde_json::to_vec_pretty(result)?)?;
    f.sync_all()?;
    drop(f);
    // Readable by Builtin Users (BU: FRFX), writable only by SYSTEM/Administrators.
    vdd::secure_file(&tmp)?;
    unsafe {
        MoveFileExW(
            PCWSTR(wide(&tmp).as_ptr()),
            PCWSTR(wide(&dst).as_ptr()),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        )?;
    }
    Ok(())
}

fn cleanup_after_success(upd: &Path, staged: &Path, log: &mut ApplyLog) {
    let incoming = upd.join("incoming");
    if let Err(e) = remove_dir_safe(&incoming) {
        log.line(&format!("Warning: cleanup incoming: {e:#}"));
    }
    let _ = fs::remove_file(upd.join("pending.json"));

    // Remove every unlocked file in `staged`. This binary itself (`staged\sill-windows.exe`)
    // is running, so schedule it and the `staged` folder for deletion at next reboot if locked.
    if let Ok(entries) = fs::read_dir(staged) {
        for entry in entries.flatten() {
            let path = entry.path();
            if fs::remove_file(&path).is_err() {
                unsafe {
                    let _ = MoveFileExW(
                        PCWSTR(wide(&path).as_ptr()),
                        PCWSTR::null(),
                        MOVEFILE_DELAY_UNTIL_REBOOT,
                    );
                }
            }
        }
    }
    if fs::remove_dir(staged).is_err() {
        unsafe {
            let _ = MoveFileExW(
                PCWSTR(wide(staged).as_ptr()),
                PCWSTR::null(),
                MOVEFILE_DELAY_UNTIL_REBOOT,
            );
        }
    }
}

fn panic_text(panic: &Box<dyn std::any::Any + Send>) -> String {
    panic
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| panic.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "unknown panic".to_owned())
}

/// Runs on a plain thread (see main.rs): the health check builds its own tokio runtime,
/// which panics inside the async main's runtime.
pub fn run() -> Result<()> {
    require_system()?;
    let root = install::root()?;
    let upd = update_dir()?;
    let staged = upd.join("staged");
    let previous = upd.join("previous");
    require_staged_exe(&staged.join(REQUIRED_EXE))?;

    let _lock = acquire_lock(&upd.join("apply.lock"))?;
    let mut log = ApplyLog::open(&upd.join("apply.log"))?;
    log.line("update-apply started.");

    let pending: PendingUpdate = fs::read(upd.join("pending.json"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| PendingUpdate {
            from: "unknown".into(),
            to: running_label(),
        });
    log.line(&format!("Applying update {} -> {}", pending.from, pending.to));

    let existing_port = install::firewall_port();
    let saved_port = install::saved_port();
    let mut probe_ports = Vec::new();
    if let Some(p) = existing_port {
        probe_ports.push(p);
    }
    if !probe_ports.contains(&saved_port) {
        probe_ports.push(saved_port);
    }

    let mut host_proc: Option<crate::secure::Handle> = None;
    // A panic here must still roll back: the old payload is already overwritten.
    let apply_result: Result<()> = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        log.line("Step 1: running install plan from update\\staged.");
        install::execute_from(false, false, &staged, existing_port, |line| log.line(line))?;

        log.line("Step 2: starting console host.");
        let started_at = Instant::now();
        host_proc = start_console_host(&root, &mut log)?;

        log.line("Step 3: proving service and host health.");
        prove_health(host_proc.as_ref(), started_at, &probe_ports, &mut log)?;
        Ok(())
    }))
    .unwrap_or_else(|panic| Err(anyhow::anyhow!("update-apply panicked: {}", panic_text(&panic))));

    let (outcome, why) = match apply_result {
        Ok(()) => {
            log.line("Update succeeded.");
            ("installed".to_owned(), String::new())
        }
        Err(err) => {
            let reason = format!("{err:#}");
            log.line(&format!("Update failed: {reason}. Starting rollback."));
            // Stop the failing new host process if it is still lingering, so rollback isn't blocked.
            if let Some(proc) = host_proc.take()
                && handle_alive(&proc)
            {
                unsafe {
                    let _ = TerminateProcess(proc.0, 1);
                    let _ = WaitForSingleObject(proc.0, 5000);
                }
            }
            let rollback: Result<()> = (|| {
                install::execute_from(
                    false,
                    false,
                    &previous,
                    existing_port,
                    |line| log.line(&format!("[rollback] {line}")),
                )?;
                let _ = start_console_host(&root, &mut log)?;
                Ok(())
            })();
            match rollback {
                Ok(()) => {
                    log.line("Rollback succeeded.");
                    ("rolled_back".to_owned(), reason)
                }
                Err(rb_err) => {
                    let combined = format!("{reason}; rollback failed: {rb_err:#}");
                    log.line(&format!("Rollback failed: {rb_err:#}"));
                    ("failed".to_owned(), combined)
                }
            }
        }
    };

    let result = ApplyResult {
        from: pending.from,
        to: pending.to,
        outcome: outcome.clone(),
        why,
        at: now_unix(),
        token: format!("{:032x}", rand::random::<u128>()),
    };
    if let Err(e) = write_result_atomic(&upd, &result) {
        log.line(&format!("Failed to write result.json: {e:#}"));
        bail!(e);
    }
    if outcome == "installed" {
        cleanup_after_success(&upd, &staged, &mut log);
    }
    log.line(&format!("update-apply finished (outcome={outcome})."));
    Ok(())
}
