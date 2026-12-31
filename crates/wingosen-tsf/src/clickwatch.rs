//! Notices mouse clicks in this thread's windows. A click can move the caret,
//! so a word kept from the keys alone is then no longer the one before it.
use std::cell::{Cell, RefCell};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::rc::Rc;

use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, HC_ACTION, HHOOK, MOUSEHOOKSTRUCT, SetWindowsHookExW, UnhookWindowsHookEx, WH_MOUSE, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_MBUTTONDOWN, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN, WM_NCMOUSEMOVE,
    WM_RBUTTONDOWN, WM_XBUTTONDOWN,
};

thread_local! {
    static HOOK: Cell<Option<HHOOK>> = const { Cell::new(None) };
    static CLICKED: Cell<bool> = const { Cell::new(false) };
    static COUNT: Cell<u32> = const { Cell::new(0) };
    static PRESSES: Cell<u32> = const { Cell::new(0) };
    static STARTS: Cell<u32> = const { Cell::new(0) };
    static CLIENT_PRESSES: Cell<u32> = const { Cell::new(0) };
    static ON_PRESS: RefCell<Option<Rc<dyn Fn()>>> = const { RefCell::new(None) };
}

unsafe extern "system" fn on_mouse(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    // First: a hook after this one may swallow the press, and the field then
    // keeps its caret and its composition.
    let next = unsafe { CallNextHookEx(None, code, wp, lp) };
    if code == HC_ACTION as i32 && !matches!(wp.0 as u32, WM_MOUSEMOVE | WM_NCMOUSEMOVE | WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
        crate::old_word::moved();
    }
    if code >= 0
        && matches!(
            wp.0 as u32,
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_NCLBUTTONDOWN
        )
    {
        CLICKED.set(true);
        COUNT.set(COUNT.get().wrapping_add(1));
        PRESSES.set(PRESSES.get().wrapping_add(1));
        if wp.0 as u32 != WM_NCLBUTTONDOWN {
            CLIENT_PRESSES.set(CLIENT_PRESSES.get().wrapping_add(1));
        }
        // Taken from the queue (not peeked) and aimed at the field with the
        // keyboard: the app has not moved its caret yet.
        let into_field = code == HC_ACTION as i32
            && next.0 == 0
            && !matches!(wp.0 as u32, WM_NCLBUTTONDOWN | WM_XBUTTONDOWN)
            && {
                let hook = unsafe { &*(lp.0 as *const MOUSEHOOKSTRUCT) };
                let focus = unsafe { GetFocus() };
                !focus.is_invalid() && hook.hwnd == focus
            };
        if into_field {
            // Cloned out so the callback may replace itself; no panic may
            // unwind into the host's message loop.
            let f = ON_PRESS.with(|slot| slot.try_borrow().ok().and_then(|f| f.clone()));
            if let Some(f) = f
                && catch_unwind(AssertUnwindSafe(|| f())).is_err()
            {
                crate::config::log("panic in the click callback");
            }
        }
    }
    // Ctrl+Shift+wheel is a shortcut (zoom) but does not move the caret.
    if code >= 0 && matches!(wp.0 as u32, WM_MOUSEWHEEL | WM_MOUSEHWHEEL) {
        COUNT.set(COUNT.get().wrapping_add(1));
    }
    next
}

/// How many times the watch has started on this thread: clicks between
/// two starts were not seen.
pub fn starts() -> u32 {
    STARTS.get()
}

/// Starts watching this thread's mouse messages. Returns false when the hook
/// cannot be set; a word kept from the keys is then not safe to rewrite.
pub fn start() -> bool {
    if HOOK.get().is_some() {
        return true;
    }
    // No module for a hook on a thread of this process: naming the DLL
    // takes a slot in a session-wide table of hook modules, and each build
    // has a new DLL name; once the table is full the hook fails (0x7E).
    let hook = unsafe { SetWindowsHookExW(WH_MOUSE, Some(on_mouse), None, GetCurrentThreadId()) };
    match hook {
        Ok(h) => {
            HOOK.set(Some(h));
            STARTS.set(STARTS.get().wrapping_add(1));
            true
        }
        Err(e) => {
            crate::config::detail(&format!("click watch not started: {e}"));
            false
        }
    }
}

/// Runs `f` at each button press in the focused field, before the app
/// handles it; None stops. The text service ends a composition there, as
/// some apps (Qt: Telegram) move the composition to where the click puts
/// the caret instead of ending it.
pub fn on_press(f: Option<Rc<dyn Fn()>>) {
    ON_PRESS.with(|slot| {
        if let Ok(mut slot) = slot.try_borrow_mut() {
            *slot = f;
        }
    });
}

/// Stops watching; the hook procedure lives in this DLL.
pub fn stop() {
    if let Some(h) = HOOK.take() {
        let _ = unsafe { UnhookWindowsHookEx(h) };
    }
    CLICKED.set(false);
}

/// Whether a click came since the last call.
pub fn take() -> bool {
    CLICKED.replace(false)
}

/// Mouse buttons pressed so far, wheel turns left out: a press can move the
/// caret, select or paste; a wheel turn only scrolls.
pub fn presses() -> u32 {
    PRESSES.get()
}

/// Presses inside windows' client areas: a press on a title bar or border
/// moves no caret.
pub fn client_presses() -> u32 {
    CLIENT_PRESSES.get()
}

/// Clicks and wheel turns seen so far; compared before and after, it does
/// not clear the flag `take` reads.
pub fn count() -> u32 {
    COUNT.get()
}
