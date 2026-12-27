//! The installed input method's DLL, loaded for the functions it exports to this window, so the window
//! follows the same rules and locks as every app. The learned words' files are never opened here.

use crate::machine::dll_version;
use crate::registry::machine_text;
use crate::sys::{ensure_folder, wide};
use std::cmp::Ordering;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::FARPROC;
use windows_sys::Win32::Globalization::*;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};
use windows_sys::core::PCSTR;
use windows_sys::{s, w};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Problem {
    NotInstalled,
    /// The installed input method is from before the function.
    OldBuild,
    /// This window runs as administrator, which leaves the files alone.
    Elevated,
    NotThere,
    /// The learned words' file holds something else: only forgetting them all helps.
    Damaged,
    Failed,
}

/// `x86`: the copy for 32-bit apps.
pub fn path(x86: bool) -> Option<String> {
    let wow = if x86 { r"WOW6432Node\" } else { "" };
    let key = format!(r"SOFTWARE\Classes\{wow}CLSID\{{FEF335C1-45C7-4881-BD3F-EFF4DE739B68}}\InprocServer32");
    machine_text(&key, "")
}

/// The installed version and its build stamp, or this program's own version.
pub fn version() -> (String, Option<String>) {
    let path = path(false).unwrap_or_default();
    match dll_version(&path) {
        Some((version, stamp)) => (version.into(), Some(stamp.into())),
        None => (env!("CARGO_PKG_VERSION").into(), None),
    }
}

fn function(name: PCSTR) -> Result<unsafe extern "system" fn() -> isize, Problem> {
    let path = path(false);
    let path = path.filter(|p| Path::new(p).is_file()).ok_or(Problem::NotInstalled)?;
    unsafe {
        // Its own imports come from its folder. Kept loaded: the input method never unloads.
        let module = LoadLibraryExW(wide(&path).as_ptr(), null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH);
        let found: FARPROC = if module.is_null() { return Err(Problem::Failed) } else { GetProcAddress(module, name) };
        found.ok_or(Problem::OldBuild)
    }
}

type Read = unsafe extern "system" fn(*mut u16, i32) -> i32;
type Take = unsafe extern "system" fn(*const u16, i32) -> i32;

fn read(name: PCSTR) -> Result<String, Problem> {
    let read: Read = unsafe { std::mem::transmute(function(name)?) };
    let mut text = vec![0u16; 8192];
    let mut n = unsafe { read(text.as_mut_ptr(), text.len() as i32) };
    // An app may learn more between the two calls.
    for _ in 0..3 {
        if n <= text.len() as i32 {
            break;
        }
        text.resize(n as usize + 1024, 0);
        n = unsafe { read(text.as_mut_ptr(), text.len() as i32) };
    }
    match n {
        -3 => Err(Problem::Elevated),
        -4 => Err(Problem::Damaged),
        n if n < 0 || n > text.len() as i32 => Err(Problem::Failed),
        n => Ok(String::from_utf16_lossy(&text[..n as usize])),
    }
}

/// `text` converted with the saved settings.
pub fn convert(text: &str) -> Result<String, Problem> {
    type Convert = unsafe extern "system" fn(*const u16, i32, *mut u16, i32) -> i32;
    let convert: Convert = unsafe { std::mem::transmute(function(s!("NgoSenConvertText"))?) };
    let text: Vec<u16> = text.encode_utf16().collect();
    let mut out = vec![0u16; text.len() + 16];
    let run =
        |out: &mut Vec<u16>| unsafe { convert(text.as_ptr(), text.len() as i32, out.as_mut_ptr(), out.len() as i32) };
    let mut n = run(&mut out);
    if n > out.len() as i32 {
        // NCR and C-string charsets write several characters for a letter.
        out.resize(n as usize, 0);
        n = run(&mut out);
    }
    if n < 0 || n > out.len() as i32 { Err(Problem::Failed) } else { Ok(String::from_utf16_lossy(&out[..n as usize])) }
}

/// The learned words the guessing table lacks, in Vietnamese order. Opens the files and waits for
/// their lock: not for the window's thread.
pub fn learned_words() -> Result<Vec<String>, Problem> {
    let text = read(s!("NgoSenLearnedWords"))?;
    let word = |line: &str| {
        let (word, count) = line.split_once('\t')?;
        (!word.is_empty() && count.parse::<u64>().is_ok()).then(|| word.to_string())
    };
    // Not an empty list for text it cannot read: that would say nothing was learned.
    let words: Option<Vec<String>> = text.split('\n').filter(|l| !l.is_empty()).map(word).collect();
    let mut words = words.ok_or(Problem::Failed)?;
    words.sort_by(|a, b| in_vietnamese(a, b));
    Ok(words)
}

/// Everything learned, as text for a backup. Waits as `learned_words` does.
pub fn learned_text() -> Result<String, Problem> {
    read(s!("NgoSenLearnedText"))
}

/// Adds a backup's learned words to those here. Waits as `learned_words` does.
pub fn take_in(text: &str) -> Result<(), Problem> {
    ensure_folder();
    let take: Take = unsafe { std::mem::transmute(function(s!("NgoSenTakeInLearned"))?) };
    let text: Vec<u16> = text.encode_utf16().collect();
    match unsafe { take(text.as_ptr(), text.len() as i32) } {
        0 => Ok(()),
        4 => Err(Problem::Elevated),
        5 => Err(Problem::Damaged),
        _ => Err(Problem::Failed),
    }
}

/// By code, đ and accented letters come after z.
fn in_vietnamese(a: &str, b: &str) -> Ordering {
    let (x, y): (Vec<u16>, Vec<u16>) = (a.encode_utf16().collect(), b.encode_utf16().collect());
    let (n, m) = (x.len() as i32, y.len() as i32);
    let order = unsafe {
        CompareStringEx(w!("vi-VN"), LINGUISTIC_IGNORECASE, x.as_ptr(), n, y.as_ptr(), m, null_mut(), null_mut(), 0)
    };
    match order {
        CSTR_LESS_THAN => Ordering::Less,
        CSTR_GREATER_THAN => Ordering::Greater,
        CSTR_EQUAL => Ordering::Equal,
        _ => a.cmp(b),
    }
}

/// Forgets one word. Waits as `learned_words` does.
pub fn forget_word(word: &str) -> Result<(), Problem> {
    let forget: Take = unsafe { std::mem::transmute(function(s!("NgoSenForgetWord"))?) };
    let word: Vec<u16> = word.encode_utf16().collect();
    match unsafe { forget(word.as_ptr(), word.len() as i32) } {
        0 => Ok(()),
        3 => Err(Problem::NotThere),
        4 => Err(Problem::Elevated),
        _ => Err(Problem::Failed),
    }
}

/// Forgets what every app learned. Waits while an app is saving.
pub fn forget_all() -> Result<(), Problem> {
    ensure_folder();
    let forget: unsafe extern "system" fn() -> i32 =
        unsafe { std::mem::transmute(function(s!("NgoSenForgetLearned"))?) };
    if unsafe { forget() } == 0 { Ok(()) } else { Err(Problem::Failed) }
}
