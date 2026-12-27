//! Saving a backup and restoring one.
use super::*;
use crate::backup::{self, Backup, MAX_BYTES, Place, Step, Stopped};
use crate::chat;
use crate::dll::{self, Problem};
use std::collections::BTreeSet;
use std::io::Result;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

const KINDS: &str = "Tệp sao lưu (*.json)|*.json|Mọi tệp (*.*)|*.*";

impl Place for User {
    fn read_kept(&self) -> Result<BTreeSet<String>> {
        chat::kept(&macros_page::counts())
    }
    fn write_kept(&mut self, key: &str, kept: bool) -> Result<()> {
        sys::ensure_folder();
        let counts = macros_page::counts();
        if kept { chat::keep_as_typed(&counts, key) } else { chat::expand_again(&counts, key) }
    }
}

fn why(problem: Problem) -> &'static str {
    match problem {
        Problem::Elevated => "cửa sổ này đang chạy bằng quyền quản trị. Mở lại Ngó Sen từ Start",
        Problem::NotInstalled | Problem::OldBuild => {
            "bộ gõ trên máy chưa có hoặc là bản cũ. Cài lại Ngó Sen rồi thử lại"
        }
        Problem::Damaged => "tệp chữ đã học bị hỏng. Vào trang Chữ đã học, bấm Quên hết để học lại từ đầu",
        _ => "tệp đang bận hoặc không đọc được. Thử lại sau",
    }
}

/// The page off while the learned words are read or added: a second backup begun meanwhile could be
/// written over by the first. Then the keyboard goes back to the button.
fn busy(hwnd: HWND, button: Id, on: bool) {
    with(|a| a.state.busy = on);
    refresh(hwnd);
    let here = with(|a| a.page == BACKUP && a.dialog.is_none()) == Some(true);
    if !on && here && unsafe { GetForegroundWindow() } == hwnd {
        let ring = with(|a| a.ring) == Some(true);
        focus(hwnd, push(button), ring);
    }
}

pub fn save(hwnd: HWND) {
    let mut t = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    let name = format!(
        "ngosen-backup-{:04}{:02}{:02}-{:02}{:02}{:02}.json",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    );
    let made = format!("{:04}-{:02}-{:02}T{:02}:{:02}:{:02}", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond);
    // As ticked now: a start with --check can turn the page under the dialog.
    let with_learned = with(|a| a.state.with_learned) == Some(true);
    let Some((path, _)) = macros_page::pick_file(hwnd, "Sao lưu ra tệp", KINDS, Some(&name)) else { return };
    if !with_learned {
        return write(hwnd, &path, &made, None);
    }
    busy(hwnd, "backup-file", true);
    lists::work(hwnd, dll::learned_text, move |hwnd, learned| {
        busy(hwnd, "backup-file", false);
        match learned {
            Ok(text) => write(hwnd, &path, &made, Some(text)),
            // Asked for, so not left out without a word.
            Err(e) => macros_page::tell(hwnd, &format!("Chưa sao lưu: không lấy được chữ đã học, {}.", why(e))),
        }
    });
}

fn write(hwnd: HWND, path: &Path, made: &str, learned: Option<String>) {
    // Read before the file is touched: a backup that cannot hold everything is not made.
    let taken = in_turn(|| Backup::take(&User, &chat::keys()));
    let Ok(mut data) = taken else {
        return macros_page::tell(hwnd, "Chưa sao lưu: có phần cài đặt đang bận hoặc không đọc được. Thử lại sau.");
    };
    let more = match &learned {
        None => "",
        Some(l) if l.is_empty() => "; chưa có chữ nào đã học",
        Some(_) => ", kèm chữ đã học",
    };
    data.learned = learned;
    let text = data.write(&dll::version().0, made);
    if text.len() > MAX_BYTES {
        return macros_page::tell(
            hwnd,
            "Chưa sao lưu: chữ đã học quá nhiều cho một tệp. Bỏ chọn “Kèm chữ đã học” rồi thử lại.",
        );
    }
    // Beside the file first: a full disk must not cost an older backup the user chose to replace.
    // A name of its own each time: one left by a failed save may be the only copy.
    static TRIES: AtomicU32 = AtomicU32::new(0);
    let mut part = path.as_os_str().to_owned();
    part.push(format!(".{}-{}.part", std::process::id(), TRIES.fetch_add(1, Ordering::Relaxed)));
    let part = PathBuf::from(part);
    let replaces = path.exists();
    if std::fs::write(&part, text).and_then(|()| sys::put_in_place(&part, path)).is_err() {
        if path.exists() || !replaces {
            let _ = std::fs::remove_file(&part);
        }
        return macros_page::tell(hwnd, "Không ghi được tệp này. Thử lưu vào thư mục khác.");
    }
    message(hwnd, &format!("Đã sao lưu ra “{}”{more}.", macros_page::file_name(path)), false);
}

pub fn open(hwnd: HWND) {
    let Some((path, _)) = macros_page::pick_file(hwnd, "Khôi phục từ tệp", KINDS, None) else { return };
    let name = macros_page::file_name(&path);
    if std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_BYTES as u64) {
        return macros_page::tell(hwnd, &format!("Tệp “{name}” quá lớn để là tệp sao lưu của Ngó Sen. Chưa đổi gì."));
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return macros_page::tell(hwnd, &format!("Không đọc được tệp “{name}”. Chưa đổi gì."));
    };
    match backup::read_file(&bytes) {
        Err(why) => macros_page::tell(hwnd, &why),
        Ok(data) => {
            let learned = data.learned.is_some();
            with(|a| a.to_restore = Some((name, data)));
            // Asked first, as nothing takes them back out one by one.
            if learned { ask(hwnd, Some("restore-file")) } else { restore(hwnd, false) }
        }
    }
}

/// `add`: the file's learned words too.
pub fn restore(hwnd: HWND, add: bool) {
    let Some((name, mut data)) = with(|a| a.to_restore.take()).flatten() else { return };
    let done =
        sys::in_turn(2000, || backup::restore(&mut User, &mut data, &chat::keys())).unwrap_or(Err(Stopped::Unchanged));
    let steps = match done {
        Ok(steps) => steps,
        // The values written first were put back, but an app may have read them meanwhile.
        Err(stopped) => {
            tsf::settings_changed();
            reload(hwnd);
            return match stopped {
                Stopped::Unchanged => macros_page::tell(
                    hwnd,
                    "Không khôi phục được: cài đặt đang bận hoặc Windows không cho ghi. Mọi thứ vẫn như trước.",
                ),
                Stopped::HalfDone(left) if left.is_empty() => macros_page::tell(
                    hwnd,
                    "Khôi phục bị dừng giữa chừng: Windows không cho ghi. Một phần cài đặt đã đổi; hãy thử khôi phục lại.",
                ),
                Stopped::HalfDone(left) => {
                    keep(left);
                    stay(
                        hwnd,
                        "Khôi phục bị dừng giữa chừng: Windows không cho ghi. Một phần cài đặt đã đổi. Bấm Hoàn tác để trả lại phần đó.",
                    );
                }
            };
        }
    };
    let changed = !steps.is_empty();
    let from = if data.from_linux { " (tệp của bản Linux)" } else { "" };
    let mut said = if changed {
        format!("Đã khôi phục từ “{name}”{from}: {}.", data.summary())
    } else {
        format!("Cài đặt không phải đổi: đã giống “{name}”.")
    };
    if data.skipped > 0 {
        said += &format!(" Bỏ qua {} mục bản này không dùng được.", data.skipped);
    }
    said += &crate::macros::english_only(data.english_macros);
    if data.from_linux {
        said += " Chế độ từng app, emoji, cách gõ tự đặt và phím tắt của Linux không chuyển sang được.";
    }
    let told = !changed || tsf::settings_changed();
    let turn = if changed { Some(keep(steps)) } else { None };
    reload(hwnd);
    // Undo works from here on, while the learned words wait too.
    if changed {
        stay(hwnd, &format!("{said}{}", if told { "" } else { REOPEN }));
    } else if !add {
        message(hwnd, &said, false);
    }
    let Some(learned) = data.learned.filter(|_| add) else { return };
    busy(hwnd, "restore-file", true);
    // Only once the settings are in.
    lists::work(
        hwnd,
        move || dll::take_in(&learned),
        move |hwnd, took| {
            busy(hwnd, "restore-file", false);
            let told = if took.is_ok() { tsf::settings_changed() && told } else { told };
            let taken = match took {
                Ok(()) => "Đã thêm chữ đã học".to_string(),
                Err(e) => format!("Chưa thêm được chữ đã học: {}", why(e)),
            };
            let reopen = if told { "" } else { REOPEN };
            let Some(turn) = turn else { return message(hwnd, &format!("{said} {taken}.{reopen}"), false) };
            if with(|a| a.restored.is_some() && a.restores == turn) == Some(true) {
                let stays = if took.is_ok() { "; Hoàn tác không gỡ phần này" } else { "" };
                stay(hwnd, &format!("{said} {taken}{stays}.{reopen}"));
            } else {
                // Undone, or something else saved meanwhile: its Undo stays.
                macros_page::tell(hwnd, &format!("{taken}.{reopen}"));
            }
        },
    );
}

/// Keeps what a restore changed for Undo; the number tells this restore from a later one.
fn keep(steps: Vec<Step>) -> u32 {
    with(|a| {
        (a.undo, a.restored) = (None, Some(steps));
        a.state.template.undoable = false;
        a.restores += 1;
        a.restores
    })
    .unwrap_or(0)
}

/// Stays until closed: Undo is the only way back from replacing whole lists.
fn stay(hwnd: HWND, text: &str) {
    message(hwnd, text, true);
    unsafe { KillTimer(hwnd, TIMER_TOAST) };
    with(|a| {
        if let Some(t) = &mut a.toast {
            t.stays = true;
        }
    });
    refresh(hwnd);
}

pub fn undo(hwnd: HWND) {
    let Some(mut steps) = with(|a| a.restored.take()).flatten() else { return };
    let left = in_turn(|| backup::undo(&mut User, &mut steps));
    let told = tsf::settings_changed();
    match left {
        Err(_) => {
            // Undo can go on with the rest.
            with(|a| a.restored = Some(steps));
            reload(hwnd);
            stay(hwnd, "Chưa hoàn tác hết: cài đặt đang bận hoặc Windows không cho ghi. Bấm Hoàn tác lần nữa.");
        }
        Ok(left) => {
            reload(hwnd);
            let left =
                if left > 0 { format!(" Giữ {left} mục bạn đã đổi sau đó.") } else { String::new() };
            message(hwnd, &format!("Đã hoàn tác khôi phục.{left}{}", if told { "" } else { REOPEN }), false);
        }
    }
}
