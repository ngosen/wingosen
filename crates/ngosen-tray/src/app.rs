//! The hidden window, the notification-area icon and what reaches them.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, ProcessIdToSessionId, WTSRegisterSessionNotification, WTSUnRegisterSessionNotification};
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::{
    CreateMutexW, GetExitCodeThread, GetProcessIdOfThread, OpenThread, THREAD_QUERY_LIMITED_INFORMATION,
};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook};
use windows::Win32::UI::Input::Ime::{ImmDisableIME, ImmGetDefaultIMEWnd};
use wingosen_typing::hotkey::Hotkey;
use wingosen_typing::own_mode::{self, NO_KEY, SwitchKey};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, HKL, HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey,
    UnregisterHotKey,
};
use windows::Win32::UI::Shell::{
    NIF_ICON, NIF_INFO, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIIF_INFO, NIIF_NONE, NIIF_RESPECT_QUIET_TIME, NIIF_WARNING, NIM_ADD,
    NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NIN_BALLOONSHOW, NIN_BALLOONUSERCLICK, NIN_SELECT, NOTIFYICON_VERSION_4, NOTIFYICONDATAW, NOTIFY_ICON_INFOTIP_FLAGS, Shell_NotifyIconW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    ASFW_ANY, AllowSetForegroundWindow, AppendMenuW, CheckMenuRadioItem, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetMessageTime, WM_INPUTLANGCHANGEREQUEST, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, EVENT_SYSTEM_FOREGROUND, FindWindowW, GUITHREADINFO, GetClassNameW, GetForegroundWindow,
    GetGUIThreadInfo, GetMessageW, GetPropW, IsWindow, GetWindowThreadProcessId, KillTimer, MB_ICONINFORMATION, MB_ICONWARNING, MB_OK,
    MB_SETFOREGROUND, MESSAGEBOX_STYLE, MF_BYCOMMAND, MF_CHECKED, MF_POPUP, MF_SEPARATOR, MF_STRING, MSG,
    MSGFLT_ALLOW, MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
    RemovePropW, SetForegroundWindow, SetPropW, SetTimer, GetShellWindow, TPM_BOTTOMALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx,
    TranslateMessage, WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS, WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_HOTKEY, WM_INPUT,
    WM_DESTROY, WM_DPICHANGED, WM_ENDSESSION, WM_NULL, WM_QUERYENDSESSION, WM_SETTINGCHANGE, WM_THEMECHANGED, WM_TIMER, WM_WTSSESSION_CHANGE, WNDCLASSW, WS_POPUP,
    ChangeWindowMessageFilterEx, WTS_SESSION_LOCK, WTS_SESSION_UNLOCK,
};
use windows_core::{HSTRING, PCWSTR, w};

use crate::icons::{Icons, Look};
use crate::state::{self, Clicks, ListNews, Lock, PutBack, Selected, Threads};
use crate::update::{self, Version};
use crate::rivals::Why;
use crate::{clipboard, fetch, keywatch, methods, mode, profiles, rivals, savelog, sys};

/// The hidden window the DLL finds. Must match wingosen-tsf's tray.rs.
const WINDOW_CLASS: PCWSTR = w!("NgoSenTray");
/// Property of that window while the icon is there. Must match wingosen-tsf's
/// tray.rs.
const ICON_SHOWN: PCWSTR = w!("NgoSenIconShown");
/// Property of the window while the input method's button is the one V / E. Must match wingosen-tsf's
/// `BUTTON_ONLY`.
const BUTTON_ONLY: PCWSTR = w!("NgoSenButtonOnly");
/// From the DLL: wParam the thread id, lParam 1 on, 0 off. Must match
/// wingosen-tsf's tray.rs.
const MSG_STATE: u32 = WM_APP + 0x100;
/// From the DLL's menu: save the typing log. Must match wingosen-tsf's
/// tray.rs.
const MSG_SAVE_LOG: u32 = WM_APP + 0x101;
/// From the DLL: wParam a thread that ended with Ngo Sen still chosen. Must
/// match wingosen-tsf's tray.rs.
const MSG_ENDED: u32 = WM_APP + 0x102;
/// The settings window's "Gõ tiếng Việt" switch. It asks with its window in
/// wParam, and is then told each state: wParam 1 on, 0 off, lParam 0, or for a
/// switch it asked for 1 when Windows refused and 2 when the window in front
/// did not follow. To switch: wParam 1 on, 0 off, lParam its
/// window. Must match ngosen-settings/src/ui/typing.rs.
const MSG_ASK_TYPING: u32 = WM_APP + 0x103;
const MSG_TYPING: u32 = WM_APP + 0x104;
const MSG_SET_TYPING: u32 = WM_APP + 0x105;
/// From the DLL: another program just rewrote a word typed in the thread in
/// wParam. Must match wingosen-tsf's tray.rs.
const MSG_OVERWRITTEN: u32 = WM_APP + 0x106;
/// From the DLL: Ctrl+Shift was tapped in an app run as administrator, whose keys Windows hides from
/// this program. Must match wingosen-tsf's tray.rs, as the next two.
const MSG_APP_SWITCH_TAP: u32 = WM_APP + 0x107;
/// From the DLL: the thread in wParam follows the UniKey style's mode.
const MSG_FOLLOWS_MODE: u32 = WM_APP + 0x108;
/// The input method's button was clicked, to switch V / E. Must match wingosen-tsf's `MSG_BUTTON`.
const MSG_BUTTON: u32 = WM_APP + 0x109;
/// An item of the button's menu that is this program's to do; wParam: 1 exit, 2 the newer version.
/// Must match wingosen-tsf's `MSG_COMMAND`.
const MSG_COMMAND: u32 = WM_APP + 0x10A;
/// Property of the window: a newer version, for the button's menu. Must match wingosen-tsf's `NEWER`.
const NEWER: PCWSTR = w!("NgoSenNewer");
/// Set on this window while it wants `MSG_APP_SWITCH_TAP`.
const ASKS_FOR_TAPS: PCWSTR = w!("NgoSenAsksForTaps");
/// The switch key taken from Windows while this program runs (`own_mode::SwitchKey::saved`).
const TAKEN: PCWSTR = w!("SwitchTapTaken");
/// 1 while the UniKey style types English, for the next start.
const ENGLISH: PCWSTR = w!("OwnModeEnglish");
/// Saves asked for closer together than this are dropped: the message may
/// come from any app, and each save writes a file.
const SAVE_GAP: Duration = Duration::from_secs(3);
/// From the notification-area icon.
const MSG_ICON: u32 = WM_APP + 1;
/// From the settings watch: a setting was saved.
const MSG_SETTINGS: u32 = WM_APP + 2;
/// The id of the user's own switch key among this window's hot keys.
const HOTKEY_SWITCH: i32 = 1;
/// From the `--check-update` copy: wParam major << 16 | minor, lParam
/// patch + 1; both 0 when the check failed.
const MSG_UPDATE: u32 = WM_APP + 3;
/// From the language watch: Windows' keyboard list changed.
const MSG_LANGUAGES: u32 = WM_APP + 4;
/// From the switch key watch: Windows' own keys changed.
const MSG_SWITCH_KEYS: u32 = WM_APP + 5;
/// From the clipboard's thread: a conversion ended.
const MSG_CONVERTED: u32 = WM_APP + 6;
const ICON_ID: u32 = 1;
/// Carries a notice while the user hides the icon: Windows shows none without
/// an icon.
const NOTICE_ICON_ID: u32 = 2;
/// NIN_SELECT with NINF_KEY: Space or Enter on the focused icon.
const NIN_KEYSELECT: u32 = NIN_SELECT | 1;

const TIMER_FIX: usize = 1;
const TIMER_RECHECK: usize = 2;
const TIMER_RIVALS: usize = 3;
const TIMER_PLACE: usize = 4;
/// A notice held back behind a warning, shown once the warning's gap is over.
const TIMER_NOTICE: usize = 5;
const TIMER_UNLOCK: usize = 6;
const TIMER_WATCH_LOCK: usize = 7;
/// "Thoát Ngó Sen" waits for the app to leave Ngo Sen.
const TIMER_EXIT: usize = 8;
/// A double-click on Windows 10 waits for the settings window (`keep_front`).
const TIMER_BACK: usize = 9;
/// The keyboard list changed: read once it is settled.
const TIMER_LIST: usize = 10;
/// Windows writes the list in several steps, and an install or this program's
/// own clean-up takes it apart and puts it together again.
const LIST_SETTLE_MS: u32 = 3000;
/// Ngo Sen off this shortly before the list lost it: Windows' doing, not a switch.
const WENT_OFF_WITH_LIST: Duration = Duration::from_secs(1);
/// 1 once the user was told that Ngo Sen is off the list, until it is back.
const REMOVAL_TOLD: PCWSTR = w!("KeyboardRemovalTold");
/// The language Ngo Sen was listed under as the session ended, 0 for none.
/// Good for one sign-in.
const LAST_LISTED: PCWSTR = w!("KeyboardLastListed");
/// Takes the notice's icon away again.
const TIMER_NOTICE_ICON: usize = 11;
/// Reads the state once more, SETTLE_MS after it changed: the first answer of
/// an app just come to may be out of date, and not every switch is reported.
const TIMER_SETTLED: usize = 12;
const SETTLE_MS: u32 = 150;
/// After a start, of this program or of the taskbar, `icon_watch` asks for what may not be there yet.
const TIMER_ICON: usize = 13;
/// Once, MERGE_MS after a start: a list left beside Windows' US keyboard, a style no longer offered,
/// goes to Ngo Sen alone. Not at once: Windows is still bringing the desktop up.
const TIMER_MERGE: usize = 14;
/// Started ahead of the desktop, the first try comes too early: `settle` goes on every SETTLE_START_MS,
/// SETTLE_TRIES times at most.
const TIMER_START: usize = 15;
const SETTLE_START_MS: u32 = 500;
const SETTLE_TRIES: u32 = 60;
const MERGE_MS: u32 = 10_000;
const MERGE_AGAIN_MS: u32 = 60_000;
const MERGE_TOLD: Duration = Duration::from_secs(60);
/// 1 once the settings program did it or left the list as it was on purpose: a user who puts the
/// US keyboard back keeps it. 2 while the move is under way, 0 after a failure: both are tried again
/// while the list is as it was. MOVED once it is done and the notice not shown yet.
const ONE_STYLE: PCWSTR = w!("OneStyle");
/// How often it was started: Windows may refuse the new list every time.
const ONE_STYLE_TRIES: PCWSTR = w!("OneStyleTries");
const ONE_STYLE_MOST: u32 = 3;
const MOVED: u32 = 3;
/// Longer than Windows keeps a notice on screen unless told otherwise. The
/// notice goes with its icon, from the notification centre too.
const NOTICE_ICON_MS: u32 = 30_000;
const BACK_EVERY_MS: u32 = 30;
/// How long an app may take to report a switch made here.
const GIVEN_WAIT: Duration = Duration::from_millis(1500);
/// How long an app may take to follow a switch made in the taskbar once it is
/// back in front (`switch_to`).
const CATCH_UP_WAIT: Duration = Duration::from_millis(300);
const BACK_WAIT: Duration = Duration::from_secs(8);
const EXIT_EVERY_MS: u32 = 50;
const EXIT_WAIT: Duration = Duration::from_secs(2);
/// Off for this long, past the recheck of a report (RECHECK_MS) and the news
/// of another window in front.
const EXIT_STEADY: Duration = Duration::from_millis(600);
const WATCH_LOCK_EVERY_MS: u32 = 5000;
const WATCH_LOCK_TRIES: u32 = 24;
/// How long after an unlock a switch to English is taken for Windows' own,
/// which came 42 to 850 ms after it (Windows 11 VM, 2026-12-18).
const UNLOCK_MS: u32 = 3000;
/// Explorer writes the icon's entry shortly after it is added: looked for
/// every two seconds, at most a minute.
const PLACE_EVERY_MS: u32 = 2000;
const PLACE_TRIES: u32 = 30;
/// Set once the icon was put on the taskbar: later the user's choice stands.
const PLACED: PCWSTR = w!("TrayIconPlaced");
/// PLACED from "Thoát Ngó Sen" until the program starts again: not 1, so the
/// DLL shows its own button, one loaded before an upgrade included.
const PLACED_BUT_EXITED: u32 = 2;
/// 1 for that same time. Must match ngosen-settings/src/checks.rs.
const EXITED: PCWSTR = w!("TrayExited");
/// The argument in the Run entry, which only a sign-in passes. Must match
/// installer/common.ps1 and ngosen-settings/src/startup.rs.
const SIGN_IN: &str = "--sign-in";
/// 1 from a first install until the user has said how to switch; the settings window asks and clears
/// it (ngosen-settings/src/checks.rs).
const ASKED: PCWSTR = w!("AskSwitching");
/// 1 when Ngo Sen was on as the last session ended, until the next start.
const LEFT_ON: PCWSTR = w!("TrayLeftOn");
/// After an "off" report: a thread that ended by then was closing, not
/// switching, and its report no longer counts for the app.
const RECHECK_MS: u32 = 500;
/// Lets a switch settle: Ngo Sen leaves a thread before Windows changes its
/// keyboard, so a check right away would see Vietnamese without Ngo Sen.
const FIX_DELAY_MS: u32 = 400;
/// Rivals are looked for when another window comes to the front, not on a
/// timer, so an idle machine never wakes the program; at most this often.
const RIVALS_EVERY: Duration = Duration::from_secs(10);
/// At most one warning in this time, should several start one by one.
const WARN_GAP: Duration = Duration::from_secs(30);
/// A program left running is told of again at most this often when it
/// rewrites words.
const OVERWRITE_GAP: Duration = Duration::from_secs(30 * 60);
/// The first update check waits this long after start: the network is often
/// not up yet at sign-in.
const UPDATE_FIRST: Duration = Duration::from_secs(120);
/// Whether a check is due is looked at, on a window change like the rival
/// scan, at most this often; a failed check is tried again after it.
const UPDATE_EVERY: Duration = Duration::from_secs(60 * 60);
/// A check that has not answered by then is taken as failed.
const UPDATE_WAIT: Duration = Duration::from_secs(120);
/// 0 turns the update check off; under HKLM it does so for every user.
const UPDATE_CHECK: PCWSTR = w!("UpdateCheck");
/// When the last answer came, in seconds since 1970.
const UPDATE_LAST_CHECK: PCWSTR = w!("UpdateLastCheck");
/// The latest release the last answer named, for the menu and Settings.
const UPDATE_LATEST: PCWSTR = w!("UpdateLatest");
/// The newest release the notice was shown for.
const UPDATE_ANNOUNCED: PCWSTR = w!("UpdateAnnounced");

const MENU_ABOUT: usize = 2;
const MENU_SETTINGS: usize = 3;
const MENU_MACROS: usize = 4;
const MENU_CAPITALS: usize = 5;
const MENU_CAP_MACROS: usize = 6;
const MENU_SAVE_LOG: usize = 7;
const MENU_RESTORE: usize = 8;
const MENU_DICTIONARY: usize = 9;
const MENU_UPDATE: usize = 10;
const MENU_EXIT: usize = 11;
const MENU_CONVERT: usize = 12;
const MENU_METHOD: usize = 100;
/// After the input methods, which run from MENU_METHOD.
const MENU_CHARSET: usize = 200;

/// The last balloon shown, so a click on it does what it says.
#[derive(Clone, Copy, PartialEq)]
enum Balloon {
    None,
    Rival,
    Update(Version),
    Removed,
    /// The list went to Ngo Sen alone by itself.
    Moved,
}

/// What a click on the icon switched away from.
#[derive(Clone, Copy)]
struct Before {
    app: HWND,
    on: bool,
    /// Another keyboard than Ngo Sen, and the mode under it, in the UniKey style.
    other: Option<bool>,
    layout: u32,
    /// With Ngo Sen still owed after an unlock, when it is.
    lock: Lock,
}

struct App {
    hwnd: HWND,
    win10: bool,
    /// Looks for the icon's entry so far (TIMER_PLACE).
    place_tries: u32,
    threads: Threads,
    icons: Option<Icons>,
    /// TrayIcon=hidden, and Ngo Sen listed under Vietnamese: no icon,
    /// everything else goes on.
    hidden: bool,
    /// Ngo Sen is the only keyboard of the English language it is listed under.
    alone: bool,
    /// Windows took the icon.
    icon_there: bool,
    /// Looks since the last start (TIMER_ICON).
    icon_looks: u32,
    /// The input method's button in the input indicator is the one V / E: no icon here either.
    button_only: bool,
    /// An app in front reported Ngo Sen on since the taskbar started: its button is in the input indicator.
    button_there: bool,
    /// An app told it is on Ngo Sen since this program started: what was saved before a sign-in says
    /// nothing.
    button_told: bool,
    /// What the icon shows: V when true, and the charset its tip names.
    /// None until it is added.
    shown: Option<(bool, &'static str)>,
    /// Ngo Sen is off Windows' keyboard list: no switch can reach it.
    removed: bool,
    overwritten: state::Overwritten,
    /// Off the list since before this sign-in or just after it, and not by the user.
    lost: Option<u16>,
    /// The language Ngo Sen was under when the list was last read, None for none.
    listed_under: Option<u16>,
    /// When this program was started by the sign-in.
    signed_in_at: Option<Instant>,
    /// Windows' settings were in front since then.
    settings_seen: bool,
    /// Whether Ngo Sen was on as it went off the list: Windows goes to another keyboard with it.
    on_before_loss: Option<bool>,
    /// When it last went off: an app can tell so before Windows tells of the list.
    went_off: Option<Instant>,
    /// The last repair of the list, which may still run.
    repair: Option<std::process::Child>,
    /// The move to Ngo Sen alone was started and the user not told yet.
    merging: Option<Instant>,
    /// The mode the apps were not told yet: Windows was not ready to take it.
    mode_due: bool,
    settle_tries: u32,
    /// The language Ngo Sen is listed under; Vietnamese while it is in none.
    home: u16,
    /// The UniKey style's own mode is English; the keyboard says nothing of it.
    english: bool,
    /// Whether the keyboard typed with is Ngo Sen, whatever the mode; `on` in the Windows style.
    ours: bool,
    /// The field's thread when this program last switched it to Ngo Sen.
    given_to: Option<u32>,
    /// Listens for the switch key taken from Windows, in the UniKey style.
    keys: Option<keywatch::KeyWatch>,
    /// Windows' value when it refused to let go of the key: not asked again until it changes.
    refused: Option<String>,
    /// Since when `last_app` is in front.
    front_since: Instant,
    /// When this program last asked for Ngo Sen's keyboard.
    asked_ours: Option<Instant>,
    /// The last window typed in, outside the taskbar and this program: a
    /// click on the icon makes the taskbar the foreground window.
    last_app: HWND,
    fg_pid: u32,
    /// The taskbar or desktop window the keyboard was switched in while it had
    /// the focus, when Windows keeps one keyboard for all windows: read in
    /// place of the last app, which follows only when the user returns to it.
    switched_in_shell: Option<HWND>,
    /// Whether the Windows 10 fix-up was tried since the field last changed,
    /// so a window Ngo Sen cannot reach is not asked again and again.
    tried: bool,
    /// Whether Ngo Sen was on when last seen off the plain Vietnamese entry:
    /// that entry is left the way the user was going (see `fix_up`).
    on_before_plain: bool,
    /// Ngo Sen's state as last read, also when the icon could not show it.
    on: bool,
    /// `on` when it was last read once more; None before that.
    stood: Option<bool>,
    lock: Lock,
    clicks: Clicks<Before>,
    /// What to put back once the settings window is in front, and since when.
    back: Option<(Option<Before>, Instant)>,
    /// The app "Thoát Ngó Sen" switched to English, and when.
    exiting: Option<(HWND, Instant)>,
    /// Since when the field has been off Ngo Sen during that.
    off_since: Option<Instant>,
    /// The settings window to tell of changes, and what it was told last.
    settings: HWND,
    told: Option<bool>,
    /// A switch to check: the window it was for, the state, and the settings
    /// window to tell, as another may ask meanwhile.
    asked: Option<(HWND, bool, HWND)>,
    unlocked_at: Instant,
    /// After a sign-in, until Ngo Sen is seen in a window (TIMER_UNLOCK).
    sign_in: state::SignIn,
    /// Whether Ngo Sen was on when Windows asked to end the session.
    ending: Option<bool>,
    /// The session is ending: the switch key stays with Windows.
    session_over: bool,
    /// This program's last switch, until the app reports it, and the layout it went to off Ngo Sen.
    given: Option<(Instant, Option<u32>)>,
    /// That switch, with Ngo Sen listed under English: an app may take it back.
    held: state::Held,
    /// The window that switch was for.
    held_in: HWND,
    /// When Windows was last asked to switch, in ms.
    asked_at: u64,
    /// Failed tries to be told of locking (TIMER_WATCH_LOCK).
    watch_tries: u32,
    /// SwitchHotkey as last acted on, whether Windows gave the chord or not.
    hotkey: Option<String>,
    warned: Vec<&'static str>,
    last_warn: Option<Instant>,
    /// When a rewritten word was last told of.
    last_overwrite: Option<Instant>,
    last_scan: Instant,
    taskbar_created: u32,
    balloon: Balloon,
    /// When the update check may next be looked at.
    update_next: Instant,
    /// When the `--check-update` copy was started, until it answers.
    checking: Option<Instant>,
    /// A notice held back while a warning about another input method shows.
    notice_waiting: Option<Version>,
}

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
}

/// Runs `f` on the program's state unless it is in use further up the
/// stack (a menu or a message box runs its own message loop).
fn with<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    APP.with(|a| a.try_borrow_mut().ok().and_then(|mut a| a.as_mut().map(f)))
}

pub fn main() {
    if std::env::args().nth(1).as_deref() == Some("--save-log") {
        // For the settings window and the DLL: the running copy saves; with
        // none running, this one saves and exits.
        // Saved here when the post fails too: the running copy may be closing.
        if let Ok(hwnd) = unsafe { FindWindowW(WINDOW_CLASS, PCWSTR::null()) }
            && !hwnd.0.is_null()
            && unsafe { PostMessageW(Some(hwnd), MSG_SAVE_LOG, WPARAM(0), LPARAM(0)) }.is_ok()
        {
            return;
        }
        unsafe {
            let _ = ImmDisableIME(u32::MAX);
        }
        save_log();
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--check-update") {
        // Started by the running copy: asks GitHub, tells it, and exits.
        // Turned off since it was started: nothing is sent.
        if !update_check_on() {
            return;
        }
        let found = fetch::latest();
        sys::log(&format!("tray: update check answered {found:?}"));
        if let Ok(hwnd) = unsafe { FindWindowW(WINDOW_CLASS, PCWSTR::null()) }
            && !hwnd.0.is_null()
        {
            let (w, l) = match found {
                Ok(v) => (((v.0 as usize) << 16) | v.1 as usize, v.2 as isize + 1),
                Err(_) => (0, 0),
            };
            let _ = unsafe { PostMessageW(Some(hwnd), MSG_UPDATE, WPARAM(w), LPARAM(l)) };
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--quit") {
        // For the installer: the running copy closes its icon and exits.
        if let Ok(hwnd) = unsafe { FindWindowW(WINDOW_CLASS, PCWSTR::null()) } {
            let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        }
        return;
    }
    // The task that starts this program ahead of the Run entry runs for every user: not for one who
    // switched the start at sign-in off.
    if std::env::args().nth(1).as_deref() == Some(SIGN_IN) && !sys::starts_at_sign_in() {
        return;
    }
    // One copy per sign-in; the handle is kept until the program exits.
    let mutex = unsafe { CreateMutexW(None, false, w!("Local\\NgoSenTray")) };
    if mutex.is_err() || unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return;
    }
    unsafe {
        // The input method would otherwise load into this program when its
        // menu takes the focus, and keep its word lists in memory.
        let _ = ImmDisableIME(u32::MAX);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let Some(hwnd) = create_window() else {
        sys::log("tray: no window");
        return;
    };
    if sys::dword(EXITED) == Some(1) {
        sys::set_dword(EXITED, 0);
    }
    if sys::dword(PLACED) == Some(PLACED_BUT_EXITED) {
        sys::set_dword(PLACED, 1);
    }
    let win10 = sys::windows_10();
    let taskbar_created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    unsafe {
        // Apps run with lower rights (app containers, low integrity) may
        // post the DLL's message only when this window allows it.
        let _ = ChangeWindowMessageFilterEx(hwnd, MSG_STATE, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(hwnd, MSG_SAVE_LOG, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(hwnd, MSG_ENDED, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(hwnd, MSG_OVERWRITTEN, MSGFLT_ALLOW, None);
        // Not MSG_APP_SWITCH_TAP, which only apps with higher rights send, nor MSG_COMMAND, which
        // would let an app container end this program.
        let _ = ChangeWindowMessageFilterEx(hwnd, MSG_FOLLOWS_MODE, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(hwnd, MSG_BUTTON, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(hwnd, taskbar_created, MSGFLT_ALLOW, None);
        // Told of a sign-out before the apps: as they close, windows left in
        // another keyboard come to the front and are read instead of the
        // user's (Windows 10, 2026-12-24). 0x3FF is the first an app may ask.
        let _ = windows::Win32::System::Threading::SetProcessShutdownParameters(0x3FF, 0);
    }
    let under = sys::ngosen_language();
    let lost = state::lost_between_sessions(
        under.map(|l| l.is_some()),
        sys::dword(LAST_LISTED),
        std::env::args().nth(1).as_deref() == Some(SIGN_IN),
    );
    let overwritten = sys::ngosen_overwritten();
    // Off the list, but about to be put back there.
    let home = overwritten.or(lost).unwrap_or_else(home_language);
    if sys::dword(LAST_LISTED).is_some_and(|l| l != 0) {
        sys::set_dword(LAST_LISTED, 0);
    }
    let removed = sys::ngosen_listed() == Some(false) && overwritten.is_none();
    let alone = profiles::alone(home).unwrap_or(false);
    let button_only = false;
    APP.with(|a| {
        *a.borrow_mut() = Some(App {
            hwnd,
            win10,
            place_tries: 0,
            icon_there: false,
            icon_looks: 0,
            threads: Threads::default(),
            icons: None,
            hidden: button_only || icon_hidden(home),
            alone,
            button_only,
            button_there: false,
            button_told: false,
            shown: None,
            removed,
            overwritten: state::Overwritten::default(),
            lost,
            listed_under: under.flatten(),
            signed_in_at: (std::env::args().nth(1).as_deref() == Some(SIGN_IN)).then(Instant::now),
            settings_seen: false,
            on_before_loss: None,
            went_off: None,
            repair: None,
            merging: None,
            mode_due: false,
            settle_tries: 0,
            home,
            english: false,
            ours: false,
            given_to: None,
            keys: None,
            refused: None,
            front_since: Instant::now(),
            asked_ours: None,
            last_app: HWND::default(),
            fg_pid: 0,
            switched_in_shell: None,
            tried: false,
            on_before_plain: false,
            on: false,
            stood: None,
            clicks: Clicks::default(),
            back: None,
            exiting: None,
            off_since: None,
            settings: HWND::default(),
            told: None,
            asked: None,
            lock: Lock::default(),
            unlocked_at: Instant::now(),
            sign_in: Default::default(),
            ending: None,
            session_over: false,
            given: None,
            held: Default::default(),
            held_in: HWND::default(),
            asked_at: 0,
            watch_tries: 0,
            hotkey: None,
            warned: Vec::new(),
            last_warn: None,
            last_overwrite: None,
            last_scan: Instant::now(),
            taskbar_created,
            balloon: Balloon::None,
            update_next: Instant::now() + UPDATE_FIRST,
            checking: None,
            notice_waiting: None,
        })
    });
    let hook: HWINEVENTHOOK = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_foreground_event),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    // The icon follows TrayIcon and OutputCharset as soon as they are saved.
    let target = hwnd.0 as usize;
    sys::watch_settings(move || {
        let _ = unsafe { PostMessageW(Some(HWND(target as *mut _)), MSG_SETTINGS, WPARAM(0), LPARAM(0)) };
    });
    sys::watch_languages(move || {
        let _ = unsafe { PostMessageW(Some(HWND(target as *mut _)), MSG_LANGUAGES, WPARAM(0), LPARAM(0)) };
    });
    sys::watch_switch_keys(move || {
        let _ = unsafe { PostMessageW(Some(HWND(target as *mut _)), MSG_SWITCH_KEYS, WPARAM(0), LPARAM(0)) };
    });
    sys::log(&format!("tray: started, windows 10 {win10}, hook {}", !hook.is_invalid()));
    sys::log(&format!(
        "tray: Ngo Sen listed {:?}, plain Vietnamese keyboard listed {}, in the session {}",
        sys::ngosen_listed(),
        sys::plain_vietnamese_listed(),
        sys::session_keyboards()
    ));
    if sys::plain_vietnamese_listed() {
        let started = sys::remove_plain_vietnamese();
        sys::log(&format!("tray: plain Vietnamese keyboard listed, removing it: {started}"));
    }
    with(|app| {
        app.add_icon();
        app.watch_icon();
        app.merge_styles_later();
        app.watch_lock();
        app.follow_hotkey();
        app.enter_style(true);
        app.signed_in();
        if !app.settle() {
            unsafe { SetTimer(Some(hwnd), TIMER_START, SETTLE_START_MS, None) };
        }
        app.foreground(unsafe { GetForegroundWindow() });
        app.check_rivals();
    });
    if sys::dword(ASKED) == Some(1) {
        run_settings(&["--welcome"]);
    }
    sys::trim_memory();

    let mut msg = MSG::default();
    while unsafe { GetMessageW(&mut msg, None, 0, 0) }.as_bool() {
        unsafe {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    if let Ok(m) = mutex {
        let _ = unsafe { CloseHandle(m) };
    }
}

fn create_window() -> Option<HWND> {
    let instance = unsafe { GetModuleHandleW(None) }.ok()?;
    let class = WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: instance.into(), lpszClassName: WINDOW_CLASS, ..Default::default() };
    if unsafe { RegisterClassW(&class) } == 0 {
        return None;
    }
    // Top-level, not message-only: FindWindow and the taskbar's
    // TaskbarCreated broadcast reach only top-level windows. Never shown.
    unsafe {
        CreateWindowExW(
            Default::default(),
            WINDOW_CLASS,
            w!("Ngó Sen"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )
    }
    .ok()
}

unsafe extern "system" fn on_foreground_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    _object: i32,
    _child: i32,
    _thread: u32,
    _time: u32,
) {
    with(|app| app.foreground(hwnd));
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        MSG_STATE => {
            with(|app| app.reported(wparam.0 as u32, lparam.0 != 0));
            LRESULT(0)
        }
        MSG_ENDED => {
            with(|app| app.ended(wparam.0 as u32));
            LRESULT(0)
        }
        MSG_FOLLOWS_MODE => {
            with(|app| app.threads.follows(wparam.0 as u32, process_of_thread(wparam.0 as u32)));
            LRESULT(0)
        }
        MSG_APP_SWITCH_TAP => {
            // Any app may post it: only while asked for.
            if !unsafe { GetPropW(hwnd, ASKS_FOR_TAPS) }.0.is_null() {
                hotkey_pressed();
            }
            LRESULT(0)
        }
        WM_INPUT => {
            let now = sent_at();
            if with(|app| app.keys.as_mut().is_some_and(|k| k.input(lparam, now))).unwrap_or(false) {
                hotkey_pressed();
            }
            // Windows frees the input there.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        MSG_BUTTON => {
            // Also while Windows 11 has the icon behind the arrow.
            if with(|app| app.home != state::LANG_VI).unwrap_or(false) {
                sys::log("tray: button clicked");
                toggle();
            }
            LRESULT(0)
        }
        MSG_COMMAND => {
            if with(|app| app.button_only).unwrap_or(false) {
                sys::log(&format!("tray: menu command {}", wparam.0));
                match wparam.0 {
                    1 => exit(),
                    2 => {
                        if let Some(v) = known_update() {
                            open_release(v);
                        }
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        MSG_OVERWRITTEN => {
            with(|app| app.overwritten());
            LRESULT(0)
        }
        MSG_ASK_TYPING => {
            with(|app| {
                app.settings = HWND(wparam.0 as *mut _);
                app.told = None;
                app.tell_settings(0);
            });
            LRESULT(0)
        }
        MSG_SET_TYPING => {
            // For the window in front: that one, unless the user left it at
            // once. The switch is for the whole session, so the app gone
            // back to follows.
            let on = wparam.0 != 0;
            let mut front = unsafe { GetForegroundWindow() };
            if front.0.is_null() || front == hwnd || shell_window(front) {
                front = with(|app| app.last_app).unwrap_or_default();
            }
            let done = switch_to(front, on, None);
            let from = HWND(lparam.0 as *mut _);
            with(|app| {
                app.settings = from;
                app.told = None;
                app.tell_settings(!done as isize);
                // Read again once the window has had time to follow.
                app.asked = done.then_some((front, on, from));
                unsafe { SetTimer(Some(app.hwnd), TIMER_RECHECK, RECHECK_MS, None) };
            });
            LRESULT(0)
        }
        WM_WTSSESSION_CHANGE => {
            with(|app| match wparam.0 as u32 {
                WTS_SESSION_LOCK => app.locked(),
                WTS_SESSION_UNLOCK => app.unlocked(),
                _ => {}
            });
            LRESULT(0)
        }
        WM_QUERYENDSESSION => {
            // Apps close after this, and what they leave says nothing.
            with(|app| app.ending = Some(app.users_state()));
            LRESULT(1)
        }
        WM_ENDSESSION => {
            with(|app| app.session_ends(wparam.0 != 0));
            LRESULT(0)
        }
        MSG_SAVE_LOG => {
            save_log_soon();
            LRESULT(0)
        }
        MSG_CONVERTED => {
            converted();
            LRESULT(0)
        }
        MSG_ICON => {
            // NOTIFYICON_VERSION_4: the event in the low word, the anchor
            // point in wParam.
            let event = (lparam.0 as u32) & 0xFFFF;
            let pt = POINT { x: (wparam.0 & 0xFFFF) as i16 as i32, y: ((wparam.0 >> 16) & 0xFFFF) as i16 as i32 };
            if matches!(event, NIN_SELECT | NIN_KEYSELECT | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_LBUTTONDBLCLK) {
                sys::log(&format!("tray: icon event {event:#x} at {} ms", unsafe { GetTickCount64() }));
            }
            match event {
                NIN_SELECT => match with(|app| app.clicks.select()) {
                    Some(Selected::Double(before)) => double_click(before),
                    Some(Selected::Told) => {}
                    _ => toggle(),
                },
                NIN_KEYSELECT => toggle(),
                WM_LBUTTONDOWN => {
                    with(|app| app.clicks.pressed(false, unsafe { GetTickCount64() }));
                }
                WM_LBUTTONDBLCLK => {
                    with(|app| app.clicks.pressed(true, unsafe { GetTickCount64() }));
                }
                // Windows 10 does not always tell the second click as a
                // selection too.
                WM_LBUTTONUP => {
                    if let Some(Some(before)) = with(|app| if app.win10 { app.clicks.released() } else { None }) {
                        double_click(before);
                    }
                }
                WM_CONTEXTMENU => show_menu(hwnd, pt),
                // Also from the notification centre after the balloon left
                // the screen: the last one shown is the one clicked.
                // Shown, not only handed over: Windows drops a balloon during
                // quiet time (NIIF_RESPECT_QUIET_TIME), and it stays due then.
                NIN_BALLOONSHOW => {
                    match with(|app| app.balloon) {
                        Some(Balloon::Update(v)) => {
                            sys::set_string(UPDATE_ANNOUNCED, &v.to_string());
                            sys::log(&format!("tray: notice for {v} shown"));
                        }
                        Some(Balloon::Moved) => {
                            sys::set_dword(ONE_STYLE, 1);
                            sys::log("tray: notice of the move shown");
                        }
                        Some(Balloon::Removed) => {
                            sys::set_dword(REMOVAL_TOLD, 1);
                            sys::log("tray: notice of the removal shown");
                        }
                        _ => {}
                    }
                }
                NIN_BALLOONUSERCLICK => {
                    match with(|app| {
                        app.end_notice();
                        std::mem::replace(&mut app.balloon, Balloon::None)
                    }) {
                        Some(Balloon::Update(v)) => open_release(v),
                        // Right whatever happened since: the page looks again.
                        Some(Balloon::Removed | Balloon::Rival) => open_check(),
                        Some(Balloon::Moved) => {
                            run_settings(&[]);
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            LRESULT(0)
        }
        WM_TIMER => {
            match wparam.0 {
                TIMER_EXIT => exit_when_off(hwnd),
                TIMER_BACK => put_back(hwnd),
                TIMER_FIX => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_FIX);
                    }
                    with(|app| app.fix_up());
                }
                TIMER_RECHECK => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_RECHECK);
                    }
                    with(|app| {
                        app.threads.retain(thread_alive);
                        app.show(false);
                        if let Some((window, on, from)) = app.asked.take()
                            && on != app.typing_on_in(window)
                        {
                            app.settings = from;
                            app.told = None;
                            app.tell_settings(2);
                        }
                    });
                }
                TIMER_WATCH_LOCK => {
                    with(|app| app.watch_lock());
                }
                TIMER_UNLOCK => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_UNLOCK);
                    }
                    with(|app| {
                        app.show(false);
                        if app.sign_in.look(app.field().0 != 0) {
                            app.lock.signed_in();
                            app.unlocked_at = Instant::now();
                            unsafe { SetTimer(Some(hwnd), TIMER_UNLOCK, UNLOCK_MS, None) };
                            app.show(false);
                            return;
                        }
                        // Off by the reports: Windows may have gone to its own
                        // Vietnamese keyboard, which the layout does not tell.
                        // By the layout: the reports may be out of date.
                        let hkl = app.field().2;
                        let off = !app.ours
                            || (app.home == state::LANG_VI && hkl != 0 && (hkl & 0xFFFF) as u16 != state::LANG_VI);
                        if app.lock.settled() && off {
                            let done = app.keyboard_ours();
                            sys::log(&format!("tray: unlock settled without Ngo Sen, back to it: {done:?}"));
                        }
                    });
                }
                TIMER_PLACE => {
                    // Explorer may keep a new icon's entry in memory until it
                    // saves (sign-out at the latest): then the next start
                    // tries again, and only a found entry is marked done.
                    let found = with(|app| {
                        app.place_tries += 1;
                        let found = sys::show_icon_on_taskbar();
                        sys::log(&format!("tray: icon placed on the taskbar: {found:?}, try {}", app.place_tries));
                        (found, app.place_tries >= PLACE_TRIES)
                    });
                    if let Some((found, last)) = found
                        && (found != Some(false) || last)
                    {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_PLACE);
                        }
                        if found == Some(true) {
                            sys::set_dword(PLACED, 1);
                        }
                    }
                }
                TIMER_NOTICE => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_NOTICE);
                    }
                    with(|app| {
                        if let Some(v) = app.notice_waiting {
                            app.announce(v);
                        }
                    });
                }
                TIMER_START => {
                    if with(|app| app.settle()) != Some(false) {
                        unsafe {
                            let _ = KillTimer(Some(hwnd), TIMER_START);
                        }
                    }
                }
                TIMER_MERGE => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_MERGE);
                    }
                    with(|app| app.merge_styles());
                }
                TIMER_ICON => {
                    with(|app| app.icon_look());
                }
                TIMER_NOTICE_ICON => {
                    with(|app| app.end_notice());
                }
                TIMER_SETTLED => {
                    with(|app| {
                        app.show(false);
                        let _ = unsafe { KillTimer(Some(hwnd), TIMER_SETTLED) };
                        // Locked, nothing was read.
                        if !app.lock.locked() {
                            app.stood = Some(app.on);
                        }
                    });
                }
                TIMER_LIST => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_LIST);
                    }
                    with(|app| app.list_changed());
                }
                TIMER_RIVALS => {
                    unsafe {
                        let _ = KillTimer(Some(hwnd), TIMER_RIVALS);
                    }
                    with(|app| app.check_rivals());
                }
                _ => {}
            }
            LRESULT(0)
        }
        MSG_SETTINGS => {
            with(|app| {
                app.follow_hidden();
                app.tell_newer();
                app.show(true);
                app.follow_hotkey();
                app.follow_switch_key();
            });
            LRESULT(0)
        }
        WM_HOTKEY if wparam.0 as i32 == HOTKEY_SWITCH => {
            hotkey_pressed();
            LRESULT(0)
        }
        MSG_SWITCH_KEYS => {
            with(|app| app.follow_switch_key());
            LRESULT(0)
        }
        MSG_LANGUAGES => {
            with(|app| {
                if app.on_before_loss.is_none() && sys::ngosen_listed() == Some(false) {
                    app.on_before_loss = Some(app.on || app.lock.owed() || app.went_off.is_some_and(|t| t.elapsed() < WENT_OFF_WITH_LIST));
                }
            });
            // Each change starts the wait again.
            unsafe { SetTimer(Some(hwnd), TIMER_LIST, LIST_SETTLE_MS, None) };
            LRESULT(0)
        }
        MSG_UPDATE => {
            let found = (lparam.0 != 0).then(|| {
                Version((wparam.0 >> 16) as u16, (wparam.0 & 0xFFFF) as u16, (lparam.0 - 1) as u16)
            });
            with(|app| app.update_answered(found));
            LRESULT(0)
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED | WM_DPICHANGED => {
            // A lighter taskbar, another scale, or TrayIcon changed; the input indicator, too.
            with(|app| {
                app.follow_hidden();
                app.show(true);
            });
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_CLOSE => {
            unsafe {
                let _ = WTSUnRegisterSessionNotification(hwnd);
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            with(|app| {
                app.leave_style(true);
                app.end_notice();
                app.remove_icon();
                unsafe {
                    let _ = RemovePropW(hwnd, ICON_SHOWN);
                    let _ = RemovePropW(hwnd, BUTTON_ONLY);
                    let _ = RemovePropW(hwnd, NEWER);
                }
                app.tell_icon("gone");
            });
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => {
            let created = with(|app| app.taskbar_created).unwrap_or(0);
            if created != 0 && msg == created {
                // Explorer restarted and forgot the icon.
                with(|app| {
                    app.shown = None;
                    app.icon_there = false;
                    // The new taskbar has no button until an app tells again.
                    app.button_there = false;
                    app.follow_hidden();
                    app.add_icon();
                    app.follow_hidden();
                    app.watch_icon();
                });
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
    }
}

impl App {
    fn data(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.hwnd,
            uID: ICON_ID,
            ..Default::default()
        }
    }

    /// The icon, or none when the user hides it.
    fn add_icon(&mut self) {
        if self.button_only {
            unsafe {
                let _ = RemovePropW(self.hwnd, ICON_SHOWN);
                let _ = SetPropW(self.hwnd, BUTTON_ONLY, Some(HANDLE(1 as *mut _)));
            }
            self.tell_newer();
            self.tell_icon("left to the button");
            self.show(true);
            return;
        }
        let _ = unsafe { RemovePropW(self.hwnd, BUTTON_ONLY) };
        if self.hidden {
            // DLLs loaded before an upgrade show their own button while this
            // is not set.
            let _ = unsafe { SetPropW(self.hwnd, ICON_SHOWN, Some(HANDLE(1 as *mut _))) };
            sys::log("tray: icon hidden by the user");
            self.show(true);
            return;
        }
        let mut data = self.data();
        data.uFlags = NIF_MESSAGE;
        data.uCallbackMessage = MSG_ICON;
        // A busy taskbar can add it and still answer too late: then it is there to be changed.
        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data).as_bool() || Shell_NotifyIconW(NIM_MODIFY, &data).as_bool() };
        // With ICON_SHOWN below: a picture it already has is given once more.
        self.shown = None;
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        // Without it a click on the icon is not understood.
        self.icon_there = added && unsafe { Shell_NotifyIconW(NIM_SETVERSION, &data) }.as_bool();
        sys::log(&format!("tray: icon added {added}"));
        // Until it has a picture (`set_icon`).
        let _ = unsafe { RemovePropW(self.hwnd, ICON_SHOWN) };
        self.show(true);
        // Windows 11 hides a new icon behind the overflow arrow, and Ngo Sen
        // has no other icon there: shown once, then left to the user.
        if added && !self.win10 && sys::dword(PLACED).is_none() {
            unsafe { SetTimer(Some(self.hwnd), TIMER_PLACE, PLACE_EVERY_MS, None) };
        }
    }

    /// Asked now; as last known when Windows does not tell.
    fn is_alone(&self) -> bool {
        profiles::alone(self.home).unwrap_or(self.alone)
    }

    /// Right after a sign-in nothing is in front, no app has the keyboard, and Windows draws an X where
    /// V / E goes: the desktop takes it, as after a click on it. Started ahead of the desktop, neither
    /// that nor telling the mode works at once. Whether nothing is left to try.
    fn settle(&mut self) -> bool {
        self.settle_tries += 1;
        let mut front = !unsafe { GetForegroundWindow() }.0.is_null();
        if !front {
            let desktop = unsafe { GetShellWindow() };
            front = !desktop.0.is_null() && unsafe { SetForegroundWindow(desktop) }.as_bool();
            if front || self.settle_tries == 1 {
                sys::log(&format!("tray: nothing in front, the desktop takes the keyboard: {front}, try {}", self.settle_tries));
            }
        }
        if self.mode_due && self.home != state::LANG_VI && !self.removed {
            self.mode_due = mode::set_english(self.english).is_err();
            if !self.mode_due {
                sys::log(&format!("tray: own mode told late, English {}, try {}", self.english, self.settle_tries));
            }
        }
        (front && !self.mode_due) || self.settle_tries >= SETTLE_TRIES
    }

    /// Whether the list is in the style no longer offered.
    fn beside_windows(&self) -> bool {
        self.home != state::LANG_VI && !self.removed && !self.is_alone()
    }

    fn merge_styles_later(&self) {
        if sys::dword(ONE_STYLE) != Some(1) {
            unsafe { SetTimer(Some(self.hwnd), TIMER_MERGE, MERGE_MS, None) };
        }
    }

    fn merge_styles(&mut self) {
        // Two at once would write the whole list from different readings.
        let busy = self.repair.as_mut().is_some_and(|r| matches!(r.try_wait(), Ok(None)));
        // The settings window writes the list too, when the user picks a style: the next start tries.
        let open = !self.settings.0.is_null() && unsafe { IsWindow(Some(self.settings)) }.as_bool();
        let tries = sys::dword(ONE_STYLE_TRIES).unwrap_or(0);
        let done = sys::dword(ONE_STYLE);
        if done == Some(MOVED) {
            // Moved in a session that ended before Windows showed the notice. Not moved again: a US
            // keyboard put back since is the user's own choice.
            if self.is_alone() { self.tell_moved() } else { sys::set_dword(ONE_STYLE, 1) }
            return;
        }
        if done == Some(1) || tries >= ONE_STYLE_MOST {
            return;
        }
        if busy || open {
            // Once they are through.
            unsafe { SetTimer(Some(self.hwnd), TIMER_MERGE, MERGE_AGAIN_MS, None) };
            return;
        }
        if !self.beside_windows() {
            if done == Some(2) && self.alone {
                sys::set_dword(ONE_STYLE, MOVED);
                self.tell_moved();
            } else if self.home == state::LANG_VI || profiles::alone(self.home) == Some(true) {
                // Nothing to move: a US keyboard put beside Ngo Sen later is the user's own choice.
                sys::set_dword(ONE_STYLE, 1);
            }
            return;
        }
        sys::set_dword(ONE_STYLE_TRIES, tries + 1);
        self.repair = start_settings(&["--one-style"]).ok();
        self.merging = self.repair.is_some().then(Instant::now);
        sys::log(&format!("tray: moving to Ngo Sen alone, started {}", self.merging.is_some()));
    }

    /// ONE_STYLE stays MOVED until Windows shows the notice: quiet time may hold it back.
    fn tell_moved(&mut self) {
        // From an icon of its own: the tray icon goes once an app shows the button, and a notice
        // goes with its icon.
        self.follow_hidden();
        let hidden = std::mem::replace(&mut self.hidden, true);
        let shown = self.notify(
            "Ngó Sen: còn một chữ V / E cạnh đồng hồ",
            "“Kiểu UniKey” nay là “Chỉ Ngó Sen”: bàn phím tiếng Anh của Windows đã được cất đi. Đổi lại ở Cài đặt › Gõ chữ.",
            NIIF_INFO | NIIF_RESPECT_QUIET_TIME,
        );
        self.hidden = hidden;
        if shown {
            self.balloon = Balloon::Moved;
        }
        sys::log(&format!("tray: told of the move to Ngo Sen alone: {shown}"));
    }

    fn watch_icon(&mut self) {
        self.icon_looks = 0;
        unsafe { SetTimer(Some(self.hwnd), TIMER_ICON, state::ICON_LOOK_MS, None) };
    }

    /// At sign-in the taskbar may be too busy to take the icon, its input indicator not shown yet, and
    /// the keyboards not known.
    fn icon_look(&mut self) {
        self.icon_looks += 1;
        self.alone = self.is_alone();
        self.follow_hidden();
        // `shown`: its picture is taken apart from it.
        let missing = |app: &Self| !app.hidden && (!app.icon_there || app.shown.is_none());
        if missing(self) {
            if self.icon_there { self.show(true) } else { self.add_icon() }
        }
        if !state::look_again(self.icon_looks, missing(self)) {
            let _ = unsafe { KillTimer(Some(self.hwnd), TIMER_ICON) };
        }
    }

    /// The newer version, for the button's menu.
    fn tell_newer(&self) {
        match known_update().and_then(|v| wingosen_typing::pack_version(v.0, v.1, v.2)) {
            Some(v) => {
                let _ = unsafe { SetPropW(self.hwnd, NEWER, Some(HANDLE(v as *mut _))) };
            }
            None => {
                let _ = unsafe { RemovePropW(self.hwnd, NEWER) };
            }
        }
    }

    fn remove_icon(&mut self) {
        let data = self.data();
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
            let _ = KillTimer(Some(self.hwnd), TIMER_PLACE);
        }
        self.icon_there = false;
        self.shown = None;
    }

    /// Follows TrayIcon as soon as it is saved, and the place the input method's button has.
    fn follow_hidden(&mut self) {
        let button_only = wingosen_typing::button_only(self.alone, self.button_there, self.removed, sys::input_indicator());
        let hidden = button_only || icon_hidden(self.home);
        if (hidden, button_only) == (self.hidden, self.button_only) {
            return;
        }
        (self.hidden, self.button_only) = (hidden, button_only);
        if hidden {
            self.remove_icon();
        } else {
            self.end_notice();
        }
        self.add_icon();
    }

    /// Shows a notice from the icon, or from one of its own while that is
    /// hidden.
    fn notify(&mut self, title: &str, text: &str, flags: NOTIFY_ICON_INFOTIP_FLAGS) -> bool {
        let mut data = self.data();
        if self.hidden {
            self.end_notice();
            data.uID = NOTICE_ICON_ID;
            data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
            data.uCallbackMessage = MSG_ICON;
            data.hIcon = self.icons.as_ref().map(|i| i.v).unwrap_or_default();
            sys::fill(&mut data.szTip, "Ngó Sen");
            if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
                return false;
            }
            data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            unsafe {
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &data);
                SetTimer(Some(self.hwnd), TIMER_NOTICE_ICON, NOTICE_ICON_MS, None);
            }
        }
        data.uFlags = NIF_INFO;
        data.dwInfoFlags = flags;
        sys::fill(&mut data.szInfoTitle, title);
        sys::fill(&mut data.szInfo, text);
        unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool()
    }

    /// Takes the notice's own icon away, if there is one.
    fn end_notice(&mut self) {
        let mut data = self.data();
        data.uID = NOTICE_ICON_ID;
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_NOTICE_ICON);
            let _ = Shell_NotifyIconW(NIM_DELETE, &data);
        }
    }

    /// No app window came to the front yet, or it closed: right after
    /// sign-in, when the desktop and the taskbar are what is typed in.
    fn no_app(&self) -> bool {
        !unsafe { IsWindow(Some(self.last_app)) }.as_bool() || shell_window(self.last_app)
    }

    /// The field typed in: the focused window's thread in the last app
    /// window (not the taskbar a click just brought forward, unless the
    /// keyboard was switched there), and its keyboard layout.
    fn field(&self) -> (u32, u32, u32, HWND) {
        if let Some(shell) = self.shell_switched()
            && let Some((tid, pid, hkl)) = self.keyboard_in(shell)
        {
            return (tid, pid, hkl, shell);
        }
        // The window in front, when it is the app's: the remembered one may be
        // another window of it that was briefly in front (Windows 11 Notepad,
        // whose focus then sits on another thread; seen on the VM).
        let front = unsafe { GetForegroundWindow() };
        let front_pid = typing_process(front);
        let fg = if !front.0.is_null() && front_pid == self.fg_pid && (!shell_window(front) || self.no_app()) {
            front
        } else if unsafe { IsWindow(Some(self.last_app)) }.as_bool() {
            self.last_app
        } else {
            front
        };
        let mut pid = 0u32;
        let fg_tid = input_thread(fg, &mut pid);
        let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        let mut tid = fg_tid;
        if unsafe { GetGUIThreadInfo(fg_tid, &mut info) }.is_ok() && !info.hwndFocus.0.is_null() {
            tid = input_thread(info.hwndFocus, &mut pid);
        }
        let hkl = unsafe { GetKeyboardLayout(tid) }.0 as usize as u32;
        (tid, pid, hkl, fg)
    }

    /// What the DLL last reported for the field `field` gave.
    fn report(&self, tid: u32, pid: u32) -> Option<state::Report> {
        if self.shell_switched().is_some() {
            // Its own only: other threads of the shell keep older states.
            return self.threads.latest(tid, 0);
        }
        if pid == self.fg_pid { self.threads.latest(tid, pid) } else { None }
    }

    /// `switched_in_shell` while no app is in front. Checked each time:
    /// Windows does not tell every change of the front window.
    fn shell_switched(&self) -> Option<HWND> {
        self.switched_in_shell
            .filter(|&w| unsafe { IsWindow(Some(w)) }.as_bool() && !self.app_window(unsafe { GetForegroundWindow() }))
    }

    /// Whether a window is an app's: not the shell's, this program's (its
    /// menu) or the lock screen's.
    fn app_window(&self, hwnd: HWND) -> bool {
        if hwnd.0.is_null() || self.lock.locked() || shell_window(hwnd) {
            return false;
        }
        let pid = typing_process(hwnd);
        pid != std::process::id() && !lock_app(pid)
    }

    /// Whether the field is on Ngo Sen now; the icon may lag behind.
    fn typing_on(&self) -> bool {
        let (tid, pid, hkl, _) = self.field();
        let report = self.report(tid, pid);
        !self.english_in(tid, pid) && self.on_ours(tid, report, hkl)
    }

    /// Whether a field with this report and layout is on Ngo Sen, whatever the mode. Under English
    /// the layout does not tell: an app that has not reported yet is on the session's keyboard, unless
    /// Windows keeps one for each window: then only a field given Ngo Sen by this program is.
    fn on_ours(&self, tid: u32, report: Option<state::Report>, hkl: u32) -> bool {
        if self.home != state::LANG_VI && report.is_none() {
            // One keyboard for all windows: a field's own past says nothing.
            let one = sys::one_keyboard_for_all();
            let given = !one && self.given_to == Some(tid);
            return !self.removed && state::unreported_on(hkl, self.home, given, one && self.ours);
        }
        types_ngosen(report, hkl, !self.removed, self.home)
    }

    /// Whether an app types English by the mode. One that did not reopen since an update does not
    /// know the mode.
    fn english_in(&self, tid: u32, pid: u32) -> bool {
        self.english && !self.threads.deaf(tid, pid)
    }

    /// As `typing_on_in`, whatever the mode.
    fn ours_in(&self, window: HWND) -> bool {
        self.keyboard_in(window).is_some_and(|(tid, pid, hkl)| self.on_ours(tid, self.threads.latest(tid, pid), hkl))
    }

    /// Switches the session to Ngo Sen.
    fn keyboard_ours(&mut self) -> windows_core::Result<()> {
        self.asked_ours = Some(Instant::now());
        let done = profiles::activate_ngosen(self.home);
        // The Windows style reads it from the app alone.
        self.ours |= done.is_ok() && self.home != state::LANG_VI;
        done
    }

    /// The UniKey style begins: the mode as it was left, on Ngo Sen's keyboard. Nothing to do in
    /// the Windows style.
    fn enter_style(&mut self, starting: bool) {
        // Read before the key is taken below.
        let stood_in = own_mode::stands_in(None, Some(&sys::windows_layout_key()), sys::string(TAKEN).as_deref());
        self.follow_switch_key();
        if self.home == state::LANG_VI || self.removed {
            return;
        }
        self.english = sys::dword(ENGLISH) == Some(1);
        // The input method went on switching while this program was away.
        if starting && (stood_in || self.is_alone()) {
            self.english = mode::english().unwrap_or(self.english);
            sys::set_dword(ENGLISH, self.english as u32);
        }
        let told = mode::set_english(self.english);
        self.mode_due = told.is_err();
        // At sign-in `signed_in` does it, once the desktop is up.
        let signing_in = starting && std::env::args().nth(1).as_deref() == Some(SIGN_IN);
        let done = (!signing_in).then(|| self.keyboard_ours());
        sys::log(&format!("tray: own mode, English {}, told {told:?}, keyboard {done:?}", self.english));
    }

    /// The UniKey style ends, or this program does: Windows has its key back, and Ngo Sen types
    /// Vietnamese wherever it is chosen.
    fn leave_style(&mut self, ending: bool) {
        // Alone, the input method goes on switching in the apps: the mode stays, and so does the key,
        // which Windows would otherwise swallow with nothing to switch to.
        if ending && self.is_alone() {
            self.keys = None;
            return;
        }
        self.give_key_back();
        if std::mem::take(&mut self.english) {
            let told = mode::set_english(false);
            sys::log(&format!("tray: own mode left, told {told:?}"));
        }
    }

    /// In the UniKey style, takes over the key that Windows switches keyboards with, so that it
    /// switches the mode instead.
    fn follow_switch_key(&mut self) {
        if self.session_over {
            return;
        }
        let windows = sys::windows_layout_key();
        if self.refused.as_ref() == Some(&windows) {
            return;
        }
        self.refused = None;
        let taken = sys::string(TAKEN);
        let key = own_mode::users_key(&windows, taken.as_deref());
        let Some(key) = key.filter(|_| self.home != state::LANG_VI && !self.removed) else {
            // The settings window just moved it under English, or put it back there, and saved the key as
            // taken: `list_changed` follows.
            let moved = if self.removed { sys::ngosen_listed() == Some(true) } else { home_language() != self.home };
            if moved {
                return;
            }
            self.give_key_back();
            return;
        };
        if self.keys.as_ref().is_none_or(|k| k.key() != key) {
            self.keys = None;
            self.keys = keywatch::KeyWatch::start(self.hwnd, key);
            sys::log(&format!("tray: listening for {key:?}: {}", self.keys.is_some()));
            if self.keys.is_none() {
                self.give_key_back();
                return;
            }
        }
        if windows != NO_KEY {
            // First, so that the key is never lost: Windows' own value goes away next.
            sys::set_string(TAKEN, key.saved());
            if sys::string(TAKEN).as_deref() != Some(key.saved()) || !sys::set_windows_layout_key(NO_KEY) {
                sys::log("tray: the switch key could not be taken from Windows");
                self.keys = None;
                sys::set_string(TAKEN, "");
                self.refused = Some(windows);
                return;
            }
        }
        // The input method does not see Alt go down, so it can tell of Ctrl+Shift only.
        if key == SwitchKey::CtrlShift && !sys::elevated() {
            let _ = unsafe { SetPropW(self.hwnd, ASKS_FOR_TAPS, Some(HANDLE(1 as *mut _))) };
        } else {
            let _ = unsafe { RemovePropW(self.hwnd, ASKS_FOR_TAPS) };
        }
    }

    fn give_key_back(&mut self) {
        self.keys = None;
        let _ = unsafe { RemovePropW(self.hwnd, ASKS_FOR_TAPS) };
        let Some(taken) = sys::string(TAKEN).filter(|t| !t.is_empty()) else { return };
        let windows = sys::windows_layout_key();
        if windows == NO_KEY
            && let Some(key) = own_mode::users_key(&windows, Some(&taken))
        {
            let done = sys::set_windows_layout_key(key.windows());
            sys::log(&format!("tray: {key:?} given back to Windows: {done}"));
            if !done {
                return;
            }
        }
        sys::set_string(TAKEN, "");
    }

    /// Whether that window's app does not know the UniKey style's mode.
    fn deaf_in(&self, window: HWND) -> bool {
        self.keyboard_in(window).is_some_and(|(tid, pid, _)| self.threads.deaf(tid, pid))
    }

    fn set_english(&mut self, english: bool) -> windows_core::Result<()> {
        mode::set_english(english)?;
        self.english = english;
        sys::set_dword(ENGLISH, english as u32);
        Ok(())
    }

    /// As `typing_on`, for a window that may no longer be in front. A window
    /// that closed types nothing.
    fn typing_on_in(&self, window: HWND) -> bool {
        self.ours_in(window) && self.keyboard_in(window).is_some_and(|(tid, pid, _)| !self.english_in(tid, pid))
    }

    /// The thread, process and layout of a window's field.
    fn keyboard_in(&self, window: HWND) -> Option<(u32, u32, u32)> {
        let mut pid = 0u32;
        let mut tid = input_thread(window, &mut pid);
        if tid == 0 {
            return None;
        }
        let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
        if unsafe { GetGUIThreadInfo(tid, &mut info) }.is_ok() && !info.hwndFocus.0.is_null() {
            tid = input_thread(info.hwndFocus, &mut pid);
        }
        let hkl = unsafe { GetKeyboardLayout(tid) }.0 as usize as u32;
        Some((tid, pid, hkl))
    }

    /// Whether a window took a switch. Off needs the layout too: a closing
    /// thread may report off while the app stays on Ngo Sen.
    fn followed(&self, window: HWND, on: bool) -> bool {
        let vietnamese = |hkl: u32| hkl == 0 || (hkl & 0xFFFF) as u16 == state::LANG_VI;
        // Under English the layout is the same on and off.
        let left = || self.home != state::LANG_VI || self.keyboard_in(window).is_some_and(|(_, _, hkl)| !vietnamese(hkl));
        self.typing_on_in(window) == on && (on || left())
    }

    /// Shows the field's state; `relook` redraws the icons first.
    fn show(&mut self, relook: bool) {
        if self.lock.locked() {
            // The lock screen's keyboard is not the user's.
            return;
        }
        // The look is reread every time: Settings changes TrayIcon without a
        // message this window gets. Icons are only rebuilt when it changed.
        let _ = relook;
        {
            let look = Look::now();
            if self.icons.as_ref().map(|p| p.look) != Some(look) {
                self.icons = Some(Icons::new(look));
                self.shown = None;
            }
        }
        let (tid, pid, hkl, _) = self.field();
        let report = self.report(tid, pid);
        let known = report.map(|r| r.on);
        let seen = state::shows_on(report, hkl, !self.removed, self.home);
        self.ours = if self.home == state::LANG_VI { seen } else { self.on_ours(tid, report, hkl) };
        if !self.button_there && self.button_told && self.ours && report.is_some_and(|r| r.on) {
            self.button_there = true;
            self.follow_hidden();
        }
        let on = self.ours && !self.english_in(tid, pid);
        sys::log(&format!("tray: show thread {tid} of {pid} hkl {hkl:08x} known {report:?} -> {}", if on { 'V' } else { 'E' }));
        if self.on && !on {
            self.went_off = Some(Instant::now());
        }
        self.on = on;
        if self.asked.is_some_and(|(window, want, _)| self.followed(window, want)) {
            // What comes after is another switch.
            self.asked = None;
        }
        self.set_icon(on);
        self.read_again();
        self.tell_settings(0);
        if self.removed {
            return;
        }
        let settled = seen && (self.home != state::LANG_VI || (hkl & 0xFFFF) as u16 == state::LANG_VI);
        if self.sign_in.seen(tid != 0, settled) {
            self.lock.settled();
        }
        // Not before a window is there: switched while Windows still brings the
        // desktop up, the session went back to English (Windows 11, 2026-12-24).
        if tid != 0 && hkl != 0 && self.lock.give_back(seen, hkl, self.home) {
            // Windows moved, not the user on the way out (see `fix_up`).
            self.on_before_plain = false;
            let done = self.keyboard_ours();
            if done.is_err() {
                self.lock.not_given();
            }
            sys::log(&format!("tray: unlocked into another keyboard, back to Ngo Sen after {} ms: {done:?}", self.unlocked_at.elapsed().as_millis()));
            return;
        }
        // Under English the plain Vietnamese entry is not Ngo Sen's neighbour.
        if self.home != state::LANG_VI || !state::on_plain_vietnamese(known, hkl) {
            self.on_before_plain = seen;
        } else if !self.tried {
            unsafe { SetTimer(Some(self.hwnd), TIMER_FIX, FIX_DELAY_MS, None) };
        }
    }

    /// Starts the wait over with each read, until the state has stood.
    fn read_again(&self) {
        unsafe {
            if self.stood != Some(self.on) {
                SetTimer(Some(self.hwnd), TIMER_SETTLED, SETTLE_MS, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_SETTLED);
            }
        }
    }

    /// SwitchHotkey was saved, or this program has just started: Windows is
    /// asked for the chord, and the settings window is told which one is held
    /// (SwitchHotkeyHeld), empty when another program had it first.
    fn follow_hotkey(&mut self) {
        let saved = sys::string(w!("SwitchHotkey")).filter(|s| !s.is_empty());
        if saved == self.hotkey {
            return;
        }
        if self.hotkey.is_some() {
            let _ = unsafe { UnregisterHotKey(Some(self.hwnd), HOTKEY_SWITCH) };
        }
        self.hotkey = saved.clone();
        let held = saved.as_deref().and_then(Hotkey::parse).filter(|key| {
            let mut mods = MOD_NOREPEAT;
            for (on, flag) in [(key.ctrl, MOD_CONTROL), (key.alt, MOD_ALT), (key.shift, MOD_SHIFT)] {
                if on {
                    mods |= flag;
                }
            }
            let given = unsafe { RegisterHotKey(Some(self.hwnd), HOTKEY_SWITCH, HOT_KEY_MODIFIERS(mods.0), key.key as u32) };
            sys::log(&format!("tray: own switch key asked of Windows, given {}", given.is_ok()));
            given.is_ok()
        });
        let held = held.and_then(|key| key.saved()).unwrap_or_default();
        // Written only when it changes: the write itself comes back as a saved setting.
        if sys::string(w!("SwitchHotkeyHeld")).unwrap_or_default() != held {
            sys::set_string(w!("SwitchHotkeyHeld"), &held);
        }
    }

    /// Keeps the settings window's switch on the state the icon shows.
    fn tell_settings(&mut self, failed: isize) {
        if self.settings.0.is_null() || self.told == Some(self.on) {
            return;
        }
        let (on, failed) = (WPARAM(self.on as usize), LPARAM(failed));
        if unsafe { PostMessageW(Some(self.settings), MSG_TYPING, on, failed) }.is_ok() {
            self.told = Some(self.on);
        } else {
            // The window closed.
            self.settings = HWND::default();
        }
    }

    fn set_icon(&mut self, on: bool) {
        if self.hidden {
            return;
        }
        let Some(icons) = &self.icons else { return };
        // The dot on the V says a legacy charset is on; the tip names the
        // same reading of it.
        let charset = icons.look.charset;
        if self.shown == Some((on, charset)) {
            return;
        }
        let mut data = self.data();
        data.uFlags = NIF_ICON | NIF_TIP | NIF_SHOWTIP;
        data.hIcon = match (self.removed, on) {
            (true, _) => icons.off,
            (false, true) => icons.v,
            (false, false) => icons.e,
        };
        let tip = match (on, charset) {
            _ if self.removed => "Ngó Sen không còn trong danh sách bàn phím\nBấm để xem cách thêm lại".to_string(),
            (true, "Unicode") => "Ngó Sen: gõ tiếng Việt\nBấm để chuyển sang tiếng Anh".to_string(),
            // The saved choice; consoles type Unicode whatever it is.
            (true, legacy) => format!("Ngó Sen: gõ tiếng Việt, bảng mã {legacy} (cửa sổ dòng lệnh vẫn Unicode)\nBấm để chuyển sang tiếng Anh"),
            (false, _) => "Ngó Sen: đang gõ tiếng Anh\nBấm để chuyển sang tiếng Việt".to_string(),
        };
        sys::fill(&mut data.szTip, &tip);
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &data) }.as_bool() {
            self.shown = Some((on, charset));
            if unsafe { GetPropW(self.hwnd, ICON_SHOWN) }.0.is_null() {
                let _ = unsafe { SetPropW(self.hwnd, ICON_SHOWN, Some(HANDLE(1 as *mut _))) };
                self.tell_icon("there");
            }
        }
    }

    /// The input method's own V / E is empty while the icon is there: the app in front would
    /// otherwise only see to it at its next focus change.
    fn tell_icon(&self, what: &str) {
        if self.win10 || self.home != state::LANG_VI {
            let told = mode::look_again();
            sys::log(&format!("tray: icon {what}, told {told:?}"));
        }
    }

    /// Windows does not tell every change of the front window, for one when a
    /// program ties its input to the other's: the app there reports anyway.
    fn catch_up(&mut self, pid: u32) {
        let front = unsafe { GetForegroundWindow() };
        if front.0.is_null() || pid == 0 {
            return;
        }
        // Another window, or the same one whose focus has since moved to
        // this process: a Store app's window belongs to its frame host, and
        // its field to the app, which may take the focus a little later.
        if pid == typing_process(front) && (front != self.last_app || pid != self.fg_pid) {
            self.foreground(front);
        }
    }

    fn foreground(&mut self, hwnd: HWND) {
        // The taskbar keeps showing the app it came from; right after
        // sign-in, with no app yet, the desktop is where keys go.
        if hwnd.0.is_null() || shell_window(hwnd) && !self.no_app() {
            return;
        }
        let pid = typing_process(hwnd);
        if pid == std::process::id() || self.lock.locked() || lock_app(pid) {
            return;
        }
        self.settings_seen |= windows_settings(pid);
        if hwnd != self.last_app {
            self.front_since = Instant::now();
        }
        self.last_app = hwnd;
        if !shell_window(hwnd) {
            self.switched_in_shell = None;
        }
        if pid != self.fg_pid {
            // Where the user came from counts only within one app.
            self.on_before_plain = false;
        }
        self.fg_pid = pid;
        self.tried = false;
        if self.threads.len() > state::PRUNE_AT {
            self.threads.retain(thread_alive);
        }
        // The input indicator can be turned off and on in Windows' settings.
        self.follow_hidden();
        self.show(false);
        self.check_update_soon();
        let since = self.last_scan.elapsed();
        if since >= RIVALS_EVERY {
            self.check_rivals();
        } else {
            // Too soon: once the gap is over, so a rival that just started
            // is not missed while the user stays in one window.
            let wait = (RIVALS_EVERY - since).as_millis() as u32 + 1;
            unsafe { SetTimer(Some(self.hwnd), TIMER_RIVALS, wait, None) };
        }
    }

    fn reported(&mut self, tid: u32, on: bool) {
        let pid = process_of_thread(tid);
        if pid == std::process::id() {
            return;
        }
        let was_on = self.threads.latest(tid, pid).map_or_else(|| self.ours || !sys::one_keyboard_for_all(), |r| r.on);
        self.threads.set(tid, pid, on);
        self.button_told |= on;
        // When it was sent: starting the settings window can hold this program
        // up for longer than an app takes to go back.
        let now = sent_at();
        sys::log(&format!("tray: thread {tid} of {pid} {}, front {} at {now} ms", if on { "on" } else { "off" }, self.fg_pid));
        self.catch_up(pid);
        let front = unsafe { GetForegroundWindow() };
        let in_shell = shell_window(front);
        if self.app_window(front) {
            // Back in an app, also when Windows did not tell so.
            self.switched_in_shell = None;
        } else if in_shell
            && state::switched_in_shell(self.keyboard_in(front).is_some_and(|(t, ..)| t == tid), on && !self.english, self.on)
            && sys::one_keyboard_for_all()
        {
            self.switched_in_shell = Some(front);
        }
        let own_switch = self.asked_ours.is_some_and(|at| at.elapsed() < GIVEN_WAIT);
        if self.english
            && pid == self.fg_pid
            && !in_shell
            && own_mode::back_from_other_keyboard(was_on, on, self.front_since.elapsed().as_millis() as u64, own_switch)
        {
            let told = self.set_english(false);
            sys::log(&format!("tray: back from another keyboard, Vietnamese: {told:?}"));
        }
        if pid == self.fg_pid || self.shell_switched().is_some_and(|w| self.keyboard_in(w).is_some_and(|(t, ..)| t == tid)) {
            self.tried = false;
            if on == self.on {
                self.given = None;
            }
            if on {
                self.lock.reported_on();
            }
            self.show(false);
        }
        // The settings window comes after a double-click.
        let there = typing_process(front);
        if (there == pid || sys::process_name(there).is_some_and(|n| n.eq_ignore_ascii_case("NgoSen.Settings.exe")))
            && let Some(layout) = self.held.taken_back(pid, on, now)
        {
            self.switch_again(!on, layout);
        }
        if !on {
            unsafe { SetTimer(Some(self.hwnd), TIMER_RECHECK, RECHECK_MS, None) };
        }
    }

    /// Back in front after a click on the icon, an app under Windows 11 first
    /// follows the switch, then returns to the keyboard it had before the click.
    /// In the Windows style `switch_to` waits for that by the layout, which is
    /// the same for both keyboards under English.
    fn switch_again(&mut self, on: bool, layout: Option<u32>) {
        let done = if on {
            self.keyboard_ours().map(|_| None)
        } else {
            profiles::activate_other(layout, self.home)
        };
        if let Ok(Some(hkl)) = done
            && !hkl.is_invalid()
        {
            ask_field(self.held_in, hkl);
        }
        sys::log(&format!("tray: the app went back, switched again to {on}: {done:?}"));
    }

    /// The thread's window closed with Ngo Sen on.
    fn ended(&mut self, tid: u32) {
        let pid = self.threads.forget(tid);
        sys::log(&format!("tray: thread {tid} of {pid:?} ended, front {}", self.fg_pid));
        if pid == Some(self.fg_pid) {
            self.show(false);
        }
    }

    /// Asks to be told of locking. Refused while Windows' session service is
    /// still starting, as it may be at sign-in: then asked again for a while.
    fn watch_lock(&mut self) {
        let Err(e) = (unsafe { WTSRegisterSessionNotification(self.hwnd, NOTIFY_FOR_THIS_SESSION) }) else {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), TIMER_WATCH_LOCK);
            }
            return;
        };
        self.watch_tries += 1;
        sys::log(&format!("tray: not told of locking, try {}: {e}", self.watch_tries));
        unsafe {
            if self.watch_tries < WATCH_LOCK_TRIES {
                SetTimer(Some(self.hwnd), TIMER_WATCH_LOCK, WATCH_LOCK_EVERY_MS, None);
            } else {
                let _ = KillTimer(Some(self.hwnd), TIMER_WATCH_LOCK);
            }
        }
    }

    /// Whether the user has Ngo Sen on, before Windows takes the screen or
    /// the session away.
    fn users_state(&mut self) -> bool {
        // Read again: a switch to English is not always reported. Not once the
        // app has closed, which would read the lock screen's keyboard.
        if unsafe { IsWindow(Some(self.last_app)) }.as_bool() || self.shell_switched().is_some() {
            self.show(false);
        }
        if self.home != state::LANG_VI {
            // The mode is kept by itself: only the keyboard may be lost.
            return self.lock.left_on(self.ours);
        }
        // A double-click still waiting: the keyboard before it is the user's.
        let on = self.back.and_then(|(before, _)| before).map_or(self.on, |b| b.on);
        self.lock.left_on(on)
    }

    fn locked(&mut self) {
        let on = self.users_state();
        self.back = None;
        self.sign_in = Default::default();
        self.lock.lock(on);
        self.stood = None;
        sys::log(&format!("tray: locked, Ngo Sen on {on}"));
        unsafe {
            let _ = KillTimer(Some(self.hwnd), TIMER_FIX);
            let _ = KillTimer(Some(self.hwnd), TIMER_UNLOCK);
            let _ = KillTimer(Some(self.hwnd), TIMER_SETTLED);
        }
    }

    fn unlocked(&mut self) {
        let owed = self.lock.unlock();
        self.unlocked_at = Instant::now();
        // Whatever keyboard comes now is Windows' choice: not on the way out
        // of Ngo Sen (see `fix_up`).
        self.on_before_plain = false;
        sys::log(&format!("tray: unlocked, Ngo Sen to give back {owed}"));
        self.foreground(unsafe { GetForegroundWindow() });
        // Also with nothing owed: the app in front may have changed unseen.
        unsafe { SetTimer(Some(self.hwnd), TIMER_UNLOCK, UNLOCK_MS, None) };
    }

    /// Windows starts each session on the first keyboard of the list: back to
    /// Ngo Sen when the last one ended on it.
    fn signed_in(&mut self) {
        let left = sys::dword(LEFT_ON);
        if left == Some(1) {
            // Once: also for a start by hand, which is no sign-in.
            sys::set_dword(LEFT_ON, 0);
        }
        let started = std::env::args().nth(1).as_deref() == Some(SIGN_IN);
        let back = !self.removed && state::back_after_sign_in(left, started);
        sys::log(&format!("tray: Ngo Sen on when the last session ended {left:?}, started at sign-in {started}, back to it {back}"));
        if back {
            self.owe_ngosen();
        }
    }

    /// Windows went to another keyboard by itself: back to Ngo Sen.
    fn owe_ngosen(&mut self) {
        if !self.lock.owe() {
            return;
        }
        self.sign_in = state::SignIn::start();
        self.unlocked_at = Instant::now();
        unsafe { SetTimer(Some(self.hwnd), TIMER_UNLOCK, UNLOCK_MS, None) };
    }

    fn session_ends(&mut self, ends: bool) {
        // An app may have refused, or this is the only message sent.
        let on = self.ending.take().unwrap_or_else(|| self.users_state());
        if ends {
            // The next sign-in may come without this program.
            self.session_over = true;
            if !self.is_alone() {
                self.give_key_back();
            }
            sys::set_dword(LEFT_ON, (on && !self.removed) as u32);
            // Still lost: tried again at the next sign-in.
            let listed = self.lost.or_else(|| sys::ngosen_language().flatten()).unwrap_or(0);
            sys::set_dword(LAST_LISTED, listed as u32);
            sys::log(&format!("tray: session ends, Ngo Sen on {on}, listed under {listed:04x}"));
        }
    }

    /// The extra "Vietnamese - US keyboard" entry, still in use
    /// once the switch settled: back to Ngo Sen.
    fn fix_up(&mut self) {
        // The user's own default is left alone; locked, a timer set before may
        // still arrive.
        if self.removed || self.tried || self.lock.locked() || sys::plain_vietnamese_default() {
            return;
        }
        let (tid, pid, hkl, window) = self.field();
        let report = self.report(tid, pid);
        let known = report.map(|r| r.on);
        // Under English the plain Vietnamese entry is not Ngo Sen's neighbour.
        if self.home != state::LANG_VI || !state::on_plain_vietnamese(known, hkl) {
            return;
        }
        self.tried = true;
        // Win+Space and Ctrl+Shift pass the entry on their way round: from
        // Ngo Sen it goes on to the other keyboard, or Ngo Sen could never be
        // left when the entry follows it (Windows 11 lists it there).
        // After an unlock it was Windows that moved, not the user.
        if self.lock.owed() || state::leave_plain_for_ngosen(self.on_before_plain, report) {
            let done = profiles::activate_ngosen(self.home);
            if done.is_ok() {
                // Given back: the next switch is the user's.
                self.lock.settled();
            }
            sys::log(&format!("tray: plain Vietnamese keyboard, back to Ngo Sen: {done:?}"));
        } else {
            let done = profiles::activate_other(None, self.home);
            if let Ok(Some(hkl)) = done
                && !hkl.is_invalid()
            {
                ask_field(window, hkl);
            }
            sys::log(&format!("tray: plain Vietnamese keyboard, on to the other keyboard: {done:?}"));
        }
    }

    /// Reads Windows' keyboard list again.
    fn list_changed(&mut self) {
        let told = sys::dword(REMOVAL_TOLD) == Some(1);
        let under = sys::ngosen_language();
        let news = state::list_news(under.map(|l| l.is_some()), told);
        // Off the list there is no language to read: the last one stays, and
        // with it the old style's icon, to tell of the removal.
        let home = if matches!(news, Some(ListNews::Listed)) { home_language() } else { self.home };
        if home != self.home {
            // The settings window moved it between Vietnamese and English.
            sys::log(&format!("tray: Ngo Sen listed under {home:04x}"));
            self.leave_style(false);
            self.home = home;
            self.enter_style(false);
            self.follow_hidden();
            self.shown = None;
            self.show(true);
        }
        let Some(news) = news else { return };
        let listed = news == ListNews::Listed;
        let returned = listed && self.lost.is_some();
        if listed {
            self.lost = None;
            self.listed_under = under.flatten();
        } else {
            self.settings_seen |= windows_settings(typing_process(unsafe { GetForegroundWindow() }));
            let since = self.signed_in_at.map(|t| t.elapsed());
            let lost = state::lost_after_sign_in(Some(false), self.listed_under.take(), since, self.settings_seen);
            if lost.is_some() {
                sys::log(&format!("tray: off the list {since:?} after the start, not by the user"));
                self.lost = lost;
            }
        }
        let overwritten = sys::ngosen_overwritten();
        let still_typed = overwritten.is_some();
        let mut put_back = self.overwritten.seen(still_typed || self.lost.is_some(), Duration::from_millis(unsafe { GetTickCount64() }));
        // Two at once would write the whole list from different readings.
        if put_back == PutBack::Now && self.repair.as_mut().is_some_and(|r| matches!(r.try_wait(), Ok(None))) {
            put_back = PutBack::No;
        }
        // Tried without success: as if the user took it off.
        let removed = !listed && (put_back == PutBack::No || !still_typed);
        match profiles::alone(self.home) {
            Some(alone) => self.alone = alone,
            // Asked again soon: nothing else may change the list for a long time.
            None => self.watch_icon(),
        }
        // Left as it was beside another layout: a later move is the user's own.
        if self.alone && sys::dword(ONE_STYLE) == Some(2) && self.merging.take().is_some_and(|at| at.elapsed() < MERGE_TOLD) {
            sys::set_dword(ONE_STYLE, MOVED);
            self.tell_moved();
        }
        if removed != self.removed {
            sys::log(&format!("tray: Ngo Sen off the keyboard list {removed}, in the session {}", sys::session_keyboards()));
            self.removed = removed;
            self.shown = None;
            self.tried = false;
            // Back on the list: the mode was not read while it was off.
            self.enter_style(false);
            self.show(true);
        }
        self.follow_hidden();
        if self.lost.is_none() && self.on_before_loss.take() == Some(true) && returned {
            self.owe_ngosen();
        }
        match put_back {
            PutBack::No => {}
            PutBack::LookAgain(wait) => {
                unsafe { SetTimer(Some(self.hwnd), TIMER_LIST, wait.as_millis() as u32 + 1, None) };
                return;
            }
            PutBack::Now => {
                let home = overwritten.or(self.lost).unwrap_or(state::LANG_VI);
                let place = if home == state::LANG_VI { "vi" } else { "en" };
                self.repair = start_settings(&["--put-keyboard-back", place]).ok();
                let started = self.repair.is_some();
                sys::log(&format!("tray: the keyboard list was written over, Ngo Sen put back under {home:04x}: {started}"));
                // The list's own change comes first when it worked.
                unsafe { SetTimer(Some(self.hwnd), TIMER_LIST, state::PUT_BACK_TIME.as_millis() as u32 + 1, None) };
                return;
            }
        }
        match news {
            ListNews::Listed if told => sys::set_dword(REMOVAL_TOLD, 0),
            ListNews::Tell => self.tell_removed(),
            _ => {}
        }
    }

    fn tell_removed(&mut self) {
        if let Some(gap) = self.last_warn.map(|t| t.elapsed()).filter(|&e| e < WARN_GAP)
            && self.balloon == Balloon::Rival
        {
            // A warning still shows: the list is read again once it is over.
            let wait = (WARN_GAP - gap).as_millis() as u32 + 1;
            unsafe { SetTimer(Some(self.hwnd), TIMER_LIST, wait, None) };
            return;
        }
        let shown = self.notify(
            "Ngó Sen đã bị gỡ khỏi danh sách bàn phím",
            "Mục Vietnamese của Windows chứa cả Ngó Sen. Bấm để xem cách thêm lại.",
            NIIF_WARNING | NIIF_RESPECT_QUIET_TIME,
        );
        sys::log(&format!("tray: told of the removal: {shown}"));
        if shown {
            self.balloon = Balloon::Removed;
        }
    }

    fn check_rivals(&mut self) {
        self.last_scan = Instant::now();
        let running = running_rivals();
        let new = rivals::to_warn(&running, &mut self.warned);
        if new.is_empty() {
            return;
        }
        if let Some(gap) = self.last_warn.map(|t| t.elapsed()).filter(|&e| e < WARN_GAP) {
            // Warned a moment ago: this one is told once the gap is over.
            let wait = (WARN_GAP - gap).as_millis() as u32 + 1;
            unsafe { SetTimer(Some(self.hwnd), TIMER_RIVALS, wait, None) };
            return;
        }
        if self.warn_rivals(&new, Why::Running) {
            self.warned.extend(new);
        }
    }

    /// A word was rewritten by another program. Only said with a known input
    /// method running: text expanders rewrite words too.
    fn overwritten(&mut self) {
        let recent = |t: Option<Instant>, gap| t.is_some_and(|t| t.elapsed() < gap);
        if recent(self.last_warn, WARN_GAP) || recent(self.last_overwrite, OVERWRITE_GAP) {
            return;
        }
        let mut names = running_rivals();
        names.sort_unstable();
        names.dedup();
        if names.is_empty() {
            return;
        }
        if self.warn_rivals(&names, Why::Overwrote) {
            self.last_overwrite = Some(Instant::now());
            self.warned = names;
        }
    }

    fn warn_rivals(&mut self, names: &[&'static str], why: Why) -> bool {
        sys::log(&format!("tray: warned about {} ({why:?})", names.join(", ")));
        let (title, text) = rivals::warning(names, why);
        let shown = self.notify(&title, &text, NIIF_WARNING);
        if shown {
            self.last_warn = Some(Instant::now());
            self.balloon = Balloon::Rival;
        }
        shown
    }

    /// Starts the update check when it is on and due. Looked at on window
    /// changes, at most hourly, so an idle machine is never woken for it.
    fn check_update_soon(&mut self) {
        if let Some(v) = self.notice_waiting {
            self.announce(v);
        }
        let now = Instant::now();
        if now < self.update_next || self.checking.is_some_and(|t| t.elapsed() < UPDATE_WAIT) {
            return;
        }
        self.update_next = now + UPDATE_EVERY;
        self.checking = None;
        if !update_check_on() || !update::due(sys::unix_now(), sys::dword(UPDATE_LAST_CHECK)) {
            return;
        }
        let Ok(exe) = std::env::current_exe() else { return };
        match std::process::Command::new(exe).arg("--check-update").spawn() {
            Ok(_) => self.checking = Some(now),
            Err(e) => sys::log(&format!("tray: update check did not start: {e}")),
        }
    }

    /// The `--check-update` copy's answer; None when it failed, tried again
    /// in an hour.
    fn update_answered(&mut self, found: Option<Version>) {
        self.checking = None;
        sys::log(&format!("tray: latest release {found:?}, running {}", running()));
        let Some(latest) = found else { return };
        sys::set_dword(UPDATE_LAST_CHECK, sys::unix_now());
        sys::set_string(UPDATE_LATEST, &latest.to_string());
        self.tell_newer();
        let announced = sys::string(UPDATE_ANNOUNCED).as_deref().and_then(Version::parse);
        if update_check_on() && update::announce(running(), latest, announced) {
            self.announce(latest);
        }
    }

    /// The notice for a newer release, after any warning still on screen.
    fn announce(&mut self, v: Version) {
        if let Some(gap) = self.last_warn.map(|t| t.elapsed()).filter(|&e| e < WARN_GAP)
            && self.balloon == Balloon::Rival
        {
            self.notice_waiting = Some(v);
            let wait = (WARN_GAP - gap).as_millis() as u32 + 1;
            unsafe { SetTimer(Some(self.hwnd), TIMER_NOTICE, wait, None) };
            return;
        }
        self.notice_waiting = None;
        if !update_check_on() {
            return;
        }
        // No picture: NIIF_USER would show the tray's current letter, an E
        // while typing English. Held back during presentations and games.
        let shown = self.notify(
            &format!("Đã có Ngó Sen {v}"),
            "Bấm để xem có gì mới và tải về.",
            NIIF_NONE | NIIF_RESPECT_QUIET_TIME,
        );
        sys::log(&format!("tray: told about {v}: {shown}"));
        if shown {
            // Marked told once Windows shows it (NIN_BALLOONSHOW); the menu
            // keeps offering it should it go unseen.
            self.balloon = Balloon::Update(v);
        }
    }
}

fn icon_hidden(home: u16) -> bool {
    wingosen_typing::tray_hidden(sys::string(w!("TrayIcon")).as_deref(), home != state::LANG_VI)
}

/// The version of this program.
fn running() -> Version {
    Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
}

/// Unset means on; an administrator's 0 under HKLM wins.
fn update_check_on() -> bool {
    sys::machine_dword(UPDATE_CHECK) != Some(0) && sys::dword(UPDATE_CHECK) != Some(0)
}

/// A newer release the last check found, while the check is on.
fn known_update() -> Option<Version> {
    if !update_check_on() {
        return None;
    }
    update::newer(running(), sys::string(UPDATE_LATEST).as_deref().and_then(Version::parse))
}

fn open_release(v: Version) {
    let opened = sys::open_url(&v.release_page());
    sys::log(&format!("tray: opened the page of {v}: {opened}"));
}

/// The taskbar and its overflow area: a click on the icon brings them to
/// the front, and they are no field to type in.
/// Windows of the taskbar's own process other than folder windows: the
/// taskbar, the desktop, and the keyboard list Win+Space and Ctrl+Shift pop
/// up on Windows 10. They take the front for a moment; the icon keeps showing
/// the app the keys go back to.
fn types_ngosen(report: Option<state::Report>, hkl: u32, listed: bool, home: u16) -> bool {
    // Without a report the layout alone says Ngo Sen, unless the user made the
    // plain Vietnamese keyboard, which has the same one, the default.
    state::shows_on(report, hkl, listed, home)
        && !(state::on_plain_vietnamese(report.map(|r| r.on), hkl) && sys::plain_vietnamese_default())
}

/// The language Ngo Sen is listed under, Vietnamese when in none or unknown.
fn home_language() -> u16 {
    sys::ngosen_language().flatten().unwrap_or(state::LANG_VI)
}

fn shell_window(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    let class = String::from_utf16_lossy(&buf[..n]);
    if matches!(
        class.as_str(),
        "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "TopLevelWindowForOverflowXamlIsland"
    ) {
        return true;
    }
    let shell = unsafe { GetShellWindow() };
    if shell.0.is_null() || class == "CabinetWClass" {
        return false;
    }
    let (mut ours, mut theirs) = (0u32, 0u32);
    unsafe {
        GetWindowThreadProcessId(shell, Some(&mut theirs));
        GetWindowThreadProcessId(hwnd, Some(&mut ours));
    }
    let skip = ours == theirs;
    sys::log(&format!("tray: front window class {class}, shell {skip}"));
    skip
}

/// The thread and process that take a window's keys. A console window counts as the program's that
/// runs in it, while its host takes the keys and has the keyboard: the input method's window there is
/// the host's own.
fn input_thread(hwnd: HWND, pid: &mut u32) -> u32 {
    let tid = unsafe { GetWindowThreadProcessId(hwnd, Some(pid)) };
    let mut buf = [0u16; 32];
    let n = unsafe { GetClassNameW(hwnd, &mut buf) } as usize;
    if String::from_utf16_lossy(&buf[..n]) != "ConsoleWindowClass" {
        return tid;
    }
    let ime = unsafe { ImmGetDefaultIMEWnd(hwnd) };
    let mut host = 0u32;
    match unsafe { GetWindowThreadProcessId(ime, Some(&mut host)) } {
        0 => tid,
        thread => {
            *pid = host;
            thread
        }
    }
}

/// The process typed in through `hwnd`: the one holding the focus in its
/// thread, which for a Store app is the app, not its frame host.
fn typing_process(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    let tid = input_thread(hwnd, &mut pid);
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    if tid != 0 && unsafe { GetGUIThreadInfo(tid, &mut info) }.is_ok() && !info.hwndFocus.0.is_null() {
        input_thread(info.hwndFocus, &mut pid);
    }
    pid
}

/// The lock screen comes to the front before the lock is told.
fn lock_app(pid: u32) -> bool {
    sys::process_name(pid).is_some_and(|n| n.eq_ignore_ascii_case("LockApp.exe"))
}

/// Windows' own settings, where the user takes a keyboard off.
fn windows_settings(pid: u32) -> bool {
    sys::process_name(pid).is_some_and(|n| n.eq_ignore_ascii_case("SystemSettings.exe"))
}

fn process_of_thread(tid: u32) -> u32 {
    let Ok(thread) = (unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, tid) }) else { return 0 };
    let pid = unsafe { GetProcessIdOfThread(thread) };
    unsafe {
        let _ = CloseHandle(thread);
    }
    pid
}

fn thread_alive(tid: u32) -> bool {
    const STILL_ACTIVE: u32 = 259;
    let Ok(thread) = (unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, tid) }) else { return false };
    let mut code = 0u32;
    let alive = unsafe { GetExitCodeThread(thread, &mut code) }.is_ok() && code == STILL_ACTIVE;
    unsafe {
        let _ = CloseHandle(thread);
    }
    alive
}

fn running_rivals() -> Vec<&'static str> {
    let mut found = Vec::new();
    let mut own_session = 0u32;
    if unsafe { ProcessIdToSessionId(std::process::id(), &mut own_session) }.is_err() {
        return found;
    }
    let Ok(snap) = (unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }) else { return found };
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut more = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
    while more {
        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        if let Some(name) = rivals::rival(&String::from_utf16_lossy(&entry.szExeFile[..len])) {
            // Another signed-in user's copy does not type here.
            let mut session = u32::MAX;
            if unsafe { ProcessIdToSessionId(entry.th32ProcessID, &mut session) }.is_ok() && session == own_session {
                found.push(name);
            }
        }
        more = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
    }
    unsafe {
        let _ = CloseHandle(snap);
    }
    found
}

/// A click on the icon: Ngo Sen off when on, on when off, for the app
/// typed in last, which then gets the focus back.
/// The user's own switch key: as a click on the icon, for the app in front,
/// which keeps the focus all along.
fn hotkey_pressed() {
    let Some((front, on)) = with(|app| {
        let front = unsafe { GetForegroundWindow() };
        // Right after a switch of this program's the app may not have followed.
        let given = app.given.is_some_and(|(at, _)| at.elapsed() < GIVEN_WAIT);
        let on = if given { app.on } else { app.typing_on() };
        (!app.removed && !app.lock.locked() && !front.is_invalid()).then_some((front, on))
    })
    .flatten() else {
        return;
    };
    switch_to(front, !on, None);
}

fn toggle() {
    if with(|app| app.removed).unwrap_or(false) {
        // Nothing to switch to. Not added back here: the first half of a
        // double-click lands here too.
        open_check();
        return;
    }
    let Some((last, on)) = with(|app| {
        // A second click puts back what was there, not what the icon said; and
        // while an earlier double-click still waits, what was there before it.
        // Right after a switch of this program's the app may not have followed.
        let given = app.given.filter(|(at, _)| at.elapsed() < GIVEN_WAIT);
        let on = if given.is_some() { app.on } else { app.typing_on() };
        let seen = app.field().2;
        let layout = given.and_then(|(_, layout)| layout).filter(|_| (seen & 0xFFFF) as u16 == state::LANG_VI).unwrap_or(seen);
        let other = (app.home != state::LANG_VI && !app.ours).then_some(app.english);
        let now = Before { app: app.last_app, on, other, layout, lock: app.lock };
        let waiting = app.back.take().and_then(|(before, _)| before);
        app.clicks.switched(waiting.unwrap_or(now));
        // The icon still shows what that one is about to undo.
        let shows = if app.button_only { on } else { app.shown.is_some_and(|(v, _)| v) };
        (app.last_app, waiting.map_or(shows, |b| b.on))
    }) else {
        return;
    };
    if switch_to(last, !on, None) {
        expect_back(last);
    }
}

/// After a click on the icon, whose switch the app in `window` may take back.
fn expect_back(window: HWND) {
    with(|app| {
        if let Some((_, layout)) = app.given
            && app.home != state::LANG_VI
        {
            app.held = state::Held::new(typing_process(window), app.on, layout, app.asked_at);
            app.held_in = window;
        }
    });
}

/// `double_click` on Windows 10, where the app takes the front again while the
/// settings window starts, and Windows then refuses it to that window: this
/// program holds the front until the window has it. Only then is the keyboard
/// put back, for the whole session: the app follows when the user returns.
/// A third keyboard picked with Win+Space while the window opens is undone too.
fn keep_front(hwnd: HWND, before: Option<Before>) {
    let allowed = unsafe { AllowSetForegroundWindow(ASFW_ANY) }.is_ok();
    sys::log(&format!("tray: double-click, switched before {}, front held, window may come to the front {allowed}", before.is_some()));
    with(|app| {
        // An earlier one still waits: it knows the keyboard before both.
        let before = before.or_else(|| app.back.take().and_then(|(b, _)| b));
        app.back = Some((before, Instant::now()));
    });
    if !run_settings(&[]) {
        // Nothing to wait for, unless the user did something else meanwhile.
        with(|app| {
            if let (Some((_, since)), Some(over)) = (&mut app.back, Instant::now().checked_sub(BACK_WAIT)) {
                *since = over;
            }
        });
    }
    unsafe { SetTimer(Some(hwnd), TIMER_BACK, BACK_EVERY_MS, None) };
}

fn put_back(hwnd: HWND) {
    let Some(Some((before, since))) = with(|app| app.back) else {
        let _ = unsafe { KillTimer(Some(hwnd), TIMER_BACK) };
        return;
    };
    let front = unsafe { GetForegroundWindow() };
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(front, Some(&mut pid)) };
    let there = sys::process_name(pid).is_some_and(|n| n.eq_ignore_ascii_case("NgoSen.Settings.exe"));
    if !there && since.elapsed() < BACK_WAIT {
        return;
    }
    let _ = unsafe { KillTimer(Some(hwnd), TIMER_BACK) };
    with(|app| app.back = None);
    sys::log(&format!("tray: settings window in front {there} after {} ms", since.elapsed().as_millis()));
    // Without that window: the one the user went to, or the app as before.
    let held = front == hwnd || front.0.is_null() || shell_window(front);
    match before {
        Some(b) => put_keyboard_back(if held { b.app } else { front }, &b),
        None if held => {
            give_focus(with(|app| app.last_app).unwrap_or_default());
        }
        None => {}
    }
}

fn put_keyboard_back(window: HWND, b: &Before) {
    let done = match b.other {
        Some(english) => {
            let told = with(|app| app.set_english(english));
            switch_keyboard(window, false, Some(b.layout)) && told.is_some_and(|t| t.is_ok())
        }
        None => {
            // Such an app types English only on another keyboard (`switch_mode`).
            let deaf = with(|app| app.keyboard_in(window).is_some_and(|(tid, pid, _)| app.threads.deaf(tid, pid))).unwrap_or(false);
            let done = switch_to(window, b.on, (!b.on).then_some(b.layout));
            // A third keyboard picked meanwhile goes too: in English the switch leaves it.
            with(|app| {
                if app.home != state::LANG_VI && !app.ours && !deaf {
                    let back = app.keyboard_ours();
                    sys::log(&format!("tray: Ngo Sen's keyboard put back: {back:?}"));
                }
            });
            done
        }
    };
    if done {
        expect_back(window);
    }
    with(|app| {
        // Past this time nothing would settle it again (TIMER_UNLOCK).
        if app.unlocked_at.elapsed() < Duration::from_millis(UNLOCK_MS as u64) {
            app.lock = b.lock;
        }
    });
}

/// The first click of a double-click has switched already, so that a single
/// click does not wait: put back here, then the settings window opens.
/// A keyboard of Windows' own for Vietnamese is not put back, nor is the right
/// one of two input methods for one language: English or the other comes.
fn double_click(before: Option<Before>) {
    // Refused the front, it goes as on Windows 11.
    if let Some((true, hwnd)) = with(|app| (app.win10, app.hwnd))
        && unsafe { SetForegroundWindow(hwnd) }.as_bool()
    {
        return keep_front(hwnd, before);
    }
    // Allowed while the click still lets this program do so; the app gets the
    // focus back first, and the window would open behind it.
    let allowed = unsafe { AllowSetForegroundWindow(ASFW_ANY) }.is_ok();
    sys::log(&format!("tray: double-click, switched before {}, window may come to the front {allowed}", before.is_some()));
    if let Some(b) = before {
        put_keyboard_back(b.app, &b);
    }
    run_settings(&[]);
}

/// Switches `last` and the session to Ngo Sen, or away from it to `layout`
/// (the usual other keyboard when None). False when there was nothing to
/// switch to or Windows refused.
fn switch_to(last: HWND, to_ngosen: bool, layout: Option<u32>) -> bool {
    if with(|app| app.home != state::LANG_VI).unwrap_or(false) { switch_mode(last, to_ngosen) } else { switch_keyboard(last, to_ngosen, layout) }
}

/// The UniKey style: Ngo Sen stays the keyboard and types English itself.
fn switch_mode(last: HWND, vietnamese: bool) -> bool {
    let told = with(|app| {
        app.lock.settled();
        app.sign_in = Default::default();
        app.asked = None;
        app.held = Default::default();
        app.back = None;
        app.switched_in_shell = None;
        // The mode is known at once; only a switch of the keyboard takes an app time.
        app.given = None;
        app.set_english(!vietnamese)
    });
    let Some(Ok(())) = told else {
        sys::log(&format!("tray: own mode not switched: {told:?}"));
        return false;
    };
    // An app that did not reopen since an update does not know the mode.
    let deaf = !vietnamese
        && with(|app| app.deaf_in(last)).unwrap_or(false);
    if deaf {
        // Alone, another keyboard need not be an English one.
        if with(|app| app.is_alone()) == Some(true) {
            message(REOPEN_APP, MB_ICONWARNING);
            return false;
        }
        return switch_keyboard(last, false, None);
    }
    give_focus(last);
    let switched = with(|app| {
        // From another keyboard, Vietnamese brings Ngo Sen back too.
        let back = vietnamese.then(|| app.keyboard_ours());
        sys::log(&format!("tray: own mode, Vietnamese {vietnamese}, keyboard {back:?}"));
        if back.is_some_and(|b| b.is_err()) {
            app.show(false);
            return false;
        }
        if vietnamese {
            app.asked_at = unsafe { GetTickCount64() };
            app.given = Some((Instant::now(), None));
            app.given_to = Some(app.field().0);
        }
        app.tried = true;
        app.on = vietnamese;
        app.set_icon(vietnamese);
        // No app reports a switch of the mode. A wait already begun goes on.
        if app.stood != Some(vietnamese) {
            unsafe { SetTimer(Some(app.hwnd), TIMER_SETTLED, SETTLE_MS, None) };
        }
        app.tell_settings(0);
        true
    });
    sys::trim_memory();
    switched.unwrap_or(false)
}

fn switch_keyboard(last: HWND, to_ngosen: bool, layout: Option<u32>) -> bool {
    let on = !to_ngosen;
    // The user's own switch: an unlock no longer takes it back.
    let in_shell = with(|app| {
        app.lock.settled();
        app.sign_in = Default::default();
        // An earlier one from the settings window no longer counts.
        app.asked = None;
        app.held = Default::default();
        app.back = None;
        let shell = app.shell_switched().and_then(|w| app.keyboard_in(w)).map(|(_, _, hkl)| hkl);
        app.switched_in_shell = None;
        shell
    })
    .flatten();
    // The app first, the keyboard after: switched while the taskbar is still in
    // front, Windows brought another window up in place of the app's (Edge and
    // a folder window, 2026-12-18).
    let back = give_focus(last);
    // Coming forward, the app first takes the keyboard switched to in the
    // taskbar: done after this switch, that would undo it (Notepad on Windows
    // 11, 2026-12-22).
    if let Some(hkl) = in_shell {
        let since = Instant::now();
        let caught_up = || with(|app| app.keyboard_in(last).is_none_or(|(_, _, now)| now == hkl)).unwrap_or(true);
        while !caught_up() && since.elapsed() < CATCH_UP_WAIT {
            std::thread::sleep(Duration::from_millis(10));
        }
        sys::log(&format!("tray: switched in the taskbar before, app there after {} ms", since.elapsed().as_millis()));
    }
    let home = with(|app| {
        app.asked_at = unsafe { GetTickCount64() };
        app.home
    })
    .unwrap_or(state::LANG_VI);
    let switched =
        if on { profiles::activate_other(layout, home) } else { profiles::activate_ngosen(home).map(|_| None) };
    sys::log(&format!("tray: click, Ngo Sen was on {on}, app in front {back}, switched {switched:?}"));
    if !back {
        give_focus(last);
    }
    // Off Ngo Sen, the session switch alone leaves an app that has Ngo Sen
    // active on it (Windows 11, measured 2026-12-17): the field typed in is
    // asked for the layout too, as a click on the language list does.
    if let Ok(Some(hkl)) = switched
        && !hkl.is_invalid()
    {
        let asked = ask_field(last, hkl);
        sys::log(&format!("tray: asked the field for {:08x}: {asked}", hkl.0 as usize as u32));
    }
    let layout = switched.as_ref().ok().copied().flatten().map(|hkl| hkl.0 as usize as u32);
    let switched = switched.is_ok_and(|hkl| !on || hkl.is_some());
    if switched {
        with(|app| {
            app.given = Some((Instant::now(), layout));
            // The app confirms once it has the focus again.
            app.tried = true;
            app.on = !on;
            app.ours = !on;
            if on {
                app.given_to = None;
            }
            app.set_icon(!on);
            app.tell_settings(0);
        });
    }
    sys::trim_memory();
    switched
}

/// When the message being handled was sent, on GetTickCount64's clock.
fn sent_at() -> u64 {
    let now = unsafe { GetTickCount64() };
    now.saturating_sub((now as u32).wrapping_sub(unsafe { GetMessageTime() } as u32) as u64)
}

/// "Thoát Ngó Sen": English, then the icon goes. The keyboard stays in
/// Windows' list; the settings window or the next sign-in starts the program
/// again.
fn exit() {
    let Some((hwnd, on, last)) = with(|app| {
        // Leaving is the user's own switch: an unlock no longer takes it back,
        // nor does a double-click still waiting for the settings window.
        app.lock.settled();
        app.sign_in = Default::default();
        app.back = None;
        // The UniKey style leaves Ngo Sen's keyboard too: without this program it types Vietnamese.
        let on = if app.home == state::LANG_VI { app.typing_on() } else { app.ours };
        (app.hwnd, on, app.last_app)
    }) else {
        return;
    };
    if with(|app| app.is_alone()) == Some(true) {
        // No keyboard to leave for: English is Ngo Sen's own, and every app knows it at once, but for
        // one still open since before an update.
        if with(|app| app.deaf_in(last)) == Some(true) {
            message(REOPEN_APP, MB_ICONWARNING);
            return;
        }
        let told = with(|app| app.set_english(true));
        sys::log(&format!("tray: exit with Ngo Sen alone, English told {told:?}"));
        if !matches!(told, Some(Ok(()))) {
            message("Chưa thoát được: không chuyển được sang tiếng Anh. Hãy thử lại.", MB_ICONWARNING);
            return;
        }
        give_focus(last);
        close_for_good(hwnd);
        return;
    }
    // The menu took the front; left there, it would fall to any window.
    if !on {
        give_focus(last);
    }
    if !on || switch_keyboard(last, false, None) {
        // Not before the app in front types English (TIMER_EXIT).
        with(|app| {
            app.exiting = Some((last, Instant::now()));
            app.off_since = None;
        });
        unsafe { SetTimer(Some(hwnd), TIMER_EXIT, EXIT_EVERY_MS, None) };
    } else {
        message(
            "Chưa thoát được: không chuyển được sang tiếng Anh.\n\nHãy chuyển sang tiếng Anh bằng Win+Space rồi thoát lại. Nếu chưa có tiếng Anh, thêm trong Cài đặt Windows, mục Thời gian & ngôn ngữ.",
            MB_ICONWARNING,
        );
    }
}

fn close_for_good(hwnd: HWND) {
    sys::log("tray: exit chosen");
    sys::set_dword(EXITED, 1);
    if sys::dword(PLACED) == Some(1) {
        sys::set_dword(PLACED, PLACED_BUT_EXITED);
    }
    if sys::dword(EXITED) != Some(1) || sys::dword(PLACED) == Some(1) {
        // The input method would not know to show its own button.
        message("Chưa thoát được: Windows không cho ghi cài đặt.", MB_ICONWARNING);
        return;
    }
    let _ = unsafe { PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) };
}

/// Closes once the app types English: gone earlier, it could go on typing
/// Vietnamese with no icon to turn that off.
fn exit_when_off(hwnd: HWND) {
    let Some(Some((on, late, steady))) = with(|app| {
        let (window, since) = app.exiting?;
        // That app, and the one the user may have gone to meanwhile.
        let on = if app.home == state::LANG_VI {
            app.typing_on_in(window) || app.typing_on()
        } else {
            app.show(false);
            app.ours_in(window) || app.ours
        };
        app.off_since = if on { None } else { app.off_since.or(Some(Instant::now())) };
        let steady = app.off_since.is_some_and(|t| t.elapsed() >= EXIT_STEADY);
        Some((on, since.elapsed() >= EXIT_WAIT, steady))
    }) else {
        return;
    };
    let wait = if on { !late } else { !steady };
    if wait {
        return;
    }
    unsafe {
        let _ = KillTimer(Some(hwnd), TIMER_EXIT);
    }
    if on {
        message("Chưa thoát được: ứng dụng đang mở vẫn gõ tiếng Việt.\n\nBấm vào ô đang gõ, chuyển sang tiếng Anh (E) rồi thoát lại.", MB_ICONWARNING);
    } else {
        close_for_good(hwnd);
    }
}

/// Brings the app back to the front and waits until it is there, which took 3
/// to 6 ms; an app that does not answer is not waited for longer than this.
fn give_focus(app: HWND) -> bool {
    const WAIT: Duration = Duration::from_millis(300);
    if app.0.is_null() || !unsafe { IsWindow(Some(app)) }.as_bool() || !unsafe { SetForegroundWindow(app) }.as_bool() {
        return false;
    }
    let start = Instant::now();
    while unsafe { GetForegroundWindow() } != app {
        if start.elapsed() >= WAIT {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    true
}

/// Posts WM_INPUTLANGCHANGEREQUEST to the focused window of `top`'s thread
/// (the app's own window when nothing in it has the focus).
fn ask_field(top: HWND, hkl: HKL) -> bool {
    let top = if top.0.is_null() { unsafe { GetForegroundWindow() } } else { top };
    let tid = unsafe { GetWindowThreadProcessId(top, None) };
    // The window closed: thread 0 would read the foreground thread instead.
    if tid == 0 {
        return false;
    }
    let mut info = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let target = if unsafe { GetGUIThreadInfo(tid, &mut info) }.is_ok() && !info.hwndFocus.0.is_null() {
        info.hwndFocus
    } else {
        top
    };
    unsafe { PostMessageW(Some(target), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(hkl.0 as isize)) }.is_ok()
}

fn show_menu(hwnd: HWND, pt: POINT) {
    let Ok(menu) = (unsafe { CreatePopupMenu() }) else { return };
    let update = known_update();
    unsafe {
        if let Some(v) = update {
            // First, as the notice may have gone unseen.
            let _ = AppendMenuW(menu, MF_STRING, MENU_UPDATE, &HSTRING::from(format!("Đã có bản {v}, tải về…")));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        }
        if let Ok(methods) = CreatePopupMenu() {
            let current = methods::current(sys::string(w!("InputMethod")).as_deref());
            let mut checked = None;
            for (i, name) in methods::offered(current).enumerate() {
                let id = MENU_METHOD + i;
                let _ = AppendMenuW(methods, MF_STRING, id, &HSTRING::from(name));
                if name == current {
                    checked = Some(id as u32);
                }
            }
            if let Some(id) = checked {
                let _ = CheckMenuRadioItem(methods, MENU_METHOD as u32, id, id, MF_BYCOMMAND.0);
            }
            // Once attached, DestroyMenu below takes the submenu with it.
            if AppendMenuW(menu, MF_POPUP, methods.0 as usize, w!("Kiểu gõ")).is_err() {
                let _ = DestroyMenu(methods);
            }
        }
        if let Ok(charsets) = CreatePopupMenu() {
            let current = sys::string(w!("OutputCharset")).and_then(|c| wingosen_typing::output_charset(&c)).unwrap_or("Unicode");
            for (i, name) in wingosen_typing::OUTPUT_CHARSETS.iter().enumerate() {
                let _ = AppendMenuW(charsets, MF_STRING, MENU_CHARSET + i, &HSTRING::from(*name));
                if *name == current {
                    let id = (MENU_CHARSET + i) as u32;
                    let _ = CheckMenuRadioItem(charsets, MENU_CHARSET as u32, id, id, MF_BYCOMMAND.0);
                }
            }
            // The menu says which charset is on, as it is easy to forget.
            let label = HSTRING::from(format!("Bảng mã: {current}"));
            if AppendMenuW(menu, MF_POPUP, charsets.0 as usize, &label).is_err() {
                let _ = DestroyMenu(charsets);
            }
        }
        // Unset means on, as the DLL reads it.
        let macros = if sys::dword(w!("Macros")) != Some(0) { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, macros, MENU_MACROS, w!("Gõ tắt"));
        let cap_macros = if wingosen_typing::capitalize_macros(sys::dword(w!("CapitalizeMacros"))) { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, cap_macros, MENU_CAP_MACROS, w!("Viết hoa theo chữ tắt"));
        // Read as the DLL reads them: one item for both.
        let capitals = wingosen_typing::capital_options(
            sys::dword(w!("AutoCapitalizeAfterPunctuation")),
            sys::dword(w!("CapitalizeLineStart")),
            sys::dword(w!("CapitalizeStartOfText")),
        )
        .any();
        let _ = AppendMenuW(menu, if capitals { MF_STRING | MF_CHECKED } else { MF_STRING }, MENU_CAPITALS, w!("Tự viết hoa"));
        // Unset means on, as the DLL reads it.
        let restore = if sys::dword(w!("AutoNonVnRestore")) != Some(0) { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, restore, MENU_RESTORE, w!("Giữ nguyên từ không phải tiếng Việt"));
        // On only at 1, as the DLL reads it.
        let dictionary = if sys::dword(w!("EnableDictionary")) == Some(1) { MF_STRING | MF_CHECKED } else { MF_STRING };
        let _ = AppendMenuW(menu, dictionary, MENU_DICTIONARY, w!("Chữ của tôi"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_CONVERT, &HSTRING::from(clipboard::label()));
        let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("Cài đặt…"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_SAVE_LOG, w!("Lưu nhật ký gõ"));
        let _ = AppendMenuW(menu, MF_STRING, MENU_ABOUT, w!("Giới thiệu Ngó Sen"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("Thoát Ngó Sen"));
        // Without it the menu stays open after a click elsewhere.
        let _ = SetForegroundWindow(hwnd);
        let id = TrackPopupMenuEx(menu, (TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN).0, pt.x, pt.y, hwnd, None);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(menu);
        if id.0 as usize == MENU_UPDATE {
            if let Some(v) = update {
                open_release(v);
            }
        } else {
            select(id.0 as usize);
        }
    }
    sys::trim_memory();
}

fn select(id: usize) {
    match id {
        MENU_ABOUT => message(
            &format!(
                "Ngó Sen {}\n\nBộ gõ tiếng Việt cho Windows.\nBấm biểu tượng V/E hoặc Win+Space để đổi Việt/Anh. Chọn phím khác trong Cài đặt.",
                env!("CARGO_PKG_VERSION")
            ),
            MB_ICONINFORMATION,
        ),
        MENU_SETTINGS => { run_settings(&[]); }
        MENU_SAVE_LOG => save_log_soon(),
        MENU_CONVERT => {
            if let Some((hwnd, last)) = with(|app| (app.hwnd, app.last_app)) {
                // The menu took the focus: the next key is the paste.
                let front = unsafe { GetForegroundWindow() };
                if front == hwnd || front.0.is_null() || shell_window(front) {
                    give_focus(last);
                }
                clipboard::start(hwnd, MSG_CONVERTED);
            }
        }
        MENU_EXIT => exit(),
        // The settings app flips it: two quick clicks give two flips.
        MENU_MACROS => { run_settings(&["--menu-toggle", "Macros"]); }
        MENU_CAPITALS => { run_settings(&["--menu-toggle", "BothCapitals"]); }
        MENU_RESTORE => { run_settings(&["--menu-toggle", "AutoNonVnRestore"]); }
        MENU_DICTIONARY => { run_settings(&["--menu-toggle", "EnableDictionary"]); }
        MENU_CAP_MACROS => { run_settings(&["--menu-toggle", "CapitalizeMacros"]); }
        id if id >= MENU_CHARSET => {
            if let Some(name) = wingosen_typing::OUTPUT_CHARSETS.get(id - MENU_CHARSET) {
                run_settings(&["--menu-set", "OutputCharset", name]);
            }
        }
        id if id >= MENU_METHOD => {
            let current = methods::current(sys::string(w!("InputMethod")).as_deref());
            if let Some(name) = methods::offered(current).nth(id - MENU_METHOD) {
                run_settings(&["--menu-set", "InputMethod", name]);
            }
        }
        _ => {}
    }
}

/// The clipboard was converted, or not: tells which.
fn converted() {
    let Some((title, text)) = clipboard::said() else { return };
    with(|app| {
        if app.notify(title, &text, NIIF_NONE) {
            // A click on this notice must not do what the one before it said.
            app.balloon = Balloon::None;
        }
    });
    sys::trim_memory();
}

/// A save asked for by the menu or a message, unless one was just made.
fn save_log_soon() {
    thread_local!(static LAST: std::cell::Cell<Option<Instant>> = const { std::cell::Cell::new(None) });
    if LAST.get().is_some_and(|t| t.elapsed() < SAVE_GAP) {
        sys::log("tray: typing log save dropped, one was just made");
        return;
    }
    LAST.set(Some(Instant::now()));
    save_log();
    // Counted from the end: a slow save does not let the next one in at once.
    LAST.set(Some(Instant::now()));
    sys::trim_memory();
}

/// Gathers the typing log and shows the file in Explorer. One save at a
/// time: a request that arrives during the collection or the message box
/// after it (both pump messages) is dropped.
fn save_log() {
    thread_local!(static SAVING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });
    if SAVING.replace(true) {
        sys::log("tray: typing log save dropped, one is under way");
        return;
    }
    match savelog::save() {
        savelog::Saved::File(file, true) => {
            sys::log("tray: typing log saved");
            savelog::show(&file);
        }
        savelog::Saved::File(file, false) => {
            sys::log("tray: typing log saved with no app's lines");
            savelog::show(&file);
            message(
                "Không lấy được nhật ký từ app đang gõ: app đó chạy với quyền quản trị hoặc đang treo. Tên app có trong tệp vừa lưu.",
                MB_ICONWARNING,
            );
        }
        savelog::Saved::Nothing => message(
            "Chưa có nhật ký gõ nào để lưu. Hãy gõ vài chữ ở app bị lỗi rồi chọn Lưu nhật ký gõ lại.",
            MB_ICONINFORMATION,
        ),
        savelog::Saved::Busy => sys::log("tray: typing log save dropped, one is under way"),
        savelog::Saved::Failed(e) => {
            sys::log(&format!("tray: typing log not saved: {e}"));
            message("Không lưu được nhật ký gõ.", MB_ICONWARNING);
        }
    }
    SAVING.set(false);
}

const REOPEN_APP: &str = "App này mở từ trước khi cập nhật Ngó Sen nên chưa đổi sang tiếng Anh được. Hãy đóng app rồi mở lại.";

fn message(text: &str, icon: MESSAGEBOX_STYLE) {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Ngó Sen"), MB_OK | MB_SETFOREGROUND | icon) };
}

/// The settings window's check page, which can put Ngo Sen back on the list.
fn open_check() {
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
    run_settings(&["--check"]);
}

/// Starts the settings window installed beside this program, with the
/// same arguments the DLL's menu passes: it saves the setting and tells
/// every app to read it again.
fn settings_program() -> Option<std::path::PathBuf> {
    std::env::current_exe().ok()?.parent().map(|d| d.join("NgoSen.Settings.exe")).filter(|e| e.exists())
}

/// Without a word to the user when it fails.
fn start_settings(args: &[&str]) -> std::io::Result<std::process::Child> {
    std::process::Command::new(settings_program().ok_or(std::io::ErrorKind::NotFound)?).args(args).spawn()
}

fn run_settings(args: &[&str]) -> bool {
    let Some(exe) = settings_program() else {
        message("Không tìm thấy chương trình Cài đặt của Ngó Sen. Hãy cài lại Ngó Sen.", MB_ICONWARNING);
        return false;
    };
    let started = std::process::Command::new(&exe).args(args).spawn();
    if let Err(e) = &started {
        sys::log(&format!("tray: settings window did not start: {e}"));
        message("Không mở được cửa sổ Cài đặt của Ngó Sen.", MB_ICONWARNING);
    }
    started.is_ok()
}
