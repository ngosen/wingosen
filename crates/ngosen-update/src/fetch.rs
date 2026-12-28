//! The one network request Ngo Sen makes: where GitHub's latest-release
//! address redirects to.

use std::ffi::c_void;

use ngosen_update::{HOST, LATEST_PATH, Version, from_location};
use windows::Win32::Networking::WinHttp::*;
use windows_core::{HSTRING, PCWSTR, w};

type H = *mut c_void;

const HTTPS_PORT: u16 = 443;
/// Each step (name lookup, connect, send, receive) gives up after this.
const TIMEOUT_MS: i32 = 20_000;
/// The answer names no release: not an error of Windows or a status.
const NOT_A_RELEASE: u32 = 1;

struct Handle(H);

impl Handle {
    fn new(h: H) -> Result<Self, u32> {
        if h.is_null() { Err(std::io::Error::last_os_error().raw_os_error().unwrap_or(0) as u32) } else { Ok(Self(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn code(e: windows_core::Error) -> u32 {
    e.code().0 as u32 & 0xFFFF
}

/// The latest release's version, or the error code or HTTP status that kept
/// it unknown. Sends no cookie, no credentials and nothing about the machine;
/// the User-Agent says only "NgoSen-Windows".
pub fn latest() -> Result<Version, u32> {
    let none = PCWSTR::null();
    // The user's proxy settings, automatic configuration included (8.1+).
    let session =
        Handle::new(unsafe { WinHttpOpen(w!("NgoSen-Windows"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, none, none, 0) })?;
    unsafe { WinHttpSetTimeouts(session.0, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS) }.map_err(code)?;
    let connection = Handle::new(unsafe { WinHttpConnect(session.0, &HSTRING::from(HOST), HTTPS_PORT, 0) })?;
    let path = HSTRING::from(LATEST_PATH);
    let request = Handle::new(unsafe {
        WinHttpOpenRequest(connection.0, w!("HEAD"), &path, none, none, std::ptr::null(), WINHTTP_FLAG_SECURE)
    })?;
    let off = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_AUTHENTICATION;
    unsafe {
        WinHttpSetOption(Some(request.0), WINHTTP_OPTION_DISABLE_FEATURE, Some(&off.to_ne_bytes())).map_err(code)?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).map_err(code)?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).map_err(code)?;
    }

    let mut status = 0u32;
    let mut len = 4u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            none,
            Some((&mut status as *mut u32).cast()),
            &mut len,
            std::ptr::null_mut(),
        )
    }
    .map_err(code)?;
    if status != 302 {
        return Err(status);
    }
    let mut buf = [0u16; 256];
    let mut len = std::mem::size_of_val(&buf) as u32;
    unsafe {
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_LOCATION,
            none,
            Some(buf.as_mut_ptr().cast()),
            &mut len,
            std::ptr::null_mut(),
        )
    }
    .map_err(code)?;
    let chars = (len as usize / 2).min(buf.len());
    from_location(&String::from_utf16_lossy(&buf[..chars])).ok_or(NOT_A_RELEASE)
}
