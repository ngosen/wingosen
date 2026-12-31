//! The word the caret was put behind in Telegram, which tells an input method
//! neither its text nor its caret. Qt tells both to screen readers, through UI
//! Automation; read from inside the app that takes 1 to 2 ms and changes
//! nothing in the field.
//!
//! Qt handles a click or a key only on a later turn of its message loop, so the
//! caret is not read until it had time to move there.
use std::cell::Cell;
use std::sync::OnceLock;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{IDispatch, IServiceProvider};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
use windows::Win32::System::Ole::{SafeArrayDestroy, SafeArrayGetElement};
use windows::Win32::System::Variant::{VARIANT, VT_DISPATCH, VariantClear};
use windows::Win32::UI::Accessibility::{
    IAccessible, IAccessibleEx, IRawElementProviderSimple, ITextProvider, ITextRangeProvider, TextPatternRangeEndpoint_End,
    TextPatternRangeEndpoint_Start, TextUnit_Character, UIA_TextPatternId,
};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, OBJID_CLIENT, SetTimer};
use windows::core::{GUID, HRESULT, Interface, Result, s, w};

/// Characters read before the caret: one more than a word may have.
const BEFORE: i32 = 33;
const TICK_MS: u32 = 10;
/// A timer fires only when the queue is empty, and Qt handles what it took from
/// the queue before it waits again: at the second tick the caret has moved.
const TICKS: u32 = 2;

thread_local! {
    static ON: Cell<bool> = const { Cell::new(false) };
    static TIMER: Cell<usize> = const { Cell::new(0) };
    static SEEN: Cell<u32> = const { Cell::new(0) };
}

/// Whether this thread's app is read at all.
pub fn enable(on: bool) {
    ON.set(on);
    if !on {
        stop();
    }
}

pub fn stop() {
    let timer = TIMER.take();
    if timer != 0 {
        let _ = unsafe { KillTimer(None, timer) };
    }
}

unsafe extern "system" fn tick(_hwnd: HWND, _msg: u32, _id: usize, _time: u32) {
    SEEN.set(SEEN.get() + 1);
    if SEEN.get() >= TICKS {
        stop();
    }
}

/// A click or a key that may move the caret or change the text goes to the app.
pub fn moved() {
    if !ON.get() {
        return;
    }
    stop();
    SEEN.set(0);
    TIMER.set(unsafe { SetTimer(None, 0, TICK_MS, Some(tick)) });
}

/// Whether the caret had time to get where the last `moved` put it.
pub fn settled() -> bool {
    ON.get() && SEEN.get() >= TICKS
}

/// The word right before the caret of the focused field. None inside a word,
/// with text selected, or when the app does not tell.
pub fn read(hwnd: HWND) -> Option<String> {
    let start = std::time::Instant::now();
    let read = around_caret(hwnd);
    let word = match &read {
        Ok(Some((before, after))) => {
            wingosen_typing::word_behind_caret(before, *after).map(str::to_owned)
        }
        _ => None,
    };
    // Whether and how long only, never the text.
    crate::config::detail(&format!(
        "old word: {}, {} letters, {} us",
        match &read {
            Ok(Some(_)) => "read".to_owned(),
            Ok(None) => "text selected".to_owned(),
            Err(e) => format!("not told {:?}", e.code()),
        },
        word.as_ref().map_or(0, |w| w.chars().count()),
        start.elapsed().as_micros()
    ));
    word
}

/// The text before the caret and the character behind it; None with text
/// selected.
fn around_caret(hwnd: HWND) -> Result<Option<(String, Option<char>)>> {
    let service: IServiceProvider = focused(hwnd)?.cast()?;
    let element: IAccessibleEx = unsafe { service.QueryService(&IAccessibleEx::IID)? };
    let element: IRawElementProviderSimple = element.cast()?;
    let text: ITextProvider = unsafe { element.GetPatternProvider(UIA_TextPatternId)? }.cast()?;
    let array = unsafe { text.GetSelection()? };
    let mut raw: *mut core::ffi::c_void = std::ptr::null_mut();
    let got = unsafe { SafeArrayGetElement(array, &0, (&raw mut raw).cast()) };
    let _ = unsafe { SafeArrayDestroy(array) };
    got?;
    if raw.is_null() {
        return Err(windows::Win32::Foundation::E_POINTER.into());
    }
    let caret: ITextRangeProvider = unsafe { windows::core::IUnknown::from_raw(raw) }.cast()?;
    let told = |range: &ITextRangeProvider| {
        unsafe { range.GetText(-1) }.map(|t| String::from_utf16_lossy(&t))
    };
    if !told(&caret)?.is_empty() {
        return Ok(None);
    }
    let before = unsafe { caret.Clone()? };
    unsafe {
        before.MoveEndpointByUnit(TextPatternRangeEndpoint_Start, TextUnit_Character, -BEFORE)?
    };
    unsafe { caret.MoveEndpointByUnit(TextPatternRangeEndpoint_End, TextUnit_Character, 1)? };
    Ok(Some((told(&before)?, told(&caret)?.chars().next())))
}

type ObjectFromWindow = unsafe extern "system" fn(HWND, u32, *const GUID, *mut *mut core::ffi::c_void) -> HRESULT;

/// AccessibleObjectFromWindow, loaded at the first read: linked, every app
/// would load oleacc.dll for Telegram's sake.
fn object_from_window() -> Result<ObjectFromWindow> {
    static FOUND: OnceLock<Option<ObjectFromWindow>> = OnceLock::new();
    FOUND
        .get_or_init(|| unsafe {
            let library = LoadLibraryExW(w!("oleacc.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            let found = GetProcAddress(library, s!("AccessibleObjectFromWindow"))?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, ObjectFromWindow>(found))
        })
        .ok_or_else(|| windows::Win32::Foundation::E_NOTIMPL.into())
}

fn focused(hwnd: HWND) -> Result<IAccessible> {
    let mut raw = std::ptr::null_mut();
    unsafe { object_from_window()?(hwnd, OBJID_CLIENT.0 as u32, &IAccessible::IID, &mut raw).ok()? };
    if raw.is_null() {
        return Err(windows::Win32::Foundation::E_POINTER.into());
    }
    let mut at = unsafe { IAccessible::from_raw(raw) };
    // The field is one step down; a few more in case that changes.
    for _ in 0..4 {
        let Some(next) = unsafe { at.accFocus() }
            .ok()
            .and_then(|mut v| object(&mut v))
        else {
            break;
        };
        at = next;
    }
    Ok(at)
}

/// The object `v` holds; None for the element itself. Clears `v`.
fn object(v: &mut VARIANT) -> Option<IAccessible> {
    let held: Option<IDispatch> = unsafe {
        let v = &v.Anonymous.Anonymous;
        if v.vt == VT_DISPATCH {
            (*v.Anonymous.pdispVal).clone()
        } else {
            None
        }
    };
    let _ = unsafe { VariantClear(v) };
    held?.cast().ok()
}
