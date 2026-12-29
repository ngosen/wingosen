//! The one network request Ngo Sen makes: where GitHub's latest-release
//! address redirects to. Runs in a short-lived copy of this program
//! (`--check-update`), and WinHTTP is loaded at run time, so the copy that
//! runs all day never maps the network libraries.

use std::ffi::c_void;

use windows::Win32::Foundation::{FreeLibrary, HMODULE};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows_core::{BOOL, HSTRING, PCSTR, PCWSTR, s, w};

use crate::update;

type H = *mut c_void;
type Open = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, u32) -> H;
type SetTimeouts = unsafe extern "system" fn(H, i32, i32, i32, i32) -> BOOL;
type Connect = unsafe extern "system" fn(H, PCWSTR, u16, u32) -> H;
type OpenRequest = unsafe extern "system" fn(H, PCWSTR, PCWSTR, PCWSTR, PCWSTR, *const PCWSTR, u32) -> H;
type SetOption = unsafe extern "system" fn(H, u32, *const c_void, u32) -> BOOL;
type SendRequest = unsafe extern "system" fn(H, PCWSTR, u32, *const c_void, u32, u32, usize) -> BOOL;
type ReceiveResponse = unsafe extern "system" fn(H, *mut c_void) -> BOOL;
type QueryHeaders = unsafe extern "system" fn(H, u32, PCWSTR, *mut c_void, *mut u32, *mut u32) -> BOOL;
type CloseHandle = unsafe extern "system" fn(H) -> BOOL;

// windows::Win32::Networking::WinHttp, not enabled: see the module comment.
/// The user's proxy settings, automatic configuration included (8.1+).
const ACCESS_TYPE_AUTOMATIC_PROXY: u32 = 4;
const FLAG_SECURE: u32 = 0x0080_0000;
const OPTION_DISABLE_FEATURE: u32 = 63;
const DISABLE_COOKIES: u32 = 1;
const DISABLE_REDIRECTS: u32 = 2;
const DISABLE_AUTHENTICATION: u32 = 4;
const QUERY_STATUS_CODE: u32 = 19;
const QUERY_LOCATION: u32 = 33;
const QUERY_FLAG_NUMBER: u32 = 0x2000_0000;
const HTTPS_PORT: u16 = 443;
/// Each step (name lookup, connect, send, receive) gives up after this.
const TIMEOUT_MS: i32 = 20_000;

struct Lib(HMODULE);

impl Drop for Lib {
    fn drop(&mut self) {
        let _ = unsafe { FreeLibrary(self.0) };
    }
}

impl Lib {
    fn get<F: Copy>(&self, name: PCSTR) -> Result<F, String> {
        let f = unsafe { GetProcAddress(self.0, name) }.ok_or_else(|| format!("{} missing", unsafe { name.display() }))?;
        debug_assert_eq!(std::mem::size_of::<F>(), std::mem::size_of_val(&f));
        Ok(unsafe { std::mem::transmute_copy(&f) })
    }
}

/// Closes WinHTTP handles in reverse order of opening.
struct Handles<'a> {
    close: CloseHandle,
    open: Vec<H>,
    _lib: &'a Lib,
}

impl Handles<'_> {
    fn keep(&mut self, h: H, what: &str) -> Result<H, String> {
        if h.is_null() {
            return Err(format!("{what} failed: {}", std::io::Error::last_os_error()));
        }
        self.open.push(h);
        Ok(h)
    }
}

impl Drop for Handles<'_> {
    fn drop(&mut self) {
        for &h in self.open.iter().rev() {
            let _ = unsafe { (self.close)(h) };
        }
    }
}

fn ok(b: BOOL, what: &str) -> Result<(), String> {
    if b.as_bool() { Ok(()) } else { Err(format!("{what} failed: {}", std::io::Error::last_os_error())) }
}

/// The latest release's version, or why it is not known. Sends no cookie,
/// no credentials and nothing about the machine; the User-Agent says only
/// "NgoSen-Windows".
pub fn latest() -> Result<update::Version, String> {
    let module = unsafe { LoadLibraryExW(w!("winhttp.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
        .map_err(|e| format!("winhttp.dll: {e}"))?;
    let lib = Lib(module);
    let open: Open = lib.get(s!("WinHttpOpen"))?;
    let set_timeouts: SetTimeouts = lib.get(s!("WinHttpSetTimeouts"))?;
    let connect: Connect = lib.get(s!("WinHttpConnect"))?;
    let open_request: OpenRequest = lib.get(s!("WinHttpOpenRequest"))?;
    let set_option: SetOption = lib.get(s!("WinHttpSetOption"))?;
    let send: SendRequest = lib.get(s!("WinHttpSendRequest"))?;
    let receive: ReceiveResponse = lib.get(s!("WinHttpReceiveResponse"))?;
    let query: QueryHeaders = lib.get(s!("WinHttpQueryHeaders"))?;
    let mut handles = Handles { close: lib.get(s!("WinHttpCloseHandle"))?, open: Vec::new(), _lib: &lib };

    let session = unsafe { open(w!("NgoSen-Windows"), ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0) };
    let session = handles.keep(session, "WinHttpOpen")?;
    ok(unsafe { set_timeouts(session, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS, TIMEOUT_MS) }, "WinHttpSetTimeouts")?;
    let host = HSTRING::from(update::HOST);
    let connection = unsafe { connect(session, PCWSTR(host.as_ptr()), HTTPS_PORT, 0) };
    let connection = handles.keep(connection, "WinHttpConnect")?;
    let path = HSTRING::from(update::LATEST_PATH);
    let request = unsafe {
        open_request(
            connection,
            w!("HEAD"),
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            FLAG_SECURE,
        )
    };
    let request = handles.keep(request, "WinHttpOpenRequest")?;
    let off = DISABLE_COOKIES | DISABLE_REDIRECTS | DISABLE_AUTHENTICATION;
    ok(
        unsafe { set_option(request, OPTION_DISABLE_FEATURE, (&off as *const u32).cast(), 4) },
        "WinHttpSetOption",
    )?;
    ok(unsafe { send(request, PCWSTR::null(), 0, std::ptr::null(), 0, 0, 0) }, "WinHttpSendRequest")?;
    ok(unsafe { receive(request, std::ptr::null_mut()) }, "WinHttpReceiveResponse")?;

    let mut status = 0u32;
    let mut len = 4u32;
    ok(
        unsafe {
            query(
                request,
                QUERY_STATUS_CODE | QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                (&mut status as *mut u32).cast(),
                &mut len,
                std::ptr::null_mut(),
            )
        },
        "status",
    )?;
    if status != 302 {
        return Err(format!("status {status}"));
    }
    let mut buf = [0u16; 256];
    let mut len = std::mem::size_of_val(&buf) as u32;
    ok(
        unsafe { query(request, QUERY_LOCATION, PCWSTR::null(), buf.as_mut_ptr().cast(), &mut len, std::ptr::null_mut()) },
        "location",
    )?;
    let chars = (len as usize / 2).min(buf.len());
    let location = String::from_utf16_lossy(&buf[..chars]);
    // Not the address: a proxy may redirect to its own sign-in page, with a token in it.
    update::from_location(&location).ok_or_else(|| "unexpected location".into())
}
