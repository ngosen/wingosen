//! "Chuyển mã clipboard" in the tray menu: the copied text is replaced by itself in another charset.

use crate::sys;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND, LPARAM, WPARAM};
use windows::Win32::Globalization::{GetLocaleInfoW, LOCALE_IDEFAULTANSICODEPAGE, MULTI_BYTE_TO_WIDE_CHAR_FLAGS, MultiByteToWideChar};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, EnumClipboardFormats, GetClipboardData, GetClipboardOwner, IsClipboardFormatAvailable,
    OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::w;
use wingosen_typing::{ConvertSettings, Copied, Written, convert_copied, convert_settings, detect_charset};

const CF_TEXT: u32 = 1;
const CF_UNICODETEXT: u32 = 13;
const CF_LOCALE: u32 = 16;
const ENGLISH_US: u32 = 0x409;
/// What one click may allocate: refused above it, never cut short.
const MAX_UNITS: usize = 8 << 20;

/// A title and a text for the user.
pub type Said = (&'static str, String);

static LAST: Mutex<Option<Written>> = Mutex::new(None);
static SAID: Mutex<Option<Said>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);

fn settings() -> ConvertSettings {
    convert_settings(
        sys::string(w!("ConvertFrom")).as_deref(),
        sys::string(w!("ConvertTo")).as_deref(),
        sys::dword(w!("ConvertCase")),
        sys::dword(w!("ConvertStripDiacritics")),
    )
}

/// The menu's item, which names the target as it is chosen on another page. The source is told
/// afterwards, as the text may be in another than the chosen one.
pub fn label() -> String {
    format!("Chuyển mã clipboard sang {}", settings().to)
}

/// Closes the clipboard on every way out.
struct Open;

impl Open {
    /// The app that copied last, or a clipboard manager, may hold it for a moment.
    fn new(owner: HWND) -> Option<Self> {
        (0..10)
            .any(|n| {
                if n > 0 {
                    std::thread::sleep(Duration::from_millis(20));
                }
                unsafe { OpenClipboard(Some(owner)) }.is_ok()
            })
            .then_some(Self)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        let _ = unsafe { CloseClipboard() };
    }
}

/// The bytes of a clipboard format; `None` above `most`.
fn bytes(_open: &Open, format: u32, most: usize) -> Option<Vec<u8>> {
    unsafe {
        let Ok(data) = GetClipboardData(format) else { return Some(vec![]) };
        let data = HGLOBAL(data.0);
        let size = GlobalSize(data);
        if size > most {
            return None;
        }
        let at = GlobalLock(data);
        if at.is_null() {
            return Some(vec![]);
        }
        let bytes = std::slice::from_raw_parts(at.cast::<u8>(), size).to_vec();
        let _ = GlobalUnlock(data);
        Some(bytes)
    }
}

fn text_of(bytes: &[u8], codepage: u32) -> String {
    let text = bytes.split(|b| *b == 0).next().unwrap_or(&[]);
    let mut wide = vec![0u16; text.len()];
    let n = unsafe { MultiByteToWideChar(codepage, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), text, Some(&mut wide)) };
    String::from_utf16_lossy(&wide[..n as usize])
}

/// The code page Windows uses between the clipboard's bytes and its Unicode text.
fn codepage(open: &Open) -> Option<u32> {
    let locale = bytes(open, CF_LOCALE, 64)?;
    let locale = u32::from_ne_bytes(locale.get(..4)?.try_into().ok()?);
    let mut digits = [0u16; 8];
    let n = unsafe { GetLocaleInfoW(locale, LOCALE_IDEFAULTANSICODEPAGE, Some(&mut digits)) };
    String::from_utf16_lossy(digits.get(..(n as usize).checked_sub(1)?)?).parse().ok()
}

/// Whether the bytes come first: Windows lists what an app gave before what it made of it.
fn bytes_first(_open: &Open) -> bool {
    let mut format = 0;
    loop {
        format = unsafe { EnumClipboardFormats(format) };
        match format {
            CF_TEXT => return true,
            CF_UNICODETEXT | 0 => return false,
            _ => {}
        }
    }
}

/// The text, and whether apps are given another one for it. `None` when it is too long. Whoever put it
/// there may have left out the closing zero.
fn read(open: &Open, from: &str) -> Option<(String, bool)> {
    let all = bytes(open, CF_UNICODETEXT, MAX_UNITS * 2)?;
    let units: Vec<u16> =
        all.chunks_exact(2).map(|b| u16::from_ne_bytes([b[0], b[1]])).take_while(|u| *u != 0).collect();
    let text = String::from_utf16_lossy(&units);
    if !bytes_first(open) {
        return Some((text, false));
    }
    // An old app gives bytes only, and Windows makes Unicode of them by the clipboard's language: under
    // Vietnamese some TCVN3 codes become other letters. The converter takes them as Western European
    // text. An app that gave both may have put more in the Unicode text, which then differs.
    let Some(old) = bytes(open, CF_TEXT, MAX_UNITS) else { return Some((text, false)) };
    let made = codepage(open).is_some_and(|page| text_of(&old, page) == text);
    if !made {
        return Some((text, false));
    }
    let western = text_of(&old, 1252);
    // Chosen as Unicode, it is so unless its bytes surely are in an old charset.
    let old_charset = || detect_charset(&western, from).is_some_and(|c| !c.starts_with("Unicode"));
    if from.starts_with("Unicode") && !old_charset() {
        return Some((text, false));
    }
    let garbled = western != text;
    Some((western, garbled))
}

/// What the copying app asked of clipboard history, the cloud clipboard and clipboard managers, to be asked again for the
/// result.
fn wishes(open: &Open) -> Vec<(u32, Vec<u8>)> {
    [
        w!("ExcludeClipboardContentFromMonitorProcessing"),
        w!("CanIncludeInClipboardHistory"),
        w!("CanUploadToCloudClipboard"),
        // Older than the three above; Ditto and KeePass still use it.
        w!("Clipboard Viewer Ignore"),
    ]
    .into_iter()
    .map(|name| unsafe { RegisterClipboardFormatW(name) })
    .filter(|&format| unsafe { IsClipboardFormatAvailable(format) }.is_ok())
    .map(|format| {
        let asked = bytes(open, format, 64).filter(|b| !b.is_empty());
        (format, asked.unwrap_or_else(|| vec![0; 4]))
    })
    .collect()
}

fn block(bytes: &[u8]) -> Option<HGLOBAL> {
    unsafe {
        let data = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).ok()?;
        let at = GlobalLock(data);
        if at.is_null() {
            let _ = GlobalFree(Some(data));
            return None;
        }
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), at.cast(), bytes.len());
        let _ = GlobalUnlock(data);
        Some(data)
    }
}

/// Leaves `text` as all the clipboard holds: another format would still be the old text.
fn write(open: &Open, text: &str, to: &str) -> bool {
    let mut all = wishes(open);
    if !to.starts_with("Unicode") {
        // An old app asks for bytes, which Windows makes by this language: under Vietnamese some TCVN3
        // letters would be lost.
        all.push((CF_LOCALE, ENGLISH_US.to_ne_bytes().to_vec()));
    }
    // Last: without the wishes the text is not put there.
    all.push((CF_UNICODETEXT, text.encode_utf16().chain([0]).flat_map(u16::to_ne_bytes).collect()));
    // Before the clipboard is emptied, so running out of memory leaves it as it was.
    let mut blocks = Vec::new();
    for (format, bytes) in &all {
        blocks.push((*format, block(bytes)));
    }
    let mut ok = blocks.iter().all(|(_, data)| data.is_some()) && unsafe { EmptyClipboard() }.is_ok();
    for (format, data) in blocks {
        let Some(data) = data else { continue };
        // Windows' from here on, unless refused.
        ok = ok && unsafe { SetClipboardData(format, Some(HANDLE(data.0))) }.is_ok();
        if !ok {
            let _ = unsafe { GlobalFree(Some(data)) };
        }
    }
    ok
}

/// Converts what was copied, then posts `done` to `owner`, where `said` has the outcome. On a thread
/// of its own: an app that renders its copy only when asked may take long, or hang.
pub fn start(owner: HWND, done: u32) {
    if BUSY.swap(true, Ordering::AcqRel) {
        sys::log("tray: clipboard conversion dropped, one is under way");
        return;
    }
    let target = owner.0 as usize;
    let work = move || {
        let owner = HWND(target as *mut _);
        let said = convert(owner);
        *SAID.lock().unwrap() = Some(said);
        BUSY.store(false, Ordering::Release);
        let _ = unsafe { PostMessageW(Some(owner), done, WPARAM(0), LPARAM(0)) };
    };
    if std::thread::Builder::new().spawn(work).is_err() {
        BUSY.store(false, Ordering::Release);
        sys::log("tray: clipboard not converted, no thread");
    }
}

pub fn said() -> Option<Said> {
    SAID.lock().unwrap().take()
}

fn convert(owner: HWND) -> Said {
    let s = settings();
    let Some(open) = Open::new(owner) else {
        sys::log("tray: clipboard not converted, another program holds it");
        return ("Chưa chuyển mã được", "App khác đang giữ clipboard. Chọn lại sau giây lát.".into());
    };
    let Some((text, garbled)) = read(&open, &s.from) else {
        sys::log("tray: clipboard not converted, too long");
        return ("Chưa chuyển mã được", "Đoạn chữ trong clipboard quá dài. Chép từng phần rồi chọn lại.".into());
    };
    let ours = unsafe { GetClipboardOwner() }.is_ok_and(|w| w == owner);
    let mut last = LAST.lock().unwrap();
    let copied = match convert_copied(&text, ours, &s, last.as_ref()) {
        // Right as it was copied, but not as apps are given it.
        Copied::InTarget if garbled => Copied::Converted { text, from: s.to.clone() },
        copied => copied,
    };
    let read_in = if let Copied::Converted { from, .. } = &copied { from.clone() } else { s.from.clone() };
    let (said, title, more) = match copied {
        Copied::Converted { text: new, from } => {
            let done = write(&open, &new, &s.to);
            *last = done.then(|| Written::new(&new, &s));
            if done {
                ("converted", "Đã chuyển mã clipboard", format!("{} → {}. Giờ chỉ cần dán; đậm, nghiêng và font không giữ lại.", from, s.to))
            } else {
                ("not written", "Chưa chuyển mã được", "Windows không cho ghi vào clipboard. Chép lại rồi thử lần nữa.".into())
            }
        }
        Copied::NoText => ("no text", "Clipboard không có chữ", "Chép đoạn chữ cần chuyển mã rồi chọn lại.".into()),
        Copied::Same => (
            "same in both",
            "Không có gì để chuyển",
            "Đoạn này giống nhau ở cả hai bảng mã. Xem lại bảng mã ở Cài đặt, trang Chuyển mã.".into(),
        ),
        Copied::NotInSource => (
            "not in the source charset",
            "Chưa chuyển mã",
            format!("Đoạn này có chữ không thuộc {}. Chọn lại bảng mã gốc ở Cài đặt, trang Chuyển mã.", s.from),
        ),
        Copied::InTarget => (
            "in the target charset",
            "Không cần chuyển mã",
            format!("Đoạn này đã là {} rồi: chỉ cần dán.", s.to),
        ),
        Copied::AlreadyConverted => (
            "already converted",
            "Đoạn này vừa chuyển mã xong",
            "Clipboard đang giữ kết quả lần trước: chỉ cần dán.".into(),
        ),
    };
    // Never the text itself.
    sys::log(&format!("tray: clipboard {read_in} -> {}: {said}", s.to));
    (title, more)
}
