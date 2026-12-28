//! Windows itself: this account, names shared between its processes, messages and the tray program.

use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::LazyLock;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows_sys::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::System::Time::SystemTimeToTzSpecificLocalTime;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
use windows_sys::w;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// The text a pointer from Windows leads to, up to its closing zero.
///
/// # Safety
/// `at` must be such a pointer.
pub unsafe fn text_at(at: *const u16) -> String {
    let len = (0..).take_while(|&i| unsafe { *at.add(i) } != 0).count();
    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(at, len) })
}

/// This account's SID, for names shared between its processes and for the macro key's rules.
pub static USER: LazyLock<String> = LazyLock::new(|| unsafe {
    let (mut token, mut sid, mut n) = (null_mut(), null_mut(), 0);
    // A token's user fits well within this; u64 for its alignment.
    let mut info = [0u64; 32];
    if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
        return String::new();
    }
    let got = GetTokenInformation(token, TokenUser, info.as_mut_ptr().cast(), size_of_val(&info) as u32, &mut n);
    CloseHandle(token);
    if got == 0 || ConvertSidToStringSidW((*info.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut sid) == 0 {
        return String::new();
    }
    let text = text_at(sid);
    LocalFree(sid.cast());
    text
});

/// One window for each account and session.
pub fn single_name() -> String {
    format!(r"Local\NgoSen.Settings-{}", *USER)
}
/// Held by a save from the tray menu.
pub fn save_name() -> String {
    format!(r"Local\NgoSen.MenuSave-{}", *USER)
}
/// Set by a save from the tray menu, so an open settings window shows it.
pub fn changed_name() -> String {
    format!(r"Local\NgoSen.SettingsChanged-{}", *USER)
}
/// Set by a window started with --check while another is open: that one goes to the check page.
pub fn check_name() -> String {
    format!(r"Local\NgoSen.SettingsCheck-{}", *USER)
}

/// A kernel object, closed with this.
pub struct Handle(pub HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// An event other processes of this account signal; None when it cannot be made.
pub fn event(name: &str) -> Option<Handle> {
    let h = unsafe { CreateEventW(null(), 0, 0, wide(name).as_ptr()) };
    (!h.is_null()).then_some(Handle(h))
}

/// Signals an open window, if there is one.
pub fn signal(name: &str) {
    unsafe {
        let h = OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr());
        if !h.is_null() {
            SetEvent(h);
            CloseHandle(h);
        }
    }
}

/// Runs `work` while no other save does; None when the turn did not come in time.
pub fn in_turn<T>(wait: u32, work: impl FnOnce() -> T) -> Option<T> {
    unsafe {
        let lock = Handle(CreateMutexW(null(), 0, wide(&save_name()).as_ptr()));
        if lock.0.is_null() || !matches!(WaitForSingleObject(lock.0, wait), WAIT_OBJECT_0 | WAIT_ABANDONED) {
            return None;
        }
        let done = work();
        ReleaseMutex(lock.0);
        Some(done)
    }
}

/// Whether this runs with a packaged app's identity: what it writes to the registry would then go to
/// that package's own copy.
pub fn has_package() -> bool {
    let mut n = 0;
    unsafe { GetCurrentPackageFullName(&mut n, null_mut()) != APPMODEL_ERROR_NO_PACKAGE }
}

/// A message with no window to own it, in front of the app the tray menu was opened from.
pub fn say(text: &str, error: bool) {
    let icon = if error { MB_ICONWARNING } else { MB_ICONINFORMATION };
    unsafe { MessageBoxW(null_mut(), wide(text).as_ptr(), w!("Ngó Sen"), MB_OK | icon | MB_DEFAULT_DESKTOP_ONLY) };
}

/// The tray program's hidden window, null when it is not running in this session. The name must
/// match WINDOW_CLASS in crates/ngosen-tray/src/app.rs.
pub fn tray_window() -> HWND {
    unsafe { FindWindowW(w!("NgoSenTray"), null()) }
}

/// Whether Windows would give this chord: another program may hold it. Asked by taking it for a moment.
pub fn hotkey_free(key: wingosen_typing::hotkey::Hotkey) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
    let mut mods = MOD_NOREPEAT;
    for (on, flag) in [(key.ctrl, MOD_CONTROL), (key.alt, MOD_ALT), (key.shift, MOD_SHIFT)] {
        if on {
            mods |= flag;
        }
    }
    unsafe {
        if RegisterHotKey(null_mut(), 1, mods, key.key as u32) == 0 {
            return false;
        }
        UnregisterHotKey(null_mut(), 1);
    }
    true
}

pub fn windows_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()))
}
/// A program installed beside this one.
pub fn beside(name: &str) -> Option<PathBuf> {
    Some(std::env::current_exe().ok()?.parent()?.join(name)).filter(|p| p.is_file())
}

/// Opening Ngó Sen brings its icon back after "Thoát Ngó Sen". The window works without it.
pub fn start_tray() {
    if !tray_window().is_null() {
        return;
    }
    let Some(exe) = beside("ngosen-tray.exe") else { return };
    // From Explorer, so it gets the user's rights even when an elevated program opened this window.
    let _ = std::process::Command::new(windows_folder().join("explorer.exe")).arg(exe).spawn();
}

/// Restarts Windows; apps with something unsaved can still hold it.
pub fn restart_windows() -> bool {
    std::process::Command::new(windows_folder().join(r"System32\shutdown.exe")).args(["/r", "/t", "0"]).spawn().is_ok()
}

/// False when another program keeps the clipboard open.
pub fn set_clipboard_text(hwnd: HWND, text: &str) -> bool {
    let text = wide(text);
    unsafe {
        let open = (0..10).any(|n| {
            if n > 0 {
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            OpenClipboard(hwnd) != 0
        });
        if !open {
            return false;
        }
        EmptyClipboard();
        let data = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2);
        let at = if data.is_null() { null_mut() } else { GlobalLock(data) };
        let mut done = false;
        if !at.is_null() {
            std::ptr::copy_nonoverlapping(text.as_ptr(), at.cast(), text.len());
            GlobalUnlock(data);
            // Windows' from here on, unless refused.
            done = !SetClipboardData(CF_UNICODETEXT, data).is_null();
        }
        if !done && !data.is_null() {
            GlobalFree(data);
        }
        CloseClipboard();
        done
    }
}

pub fn open_url(hwnd: HWND, url: &str) -> bool {
    // Above 32 means it worked.
    unsafe { ShellExecuteW(hwnd, w!("open"), wide(url).as_ptr(), null(), null(), SW_SHOWNORMAL) as usize > 32 }
}

/// The day of a build stamp (UTC yyyyMMddHHmm) where the user is, as 22/12/2026.
pub fn local_day(stamp: &str) -> Option<String> {
    let part = |from: usize, to: usize| stamp.get(from..to)?.parse::<u16>().ok();
    let utc = SYSTEMTIME {
        wYear: part(0, 4)?,
        wMonth: part(4, 6)?,
        wDayOfWeek: 0,
        wDay: part(6, 8)?,
        wHour: part(8, 10)?,
        wMinute: part(10, 12)?,
        wSecond: 0,
        wMilliseconds: 0,
    };
    let mut day = utc;
    let known = unsafe { SystemTimeToTzSpecificLocalTime(null(), &utc, &mut day) } != 0;
    known.then(|| format!("{:02}/{:02}/{}", day.wDay, day.wMonth, day.wYear))
}

/// The text in the clipboard.
pub fn clipboard_text(hwnd: HWND) -> Option<String> {
    unsafe {
        if OpenClipboard(hwnd) == 0 {
            return None;
        }
        let data = GetClipboardData(CF_UNICODETEXT);
        let at = if data.is_null() { null_mut() } else { GlobalLock(data) };
        let text = (!at.is_null()).then(|| {
            // Held to the size of the block: whoever put it there may have left out the closing zero.
            let units = std::slice::from_raw_parts(at.cast::<u16>(), GlobalSize(data) / 2);
            let text = String::from_utf16_lossy(units.split(|u| *u == 0).next().unwrap_or(&[]));
            GlobalUnlock(data);
            text
        });
        CloseClipboard();
        text
    }
}
const CF_UNICODETEXT: u32 = 13;

/// Where learned words and logs are kept. Another account than the installer's has no such folder,
/// and its apps would learn nothing.
pub fn data_file(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("NgoSen").join(name)
}
pub fn ensure_folder() {
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        let _ = std::fs::create_dir_all(PathBuf::from(local).join("NgoSen"));
    }
}

pub fn windows10() -> bool {
    // GetVersionEx tells a program without a manifest entry an older version; the registry does not.
    crate::registry::machine_text(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", "CurrentBuildNumber")
        .and_then(|b| b.parse::<u32>().ok())
        .is_some_and(|b| b < 22000)
}

/// Moves a finished file over `to`. One already there keeps who may read it. When this fails with `to`
/// gone, `from` is all that is left.
pub fn put_in_place(from: &Path, to: &Path) -> std::io::Result<()> {
    use windows_sys::Win32::Storage::FileSystem::ReplaceFileW;
    if !to.exists() {
        return std::fs::rename(from, to);
    }
    let (new, old) = (wide_path(from), wide_path(to));
    if unsafe { ReplaceFileW(old.as_ptr(), new.as_ptr(), null(), 0, null(), null()) } != 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    // It can stop between taking the old file away and naming the new one.
    if to.exists() { Err(error) } else { std::fs::rename(from, to) }
}

fn wide_path(path: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    path.as_os_str().encode_wide().chain([0]).collect()
}
