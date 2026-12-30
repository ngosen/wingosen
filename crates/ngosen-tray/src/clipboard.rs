//! "Chuyển mã clipboard" in the tray menu: the copied text is replaced by itself in another charset.

use crate::sys;
use std::cell::RefCell;
use std::time::Duration;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, GetClipboardSequenceNumber, OpenClipboard, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock};
use windows_core::w;
use wingosen_typing::{ConvertSettings, Copied, Written, convert_copied, convert_settings};

const CF_UNICODETEXT: u32 = 13;
/// What one click may allocate: refused above it, never cut short.
const MAX_UNITS: usize = 8 << 20;

thread_local!(static LAST: RefCell<Option<Written>> = const { RefCell::new(None) });

fn settings() -> ConvertSettings {
    convert_settings(
        sys::string(w!("ConvertFrom")).as_deref(),
        sys::string(w!("ConvertTo")).as_deref(),
        sys::dword(w!("ConvertCase")),
        sys::dword(w!("ConvertStripDiacritics")),
    )
}

/// The menu's item, which names the charsets as they are chosen on another page.
pub fn label() -> String {
    let s = settings();
    format!("Chuyển mã clipboard: {} → {}", s.from, s.to)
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

/// `None` when it is too long.
fn read(_open: &Open) -> Option<String> {
    unsafe {
        let Ok(data) = GetClipboardData(CF_UNICODETEXT) else { return Some(String::new()) };
        let data = HGLOBAL(data.0);
        let units = GlobalSize(data) / 2;
        if units > MAX_UNITS {
            return None;
        }
        let at = GlobalLock(data);
        if at.is_null() {
            return Some(String::new());
        }
        // Held to the size of the block: whoever put it there may have left out the closing zero.
        let all = std::slice::from_raw_parts(at.cast::<u16>(), units);
        let text = String::from_utf16_lossy(all.split(|u| *u == 0).next().unwrap_or(&[]));
        let _ = GlobalUnlock(data);
        Some(text)
    }
}

/// Leaves `text` as all the clipboard holds: another format would still be the old text.
fn write(_open: &Open, text: &str) -> bool {
    let text: Vec<u16> = text.encode_utf16().chain([0]).collect();
    unsafe {
        // Before the clipboard is emptied, so running out of memory leaves it as it was.
        let Ok(data) = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2) else { return false };
        let at = GlobalLock(data);
        let filled = !at.is_null();
        if filled {
            std::ptr::copy_nonoverlapping(text.as_ptr(), at.cast(), text.len());
            let _ = GlobalUnlock(data);
        }
        // Windows' from here on, unless refused.
        let done = filled && EmptyClipboard().is_ok() && SetClipboardData(CF_UNICODETEXT, Some(HANDLE(data.0))).is_ok();
        if !done {
            let _ = GlobalFree(Some(data));
        }
        done
    }
}

/// Converts what was copied. The title and text to tell the user.
pub fn convert(owner: HWND) -> (&'static str, String) {
    let s = settings();
    let Some(open) = Open::new(owner) else {
        sys::log("tray: clipboard not converted, another program holds it");
        return ("Chưa chuyển mã được", "App khác đang giữ clipboard. Chọn lại sau giây lát.".into());
    };
    let Some(text) = read(&open) else {
        sys::log("tray: clipboard not converted, too long");
        return ("Chưa chuyển mã được", "Đoạn chữ trong clipboard quá dài. Chép từng phần rồi chọn lại.".into());
    };
    let sequence = unsafe { GetClipboardSequenceNumber() };
    let copied = LAST.with_borrow(|last| convert_copied(&text, sequence, &s, last.as_ref()));
    let (said, title, more) = match copied {
        Copied::Converted(new) => {
            let done = write(&open, &new);
            // Read once closed, when no change of ours is left to count.
            drop(open);
            let sequence = unsafe { GetClipboardSequenceNumber() };
            LAST.set(done.then(|| Written::new(sequence, &new, &s)));
            if done {
                ("converted", "Đã chuyển mã clipboard", format!("{} → {}. Giờ chỉ cần dán; đậm, nghiêng và font không giữ lại.", s.from, s.to))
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
        Copied::AlreadyConverted => (
            "already converted",
            "Đoạn này vừa chuyển mã xong",
            "Clipboard đang giữ kết quả lần trước: chỉ cần dán.".into(),
        ),
    };
    // Never the text itself.
    sys::log(&format!("tray: clipboard {} -> {}: {said}", s.from, s.to));
    (title, more)
}
