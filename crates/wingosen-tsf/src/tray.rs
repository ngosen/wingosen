//! Tells Ngo Sen's background program (ngosen-tray) whether the input method
//! is on in this thread. Windows lets no other process see which keyboard a
//! thread uses (GetActiveProfile and the activation sink only report the
//! caller's own; measured 2026-12-14), so the program learns it from here.

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::TextServices::{
    CLSID_TF_InputProcessorProfiles, GUID_TFCAT_TIP_KEYBOARD, ITfInputProcessorProfileMgr, TF_INPUTPROCESSORPROFILE,
    TF_IPP_FLAG_ENABLED, TF_PROFILETYPE_KEYBOARDLAYOUT,
};
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, FindWindowW, GetPropW, GetWindowThreadProcessId, PostMessageW, WM_APP};
use windows_core::{PCWSTR, w};

/// The program's hidden window. Must match ngosen-tray's `WINDOW_CLASS`.
const WINDOW_CLASS: PCWSTR = w!("NgoSenTray");
/// Property of that window while the icon is there. Must match ngosen-tray's
/// `ICON_SHOWN`.
const ICON_SHOWN: PCWSTR = w!("NgoSenIconShown");
/// wParam: the thread id; lParam: 1 on, 0 off. Must match ngosen-tray's
/// `MSG_STATE`.
const MSG_STATE: u32 = WM_APP + 0x100;
/// Asks the program to save the typing log ("Lưu nhật ký gõ"). Must match
/// ngosen-tray's `MSG_SAVE_LOG`.
const MSG_SAVE_LOG: u32 = WM_APP + 0x101;
/// wParam: a thread that ended with Ngo Sen still chosen. A message of its
/// own, which an older program left running by an update ignores. Must match
/// ngosen-tray's `MSG_ENDED`.
const MSG_ENDED: u32 = WM_APP + 0x102;
/// Another program just rewrote a word typed here. Must match ngosen-tray's
/// `MSG_OVERWRITTEN`.
const MSG_OVERWRITTEN: u32 = WM_APP + 0x106;

/// Ctrl+Shift was tapped in an app whose keys Windows hides from the program. Must match
/// ngosen-tray's `MSG_APP_SWITCH_TAP`.
const MSG_APP_SWITCH_TAP: u32 = WM_APP + 0x107;
/// wParam: a thread whose input method follows the UniKey style's mode. A message of its own: an
/// older program takes any lParam but 0 of `MSG_STATE` for "on". Must match ngosen-tray's
/// `MSG_FOLLOWS_MODE`.
const MSG_FOLLOWS_MODE: u32 = WM_APP + 0x108;
/// Property of the program's window while it wants `MSG_APP_SWITCH_TAP`. Must match ngosen-tray's
/// `ASKS_FOR_TAPS`.
const ASKS_FOR_TAPS: PCWSTR = w!("NgoSenAsksForTaps");

/// Property of the program's window while the button in the input indicator is the one V / E. Must
/// match ngosen-tray's `BUTTON_ONLY`.
const BUTTON_ONLY: PCWSTR = w!("NgoSenButtonOnly");
/// That button was clicked, to switch V / E. Must match ngosen-tray's `MSG_BUTTON`.
const MSG_BUTTON: u32 = WM_APP + 0x109;
/// An item of the button's menu that is the program's to do; wParam: a `Command`. Must match
/// ngosen-tray's `MSG_COMMAND`.
const MSG_COMMAND: u32 = WM_APP + 0x10A;
/// Property of the program's window: a newer version, as `wingosen_typing::pack_version`. Must match ngosen-tray's
/// `NEWER`.
const NEWER: PCWSTR = w!("NgoSenNewer");

fn window() -> Option<HWND> {
    unsafe { FindWindowW(WINDOW_CLASS, PCWSTR::null()) }.ok().filter(|h| !h.0.is_null())
}

/// Whether the program is there and Windows took its icon.
pub fn icon_shown() -> bool {
    window().is_some_and(|hwnd| !unsafe { GetPropW(hwnd, ICON_SHOWN) }.0.is_null())
}

#[derive(Clone, Copy)]
pub enum Command {
    Exit = 1,
    Update = 2,
}

/// The program's window while the button is the one V / E.
fn button_only() -> Option<HWND> {
    window().filter(|&h| !unsafe { GetPropW(h, BUTTON_ONLY) }.0.is_null())
}

/// Whether the button's menu has the program's own items, and the newer version it knows of.
pub fn menu_items() -> Option<Option<String>> {
    let newer = unsafe { GetPropW(button_only()?, NEWER) }.0 as usize;
    Some((newer != 0).then(|| wingosen_typing::unpack_version(newer)))
}

pub fn tell_command(command: Command) {
    let Some(hwnd) = button_only() else { return };
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        // For the browser or the message it may show.
        let _ = AllowSetForegroundWindow(pid);
        let _ = PostMessageW(Some(hwnd), MSG_COMMAND, WPARAM(command as usize), LPARAM(0));
    }
}

/// Hands a click on the button to the program, which keeps the mode too; false when it is not running.
pub fn tell_click() -> bool {
    window().is_some_and(|hwnd| unsafe { PostMessageW(Some(hwnd), MSG_BUTTON, WPARAM(0), LPARAM(0)) }.is_ok())
}

/// Asks the program to save the typing log; false when it is not running or
/// the message is refused.
pub fn ask_to_save_log() -> bool {
    window().is_some_and(|hwnd| unsafe { PostMessageW(Some(hwnd), MSG_SAVE_LOG, WPARAM(0), LPARAM(0)) }.is_ok())
}

/// Whether Ngo Sen is still the keyboard chosen in this thread. Asked when the
/// service is taken off it: another one is chosen by then when the user
/// switched, Ngo Sen still when the thread is ending (measured 2026-12-18).
/// False when it cannot be read: the layout is no help, as Windows' extra
/// "Vietnamese - US keyboard" has the same one.
pub fn still_chosen() -> bool {
    active_profile().is_some_and(|p| p.clsid == crate::CLSID_WINGOSEN)
}

/// Whether this thread's Ngo Sen is the one listed under English, where
/// Windows shows ENG for it and for the plain keyboard.
pub fn under_english() -> bool {
    active_profile().is_some_and(|p| {
        p.clsid == crate::CLSID_WINGOSEN && wingosen_typing::ENGLISH_PROFILE_LANGUAGES.contains(&p.langid)
    })
}

fn active_profile() -> Option<TF_INPUTPROCESSORPROFILE> {
    let mut profile = TF_INPUTPROCESSORPROFILE::default();
    let read = unsafe { CoCreateInstance::<_, ITfInputProcessorProfileMgr>(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER) }
        .and_then(|mgr| unsafe { mgr.GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut profile) });
    read.is_ok().then_some(profile)
}

thread_local! {
    /// The program's window this thread last told its state.
    static TOLD: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

pub fn tell(on: bool) {
    if on {
        // First, so that the program knows it when the state comes.
        post(MSG_FOLLOWS_MODE, 0);
    }
    TOLD.set(post(MSG_STATE, on as isize).map_or(0, |h| h.0 as isize));
}

/// Tells a program started since, which knows nothing of this thread, that
/// the input method is on. Asked for while it is.
pub fn tell_new() {
    if window().is_some_and(|h| h.0 as isize != TOLD.get()) {
        tell(true);
    }
}

/// Tells that this thread ends, which is no switch.
pub fn tell_ended() {
    post(MSG_ENDED, 0);
}

/// Whether no plain keyboard is on in the language Ngo Sen is chosen under. As `alone` in
/// ngosen-tray's profiles.rs.
fn alone() -> windows_core::Result<bool> {
    let Some(home) = active_profile().map(|p| p.langid) else { return Ok(false) };
    unsafe {
        let mgr: ITfInputProcessorProfileMgr = CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)?;
        let profiles = mgr.EnumProfiles(0)?;
        loop {
            let mut p = [TF_INPUTPROCESSORPROFILE::default()];
            let mut got = 0u32;
            if profiles.Next(&mut p, &mut got).is_err() || got == 0 {
                return Ok(true);
            }
            let p = p[0];
            if p.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT && p.dwFlags & TF_IPP_FLAG_ENABLED != 0 && p.langid == home {
                return Ok(false);
            }
        }
    }
}

/// Whether windows of other programs can be found from here: the taskbar runs with the same rights as
/// the program.
fn sees_windows() -> bool {
    unsafe { FindWindowW(w!("Shell_TrayWnd"), PCWSTR::null()) }.is_ok_and(|h| !h.0.is_null())
}

/// What decides where a tap of Ctrl+Shift goes.
pub fn tapped() -> wingosen_typing::own_mode::Tapped {
    let window = window();
    let tray = window.is_some();
    wingosen_typing::own_mode::Tapped {
        tray,
        tray_asks: window.is_some_and(|hwnd| !unsafe { GetPropW(hwnd, ASKS_FOR_TAPS) }.0.is_null()),
        elevated: crate::config::elevated(),
        blind: !tray && crate::langbar::sandboxed() && !sees_windows(),
        taken: crate::config::switch_key_taken() && (tray || !crate::config::windows_has_ctrl_shift()),
        alone: !tray && !crate::config::windows_has_ctrl_shift() && alone().unwrap_or(false),
    }
}

/// Asks the program to switch.
pub fn tell_switch_tap() {
    post(MSG_APP_SWITCH_TAP, 0);
}

/// Tells that another program rewrote a word typed in this thread.
pub fn tell_overwritten() {
    post(MSG_OVERWRITTEN, 0);
}

/// Posts a message about this thread; nothing happens when the program is not
/// running or the message is refused (an app container may not find it).
/// Gives the window it went to.
fn post(msg: u32, state: isize) -> Option<HWND> {
    let hwnd = window()?;
    let tid = unsafe { GetCurrentThreadId() };
    unsafe { PostMessageW(Some(hwnd), msg, WPARAM(tid as usize), LPARAM(state)) }.ok().map(|()| hwnd)
}
