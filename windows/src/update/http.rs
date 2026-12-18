//! WinHTTP client for update feed checks and verified downloads.
use crate::update::feed::{MAX_REDIRECTS, ParsedUrl, RequestKind, UrlPolicy};
use crate::update::manifest::hex_encode;
use crate::vdd::wide;
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    fs::{File, OpenOptions},
    io::Write,
    path::Path,
};
use windows::{
    Win32::{Foundation::GetLastError, Networking::WinHttp::*},
    core::{PCWSTR, w},
};

const TIMEOUT_MS: i32 = 30_000;

#[derive(Debug)]
pub enum HttpError {
    Connection(String),
    Status(u16),
    TooLarge,
    SizeMismatch,
    DisallowedUrl(String),
    Io(std::io::Error),
}

impl std::fmt::Display for HttpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connection(_) => f.write_str("no connection"),
            Self::Status(code) => write!(f, "HTTP {code}"),
            Self::TooLarge => f.write_str("the download was larger than allowed"),
            Self::SizeMismatch => f.write_str("the download size did not match the manifest"),
            Self::DisallowedUrl(why) => f.write_str(why),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for HttpError {}

impl From<std::io::Error> for HttpError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

struct WinHttpHandle(*mut c_void);
impl Drop for WinHttpHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                let _ = WinHttpCloseHandle(self.0);
            }
        }
    }
}

fn last_err(context: &str) -> HttpError {
    let code = unsafe { GetLastError().0 };
    HttpError::Connection(format!("{context} (WinHTTP error {code})"))
}

fn map_win_err(context: &str, e: windows::core::Error) -> HttpError {
    HttpError::Connection(format!("{context}: {e}"))
}

fn open_session() -> Result<WinHttpHandle, HttpError> {
    let agent = wide(format!("Palmdesk-Windows/{}", env!("CARGO_PKG_VERSION")));
    unsafe {
        let mut h = WinHttpOpen(
            PCWSTR(agent.as_ptr()),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        );
        if h.is_null() {
            h = WinHttpOpen(
                PCWSTR(agent.as_ptr()),
                WINHTTP_ACCESS_TYPE_DEFAULT_PROXY,
                PCWSTR::null(),
                PCWSTR::null(),
                0,
            );
        }
        if h.is_null() {
            return Err(last_err("WinHttpOpen"));
        }
        let session = WinHttpHandle(h);
        WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)
            .map_err(|e| map_win_err("WinHttpSetTimeouts", e))?;
        Ok(session)
    }
}

fn query_status(request: *mut c_void) -> Result<u16, HttpError> {
    let mut status: u32 = 0;
    let mut len = size_of::<u32>() as u32;
    let mut index = 0u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&mut status as *mut u32).cast()),
            &mut len,
            &mut index,
        )
        .map_err(|e| map_win_err("WinHttpQueryHeaders(status)", e))?;
    }
    Ok(status as u16)
}

fn query_location(request: *mut c_void) -> Result<String, HttpError> {
    let mut buf = [0u16; 2048];
    let mut len = (buf.len() * 2) as u32;
    let mut index = 0u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            Some(buf.as_mut_ptr().cast()),
            &mut len,
            &mut index,
        )
        .map_err(|e| map_win_err("WinHttpQueryHeaders(Location)", e))?;
    }
    let chars = (len as usize / 2).min(buf.len());
    Ok(String::from_utf16_lossy(&buf[..chars])
        .trim_end_matches('\0')
        .to_owned())
}

fn query_content_length(request: *mut c_void) -> Option<u64> {
    let mut cl: u64 = 0;
    let mut len = size_of::<u64>() as u32;
    let mut index = 0u32;
    unsafe {
        WinHttpQueryHeaders(
            request,
            WINHTTP_QUERY_CONTENT_LENGTH | WINHTTP_QUERY_FLAG_NUMBER64,
            PCWSTR::null(),
            Some((&mut cl as *mut u64).cast()),
            &mut len,
            &mut index,
        )
        .ok()?;
    }
    Some(cl)
}

/// Perform a GET following validated redirects manually (up to `MAX_REDIRECTS`).
/// Returns `(session, connect, request)` positioned at HTTP 200 ready for reading.
fn send_following_redirects(
    initial_url: &str,
    policy: &UrlPolicy,
    kind: RequestKind,
    github_api: bool,
) -> Result<(WinHttpHandle, WinHttpHandle, WinHttpHandle), HttpError> {
    let mut current = ParsedUrl::parse(initial_url)
        .ok_or_else(|| HttpError::DisallowedUrl("invalid update URL".into()))?;
    policy
        .validate_initial(&current, kind)
        .map_err(|e| HttpError::DisallowedUrl(e.to_string()))?;

    let session = open_session()?;
    let mut redirects = 0usize;

    loop {
        let host_w = wide(current.host_for_connect());
        let path_w = wide(&current.path_and_query);
        let flags = if current.is_https() {
            WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH
        } else {
            WINHTTP_FLAG_REFRESH
        };

        let connect = unsafe {
            let h = WinHttpConnect(session.0, PCWSTR(host_w.as_ptr()), current.port, 0);
            if h.is_null() {
                return Err(last_err("WinHttpConnect"));
            }
            WinHttpHandle(h)
        };

        let request = unsafe {
            let h = WinHttpOpenRequest(
                connect.0,
                w!("GET"),
                PCWSTR(path_w.as_ptr()),
                PCWSTR::null(),
                PCWSTR::null(),
                std::ptr::null(),
                flags,
            );
            if h.is_null() {
                return Err(last_err("WinHttpOpenRequest"));
            }
            WinHttpHandle(h)
        };

        unsafe {
            // No cookies, no credentials/proxy auth, no automatic redirects.
            let disable: u32 = WINHTTP_DISABLE_REDIRECTS
                | WINHTTP_DISABLE_COOKIES
                | WINHTTP_DISABLE_AUTHENTICATION;
            WinHttpSetOption(
                Some(request.0.cast_const()),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&disable.to_ne_bytes()),
            )
            .map_err(|e| map_win_err("WinHttpSetOption(DISABLE_FEATURE)", e))?;

            let redir = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
            WinHttpSetOption(
                Some(request.0.cast_const()),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&redir.to_ne_bytes()),
            )
            .map_err(|e| map_win_err("WinHttpSetOption(REDIRECT_POLICY)", e))?;

            let autologon = WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH;
            WinHttpSetOption(
                Some(request.0.cast_const()),
                WINHTTP_OPTION_AUTOLOGON_POLICY,
                Some(&autologon.to_ne_bytes()),
            )
            .map_err(|e| map_win_err("WinHttpSetOption(AUTOLOGON_POLICY)", e))?;

            WinHttpSetTimeouts(request.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS)
                .map_err(|e| map_win_err("WinHttpSetTimeouts(request)", e))?;

            if github_api && redirects == 0 {
                let headers: Vec<u16> =
                    "Accept: application/vnd.github+json\r\nX-GitHub-Api-Version: 2022-11-28\r\n"
                        .encode_utf16()
                        .collect();
                WinHttpAddRequestHeaders(
                    request.0,
                    &headers,
                    WINHTTP_ADDREQ_FLAG_ADD | WINHTTP_ADDREQ_FLAG_REPLACE,
                )
                .map_err(|e| map_win_err("WinHttpAddRequestHeaders", e))?;
            }

            WinHttpSendRequest(request.0, None, None, 0, 0, 0)
                .map_err(|e| map_win_err("WinHttpSendRequest", e))?;
            WinHttpReceiveResponse(request.0, std::ptr::null_mut())
                .map_err(|e| map_win_err("WinHttpReceiveResponse", e))?;
        }

        let status = query_status(request.0)?;
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            if redirects >= MAX_REDIRECTS {
                return Err(HttpError::DisallowedUrl("too many redirects".into()));
            }
            let loc = query_location(request.0)?;
            let next = current
                .resolve_redirect(&loc)
                .ok_or_else(|| HttpError::DisallowedUrl("invalid redirect target".into()))?;
            policy
                .validate_redirect(&next, kind)
                .map_err(|e| HttpError::DisallowedUrl(e.to_string()))?;
            current = next;
            redirects += 1;
            continue;
        }
        if status != 200 {
            return Err(HttpError::Status(status));
        }
        return Ok((session, connect, request));
    }
}

pub fn get_bytes(
    url: &str,
    policy: &UrlPolicy,
    kind: RequestKind,
    max_bytes: usize,
    github_api: bool,
) -> Result<Vec<u8>, HttpError> {
    let (_session, _connect, request) = send_following_redirects(url, policy, kind, github_api)?;
    if let Some(cl) = query_content_length(request.0)
        && cl > max_bytes as u64
    {
        return Err(HttpError::TooLarge);
    }

    let mut out = Vec::new();
    let mut buf = [0u8; 16 * 1024];
    loop {
        let mut read = 0u32;
        unsafe {
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
            )
            .map_err(|e| map_win_err("WinHttpReadData", e))?;
        }
        if read == 0 {
            break;
        }
        let n = read as usize;
        if out.len().saturating_add(n) > max_bytes {
            return Err(HttpError::TooLarge);
        }
        out.extend_from_slice(&buf[..n]);
    }
    Ok(out)
}

/// Stream an asset to a fresh file, enforcing `expected_size` exactly and reporting progress.
/// Returns the downloaded file's lowercase hex SHA-256.
pub fn download_exact_to_file(
    url: &str,
    policy: &UrlPolicy,
    dest: &Path,
    expected_size: u64,
    mut on_progress: impl FnMut(u64, u64),
) -> Result<String, HttpError> {
    let (_session, _connect, request) =
        send_following_redirects(url, policy, RequestKind::Asset, false)?;
    if let Some(cl) = query_content_length(request.0)
        && cl != expected_size
    {
        return Err(HttpError::SizeMismatch);
    }

    let mut file: File = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(dest)?;
    let mut hasher = Sha256::new();
    let mut received: u64 = 0;
    let mut buf = [0u8; 64 * 1024];

    on_progress(0, expected_size);
    loop {
        let mut read = 0u32;
        unsafe {
            WinHttpReadData(
                request.0,
                buf.as_mut_ptr().cast(),
                buf.len() as u32,
                &mut read,
            )
            .map_err(|e| map_win_err("WinHttpReadData", e))?;
        }
        if read == 0 {
            break;
        }
        let n = read as usize;
        received = received.saturating_add(n as u64);
        if received > expected_size {
            return Err(HttpError::SizeMismatch);
        }
        file.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        on_progress(received, expected_size);
    }
    if received != expected_size {
        return Err(HttpError::SizeMismatch);
    }
    file.sync_all()?;
    Ok(hex_encode(&hasher.finalize()))
}
