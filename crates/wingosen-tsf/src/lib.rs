//! wingosen text service: a TSF keyboard TIP that edits Vietnamese words in
//! place, without an underlined composition, wherever the app allows it.
#![cfg(windows)]
#![allow(non_snake_case)]

mod attr;
mod clickwatch;
mod config;
mod convert_key;
mod edit;
mod imm;
mod langbar;
mod logwin;
mod in_place;
mod notice;
mod old_word;
mod register;
mod repost;
mod service;
mod sta;
mod table;
mod tray;

use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Once;
use std::sync::atomic::{AtomicPtr, Ordering};

use windows::Win32::Foundation::{
    CLASS_E_CLASSNOTAVAILABLE, CLASS_E_NOAGGREGATION, E_POINTER, E_UNEXPECTED, HINSTANCE, HMODULE, S_FALSE,
};
use windows::Win32::System::Com::{IClassFactory, IClassFactory_Impl};
use windows::Win32::System::LibraryLoader::{
    GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_PIN, GetModuleHandleExW,
};
use windows::Win32::System::SystemServices::DLL_PROCESS_ATTACH;
use windows_core::{BOOL, GUID, HRESULT, IUnknown, Interface, PCWSTR, Ref, Result, implement};

/// COM class id of the text service.
pub const CLSID_WINGOSEN: GUID = GUID::from_u128(0xfef335c1_45c7_4881_bd3f_eff4de739b68);
/// TSF language profile id.
pub const PROFILE_WINGOSEN: GUID = GUID::from_u128(0x4c471a3c_972c_4da5_ab01_cc2f39195df6);

static MODULE: AtomicPtr<c_void> = AtomicPtr::new(std::ptr::null_mut());

pub(crate) fn module() -> HINSTANCE {
    HINSTANCE(MODULE.load(Ordering::Relaxed))
}

/// Runs `f` and turns a panic into an error: this code runs inside other
/// people's processes and must never unwind into them.
pub(crate) fn guard<T>(what: &str, f: impl FnOnce() -> Result<T>) -> Result<T> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(_) => {
            config::log(&format!("panic in {what}"));
            Err(E_UNEXPECTED.into())
        }
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllMain(hinst: HINSTANCE, reason: u32, _reserved: *mut c_void) -> BOOL {
    if reason == DLL_PROCESS_ATTACH {
        MODULE.store(hinst.0, Ordering::Relaxed);
    }
    true.into()
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(
        &self,
        outer: Ref<IUnknown>,
        iid: *const GUID,
        object: *mut *mut c_void,
    ) -> Result<()> {
        guard("CreateInstance", || {
            if object.is_null() {
                return Err(E_POINTER.into());
            }
            unsafe { *object = std::ptr::null_mut() };
            if outer.is_some() {
                return Err(CLASS_E_NOAGGREGATION.into());
            }
            stay_loaded();
            let unknown: IUnknown = service::TextService::new().into();
            unsafe { unknown.query(iid, object).ok() }
        })
    }

    fn LockServer(&self, _lock: BOOL) -> Result<()> {
        Ok(())
    }
}

#[unsafe(no_mangle)]
extern "system" fn DllGetClassObject(
    clsid: *const GUID,
    iid: *const GUID,
    out: *mut *mut c_void,
) -> HRESULT {
    let r = guard("DllGetClassObject", || {
        if out.is_null() || clsid.is_null() {
            return Err(E_POINTER.into());
        }
        unsafe { *out = std::ptr::null_mut() };
        if unsafe { *clsid } != CLSID_WINGOSEN {
            return Err(CLASS_E_CLASSNOTAVAILABLE.into());
        }
        let factory: IClassFactory = Factory.into();
        unsafe { factory.query(iid, out).ok() }
    });
    r.map(|()| HRESULT(0)).unwrap_or_else(|e| e.code())
}

/// Keeps this DLL loaded until the process ends. `DllCanUnloadNow` is not
/// enough: the last `CoUninitialize` of a process frees every COM DLL without
/// asking, with our threads still running. PuTTY opened from WinSCP crashed
/// that way at start (#371).
fn stay_loaded() {
    static PIN: Once = Once::new();
    PIN.call_once(|| {
        let mut module = HMODULE::default();
        let address = PCWSTR(stay_loaded as *const () as *const u16);
        let flags = GET_MODULE_HANDLE_EX_FLAG_PIN | GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS;
        if let Err(e) = unsafe { GetModuleHandleExW(flags, address, &mut module) } {
            config::log(&format!("DLL not pinned: {e}"));
        }
    });
}

/// Never while COM asks; see `stay_loaded` for when it does not.
#[unsafe(no_mangle)]
extern "system" fn DllCanUnloadNow() -> HRESULT {
    S_FALSE
}

#[unsafe(no_mangle)]
extern "system" fn DllRegisterServer() -> HRESULT {
    to_hresult(guard("DllRegisterServer", register::register))
}

#[unsafe(no_mangle)]
extern "system" fn DllUnregisterServer() -> HRESULT {
    to_hresult(guard("DllUnregisterServer", register::unregister))
}

/// Called by the settings window, which loads this DLL for it: forgets what
/// Đoán dấu learned and the chat abbreviations kept as typed. 0 when done,
/// 1 when something was not forgotten (the log says what), 2 on a panic.
/// It waits for the files' lock: the window calls it off its UI thread.
#[unsafe(no_mangle)]
extern "system" fn NgoSenForgetLearned() -> i32 {
    match catch_unwind(config::forget_learned) {
        Ok(Ok(())) => {
            config::log("learned: forgotten on request");
            0
        }
        Ok(Err(e)) => {
            config::log(&format!("learned: not forgotten: {e}"));
            1
        }
        Err(_) => {
            config::log("panic in NgoSenForgetLearned");
            2
        }
    }
}

/// Called by the settings window's Chuyển mã page: converts `len` UTF-16
/// units at `text` with the stored Chuyển mã settings. Returns the result's
/// length in UTF-16 units and writes it to `out` only when it fits in `cap`,
/// so the caller asks again with a larger buffer; -1 for bad arguments, -2
/// when the text could not be converted.
///
/// # Safety
/// `text` points to `len` readable units and `out` to `cap` writable ones.
#[unsafe(no_mangle)]
unsafe extern "system" fn NgoSenConvertText(text: *const u16, len: i32, out: *mut u16, cap: i32) -> i32 {
    let (Ok(len), Ok(cap)) = (usize::try_from(len), usize::try_from(cap)) else {
        return -1;
    };
    if (text.is_null() && len > 0) || (out.is_null() && cap > 0) {
        return -1;
    }
    // SAFETY: the caller passes `len` readable units.
    let input = if len == 0 { &[][..] } else { unsafe { std::slice::from_raw_parts(text, len) } };
    let converted = catch_unwind(|| wingosen_typing::convert(&String::from_utf16_lossy(input), &config::convert_settings()));
    let Ok(Some(converted)) = converted else {
        config::log("convert: not converted");
        return -2;
    };
    // SAFETY: the caller passes `cap` writable units.
    unsafe { give(&converted, out, cap) }
}

/// Writes `text` to the caller's buffer when it fits, and returns its length
/// in UTF-16 units; -2 for a text too long to say.
///
/// # Safety
/// `out` points to `cap` writable units.
unsafe fn give(text: &str, out: *mut u16, cap: usize) -> i32 {
    let units: Vec<u16> = text.encode_utf16().collect();
    let Ok(n) = i32::try_from(units.len()) else {
        return -2;
    };
    if units.len() <= cap && !units.is_empty() {
        // SAFETY: the caller passes `cap` writable units.
        unsafe { std::ptr::copy_nonoverlapping(units.as_ptr(), out, units.len()) };
    }
    n
}

/// Called by the settings window: the learned words the table lacks, one
/// line each, the word, a tab and its count. Returns and writes as
/// `NgoSenConvertText` does; -2 when they could not be read, -3 in a window
/// run as administrator: opening the files may finish a forget another app
/// began, which writes; -4 when the file is damaged. It waits for the files' lock: called off the
/// window's UI thread.
///
/// # Safety
/// `out` points to `cap` writable units.
#[unsafe(no_mangle)]
unsafe extern "system" fn NgoSenLearnedWords(out: *mut u16, cap: i32) -> i32 {
    let Ok(cap) = usize::try_from(cap) else {
        return -1;
    };
    if out.is_null() && cap > 0 {
        return -1;
    }
    if langbar::elevated() {
        return -3;
    }
    match catch_unwind(|| table::store_files().and_then(wingosen_typing::new_words)) {
        // SAFETY: the caller passes `cap` writable units.
        Ok(Ok(words)) => unsafe { give(&words, out, cap) },
        Ok(Err(e)) => {
            config::log(&format!("learned: not listed: {e}"));
            if wingosen_typing::is_damaged(&e) { -4 } else { -2 }
        }
        Err(_) => {
            config::log("panic in NgoSenLearnedWords");
            -2
        }
    }
}

/// Called by the settings window: everything learned, as text for a backup;
/// nothing when nothing was learned. Returns and writes as
/// `NgoSenLearnedWords` does, and is called off the UI thread as it is.
///
/// # Safety
/// `out` points to `cap` writable units.
#[unsafe(no_mangle)]
unsafe extern "system" fn NgoSenLearnedText(out: *mut u16, cap: i32) -> i32 {
    let Ok(cap) = usize::try_from(cap) else {
        return -1;
    };
    if out.is_null() && cap > 0 {
        return -1;
    }
    if langbar::elevated() {
        return -3;
    }
    match catch_unwind(|| table::store_files().and_then(wingosen_typing::learned_text)) {
        // SAFETY: the caller passes `cap` writable units.
        Ok(Ok(text)) => unsafe { give(&text, out, cap) },
        Ok(Err(e)) => {
            config::log(&format!("learned: not backed up: {e}"));
            if wingosen_typing::is_damaged(&e) { -4 } else { -2 }
        }
        Err(_) => {
            config::log("panic in NgoSenLearnedText");
            -2
        }
    }
}

/// Called by the settings window: adds a backup's learned words, the `len`
/// UTF-16 units at `text`, to what was learned here. Returns as
/// `NgoSenForgetWord` does, without its 3; 5 when the file here is damaged.
/// Called off the UI thread.
///
/// # Safety
/// `text` points to `len` readable units.
#[unsafe(no_mangle)]
unsafe extern "system" fn NgoSenTakeInLearned(text: *const u16, len: i32) -> i32 {
    let Ok(len) = usize::try_from(len) else {
        return -1;
    };
    if text.is_null() || len == 0 {
        return -1;
    }
    // SAFETY: the caller passes `len` readable units.
    let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    if langbar::elevated() {
        return 4;
    }
    match catch_unwind(|| wingosen_typing::take_in_learned(table::store_files()?, &text)) {
        Ok(Ok(())) => {
            config::log("learned: words of a backup added");
            0
        }
        Ok(Err(e)) => {
            config::log(&format!("learned: backup not added: {e}"));
            if wingosen_typing::is_damaged(&e) { 5 } else { 1 }
        }
        Err(_) => {
            config::log("panic in NgoSenTakeInLearned");
            2
        }
    }
}

/// Called by the settings window: forgets the learned word of `len` UTF-16
/// units at `text`. 0 when done, 1 when it could not be (the log says why,
/// never which word), 2 on a panic, 3 when the word was not there, 4 in a
/// window run as administrator, which leaves the user's files alone, -1 for
/// bad arguments. Called off the UI thread, as `NgoSenLearnedWords`.
///
/// # Safety
/// `text` points to `len` readable units.
#[unsafe(no_mangle)]
unsafe extern "system" fn NgoSenForgetWord(text: *const u16, len: i32) -> i32 {
    let Ok(len) = usize::try_from(len) else {
        return -1;
    };
    if text.is_null() || len == 0 {
        return -1;
    }
    // SAFETY: the caller passes `len` readable units.
    let word = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(text, len) });
    if langbar::elevated() {
        return 4;
    }
    match catch_unwind(|| wingosen_typing::forget_word(table::store_files()?, &word)) {
        Ok(Ok(true)) => {
            config::log("learned: one word forgotten on request");
            0
        }
        Ok(Ok(false)) => 3,
        Ok(Err(e)) => {
            config::log(&format!("learned: word not forgotten: {e}"));
            1
        }
        Err(_) => {
            config::log("panic in NgoSenForgetWord");
            2
        }
    }
}

fn to_hresult(r: Result<()>) -> HRESULT {
    match r {
        Ok(()) => HRESULT(0),
        Err(e) => e.code(),
    }
}
