//! Sends a key press to an IMM32 app again, after the word a composition
//! handed it. Windows queues that word only once our key handler returns, so
//! the key is held back through a message-only window of ours: when our own
//! message comes up, the word is already ahead of it in the queue.
use std::cell::RefCell;
use std::collections::VecDeque;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, HWND_MESSAGE, PostMessageW, RegisterClassW, WINDOW_EX_STYLE,
    WINDOW_STYLE, WM_APP, WM_KEYDOWN, WNDCLASSW,
};
use windows_core::w;

const WM_HOP: u32 = WM_APP + 1;

thread_local! {
    static WINDOW: RefCell<Option<HWND>> = const { RefCell::new(None) };
    static PENDING: RefCell<VecDeque<(HWND, WPARAM, LPARAM)>> = const { RefCell::new(VecDeque::new()) };
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg != WM_HOP {
        return unsafe { DefWindowProcW(hwnd, msg, wp, lp) };
    }
    // A panic must not unwind out of a window procedure into the host.
    let next = std::panic::catch_unwind(|| PENDING.with_borrow_mut(|q| q.pop_front())).ok().flatten();
    if let Some((target, vk, lparam)) = next {
        let _ = unsafe { PostMessageW(Some(target), WM_KEYDOWN, vk, lparam) };
    }
    LRESULT(0)
}

fn window() -> Option<HWND> {
    if let Some(h) = WINDOW.with_borrow(|w| *w) {
        return Some(h);
    }
    let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: crate::module(), lpszClassName: w!("ngosen-repost"), ..Default::default() };
    // Fails harmlessly when another thread of this process registered it.
    unsafe { RegisterClassW(&class) };
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("ngosen-repost"),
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
    }
    .ok()?;
    WINDOW.with_borrow_mut(|w| *w = Some(hwnd));
    Some(hwnd)
}

/// Queues a key press for `target`, sent once our own message comes up.
pub fn key(target: HWND, vk: WPARAM, lparam: LPARAM) -> bool {
    let Some(hwnd) = window() else { return false };
    // The input method is handed a repeat count of 0; mintty (Git Bash) types
    // a key as many times as this says.
    let lparam = if lparam.0 & 0xFFFF == 0 { LPARAM(lparam.0 | 1) } else { lparam };
    PENDING.with_borrow_mut(|q| q.push_back((target, vk, lparam)));
    if unsafe { PostMessageW(Some(hwnd), WM_HOP, WPARAM(0), LPARAM(0)) }.is_err() {
        PENDING.with_borrow_mut(|q| q.pop_back());
        return false;
    }
    true
}

/// Destroys this thread's window before the service goes away; its window
/// procedure lives in this DLL.
pub fn close() {
    if let Some(h) = WINDOW.with_borrow_mut(|w| w.take()) {
        let _ = unsafe { DestroyWindow(h) };
    }
    PENDING.with_borrow_mut(|q| q.clear());
}
