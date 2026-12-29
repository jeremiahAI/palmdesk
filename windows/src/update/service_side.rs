//! Privileged (LocalSystem service) staging, re-verification, backup, and update-apply launch.
use crate::update::{
    archive,
    manifest::{
        ASSET_NAME, MANIFEST_ASSET_NAME, MAX_ARCHIVE_BYTES, MAX_MANIFEST_BYTES, Manifest,
        REQUIRED_EXE, hex_encode, running_release,
    },
};
use crate::vdd::{self, wide};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    os::windows::io::FromRawHandle,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
use windows::{
    Win32::{
        Foundation::*,
        Storage::FileSystem::*,
        System::{JobObjects::IsProcessInJob, Threading::*},
    },
    core::{BOOL, PCWSTR, PWSTR},
};

static IN_PROGRESS: AtomicBool = AtomicBool::new(false);

struct BusyGuard;
impl Drop for BusyGuard {
    fn drop(&mut self) {
        IN_PROGRESS.store(false, Ordering::Release);
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PendingUpdate {
    pub from: String,
    pub to: String,
}

pub fn update_dir() -> Result<PathBuf> {
    Ok(crate::install::root()?.join("update"))
}

fn check_no_reparse_ancestors(path: &Path) -> Result<()> {
    for ancestor in path.ancestors() {
        // Stop at root (e.g. `C:\`) which may be a volume mount point.
        if ancestor.parent().is_none() {
            break;
        }
        let attrs = unsafe { GetFileAttributesW(PCWSTR(wide(ancestor).as_ptr())) };
        ensure!(
            attrs != INVALID_FILE_ATTRIBUTES && attrs & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "refusing reparse point in update source path"
        );
    }
    Ok(())
}

/// Open a regular file for reading while refusing reparse points (symlinks/junctions) atomically.
fn open_regular_no_reparse(path: &Path) -> Result<File> {
    unsafe {
        let handle = CreateFileW(
            PCWSTR(wide(path).as_ptr()),
            FILE_READ_DATA.0,
            FILE_SHARE_READ,
            None,
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
        .with_context(|| format!("could not open {}", path.display()))?;
        let guard = crate::secure::Handle(handle);
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        GetFileInformationByHandle(guard.0, &mut info)?;
        ensure!(
            info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "refusing reparse point source file"
        );
        ensure!(
            info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY.0 == 0,
            "expected a regular source file"
        );
        let raw = guard.0.0;
        std::mem::forget(guard);
        Ok(File::from_raw_handle(raw))
    }
}

/// Open an exclusive lock file (refusing reparse points). Fails immediately if locked.
pub(crate) fn acquire_lock(path: &Path) -> Result<crate::secure::Handle> {
    unsafe {
        let handle = CreateFileW(
            PCWSTR(wide(path).as_ptr()),
            FILE_READ_DATA.0 | FILE_WRITE_DATA.0,
            FILE_SHARE_MODE(0),
            None,
            OPEN_ALWAYS,
            FILE_FLAG_OPEN_REPARSE_POINT,
            None,
        )
        .map_err(|e| {
            if e.code() == ERROR_SHARING_VIOLATION.to_hresult() {
                anyhow::anyhow!("an update is already in progress")
            } else {
                anyhow::Error::from(e).context("acquire update lock")
            }
        })?;
        let guard = crate::secure::Handle(handle);
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        GetFileInformationByHandle(guard.0, &mut info)?;
        ensure!(
            info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT.0 | FILE_ATTRIBUTE_DIRECTORY.0)
                == 0,
            "refusing unsafe update lock file"
        );
        Ok(guard)
    }
}

/// Remove a directory tree safely without following reparse points.
pub(crate) fn remove_dir_safe(dir: &Path) -> Result<()> {
    let meta = match fs::symlink_metadata(dir) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e.into()),
    };
    use std::os::windows::fs::MetadataExt;
    ensure!(
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
        "refusing reparse point {}",
        dir.display()
    );
    ensure!(meta.is_dir(), "expected directory {}", dir.display());
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let m = fs::symlink_metadata(&path)?;
        ensure!(
            m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0,
            "refusing reparse point {}",
            path.display()
        );
        if m.is_dir() {
            remove_dir_safe(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
    }
    fs::remove_dir(dir)?;
    Ok(())
}

fn fresh_secured_dir(dir: &Path) -> Result<()> {
    remove_dir_safe(dir)?;
    fs::create_dir(dir)?;
    vdd::secure_directory(dir)?;
    Ok(())
}

fn copy_capped_secured(src_path: &Path, dst_path: &Path, max_bytes: u64) -> Result<(u64, String)> {
    let mut src = open_regular_no_reparse(src_path)?;
    let mut dst = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dst_path)?;
    let mut hasher = Sha256::new();
    let mut total: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = src.read(&mut buf)?;
        if n == 0 {
            break;
        }
        total = total.saturating_add(n as u64);
        ensure!(total <= max_bytes, "update file exceeds size limit");
        dst.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
    }
    ensure!(total > 0, "update file is empty");
    dst.sync_all()?;
    drop(dst);
    vdd::secure_file(dst_path)?;
    Ok((total, hex_encode(&hasher.finalize())))
}

fn backup_installed_payload(root: &Path, previous: &Path) -> Result<()> {
    fresh_secured_dir(previous)?;
    let mut names = sill_viewer::runtime::FILES.to_vec();
    names.push(REQUIRED_EXE);
    for name in names {
        let src = root.join(name);
        let dst = previous.join(name);
        let (size, src_sha) = copy_capped_secured(&src, &dst, MAX_ARCHIVE_BYTES)
            .with_context(|| format!("backup {name}"))?;
        // Verify written backup hash after copy.
        let mut verify_file = open_regular_no_reparse(&dst)?;
        let (verify_size, verify_sha) = archive::hash_file(&mut verify_file)?;
        ensure!(
            verify_size == size && verify_sha == src_sha,
            "backup hash verification failed for {name}"
        );
    }
    Ok(())
}

fn spawn_apply(staged: &Path) -> Result<()> {
    let exe = staged.join(REQUIRED_EXE);
    let exe_w = wide(&exe);
    let mut cmd_w = wide(format!("\"{}\" update-apply", exe.display()));
    let dir_w = wide(staged);
    let startup = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };

    unsafe {
        let mut in_job = BOOL(0);
        let job_query_ok = IsProcessInJob(GetCurrentProcess(), None, &mut in_job).is_ok();
        let base_flags = DETACHED_PROCESS | CREATE_NO_WINDOW;
        let mut pi = PROCESS_INFORMATION::default();
        let res = CreateProcessW(
            PCWSTR(exe_w.as_ptr()),
            Some(PWSTR(cmd_w.as_mut_ptr())),
            None,
            None,
            false,
            base_flags | CREATE_BREAKAWAY_FROM_JOB,
            None,
            PCWSTR(dir_w.as_ptr()),
            &startup,
            &mut pi,
        );
        if let Err(first_err) = res {
            // Fall back without breakaway ONLY when the service is verified not to be in a job.
            if job_query_ok && !in_job.as_bool() {
                CreateProcessW(
                    PCWSTR(exe_w.as_ptr()),
                    Some(PWSTR(cmd_w.as_mut_ptr())),
                    None,
                    None,
                    false,
                    base_flags,
                    None,
                    PCWSTR(dir_w.as_ptr()),
                    &startup,
                    &mut pi,
                )
                .context("start update-apply")?;
            } else {
                return Err(first_err).context("start update-apply with job breakaway");
            }
        }
        let _ = CloseHandle(pi.hThread);
        let _ = CloseHandle(pi.hProcess);
    }
    Ok(())
}

/// Handle `Request::Update { path }` inside the LocalSystem service.
pub fn handle(source_path: &str) -> Result<()> {
    ensure!(
        crate::service::valid_update_path(source_path),
        "invalid update folder path"
    );
    if IN_PROGRESS
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .is_err()
    {
        bail!("an update is already in progress");
    }
    let _busy = BusyGuard;

    let running = running_release()
        .ok_or_else(|| anyhow::anyhow!("this build of Palmstation does not install updates"))?;

    let root = crate::install::root()?;
    vdd::secure_directory(&root)?;
    let upd = update_dir()?;
    vdd::secure_directory(&upd)?;

    // Exclusive staging lock + verify no update-apply is currently running.
    let _stage_lock = acquire_lock(&upd.join("stage.lock"))?;
    {
        let _apply_check = acquire_lock(&upd.join("apply.lock"))?;
    }

    let source_dir = Path::new(source_path);
    check_no_reparse_ancestors(source_dir)?;

    let incoming = upd.join("incoming");
    fresh_secured_dir(&incoming)?;

    let incoming_manifest = incoming.join(MANIFEST_ASSET_NAME);
    let incoming_zip = incoming.join(ASSET_NAME);

    copy_capped_secured(
        &source_dir.join(MANIFEST_ASSET_NAME),
        &incoming_manifest,
        MAX_MANIFEST_BYTES as u64,
    )
    .context("copy manifest into service staging")?;

    let (zip_size, zip_sha256) = copy_capped_secured(
        &source_dir.join(ASSET_NAME),
        &incoming_zip,
        MAX_ARCHIVE_BYTES,
    )
    .context("copy archive into service staging")?;

    // Re-verify manifest and archive inside the service against compiled-in trusted keys.
    let manifest_bytes = fs::read(&incoming_manifest)?;
    let manifest = Manifest::parse(&manifest_bytes).map_err(|p| anyhow::anyhow!("{p}"))?;
    manifest
        .verify_trusted()
        .map_err(|p| anyhow::anyhow!("{p}"))?;

    ensure!(
        manifest.release_version().is_newer_than(running),
        "it is not newer than this Palmstation"
    );
    ensure!(
        zip_size == manifest.size && zip_sha256 == manifest.sha256,
        "the download did not match the manifest"
    );

    // Extract into fresh secured update\staged, verifying every file.
    let staged = upd.join("staged");
    fresh_secured_dir(&staged)?;
    archive::extract_and_verify(&incoming_zip, &manifest, &staged)
        .context("extract and verify update archive")?;

    sill_viewer::runtime::validate(&staged)?;
    ensure!(
        sill_viewer::runtime::regular_nonempty(&staged.join(REQUIRED_EXE)),
        "extracted update is missing sill-windows.exe"
    );
    for entry in &manifest.files {
        vdd::secure_file(&staged.join(&entry.name))?;
    }

    // Back up the currently installed payload into update\previous and verify hashes.
    let previous = upd.join("previous");
    backup_installed_payload(&root, &previous)?;

    // Record from/to metadata for update-apply's result.json.
    let pending = PendingUpdate {
        from: running.to_string(),
        to: manifest.release_version().to_string(),
    };
    let pending_path = upd.join("pending.json");
    if pending_path.exists() {
        fs::remove_file(&pending_path)?;
    }
    let mut pf = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&pending_path)?;
    pf.write_all(&serde_json::to_vec(&pending)?)?;
    pf.sync_all()?;
    drop(pf);
    vdd::secure_file(&pending_path)?;

    // Launch staged update-apply as SYSTEM, session 0, detached.
    spawn_apply(&staged)?;
    Ok(())
}
