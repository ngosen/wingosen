//! Pastes a macro's text over the abbreviation before the caret. The
//! clipboard holds a promise of the text (delayed rendering), so the app's
//! read of it is seen: the user's clipboard comes back only after that, and once
//! the field shows the text where it can be read. Given back on a timer, an app
//! slow to paste would get the user's old copy.

use super::*;
use windows::Win32::Foundation::{CloseHandle, GetLastError, SetLastError, WIN32_ERROR};
use windows::Win32::System::DataExchange::GetOpenClipboardWindow;
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, KEYEVENTF_EXTENDEDKEY, VK_BACK, VK_RETURN, VK_SPACE};
use windows::Win32::UI::WindowsAndMessaging::{WM_RENDERALLFORMATS, WM_RENDERFORMAT};
use windows_core::PWSTR;
use wingosen_typing::{ComingBack, PasteWatch};

/// How long the app may take to read the text.
const READ_MS: u64 = 8000;
/// How long after that read the field may take to show the text. Browsers read
/// the clipboard as the keys come and again when the page takes the paste.
const SHOW_MS: u64 = 5000;
/// Giving the clipboard back, tries over a busy one included, ends by then:
/// before `STALE_MS`, when another thread may take it.
const LATEST_MS: u64 = 9500;
/// How long the user's keys wait for that.
const HOLD_MS: u64 = 3000;
/// From the app's read to the keys: it still has to insert the text.
const INSERT_MS: u64 = 40;
/// The same in an app that takes changes as keys. Zalo loses or moves what
/// is typed 50 ms after a paste makes its box grow; 150 ms was enough.
const AS_KEYS_INSERT_MS: u64 = 200;

/// Held keys sent on and not seen by then are taken as arrived: an app may
/// keep them from input methods. Long, as an app may be busy.
const ARRIVE_MS: u64 = 1000;
/// From the app asking about a key to handing it over.
const HAND_OVER_MS: u64 = 300;

struct Paste {
    started: u64,
    timer: usize,
    /// The window and field the text goes to: the held keys go nowhere else.
    foreground: HWND,
    focus: HWND,
    saved: Formats,
    /// An app that takes changes as keys (Zalo): the held keys go later, and
    /// one at a time.
    as_keys: bool,
    /// When the app read the text.
    read: Option<u64>,
    /// When the field showed the text, or was no longer waited for.
    shown: Option<u64>,
    /// The clipboard is settled; only held keys may still be on their way.
    settled: bool,
}

impl Paste {
    fn has_focus(&self) -> bool {
        unsafe { GetForegroundWindow() == self.foreground && GetFocus() == self.focus }
    }
}

/// A key the user typed during the paste. It is sent on with no scan code,
/// which tells it from the keys typed since.
struct HeldKey {
    vk: u16,
    extended: bool,
    shift: bool,
}

thread_local! {
    static PASTE: RefCell<Option<Paste>> = const { RefCell::new(None) };
    /// The promised text, as the clipboard takes it; empty when none is.
    static TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static READ: Cell<Option<u64>> = const { Cell::new(None) };
    /// The field the text goes to, by its context, until it shows the text.
    static WATCH: RefCell<Option<(usize, usize, PasteWatch)>> = const { RefCell::new(None) };
    static HOLDING: Cell<bool> = const { Cell::new(false) };
    static HELD: RefCell<Vec<HeldKey>> = const { RefCell::new(Vec::new()) };
    /// Held keys sent on, and when the last of them were.
    static SENT: RefCell<ComingBack> = RefCell::new(ComingBack::default());
    static SENT_AT: Cell<u64> = const { Cell::new(0) };
    /// When the app was told that a key of the user's will be taken: it does
    /// not type that key any more, so it has to be held.
    static CLAIMED: Cell<Option<u64>> = const { Cell::new(None) };
}

/// Erases `erase` characters before the caret and pastes `text` there. False,
/// with nothing sent, when the user's clipboard cannot be kept. `watch`: the
/// context, how much to read in it, and what tells that it shows the text.
pub fn start(erase: usize, text: &str, watch: Option<(usize, usize, PasteWatch)>) -> bool {
    let t = now().max(1);
    let claimed = RUNNING.try_update(Ordering::AcqRel, Ordering::Acquire, |started| {
        (started == 0 || t.saturating_sub(started) > STALE_MS).then_some(t)
    });
    if claimed.is_err() {
        config::log("paste macro: the clipboard is in use here");
        return false;
    }
    settle_kept();
    let refuse = |why: &str| {
        config::log(&format!("paste macro: {why}"));
        TEXT.take();
        end_owner();
        RUNNING.store(0, Ordering::Release);
        false
    };
    let Ok(saved) = read_all() else { return refuse("the clipboard cannot be kept") };
    TEXT.set(text.replace('\n', "\r\n").encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect());
    READ.set(None);
    if !matches!(write(&[(CF_UNICODETEXT, Vec::new())], Only::Any), Write::Done) {
        TEXT.take();
        let _ = write(&saved, Only::Ours);
        return refuse("the clipboard cannot be written");
    }
    let timer = unsafe { SetTimer(None, 0, TICK_MS, Some(tick)) };
    if timer == 0 {
        TEXT.take();
        let _ = write(&saved, Only::Ours);
        return refuse("no timer");
    }
    let (foreground, focus) = unsafe { (GetForegroundWindow(), GetFocus()) };
    HELD.take();
    SENT.take();
    CLAIMED.set(None);
    WATCH.set(watch);
    HOLDING.set(true);
    let sent = send(&paste_keys(erase));
    config::log(&format!("paste macro: {} units, {} formats kept, keys sent: {sent}", text.encode_utf16().count(), saved.len()));
    PASTE.set(Some(Paste { started: t, timer, foreground, focus, saved, as_keys: config::listed_as_keys() || config::listed_sent_keys(), read: None, shown: None, settled: false }));
    true
}

/// Backspaces, then Ctrl+V, with a Shift the user holds let go meanwhile.
fn paste_keys(erase: usize) -> Vec<INPUT> {
    let down = KEYBD_EVENT_FLAGS(0);
    let press = |vk: VIRTUAL_KEY| [input(vk.0, 0, down), input(vk.0, 0, KEYEVENTF_KEYUP)];
    let shift = shift_down();
    let mut keys = Vec::new();
    if shift {
        keys.push(input(VK_SHIFT.0, 0, KEYEVENTF_KEYUP));
    }
    for _ in 0..erase {
        keys.extend(press(VK_BACK));
    }
    keys.push(input(VK_CONTROL.0, 0, down));
    keys.extend(press(VIRTUAL_KEY(0x56)));
    keys.push(input(VK_CONTROL.0, 0, KEYEVENTF_KEYUP));
    if shift {
        keys.push(input(VK_SHIFT.0, 0, down));
    }
    keys
}

fn input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

fn send(keys: &[INPUT]) -> bool {
    keys.is_empty() || unsafe { SendInput(keys, size_of::<INPUT>() as i32) } as usize == keys.len()
}

fn shift_down() -> bool {
    (unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) }) < 0
}

fn shortcut_key_down() -> bool {
    [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}

/// Whether the user's keys wait for the text to go in. Not those typed in
/// another field since.
pub fn holding() -> bool {
    HOLDING.get() && PASTE.with_borrow(|paste| paste.as_ref().is_some_and(Paste::has_focus))
}

/// How much to read before the caret of context `ctx`, for `field_reads`.
pub fn watched(ctx: usize) -> Option<usize> {
    WATCH.with_borrow(|watch| watch.as_ref().filter(|(id, ..)| *id == ctx).map(|(_, units, _)| *units))
}

/// The text before the caret of the watched field, after a change.
pub fn field_reads(before: &str) {
    if WATCH.with_borrow(|watch| watch.as_ref().is_some_and(|(.., watch)| watch.shows(before))) {
        WATCH.take();
    }
}

/// Keeps a key typed during the paste, to go behind the text. Never logged.
pub fn hold(vk: usize, lparam: LPARAM) {
    let key = HeldKey {
        vk: vk as u16,
        extended: lparam.0 >> 24 & 1 == 1,
        // As it was for this key, which an app busy pasting may take late.
        shift: unsafe { GetKeyState(VK_SHIFT.0 as i32) } < 0,
    };
    HELD.with_borrow_mut(|held| held.push(key));
    CLAIMED.set(None);
}

/// The app asked about a key that `hold` will keep.
pub fn claim() {
    CLAIMED.set(Some(now()));
}

/// A key without a scan code came while keys are held. Whether it is one of
/// the user's, sent on; else it is the paste's own.
pub fn came_back(vk: usize) -> bool {
    SENT.with_borrow_mut(|sent| {
        sent.went_down(vk as u16);
        sent.any()
    })
}

/// Whether a key without a scan code is one of the user's sent on, in an app
/// whose words are rewritten with queued keys, which have none either.
/// `rewriting`: some of those are still on their way. They hold no letters.
pub fn sent_on(vk: usize, rewriting: bool) -> bool {
    let either = [VK_BACK, VK_SPACE, VK_RETURN].iter().any(|k| k.0 as usize == vk);
    SENT.with_borrow_mut(|sent| {
        let users = sent.expects(vk as u16) && !(rewriting && either);
        // Else `came_back` counts it.
        if users && !HOLDING.get() {
            sent.went_down(vk as u16);
        }
        users
    })
}

/// A key without a scan code was let go.
pub fn came_up(vk: usize) {
    SENT.with_borrow_mut(|sent| sent.came_up(vk as u16));
}

/// Sends the held keys on. Keys typed meanwhile are held too, until these
/// came through: one already on its way would overtake them. `last`: no
/// more waiting.
fn release_keys(paste: &Paste, last: bool) {
    if !HOLDING.get() {
        return;
    }
    if !last {
        // With Ctrl held, as while switching to English, they would be a
        // shortcut, and spoil the switch.
        if shortcut_key_down() {
            return;
        }
        if CLAIMED.get().is_some_and(|at| now().saturating_sub(at) < HAND_OVER_MS) {
            return;
        }
        if !SENT.with_borrow(ComingBack::all_in) {
            if now().saturating_sub(SENT_AT.get()) < ARRIVE_MS {
                return;
            }
            config::log("paste macro: held keys not seen again");
            SENT.with_borrow_mut(ComingBack::give_up);
        }
    }
    let mut held = HELD.take();
    if paste.as_keys && !last && held.len() > 1 {
        HELD.set(held.split_off(1));
    }
    if held.is_empty() || last {
        HOLDING.set(false);
    }
    if held.is_empty() {
        return;
    }
    if !paste.has_focus() {
        config::log("paste macro: another field has the focus, held keys dropped");
        HELD.take();
        HOLDING.set(false);
        return;
    }
    let shifted = shift_down();
    let mut now_shifted = shifted;
    let mut keys = Vec::new();
    let mut shift = |keys: &mut Vec<INPUT>, on: bool| {
        if now_shifted != on {
            keys.push(input(VK_SHIFT.0, 0, if on { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP }));
            now_shifted = on;
        }
    };
    for key in &held {
        shift(&mut keys, key.shift);
        let flags = if key.extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        keys.extend([input(key.vk, 0, flags), input(key.vk, 0, flags | KEYEVENTF_KEYUP)]);
    }
    shift(&mut keys, shifted);
    SENT.with_borrow_mut(|sent| sent.sent(held.iter().map(|key| key.vk)));
    SENT_AT.set(now());
    let sent = send(&keys);
    config::log(&format!("paste macro: {} held keys sent: {sent}", held.len()));
}

/// The owner window's messages about the promise.
pub(super) fn on_message(hwnd: HWND, msg: u32, wp: WPARAM) {
    match msg {
        WM_RENDERFORMAT if wp.0 as u32 == CF_UNICODETEXT => render(),
        // The owner goes away with the text not read: it stays, as the app
        // may still paste it.
        WM_RENDERALLFORMATS if TEXT.with_borrow(|t| !t.is_empty()) => {
            if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() {
                if unsafe { GetClipboardOwner() }.ok() == Some(hwnd) {
                    TEXT.with_borrow(|t| set(CF_UNICODETEXT, t));
                }
                let _ = unsafe { CloseClipboard() };
            }
        }
        _ => {}
    }
}

/// Puts `format` on the open clipboard as a promise.
pub(super) fn promise(format: u32) -> bool {
    unsafe { SetLastError(WIN32_ERROR(0)) };
    // Succeeding gives back no handle, which the binding calls an error.
    let _ = unsafe { SetClipboardData(format, None) };
    (unsafe { GetLastError() }) == WIN32_ERROR(0)
}

fn render() {
    let reader = unsafe { GetOpenClipboardWindow() }.ok().filter(|h| !h.is_invalid());
    let (mut pid, mut front) = (0u32, 0u32);
    if let Some(h) = reader {
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    }
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front)) };
    // A clipboard watcher (Windows Defender) in front of the app would hide
    // the app's own read. Given nothing, it leaves the promise standing.
    if reader.is_some() && pid != std::process::id() && pid != front {
        config::log(&format!("paste macro: {} may not read it", exe_of(pid)));
        return;
    }
    if TEXT.with_borrow(|t| !t.is_empty() && set(CF_UNICODETEXT, t)) {
        READ.set(Some(now()));
    }
}

fn exe_of(pid: u32) -> String {
    let Ok(process) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return "another program".into();
    };
    let mut path = [0u16; 512];
    let mut len = path.len() as u32;
    let named = unsafe { QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len) };
    let _ = unsafe { CloseHandle(process) };
    let path = String::from_utf16_lossy(&path[..if named.is_ok() { len as usize } else { 0 }]);
    path.rsplit('\\').next().filter(|name| !name.is_empty()).unwrap_or("another program").into()
}

unsafe extern "system" fn tick(_hwnd: HWND, _msg: u32, _id: usize, _time: u32) {
    let _ = std::panic::catch_unwind(|| {
        let Some(mut paste) = PASTE.take() else { return };
        paste.settled = paste.settled || advance(&mut paste);
        if paste.settled {
            release_keys(&paste, false);
        }
        // Ended with keys on their way, the next one typed would overtake them.
        if paste.settled && !HOLDING.get() { end(&paste) } else { PASTE.set(Some(paste)) }
    });
}

/// Whether the paste is over.
fn advance(paste: &mut Paste) -> bool {
    let t = now();
    if paste.read.is_none()
        && let Some(read) = READ.get()
    {
        config::log(&format!("paste macro: read after {} ms", read.saturating_sub(paste.started)));
        paste.read = Some(read);
    }
    let Some(read) = paste.read else {
        if t.saturating_sub(paste.started) > HOLD_MS {
            release_keys(paste, false);
        }
        // Never read, the text stays: the user's copy put back now could
        // still be what a late paste sends.
        let over = t.saturating_sub(paste.started) > READ_MS;
        if over {
            config::log("paste macro: never read, the text stays on the clipboard");
        }
        return over;
    };
    let since = t.saturating_sub(read);
    let insert = if paste.as_keys { AS_KEYS_INSERT_MS } else { INSERT_MS };
    if since >= insert {
        release_keys(paste, false);
    }
    if since < PASTE_MS {
        return false;
    }
    let running = t.saturating_sub(paste.started);
    if WATCH.with_borrow(Option::is_some) {
        // Someone copied since: there is nothing to give back.
        if !still_ours() {
            config::log("paste macro: a newer copy stays");
            return true;
        }
        if since < SHOW_MS && running < LATEST_MS - GIVE_BACK_MS {
            return false;
        }
        config::log("paste macro: the field did not show the text");
        WATCH.take();
    }
    let given_up = *paste.shown.get_or_insert(t) + GIVE_BACK_MS < t || running > LATEST_MS;
    give_back(paste) || given_up
}

/// Whether the clipboard still holds the promise. Opens nothing.
fn still_ours() -> bool {
    OWNER.get().is_some_and(|ours| unsafe { GetClipboardOwner() }.ok() == Some(ours))
}

fn give_back(paste: &Paste) -> bool {
    // Emptied first: the window going away would write it over the user's.
    TEXT.take();
    match write(&paste.saved, Only::Ours) {
        Write::Busy => false,
        Write::NotOurs => {
            config::log("paste macro: a newer copy stays");
            true
        }
        Write::Done | Write::Partial => {
            config::log("paste macro: clipboard given back");
            true
        }
    }
}

fn end(paste: &Paste) {
    let _ = unsafe { KillTimer(None, paste.timer) };
    release_keys(paste, true);
    end_owner();
    TEXT.take();
    WATCH.take();
    // Not when another thread took over since.
    let _ = RUNNING.compare_exchange(paste.started, 0, Ordering::AcqRel, Ordering::Relaxed);
}

/// Ends this thread's paste at once: the service is going away.
pub(super) fn cancel() {
    let Some(paste) = PASTE.take() else { return };
    if paste.read.or(READ.get()).is_some() {
        give_back(&paste);
    }
    end(&paste);
    config::log("paste macro: cancelled");
}
