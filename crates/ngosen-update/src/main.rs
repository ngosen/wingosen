//! Started by the tray program, at most once a day: asks GitHub which release
//! is the latest, posts the answer to the tray's window and ends. A program of
//! its own, so the one that listens for the switch key never uses the network.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod fetch;

#[cfg(windows)]
fn main() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
    use windows_core::{HSTRING, PCWSTR};

    let (w, l) = ngosen_update::to_message(fetch::latest());
    let class = HSTRING::from(ngosen_update::TRAY_CLASS);
    if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }
        && !hwnd.0.is_null()
    {
        let _ = unsafe { PostMessageW(Some(hwnd), ngosen_update::MSG_UPDATE, WPARAM(w), LPARAM(l)) };
    }
}

#[cfg(not(windows))]
fn main() {}
