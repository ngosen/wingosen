//! What the macro table and the chat abbreviations on Gõ nhanh do.
use super::*;
use crate::macros::{self, Pair};
use crate::{chat, sys};
use std::path::{Path, PathBuf};
use windows_sys::Win32::UI::Controls::Dialogs::*;

/// The saved table and what is kept as typed, read again.
pub fn read() {
    let stored = store::macro_table(&User);
    let unread = stored.is_err();
    let kept = chat::kept(&counts()).ok();
    with(|a| {
        a.state.macros_unread = unread;
        // What was read before stays in sight when it cannot be read now.
        let table = stored.unwrap_or_else(|_| a.state.entries("macros").to_vec());
        if a.state.entries("macros") != table {
            let gone = a.state.editing.as_ref().is_some_and(|e| macros::find(&table, e).is_none());
            // An offer stays only while the table it was made for does.
            a.state.offer.clear();
            lists::fill(a, "macros", table);
            if gone {
                a.state.editing = None;
            }
        }
        if a.state.kept != kept || a.state.entries("chat").is_empty() {
            let all = chat::entries(kept.as_ref().unwrap_or(&std::collections::BTreeSet::new()));
            a.state.kept = kept;
            lists::fill(a, "chat", all);
        }
    });
    templates_page::follow();
}

pub fn counts() -> PathBuf {
    sys::data_file("kept-chat-shorthand")
}
fn table() -> Vec<Pair> {
    with(|a| a.state.entries("macros").to_vec()).unwrap_or_default()
}
fn set_field(id: &str, text: &str) {
    if let Some(h) = with(|a| a.field(id)).flatten() {
        unsafe { SetWindowTextW(h, wide(text).as_ptr()) };
    }
}
fn to_field(hwnd: HWND, id: Id) {
    let ring = with(|a| a.ring) == Some(true);
    focus(hwnd, Act { kind: Kind::Edit, id, row: 0 }, ring);
}

fn write(hwnd: HWND, next: &[Pair], done: &str) -> bool {
    // A table that cannot be read now may not be the one `next` was made from.
    let saved = in_turn(|| store::macro_table(&User).and_then(|_| store::save_macros(&mut User, next)));
    show_saved(hwnd, saved, done, "Không lưu được gõ tắt: Windows không cho đọc hoặc ghi cài đặt.")
}

pub fn save(hwnd: HWND) {
    let Some((key, text, editing, scope)) = with(|a| {
        let s = &a.state;
        (s.text("macro-key").to_string(), s.text("macro-text").to_string(), s.editing.clone(), s.scope)
    }) else {
        return;
    };
    let all = table();
    if let Some(i) = macros::template(&all, editing.as_deref(), &key) {
        return templates_page::open_at(hwnd, &all[i].0);
    }
    let (next, done) = macros::put(&table(), editing.as_deref(), &key, &text, scope);
    if write(hwnd, &next, &done) {
        stop(hwnd);
    }
}

/// Empties the two fields, whether a line was being changed or added.
pub fn stop(hwnd: HWND) {
    empty_fields();
    refresh(hwnd);
    to_field(hwnd, "macro-key");
}

pub fn empty_fields() {
    with(|a| (a.state.editing, a.state.scope) = (None, Default::default()));
    set_field("macro-key", "");
    set_field("macro-text", "");
}

pub fn edit(hwnd: HWND, row: u32) {
    let Some(key) = with(|a| a.row_key("macros", row)) else { return };
    let all = table();
    let Some(i) = macros::find(&all, &key) else { return };
    if all[i].1.contains('\n') {
        return templates_page::open_at(hwnd, &key);
    }
    with(|a| (a.state.editing, a.state.scope) = (Some(key), all[i].2));
    set_field("macro-key", &all[i].0);
    set_field("macro-text", &all[i].1);
    refresh(hwnd);
    to_field(hwnd, "macro-text");
    if let Some(h) = with(|a| a.field("macro-text")).flatten() {
        let end = unsafe { GetWindowTextLengthW(h) };
        unsafe { SendMessageW(h, EM_SETSEL, end as usize, end as isize) };
    }
}

pub fn delete(hwnd: HWND, row: u32) {
    let Some(key) = with(|a| a.row_key("macros", row)) else { return };
    let mut next = table();
    next.retain(|p| !macros::same_key(&p.0, &key));
    let was_edited = with(|a| a.state.editing.as_ref().is_some_and(|e| macros::same_key(e, &key))) == Some(true);
    if write(hwnd, &next, &format!("Đã xoá gõ tắt “{key}”.")) && was_edited {
        empty_fields();
        refresh(hwnd);
    }
    lists::keep_focus(hwnd, "macros");
}

pub fn tell(hwnd: HWND, text: &str) {
    let undo = with(|a| a.can_undo()) == Some(true);
    message(hwnd, text, undo);
}

/// Windows' own window for picking a file: what was picked, and which of the kinds (from 1).
pub fn pick_file(hwnd: HWND, title: &str, kinds: &str, name: Option<&str>) -> Option<(PathBuf, u32)> {
    let kinds_json = kinds.contains("*.json");
    let mut path = vec![0u16; 32768];
    let start: Vec<u16> = name.unwrap_or("").encode_utf16().collect();
    path[..start.len()].copy_from_slice(&start);
    let (title, kinds) = (wide(title), wide(&kinds.replace('|', "\0")).into_iter().chain([0]).collect::<Vec<u16>>());
    let mut ask = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: kinds.as_ptr(),
        nFilterIndex: 1,
        lpstrFile: path.as_mut_ptr(),
        nMaxFile: path.len() as u32,
        lpstrTitle: title.as_ptr(),
        // Adds the picked kind's own ending when the name has none.
        lpstrDefExt: if kinds_json { w!("json") } else { w!("txt") },
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_HIDEREADONLY
            | OFN_PATHMUSTEXIST
            | if name.is_some() { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST },
        ..unsafe { std::mem::zeroed() }
    };
    let picked = unsafe { if name.is_some() { GetSaveFileNameW(&mut ask) } else { GetOpenFileNameW(&mut ask) } };
    let end = path.iter().position(|c| *c == 0).unwrap_or(0);
    let path = <std::ffi::OsString as std::os::windows::ffi::OsStringExt>::from_wide(&path[..end]);
    (picked != 0).then(|| (path.into(), ask.nFilterIndex))
}

pub fn file_name(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

pub fn import(hwnd: HWND) {
    let kinds = "Bảng gõ tắt (*.txt;*.tsv)|*.txt;*.tsv|Mọi tệp (*.*)|*.*";
    let Some((path, _)) = pick_file(hwnd, "Nhập gõ tắt từ tệp", kinds, None) else { return };
    // An offer from an earlier file must not outlive picking another.
    with(|a| a.state.offer.clear());
    let name = file_name(&path);
    let large = std::fs::metadata(&path).is_ok_and(|m| m.len() > macros::MAX_IMPORT_BYTES);
    if large {
        let most = wingosen_typing::MAX_ENTRIES;
        return tell(hwnd, &format!("Tệp “{name}” quá lớn cho một bảng gõ tắt (tối đa {most} dòng)."));
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return tell(hwnd, &format!("Không đọc được tệp “{name}”."));
    };
    let Some(text) = macros::decode(&bytes) else {
        return tell(
            hwnd,
            &format!(
                "Tệp “{name}” không phải chữ Unicode. Nếu tệp từ UniKey, mở bảng gõ tắt trong UniKey, lưu lại rồi nhập tệp đó."
            ),
        );
    };
    let file = macros::parse_file(&text);
    if file.found.is_empty() {
        return tell(hwnd, &macros::nothing_in(&name, &file));
    }
    // The table may have changed while the file was being picked.
    read();
    let merged = macros::merge(&table(), &file.found);
    let said = macros::imported(&name, &merged, &file.skipped);
    if merged.added == 0 {
        tell(hwnd, &said);
    } else if !write(hwnd, &merged.table, &said) {
        return;
    }
    // After saving, which forgets an older offer.
    with(|a| a.state.offer = merged.differing);
    refresh(hwnd);
}

pub fn take_from_file(hwnd: HWND) {
    let Some(offer) = with(|a| std::mem::take(&mut a.state.offer)).filter(|o| !o.is_empty()) else { return };
    let next = macros::take_from_file(&table(), &offer);
    let done = format!("Đã dùng chữ của tệp cho: {}.", macros::some(&macros::keys(&offer)));
    if !write(hwnd, &next, &done) {
        with(|a| a.state.offer = offer);
        refresh(hwnd);
        return;
    }
    // Its button is gone.
    to_field(hwnd, "macro-find");
}

/// `tabs`: the answer to the question asked when a file for Unikey would leave rows out.
pub fn export(hwnd: HWND, tabs: Option<bool>) {
    // The table as it is now: it may change while the file is being picked.
    let all = table();
    let left = all.len() - macros::unikey_rows(&all).len();
    if left > 0 && tabs.is_none() {
        return ask(hwnd, Some("export"));
    }
    const TXT: &str = "Bảng gõ tắt UniKey (*.txt)|*.txt";
    const TSV: &str = "Bảng gõ tắt đầy đủ, chia bằng Tab (*.tsv)|*.tsv";
    let kinds = match tabs {
        Some(true) => TSV.to_string(),
        Some(false) => TXT.to_string(),
        None => format!("{TXT}|{TSV}"),
    };
    let name = if tabs == Some(true) { macros::FILE_NAME.replace(".txt", ".tsv") } else { macros::FILE_NAME.into() };
    let Some((path, kind)) = pick_file(hwnd, "Lưu gõ tắt ra tệp", &kinds, Some(&name)) else { return };
    let tabs = tabs.unwrap_or(kind == 2);
    let text = if tabs { macros::tabs_file(&all) } else { macros::unikey_file(&all) };
    if std::fs::write(&path, text).is_err() {
        return tell(hwnd, "Không ghi được tệp này.");
    }
    let missing = if tabs { 0 } else { left };
    let mut said = format!("Đã lưu {} gõ tắt ra {}.", all.len() - missing, file_name(&path));
    if missing > 0 {
        said += &format!(" {missing} gõ tắt không có trong tệp.");
    }
    message(hwnd, &said, false);
}

pub fn toggle_chat(hwnd: HWND) {
    with(|a| {
        if !a.state.open.remove("chat-list") {
            a.state.open.insert("chat-list");
        }
    });
    read();
    refresh(hwnd);
    access::changed(hwnd);
}

pub fn keep_or_expand(hwnd: HWND, row: u32) {
    let Some((key, kept, own)) = with(|a| {
        let key = a.row_key("chat", row);
        let own = a.state.is_on("Macros") && macros::find(a.state.entries("macros"), &key).is_some();
        (key.clone(), a.state.is_kept(&key), own)
    }) else {
        return;
    };
    // The row moves when the list is sorted again.
    let ring = with(|a| a.ring) == Some(true);
    focus(hwnd, push("chat-view"), ring);
    sys::ensure_folder();
    let done = if kept { chat::expand_again(&counts(), &key) } else { chat::keep_as_typed(&counts(), &key) };
    let what = if kept { "bung lại" } else { "để nguyên" };
    if done.is_ok() {
        // An app that found no file when it started reads it from now on.
        let told = tsf::settings_changed();
        // A macro with the same key wins over the abbreviation.
        let mut said = if own {
            format!("Chữ viết tắt “{key}” {what} từ giờ; gõ tắt “{key}” của bạn vẫn được dùng thay.")
        } else {
            format!("“{key}” {what} từ giờ.")
        };
        if !told {
            said += REOPEN;
        }
        message(hwnd, &said, false);
    } else {
        tell(hwnd, &format!("Không {what} được “{key}”: tệp đang bận hoặc không ghi được. Thử lại sau."));
    }
    read();
    refresh(hwnd);
}
