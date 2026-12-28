//! Started by the tray program, at most once a day: asks GitHub which release
//! is the latest, posts the answer to the tray's window and ends. A program of
//! its own, so the one that listens for the switch key never uses the network.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod fetch;

#[cfg(windows)]
fn main() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::System::Registry::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};
    use windows::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
    use windows_core::{HSTRING, PCWSTR};

    // Turned off since the tray looked, or started by hand: nothing is sent.
    if off(HKEY_LOCAL_MACHINE) || off(HKEY_CURRENT_USER) {
        return;
    }
    let (w, l) = ngosen_update::to_message(fetch::latest());
    let class = HSTRING::from(ngosen_update::TRAY_CLASS);
    if let Ok(hwnd) = unsafe { FindWindowW(PCWSTR(class.as_ptr()), PCWSTR::null()) }
        && !hwnd.0.is_null()
    {
        let _ = unsafe { PostMessageW(Some(hwnd), ngosen_update::MSG_UPDATE, WPARAM(w), LPARAM(l)) };
    }
}

/// Whether UpdateCheck is 0 under this key; unset means on.
#[cfg(windows)]
fn off(root: windows::Win32::System::Registry::HKEY) -> bool {
    use windows::Win32::System::Registry::{RRF_RT_REG_DWORD, RegGetValueW};
    use windows_core::w;

    let (mut value, mut len) = (1u32, 4u32);
    let read = unsafe {
        RegGetValueW(
            root,
            w!("Software\\NgoSen"),
            w!("UpdateCheck"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut len),
        )
    };
    read.is_ok() && value == 0
}

#[cfg(not(windows))]
fn main() {}
