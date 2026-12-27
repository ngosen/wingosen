//! How "Lưu nhật ký gõ" reaches this process's in-memory log: a
//! message-only window per apartment thread, of a class ngosen-tray looks
//! for. The saver sends `MSG_DUMP` with its own window in wParam and a token
//! in lParam; the window answers with the ring in a WM_COPYDATA to that
//! window. Only the ring is read: nothing here touches the app's text, its
//! clipboard or TSF.
//!
//! Windows' integrity levels decide who can ask: a process at the same or a
//! higher level than the app. An app run as administrator is not reachable
//! from the user's saver, on purpose: no message filter is opened here.
use std::cell::Cell;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClassNameW, HWND_MESSAGE, IsWindow, RegisterClassW,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_APP, WM_COPYDATA, WNDCLASSW,
};
use windows_core::{PCWSTR, w};

/// Must match ngosen-tray's `RING_CLASS`.
const CLASS: PCWSTR = w!("NgoSenTypingLog");
/// The saver's window class; the ring goes to no other window. Must match
/// ngosen-tray's `SAVER_CLASS`.
const SAVER_CLASS: &str = "NgoSenLogSaver";
/// Must match ngosen-tray's `MSG_DUMP`.
const MSG_DUMP: u32 = WM_APP + 0x120;
/// How long the answer may wait for the saver.
const ANSWER_MS: u32 = 2000;

thread_local! {
    static WINDOW: Cell<Option<HWND>> = const { Cell::new(None) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != MSG_DUMP {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    let sent = crate::guard("typing log window", || Ok(answer(hwnd, HWND(wp.0 as *mut _), lp.0 as usize)));
    LRESULT(matches!(sent, Ok(true)) as isize)
}

fn answer(own: HWND, saver: HWND, token: usize) -> bool {
    if !unsafe { IsWindow(Some(saver)) }.as_bool() || !is_saver(saver) {
        return false;
    }
    // An app open since before an update still runs the DLL it loaded then, not the version in the file's header.
    let line = crate::config::prefixed(&format!("typing log saved, this app runs {}", crate::register::dll_name()));
    let part = wingosen_typing::typing_log::snapshot_with(&line);
    let data = COPYDATASTRUCT { dwData: token, cbData: part.len() as u32, lpData: part.as_ptr() as *mut _ };
    let mut result = 0usize;
    let rc = unsafe {
        SendMessageTimeoutW(
            saver,
            WM_COPYDATA,
            WPARAM(own.0 as usize),
            LPARAM(&data as *const COPYDATASTRUCT as isize),
            SMTO_ABORTIFHUNG,
            ANSWER_MS,
            Some(&mut result),
        )
    };
    rc.0 != 0 && result != 0
}

fn is_saver(hwnd: HWND) -> bool {
    let mut buf = [0u16; 32];
    let n = (unsafe { GetClassNameW(hwnd, &mut buf) }.max(0) as usize).min(buf.len());
    String::from_utf16_lossy(&buf[..n]) == SAVER_CLASS
}

/// Makes this thread's window, at activation.
pub fn open() {
    if WINDOW.get().is_some() {
        return;
    }
    let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: crate::module(), lpszClassName: CLASS, ..Default::default() };
    // Fails harmlessly when another thread of this process registered it.
    unsafe { RegisterClassW(&class) };
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            CLASS,
            None,
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(crate::module()),
            None,
        )
    };
    match hwnd {
        Ok(h) => WINDOW.set(Some(h)),
        Err(e) => crate::config::log(&format!("typing log window not made: {e:?}")),
    }
}

/// Destroys this thread's window, at deactivation.
pub fn close() {
    if let Some(h) = WINDOW.take() {
        let _ = unsafe { DestroyWindow(h) };
    }
}
