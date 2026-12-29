//! A Mac's password remembered on this PC (Remember on this PC in the Password dialog), one file
//! per host under `passwords/`, sealed with DPAPI for this Windows user (`identity::write_secret`).
//! Reading one back is gated by `verify_user`: Windows Hello, or this PC's sign-in.
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use zeroize::{Zeroize, Zeroizing};

fn path(directory: &Path, host: &str) -> PathBuf {
    let name: String = Sha256::digest(host.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    directory.join("passwords").join(format!("{name}.bin"))
}
pub fn remembered(directory: &Path, host: &str) -> bool {
    path(directory, host).exists()
}
pub fn stage(password: &str) -> Result<Vec<u8>> {
    crate::identity::seal(password.as_bytes())
}
pub fn commit(directory: &Path, host: &str, sealed: &[u8]) -> Result<()> {
    let path = path(directory, host);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    crate::identity::atomic_write(&path, sealed)
}
#[cfg(test)]
pub fn remember(directory: &Path, host: &str, password: &str) -> Result<()> {
    commit(directory, host, &stage(password)?)
}
pub fn recall(directory: &Path, host: &str) -> Result<Option<Zeroizing<String>>> {
    let path = path(directory, host);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = crate::identity::read_secret(&path)?;
    match String::from_utf8(bytes) {
        Ok(text) => Ok(Some(Zeroizing::new(text))),
        Err(e) => {
            e.into_bytes().zeroize();
            anyhow::bail!("the remembered password is damaged")
        }
    }
}
pub fn forget(directory: &Path, host: &str) -> Result<()> {
    match std::fs::remove_file(path(directory, host)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Asks this PC's user to prove it is them before a remembered password leaves its file: Windows
/// Hello when it is set up, otherwise the Windows sign-in. Blocks until they answer.
#[cfg(windows)]
pub fn verify_user(owner: isize, message: &str) -> Result<bool> {
    use windows::{
        Security::Credentials::UI::*,
        Win32::{Foundation::HWND, System::WinRT::IUserConsentVerifierInterop},
        core::{HSTRING, factory},
    };
    use windows_future::IAsyncOperation;
    let text = HSTRING::from(message);
    let hello = move || -> windows::core::Result<Option<bool>> {
        if UserConsentVerifier::CheckAvailabilityAsync()?.join()?
            != UserConsentVerifierAvailability::Available
        {
            return Ok(None);
        }
        let interop = factory::<UserConsentVerifier, IUserConsentVerifierInterop>()?;
        let answer: IAsyncOperation<UserConsentVerificationResult> =
            unsafe { interop.RequestVerificationForWindowAsync(HWND(owner as *mut _), &text)? };
        Ok(Some(
            answer.join()? == UserConsentVerificationResult::Verified,
        ))
    };
    // WinRT wants its own apartment: off the UI thread.
    match std::thread::spawn(move || hello().ok().flatten()).join() {
        Ok(Some(verified)) => Ok(verified),
        _ => sign_in(owner, message),
    }
}
/// The fallback: Windows' own credential prompt for this user, checked with LogonUser.
#[cfg(windows)]
fn sign_in(owner: isize, message: &str) -> Result<bool> {
    use windows::{
        Win32::{
            Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, HWND},
            Security::{
                Credentials::*, LOGON32_LOGON_INTERACTIVE, LOGON32_PROVIDER_DEFAULT, LogonUserW,
            },
            System::Com::CoTaskMemFree,
        },
        core::{BOOL, HSTRING, PCWSTR, PWSTR},
    };
    let caption = HSTRING::from("Palmstation");
    let message = HSTRING::from(message);
    let info = CREDUI_INFOW {
        cbSize: std::mem::size_of::<CREDUI_INFOW>() as u32,
        hwndParent: HWND(owner as *mut _),
        pszMessageText: PCWSTR(message.as_ptr()),
        pszCaptionText: PCWSTR(caption.as_ptr()),
        ..Default::default()
    };
    let mut package = 0u32;
    let mut out = std::ptr::null_mut();
    let mut out_len = 0u32;
    let mut save = BOOL(0);
    let status = unsafe {
        CredUIPromptForWindowsCredentialsW(
            Some(&info),
            0,
            &mut package,
            None,
            0,
            &mut out,
            &mut out_len,
            Some(&mut save),
            CREDUIWIN_ENUMERATE_CURRENT_USER,
        )
    };
    if status != ERROR_SUCCESS.0 {
        return Ok(false);
    }
    let mut user = [0u16; 514];
    let mut domain = [0u16; 338];
    let mut password = Zeroizing::new([0u16; 514]);
    let (mut user_len, mut domain_len, mut password_len) = (
        user.len() as u32,
        domain.len() as u32,
        password.len() as u32,
    );
    let unpacked = unsafe {
        let r = CredUnPackAuthenticationBufferW(
            CRED_PACK_FLAGS(0),
            out,
            out_len,
            Some(PWSTR(user.as_mut_ptr())),
            &mut user_len,
            Some(PWSTR(domain.as_mut_ptr())),
            Some(&mut domain_len),
            Some(PWSTR(password.as_mut_ptr())),
            &mut password_len,
        );
        std::slice::from_raw_parts_mut(out as *mut u8, out_len as usize).zeroize();
        CoTaskMemFree(Some(out));
        r
    };
    if unpacked.is_err() {
        return Ok(false);
    }
    let mut token = HANDLE::default();
    let verified = unsafe {
        LogonUserW(
            PCWSTR(user.as_ptr()),
            if domain[0] == 0 {
                PCWSTR::null()
            } else {
                PCWSTR(domain.as_ptr())
            },
            PCWSTR(password.as_ptr()),
            LOGON32_LOGON_INTERACTIVE,
            LOGON32_PROVIDER_DEFAULT,
            &mut token,
        )
    }
    .is_ok();
    if verified {
        unsafe {
            let _ = CloseHandle(token);
        }
    }
    Ok(verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn remembers_per_host_and_forgets() {
        let dir = tempfile::tempdir().unwrap();
        assert!(recall(dir.path(), "host-a").unwrap().is_none());
        remember(dir.path(), "host-a", "correct horse").unwrap();
        assert!(remembered(dir.path(), "host-a"));
        assert!(!remembered(dir.path(), "host-b"));
        assert_eq!(
            recall(dir.path(), "host-a").unwrap().unwrap().as_str(),
            "correct horse"
        );
        forget(dir.path(), "host-a").unwrap();
        forget(dir.path(), "host-a").unwrap();
        assert!(!remembered(dir.path(), "host-a"));
    }
}
