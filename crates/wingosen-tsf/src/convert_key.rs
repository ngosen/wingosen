//! The conversion hotkey (Chuyển mã in an app): copies the selection with
//! Ctrl+C, converts it with the saved settings, pastes the result with
//! Ctrl+V, then gives the user's clipboard back. Every step runs from a timer
//! on the app's own thread, so the app handles our keys between steps.
//!
//! The keys go out only once the hotkey is let go: with Ctrl and Shift still
//! held, the app would read Ctrl+Shift+C.
//!
//! Keeping the user's clipboard reads every format, which makes a program
//! that put a large copy off until asked (Excel) produce it now; the app
//! waits while it does, as it would for a paste.
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicU64, Ordering};

use windows::Win32::Foundation::{
    GetLastError, GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, LRESULT, SetLastError, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Gdi::{DeleteEnhMetaFile, GetEnhMetaFileBits, HENHMETAFILE, SetEnhMetaFileBits};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner, GetClipboardSequenceNumber,
    GetOpenClipboardWindow, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetFocus, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    KEYEVENTF_EXTENDEDKEY, VIRTUAL_KEY, VK_BACK, VK_CONTROL, VK_F9, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::System::Threading::Sleep;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClassNameW, GetForegroundWindow, GetWindowThreadProcessId, HWND_MESSAGE,
    KillTimer,
    RegisterClassW, SetTimer, WINDOW_EX_STYLE, WM_RENDERALLFORMATS, WM_RENDERFORMAT, WINDOW_STYLE, WNDCLASSW,
};
use windows_core::w;
use wingosen_typing::ConvertMiss;

use crate::config;

const CF_UNICODETEXT: u32 = 13;
const CF_ENHMETAFILE: u32 = 14;
const TICK_MS: u32 = 20;
/// How long the hotkey may stay down before the run gives up.
const RELEASE_MS: u64 = 3000;
/// How long the app may take to put the selection on the clipboard.
const COPY_MS: u64 = 1500;
/// How long the result stays on the clipboard for the app to paste it.
const PASTE_MS: u64 = 500;
/// How long a busy clipboard is waited for to give the user's back.
const GIVE_BACK_MS: u64 = 1500;
/// A run older than this is taken as lost with its thread.
const STALE_MS: u64 = 10_000;
/// The most the clipboard's formats may weigh to be kept and given back.
const KEEP_BYTES: usize = 64 << 20;

/// When this process's run started, 0 for none. One run per process: a
/// second thread's run would keep the first one's result as the user's
/// clipboard.
static RUNNING: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Copy)]
enum Step {
    /// Waiting for the hotkey's keys to go up.
    Release,
    /// Ctrl+C sent; waiting for the clipboard to change from `seq`.
    Copy { seq: u32, since: u64 },
    /// The result set and Ctrl+V sent.
    Paste { since: u64 },
}

type Formats = Vec<(u32, Vec<u8>)>;

struct Run {
    step: Step,
    started: u64,
    timer: usize,
    /// The window and field the key was pressed in: our keys go nowhere else.
    foreground: HWND,
    focus: HWND,
    /// The user's clipboard, to give back; None until read.
    saved: Option<Formats>,
}

thread_local! {
    /// Taken out while a step runs: a tick that comes in meanwhile (a
    /// program making clipboard data may pump messages) finds nothing to do.
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
    static OWNER: Cell<Option<HWND>> = const { Cell::new(None) };
    /// A step is running, with the run taken out of RUN.
    static STEPPING: Cell<bool> = const { Cell::new(false) };
    /// The service went away while a step ran: end the run after it.
    static CANCELLED: Cell<bool> = const { Cell::new(false) };
}

/// Starts a conversion; a press while one runs is dropped.
pub fn start() {
    let t = now().max(1);
    let claimed = RUNNING.try_update(Ordering::AcqRel, Ordering::Acquire, |started| {
        (started == 0 || t.saturating_sub(started) > STALE_MS).then_some(t)
    });
    if claimed.is_err() {
        config::log("convert key: already running");
        return;
    }
    // An edit in place just before: settle its clipboard now, before the
    // backup below and before our Ctrl+C could be taken for Word's copy.
    settle_kept();
    // A run of this thread taken over as stale: its timer must not go on.
    if let Some(old) = RUN.take() {
        let _ = unsafe { KillTimer(None, old.timer) };
    }
    let timer = unsafe { SetTimer(None, 0, TICK_MS, Some(tick)) };
    if timer == 0 {
        RUNNING.store(0, Ordering::Release);
        config::log("convert key: no timer");
        return;
    }
    let (foreground, focus) = unsafe { (GetForegroundWindow(), GetFocus()) };
    RUN.set(Some(Run { step: Step::Release, started: t, timer, foreground, focus, saved: None }));
    config::log("convert key: pressed");
}

/// Ends this thread's run at once, giving the clipboard back: the service
/// is going away.
pub fn cancel() {
    if let Some(p) = PASTE.take() {
        end_paste(p, "cancelled");
    }
    if STEPPING.get() {
        CANCELLED.set(true);
    }
    if let Some(mut run) = RUN.take() {
        give_back_now(&mut run);
        end(&run);
        config::log("convert key: cancelled");
    }
}

/// Gives the clipboard back before the run ends, waiting a little for a
/// program that holds it open: the backup goes with the run.
fn give_back_now(run: &mut Run) {
    for _ in 0..10 {
        if !clipboard_changed(run) || give_back(run) {
            return;
        }
        unsafe { Sleep(20) };
    }
    config::log("convert key: clipboard not given back");
}

unsafe extern "system" fn tick(_hwnd: HWND, _msg: u32, _id: usize, _time: u32) {
    let Some(mut run) = RUN.take() else { return };
    STEPPING.set(true);
    // A panic must not unwind into the app's message loop.
    let next = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| advance(&mut run)));
    STEPPING.set(false);
    if CANCELLED.take() {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| give_back_now(&mut run)));
        end(&run);
        config::log("convert key: cancelled");
        return;
    }
    match next {
        Ok(Next::Wait) => RUN.set(Some(run)),
        Ok(Next::Done) => {
            end(&run);
            config::log("convert key: done");
        }
        Ok(Next::Miss(miss)) => {
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                give_back_now(&mut run);
                config::log(&format!("convert key: {miss:?}"));
                crate::notice::show("Chưa chuyển mã", &miss.message());
            }));
            end(&run);
        }
        Err(_) => {
            end(&run);
            config::log("panic in convert key");
        }
    }
}

fn end(run: &Run) {
    let _ = unsafe { KillTimer(None, run.timer) };
    // Windows tells the clipboard's owner when it is emptied: no window of
    // ours may outlive the run, or the message could come after this DLL is
    // unloaded. What we wrote stays on the clipboard without an owner.
    end_owner();
    RUNNING.store(0, Ordering::Release);
}

fn end_owner() {
    if let Some(h) = OWNER.take() {
        let _ = unsafe { DestroyWindow(h) };
    }
}

enum Next {
    Wait,
    Done,
    Miss(ConvertMiss),
}

fn advance(run: &mut Run) -> Next {
    let t = now();
    match run.step {
        Step::Release => {
            if keys_down() {
                return if t - run.started > RELEASE_MS { Next::Miss(ConvertMiss::KeysHeld) } else { Next::Wait };
            }
            if run.saved.is_none() {
                match read_all() {
                    Ok(saved) => run.saved = Some(saved),
                    Err(Keep::TooBig) => return Next::Miss(ConvertMiss::ClipboardTooBig),
                    Err(Keep::Busy) if t - run.started > RELEASE_MS => return Next::Miss(ConvertMiss::ClipboardBusy),
                    Err(Keep::Busy) => return Next::Wait,
                }
            }
            // After the backup, which may have waited on another program.
            if !same_place(run) {
                return Next::Miss(ConvertMiss::FocusMoved);
            }
            let seq = unsafe { GetClipboardSequenceNumber() };
            if !chord(0x43) {
                return Next::Miss(ConvertMiss::KeysNotSent);
            }
            run.step = Step::Copy { seq, since: now() };
            Next::Wait
        }
        Step::Copy { seq, since } => {
            if unsafe { GetClipboardSequenceNumber() } == seq {
                return if t - since > COPY_MS { Next::Miss(ConvertMiss::NothingCopied) } else { Next::Wait };
            }
            if line_copy() {
                return Next::Miss(ConvertMiss::NothingCopied);
            }
            let text = match read_text() {
                Ok(Copied::Text(text)) => text,
                Ok(Copied::NoText) => return Next::Miss(ConvertMiss::NotText),
                Ok(Copied::Elsewhere) => {
                    // Another program wrote: that is the clipboard now, to keep.
                    run.saved = None;
                    return Next::Miss(ConvertMiss::NothingCopied);
                }
                Err(()) if t - since > COPY_MS => return Next::Miss(ConvertMiss::ClipboardBusy),
                Err(()) => return Next::Wait,
            };
            let settings = config::convert_settings();
            if wingosen_typing::not_in_source(&text, &settings) {
                return Next::Miss(ConvertMiss::NotInSource { from: settings.from });
            }
            let converted = wingosen_typing::convert(&text, &settings);
            let Some(converted) = converted.filter(|c| *c != text) else {
                return Next::Miss(ConvertMiss::Unchanged { from: settings.from });
            };
            if !same_place(run) {
                return Next::Miss(ConvertMiss::FocusMoved);
            }
            if !matches!(write(&[(CF_UNICODETEXT, utf16z(&converted))], Only::Any), Write::Done) {
                return Next::Miss(ConvertMiss::ClipboardBusy);
            }
            // From here the clipboard holds our result: a miss gives it back.
            run.step = Step::Paste { since: now() };
            if !chord(0x56) {
                return Next::Miss(ConvertMiss::KeysNotSent);
            }
            config::log(&format!(
                "convert key: {} units copied, {} pasted",
                text.encode_utf16().count(),
                converted.encode_utf16().count()
            ));
            // Timed from the paste, not the copy: converting may take a while.
            run.step = Step::Paste { since: now() };
            Next::Wait
        }
        Step::Paste { since, .. } => {
            if t - since < PASTE_MS {
                return Next::Wait;
            }
            if give_back(run) {
                return Next::Done;
            }
            if t - since > PASTE_MS + GIVE_BACK_MS {
                config::log("convert key: clipboard not given back");
                return Next::Done;
            }
            // Another program holds the clipboard open: try at the next tick.
            Next::Wait
        }
    }
}

/// Whether the clipboard may no longer hold what the user had.
fn clipboard_changed(run: &Run) -> bool {
    match run.step {
        Step::Release => false,
        // A write from another program since is the user's newer copy.
        Step::Copy { seq, .. } => (unsafe { GetClipboardSequenceNumber() }) != seq && copied_here(),
        Step::Paste { .. } => true,
    }
}

/// Puts the user's clipboard back. Once our result is on it, only while it
/// is still ours: a copy made since is the user's newer one. False only
/// while another program holds the clipboard open; the backup stays for a
/// retry.
fn give_back(run: &mut Run) -> bool {
    let Some(saved) = run.saved.as_ref() else { return true };
    let only_ours = matches!(run.step, Step::Paste { .. });
    let done = match write(saved, if only_ours { Only::Ours } else { Only::Any }) {
        // Partial: as much as could be put back; retrying would empty it again.
        Write::Done | Write::Partial | Write::NotOurs => true,
        Write::Busy => false,
    };
    if done {
        run.saved = None;
    }
    done
}

/// The user's clipboard kept around an edit made in place: Word puts the
/// text an input method edits inside the selection on the clipboard.
pub struct Kept {
    /// None when not read: the clipboard was this process's own.
    saved: Option<Formats>,
    seq: u32,
    timer: usize,
    /// Checks left while the clipboard stays busy.
    tries: u32,
}

thread_local! {
    static KEPT: RefCell<Option<Kept>> = const { RefCell::new(None) };
}

/// Keeps the clipboard before an edit in place; the miss when it cannot be.
pub fn keep_clipboard() -> std::result::Result<Kept, ConvertMiss> {
    let seq = unsafe { GetClipboardSequenceNumber() };
    let state = clip_state();
    let read = read_all();
    match &read {
        Ok(f) => {
            KEEPABLE.set(Some((seq, true)));
            config::log(&format!("clipboard kept: {} formats, {state}", f.len()));
        }
        Err(Keep::TooBig) => {
            KEEPABLE.set(Some((seq, false)));
            config::log(&format!("clipboard not kept: too big, {state}"));
        }
        Err(Keep::Busy) => config::log(&format!("clipboard not kept: busy, {state}")),
    }
    let kept = match read {
        Ok(saved) => Ok(Kept { saved: Some(saved), seq, timer: 0, tries: KEPT_TRIES }),
        Err(Keep::Busy) => Err(ConvertMiss::ClipboardBusy),
        Err(Keep::TooBig) => Err(ConvertMiss::ClipboardTooBig),
    };
    if kept.is_err() {
        end_owner();
    }
    kept
}

/// As `keep_clipboard`, for an edit made while typing (a move, a take-back).
/// A clipboard this process owns is not opened: Word renders its own
/// delayed copy inside our key handling when read, then refuses edits and
/// loses keys. Word was not seen writing for these edits; a write is only
/// noted, as there is nothing to put back.
pub fn keep_clipboard_typing() -> std::result::Result<Kept, ConvertMiss> {
    if owned_here() {
        let seq = unsafe { GetClipboardSequenceNumber() };
        config::log(&format!("clipboard not read: owned here, {}", clip_state()));
        return Ok(Kept { saved: None, seq, timer: 0, tries: KEPT_TRIES });
    }
    keep_clipboard()
}

/// Whether a window of this process owns the clipboard. Opens nothing.
fn owned_here() -> bool {
    let Ok(owner) = (unsafe { GetClipboardOwner() }) else { return false };
    if owner.is_invalid() {
        return false;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(owner, Some(&mut pid)) };
    pid == std::process::id()
}

thread_local! {
    /// The clipboard sequence number of the last `keep_clipboard`, and
    /// whether it could keep it.
    static KEEPABLE: Cell<Option<(u32, bool)>> = const { Cell::new(None) };
}

/// Whether `keep_clipboard` could keep the clipboard as it is now, as far as
/// known without touching it: no, only when it last failed on this very
/// clipboard (too big). Called on every word end, it opens nothing, and
/// nothing measures the clipboard meanwhile: reading it makes its owner
/// render it, Word too, which then refused edits and lost keys.
pub fn clipboard_keepable() -> bool {
    KEEPABLE.get().is_none_or(|(seq, keepable)| keepable || seq != unsafe { GetClipboardSequenceNumber() })
}

/// Whether a clipboard-route run is going on in this process: an edit in
/// place now could take its result for the user's clipboard.
pub fn running() -> bool {
    RUNNING.load(Ordering::Acquire) != 0
}

/// After the edit: gives the clipboard back if this process wrote to it,
/// now and again a little later, in case the app writes late or the
/// clipboard is busy.
pub fn after_edit(mut kept: Kept) {
    TYPING_RESTORE.set(false);
    if let Some(old) = KEPT.take() {
        let _ = unsafe { KillTimer(None, old.timer) };
        config::log(&format!("clipboard check replaced (kept at seq {})", old.seq));
    }
    if give_back_kept(&kept) == Settled::Yes {
        end_owner();
        return;
    }
    kept.timer = unsafe { SetTimer(None, 0, KEPT_MS, Some(kept_tick)) };
    config::log(&format!("clipboard check due (kept at seq {}, timer {})", kept.seq, kept.timer != 0));
    if kept.timer != 0 {
        KEPT.set(Some(kept));
    }
    end_owner();
}

thread_local! {
    /// The restore due was set by an edit made while typing (`after_typing_edit`).
    static TYPING_RESTORE: Cell<bool> = const { Cell::new(false) };
}

/// As `after_edit`, for an edit made while typing (a move, a take-back): the
/// next key cancels the later checks (`key_after_typing_edit`).
pub fn after_typing_edit(kept: Kept) {
    after_edit(kept);
    TYPING_RESTORE.set(KEPT.with(|k| k.borrow().is_some()));
}

/// A key came after an edit made while typing: a copy it makes (Ctrl+C in
/// the same editor) must not be taken for the app's own and replaced, so the
/// later checks for one are dropped. Opens nothing.
pub fn key_after_typing_edit() {
    if !TYPING_RESTORE.replace(false) {
        return;
    }
    if let Some(kept) = KEPT.take() {
        let _ = unsafe { KillTimer(None, kept.timer) };
        config::log(&format!("clipboard check dropped by a key (kept at seq {}), {}", kept.seq, clip_state()));
    }
    // Its owner window too, as after every other end of a check.
    if !running() {
        end_owner();
    }
}

/// When a late write is looked for after an edit in place, and how often
/// while the clipboard stays busy.
const KEPT_MS: u32 = 300;
const KEPT_TRIES: u32 = 5;

unsafe extern "system" fn kept_tick(_hwnd: HWND, _msg: u32, _id: usize, _time: u32) {
    let Some(mut kept) = KEPT.take() else { return };
    let settled =
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| give_back_kept(&kept))).unwrap_or(Settled::Yes);
    kept.tries = kept.tries.saturating_sub(1);
    // A busy clipboard is tried until the tries run out. No write yet gets
    // one more look only: Word writes during the edit, and a copy the user
    // makes later must not be taken for its.
    let again = match settled {
        Settled::Yes => false,
        Settled::Busy => kept.tries > 0,
        Settled::No => kept.tries + 1 >= KEPT_TRIES,
    };
    if again {
        KEPT.set(Some(kept));
    } else {
        let _ = unsafe { KillTimer(None, kept.timer) };
        if settled == Settled::Busy {
            config::log("convert in place: clipboard not given back");
        }
        config::log(&format!("clipboard check over (kept at seq {}), {}", kept.seq, clip_state()));
    }
    end_owner();
}

#[derive(PartialEq)]
enum Settled {
    /// Given back, or nothing to give back for.
    Yes,
    /// Nothing written yet.
    No,
    /// Written by this process, but the clipboard is busy.
    Busy,
}

/// Puts `kept` back when this process wrote to the clipboard since.
fn give_back_kept(kept: &Kept) -> Settled {
    if unsafe { GetClipboardSequenceNumber() } == kept.seq {
        config::detail(&format!("clipboard unchanged since kept (seq {})", kept.seq));
        return Settled::No;
    }
    // A copy from another program is the user's: leave it.
    if !copied_here() {
        config::log(&format!("clipboard left: written elsewhere since kept (seq {}), {}", kept.seq, clip_state()));
        return Settled::Yes;
    }
    config::log(&format!("clipboard written here since kept (seq {}), {}", kept.seq, clip_state()));
    let Some(saved) = kept.saved.as_ref() else {
        config::log("clipboard written by the app during a rewrite (owner this app)");
        return Settled::Yes;
    };
    // Checked again under the lock: a copy may come in before it is taken.
    match write(saved, Only::FromHere) {
        Write::Busy => {
            config::log("clipboard busy, not given back yet");
            return Settled::Busy;
        }
        Write::NotOurs => {
            config::log("clipboard left: written elsewhere under the lock");
            return Settled::Yes;
        }
        _ => {}
    }
    config::log(&format!("convert in place: clipboard given back, {}", clip_state()));
    Settled::Yes
}

/// Lets go of a kept clipboard no edit was made after.
pub fn drop_kept() {
    if !running() {
        end_owner();
    }
}

/// Settles a pending check at once, waiting a little for a busy
/// clipboard: before the next conversion, or when the service goes away.
pub fn settle_kept() {
    let Some(kept) = KEPT.take() else { return };
    let _ = unsafe { KillTimer(None, kept.timer) };
    config::log(&format!("clipboard check settled now (kept at seq {})", kept.seq));
    for _ in 0..10 {
        if give_back_kept(&kept) != Settled::Busy {
            break;
        }
        unsafe { Sleep(20) };
    }
    if !running() {
        end_owner();
    }
}

/// Whether the keys still go to the window and field the key was pressed in.
fn same_place(run: &Run) -> bool {
    unsafe { GetForegroundWindow() == run.foreground && GetFocus() == run.focus }
}

/// Whether the clipboard was last written from this process, as our Ctrl+C
/// makes the app do. A write with no owner says nothing either way.
fn copied_here() -> bool {
    let Ok(owner) = (unsafe { GetClipboardOwner() }) else { return true };
    if owner.is_invalid() {
        return true;
    }
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(owner, Some(&mut pid)) };
    pid == std::process::id()
}

/// The clipboard's sequence number and owner for the log. Opens nothing, so
/// its owner renders nothing; no content.
pub fn clip_state() -> String {
    let seq = unsafe { GetClipboardSequenceNumber() };
    let owner = match unsafe { GetClipboardOwner() } {
        Ok(h) if !h.is_invalid() => {
            let mut pid = 0u32;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            let mut class = [0u16; 64];
            let n = (unsafe { GetClassNameW(h, &mut class) }.max(0) as usize).min(class.len());
            let whose = if pid == std::process::id() { "this app" } else { "another app" };
            format!("{whose} ({})", String::from_utf16_lossy(&class[..n]))
        }
        _ => "none".into(),
    };
    format!("seq {seq}, owner {owner}")
}

thread_local! {
    static SEEN_SEQ: Cell<u32> = const { Cell::new(0) };
}

/// Logs a clipboard change since the last call, at Log >= 2: a timeline of
/// who wrote it between keys. Opens nothing.
pub fn note_clipboard_change() {
    if !config::detail_on() {
        return;
    }
    let seq = unsafe { GetClipboardSequenceNumber() };
    if SEEN_SEQ.replace(seq) != seq {
        config::detail(&format!("clipboard changed: {}", clip_state()));
    }
}

/// Whether a key of the hotkey is still down.
fn keys_down() -> bool {
    [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN, VK_F9].iter().any(|vk| unsafe { GetAsyncKeyState(vk.0 as i32) } < 0)
}

/// Sends Ctrl and the key, both let go. Shift and Alt are let go first,
/// under Ctrl so a lone Alt release opens no menu: an app that still reads
/// them down would take Ctrl+Shift+V, which pastes nothing in Word.
fn chord(vk: u16) -> bool {
    let key = |vk: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    };
    let inputs = [
        key(VK_CONTROL, KEYBD_EVENT_FLAGS(0)),
        key(VK_SHIFT, KEYEVENTF_KEYUP),
        key(VK_MENU, KEYEVENTF_KEYUP),
        key(VIRTUAL_KEY(vk), KEYBD_EVENT_FLAGS(0)),
        key(VIRTUAL_KEY(vk), KEYEVENTF_KEYUP),
        key(VK_CONTROL, KEYEVENTF_KEYUP),
    ];
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    sent as usize == inputs.len()
}

/// Formats that are neither a block of memory nor an enhanced metafile, or
/// that Windows makes from another format, are not kept: CF_BITMAP,
/// CF_METAFILEPICT and CF_PALETTE come back from CF_DIB and CF_ENHMETAFILE.
/// The private and GDI object ranges may hold any handle, which cannot be
/// read safely.
fn keepable(format: u32) -> bool {
    !matches!(format, 2 | 3 | 9 | 0x80 | 0x82 | 0x83 | 0x8E | 0x200..=0x3FF)
}

enum Keep {
    Busy,
    TooBig,
}

/// Every format on the clipboard as bytes. A format the clipboard cannot
/// produce is left out: there is nothing of it to lose.
fn read_all() -> Result<Formats, Keep> {
    config::log("clipboard opened: read all formats");
    unsafe { OpenClipboard(owner()) }.map_err(|_| Keep::Busy)?;
    let mut all: Formats = Vec::new();
    let mut left = KEEP_BYTES;
    let mut format = 0;
    let mut bitmap = false;
    let mut result = Ok(());
    loop {
        format = unsafe { EnumClipboardFormats(format) };
        if format == 0 {
            break;
        }
        // Behind a bitmap both DIBs are Windows' own copies of it, and the
        // second one's colors are off: kept, it would become the bitmap.
        bitmap |= format == 2 && !all.iter().any(|(f, _)| matches!(f, 8 | 17));
        if !keepable(format) || (bitmap && format == 17 && all.iter().any(|(f, _)| *f == 8)) {
            continue;
        }
        let Ok(handle) = (unsafe { GetClipboardData(format) }) else { continue };
        let bytes = if format == CF_ENHMETAFILE { metafile_bytes(handle, left) } else { bytes_of(handle, left) };
        match bytes {
            Ok(Some(bytes)) => {
                left -= bytes.len();
                all.push((format, bytes));
            }
            Ok(None) => {}
            Err(()) => {
                result = Err(Keep::TooBig);
                break;
            }
        }
    }
    let _ = unsafe { CloseClipboard() };
    result.map(|()| all)
}

/// Whether the copy was of a whole line for want of a selection (VS Code).
fn line_copy() -> bool {
    config::log("clipboard opened: line copy check");
    if unsafe { OpenClipboard(owner()) }.is_err() {
        return false;
    }
    let format = unsafe { RegisterClipboardFormatW(w!("Chromium Web Custom MIME Data Format")) };
    let data = unsafe { GetClipboardData(format) }.ok().and_then(|h| bytes_of(h, KEEP_BYTES).ok().flatten());
    let _ = unsafe { CloseClipboard() };
    data.is_some_and(|d| wingosen_typing::copied_without_selection(&d))
}

enum Copied {
    Text(String),
    NoText,
    /// Written from another process, so not by our Ctrl+C.
    Elsewhere,
}

/// What our Ctrl+C put on the clipboard, checked and read while it is held
/// open, so that no other write slips in between; Err while busy.
fn read_text() -> Result<Copied, ()> {
    config::log("clipboard opened: read text");
    unsafe { OpenClipboard(owner()) }.map_err(|_| ())?;
    if !copied_here() {
        let _ = unsafe { CloseClipboard() };
        return Ok(Copied::Elsewhere);
    }
    let bytes =
        unsafe { GetClipboardData(CF_UNICODETEXT) }.ok().and_then(|h| bytes_of(h, KEEP_BYTES).ok().flatten());
    let _ = unsafe { CloseClipboard() };
    Ok(match bytes {
        Some(b) => {
            let units: Vec<u16> =
                b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).take_while(|&u| u != 0).collect();
            Copied::Text(String::from_utf16_lossy(&units))
        }
        None => Copied::NoText,
    })
}

/// A block of memory's bytes: Err when it weighs over `limit`, checked
/// before copying it; Ok(None) when it cannot be read.
fn bytes_of(handle: HANDLE, limit: usize) -> Result<Option<Vec<u8>>, ()> {
    let mem = HGLOBAL(handle.0);
    let size = unsafe { GlobalSize(mem) };
    if size > limit {
        return Err(());
    }
    let p = unsafe { GlobalLock(mem) };
    if p.is_null() {
        return Ok(None);
    }
    let bytes = unsafe { std::slice::from_raw_parts(p.cast::<u8>(), size) }.to_vec();
    let _ = unsafe { GlobalUnlock(mem) };
    Ok(Some(bytes))
}

fn metafile_bytes(handle: HANDLE, limit: usize) -> Result<Option<Vec<u8>>, ()> {
    let emf = HENHMETAFILE(handle.0);
    let size = unsafe { GetEnhMetaFileBits(emf, None) } as usize;
    if size > limit {
        return Err(());
    }
    if size == 0 {
        return Ok(None);
    }
    let mut bytes = vec![0u8; size];
    let read = unsafe { GetEnhMetaFileBits(emf, Some(&mut bytes)) } as usize;
    Ok((read == size).then_some(bytes))
}

/// Whose clipboard `write` may replace, checked while holding it.
enum Only {
    Any,
    /// Only while our window owns it.
    Ours,
    /// Only while a window of this process owns it.
    FromHere,
}

enum Write {
    Done,
    /// Emptied, but a format could not be written.
    Partial,
    /// Another program holds the clipboard open.
    Busy,
    /// Asked to write only over our own, and someone copied since.
    NotOurs,
}

/// Replaces the clipboard with `formats`, kept out of clipboard history and
/// the cloud clipboard: neither the result nor the user's own copy put back
/// is a new copy, and only as `only` allows. Ownership, not the sequence number: on Windows 11 the
/// number had moved by then in every app tested, with nothing else copied.
fn write(formats: &[(u32, Vec<u8>)], only: Only) -> Write {
    let ours = owner();
    config::log(&format!("clipboard opened: write {} formats, {}", formats.len(), clip_state()));
    if unsafe { OpenClipboard(ours) }.is_err() {
        return Write::Busy;
    }
    let allowed = match only {
        Only::Any => true,
        Only::Ours => ours.is_some() && unsafe { GetClipboardOwner() }.ok() == ours,
        Only::FromHere => copied_here(),
    };
    if !allowed {
        let _ = unsafe { CloseClipboard() };
        config::log("clipboard write skipped: not ours");
        return Write::NotOurs;
    }
    let mut ok = unsafe { EmptyClipboard() }.is_ok();
    let zero = 0u32.to_le_bytes().to_vec();
    let private = [
        (unsafe { RegisterClipboardFormatW(w!("ExcludeClipboardContentFromMonitorProcessing")) }, zero.clone()),
        (unsafe { RegisterClipboardFormatW(w!("CanIncludeInClipboardHistory")) }, zero.clone()),
        (unsafe { RegisterClipboardFormatW(w!("CanUploadToCloudClipboard")) }, zero),
    ];
    for (format, bytes) in formats.iter().chain(private.iter()) {
        // No bytes: made when an app asks for it (WM_RENDERFORMAT).
        if bytes.is_empty() && *format == CF_UNICODETEXT {
            unsafe { SetLastError(WIN32_ERROR(0)) };
            let _ = unsafe { SetClipboardData(*format, None) };
            ok &= unsafe { GetLastError() } == WIN32_ERROR(0);
            continue;
        }
        ok &= if *format == CF_ENHMETAFILE { set_metafile(bytes) } else { set(*format, bytes) };
    }
    let _ = unsafe { CloseClipboard() };
    config::log(&format!("clipboard written ({}), {}", if ok { "all" } else { "partly" }, clip_state()));
    if ok {
        Write::Done
    } else {
        config::log("convert key: a clipboard format was not written");
        Write::Partial
    }
}

fn set(format: u32, bytes: &[u8]) -> bool {
    let Ok(mem) = (unsafe { GlobalAlloc(GMEM_MOVEABLE, bytes.len().max(1)) }) else { return false };
    let p = unsafe { GlobalLock(mem) };
    if p.is_null() {
        let _ = unsafe { GlobalFree(Some(mem)) };
        return false;
    }
    unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast::<u8>(), bytes.len()) };
    let _ = unsafe { GlobalUnlock(mem) };
    // The clipboard owns the memory once set, and only then.
    if unsafe { SetClipboardData(format, Some(HANDLE(mem.0))) }.is_err() {
        let _ = unsafe { GlobalFree(Some(mem)) };
        return false;
    }
    true
}

fn set_metafile(bytes: &[u8]) -> bool {
    let emf = unsafe { SetEnhMetaFileBits(bytes) };
    if emf.is_invalid() {
        return false;
    }
    if unsafe { SetClipboardData(CF_ENHMETAFILE, Some(HANDLE(emf.0))) }.is_err() {
        let _ = unsafe { DeleteEnhMetaFile(Some(emf)) };
        return false;
    }
    true
}

fn utf16z(text: &str) -> Vec<u8> {
    text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

fn now() -> u64 {
    crate::service::now_ms()
}

unsafe extern "system" fn owner_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let _ = std::panic::catch_unwind(|| match msg {
        WM_RENDERFORMAT if wp.0 as u32 == CF_UNICODETEXT => render(),
        // The owner goes away with the text not read yet: it stays on the
        // clipboard, as the app may still paste it.
        WM_RENDERALLFORMATS if unsafe { OpenClipboard(Some(hwnd)) }.is_ok() => {
            if unsafe { GetClipboardOwner() }.ok() == Some(hwnd) {
                PASTE_TEXT.with_borrow(|t| t.is_empty() || set(CF_UNICODETEXT, t));
            }
            let _ = unsafe { CloseClipboard() };
        }
        _ => {}
    });
    unsafe { DefWindowProcW(hwnd, msg, wp, lp) }
}

/// A window of this thread to own what we put on the clipboard during a run:
/// after EmptyClipboard with no owner, SetClipboardData may fail.
fn owner() -> Option<HWND> {
    if let Some(h) = OWNER.get() {
        return Some(h);
    }
    let class = WNDCLASSW {
        lpfnWndProc: Some(owner_proc),
        hInstance: crate::module(),
        lpszClassName: w!("ngosen-convert"),
        ..Default::default()
    };
    // Fails harmlessly when another thread of this process registered it.
    unsafe { RegisterClassW(&class) };
    let h = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("ngosen-convert"),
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
    OWNER.set(Some(h));
    Some(h)
}

/// How long the app may take to read a pasted macro text.
const READ_MS: u64 = 8000;

/// A macro text being pasted. The clipboard holds a promise of it, so the
/// app's read is seen: the user's clipboard comes back only after it, never
/// in place of the text.
struct Paste {
    started: u64,
    timer: usize,
    saved: Formats,
    /// When the app read the text.
    read: Option<u64>,
    replayed: bool,
}

/// A key typed while the paste is under way: virtual key, scan code,
/// extended, with Shift.
type HeldKey = (u16, u16, bool, bool);

thread_local! {
    static PASTE: RefCell<Option<Paste>> = const { RefCell::new(None) };
    static PASTE_TEXT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
    static RENDERED: Cell<Option<u64>> = const { Cell::new(None) };
    static HOLDING: Cell<bool> = const { Cell::new(false) };
    static HELD: RefCell<Vec<HeldKey>> = const { RefCell::new(Vec::new()) };
}

fn render() {
    let reader = unsafe { GetOpenClipboardWindow() }.ok().filter(|h| !h.is_invalid());
    let mut pid = 0u32;
    if let Some(h) = reader {
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    }
    // A clipboard watcher in front of the app would hide the app's own read:
    // with nothing given, the promise stands for the next reader.
    let mut front = 0u32;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut front)) };
    if reader.is_some() && pid != std::process::id() && pid != front {
        config::log(&format!("paste macro: read by {} refused", exe_of(pid)));
        return;
    }
    let done = PASTE_TEXT.with_borrow(|t| set(CF_UNICODETEXT, t));
    let whose = if reader.is_none() { "unknown" } else if pid == std::process::id() { "this app" } else { "another app" };
    config::log(&format!("paste macro: read by {whose}, written {done}"));
    if whose != "another app" {
        RENDERED.set(Some(now()));
    }
}

fn exe_of(pid: u32) -> String {
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    let Ok(h) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return "unknown".into() };
    let mut name = [0u16; 512];
    let mut len = name.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(name.as_mut_ptr()), &mut len) };
    let _ = unsafe { windows::Win32::Foundation::CloseHandle(h) };
    let path = String::from_utf16_lossy(&name[..if ok.is_ok() { len as usize } else { 0 }]);
    path.rsplit('\\').next().unwrap_or_default().to_string()
}

/// Erases `backspaces` characters and pastes `text`. False, with nothing
/// sent, when the clipboard cannot be kept.
pub fn paste_text(backspaces: usize, text: &str) -> bool {
    let t = now().max(1);
    if RUNNING
        .try_update(Ordering::AcqRel, Ordering::Acquire, |s| (s == 0 || t.saturating_sub(s) > STALE_MS).then_some(t))
        .is_err()
    {
        return false;
    }
    settle_kept();
    let fail = |why: &str| {
        config::log(&format!("paste macro: {why}"));
        end_owner();
        RUNNING.store(0, Ordering::Release);
        false
    };
    let Ok(saved) = read_all() else { return fail("clipboard not kept") };
    PASTE_TEXT.set(utf16z(&text.replace('\n', "\r\n")));
    RENDERED.set(None);
    if !matches!(write(&[(CF_UNICODETEXT, Vec::new())], Only::Any), Write::Done) {
        let _ = write(&saved, Only::Ours);
        return fail("clipboard not written");
    }
    let timer = unsafe { SetTimer(None, 0, TICK_MS, Some(paste_tick)) };
    let key = |vk: VIRTUAL_KEY, flags| input(vk.0, 0, flags);
    let up = KEYEVENTF_KEYUP;
    let down = KEYBD_EVENT_FLAGS(0);
    let mut inputs = vec![key(VK_SHIFT, up)];
    for _ in 0..backspaces {
        inputs.extend([key(VK_BACK, down), key(VK_BACK, up)]);
    }
    let v = VIRTUAL_KEY(0x56);
    inputs.extend([key(VK_CONTROL, down), key(v, down), key(v, up), key(VK_CONTROL, up)]);
    HELD.with_borrow_mut(Vec::clear);
    HOLDING.set(true);
    let sent = unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) } as usize == inputs.len();
    config::log(&format!("paste macro: {} units, {backspaces} erased, {} formats kept, keys sent {sent}", text.encode_utf16().count(), saved.len()));
    PASTE.set(Some(Paste { started: t, timer, saved, read: None, replayed: false }));
    true
}

fn input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } },
    }
}

pub fn holding() -> bool {
    HOLDING.get()
}

/// Keeps a key typed during the paste, to go behind the text.
pub fn hold(vk: usize, lparam: LPARAM) {
    let shift = unsafe { GetAsyncKeyState(VK_SHIFT.0 as i32) } < 0;
    HELD.with_borrow_mut(|h| h.push((vk as u16, (lparam.0 >> 16 & 0xFF) as u16, lparam.0 >> 24 & 1 == 1, shift)));
}

fn replay() {
    HOLDING.set(false);
    let held = HELD.take();
    let mut inputs = Vec::new();
    for &(vk, scan, extended, shift) in &held {
        let flags = if extended { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) };
        if shift {
            inputs.push(input(VK_SHIFT.0, 0x2A, KEYBD_EVENT_FLAGS(0)));
        }
        inputs.extend([input(vk, scan, flags), input(vk, scan, flags | KEYEVENTF_KEYUP)]);
        if shift {
            inputs.push(input(VK_SHIFT.0, 0x2A, KEYEVENTF_KEYUP));
        }
    }
    if !inputs.is_empty() {
        unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
    }
    config::log(&format!("paste macro: {} keys held, sent again", held.len()));
}

unsafe extern "system" fn paste_tick(_hwnd: HWND, _msg: u32, _id: usize, _time: u32) {
    let _ = std::panic::catch_unwind(|| {
        let Some(mut p) = PASTE.take() else { return };
        let t = now();
        if p.read.is_none()
            && let Some(read) = RENDERED.get()
        {
            config::log(&format!("paste macro: read after {} ms", read.saturating_sub(p.started)));
            p.read = Some(read);
        }
        match p.read {
            Some(read) => {
                if !p.replayed && t - read >= 40 {
                    p.replayed = true;
                    replay();
                }
                if t - read >= PASTE_MS {
                    // Read, so not to be written again as the owner goes away
                    // (WM_RENDERALLFORMATS), over the user's copy.
                    PASTE_TEXT.take();
                    match write(&p.saved, Only::Ours) {
                        Write::Busy if t - read < PASTE_MS + GIVE_BACK_MS => {}
                        Write::Busy => return end_paste(p, "clipboard busy, not given back"),
                        Write::NotOurs => return end_paste(p, "a newer copy is left"),
                        _ => return end_paste(p, "clipboard given back"),
                    }
                }
            }
            // Never read: the text stays there. Giving the user's copy back
            // could still paste that one, late, into a chat.
            None if t - p.started > READ_MS => return end_paste(p, "never read, clipboard left"),
            None => {}
        }
        PASTE.set(Some(p));
    });
}

fn end_paste(p: Paste, how: &str) {
    let _ = unsafe { KillTimer(None, p.timer) };
    config::log(&format!("paste macro: {how}"));
    if !p.replayed {
        replay();
    }
    end_owner();
    PASTE_TEXT.take();
    RUNNING.store(0, Ordering::Release);
}
