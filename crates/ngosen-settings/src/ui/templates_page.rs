//! The page that edits macros of several lines. It saves by itself: the abbreviation when its field is
//! left, the text when the field or the entry is.
use super::*;
use crate::macros::{Pair, find};
use crate::templates::{Draft, Pasted, clean, pasted, without};
use wingosen_typing::{Macro, Scope};

pub const LIST: Id = "templates";
const KEY: Id = "template-key";
const TEXT: Id = "template-text";
const REFUSED: &str = "Không lưu được gõ tắt: Windows không cho đọc hoặc ghi cài đặt.";

fn row(row: u32) -> Act {
    Act { kind: Kind::Push, id: "template-open", row }
}
fn here() -> bool {
    with(|a| a.sub == Some(LIST)) == Some(true)
}
fn state() -> Option<(Draft, String, String)> {
    with(|a| {
        let (key, text) = a.state.typed_template();
        (a.state.template.clone(), key, text)
    })
}

/// Puts what the page holds in its fields. They may not be there before the page is laid out.
fn fill_fields() {
    for id in [KEY, TEXT] {
        let set = with(|a| {
            let h = a.field(id)?;
            let wanted = a.state.text(id).to_string();
            (a.field_text(id).replace("\r\n", "\n") != wanted).then_some((h, wanted))
        });
        if let Some(Some((h, wanted))) = set {
            // Also empties the field's own Undo, which would bring the entry before back.
            unsafe { SetWindowTextW(h, wide(&wanted.replace('\n', "\r\n")).as_ptr()) };
        }
    }
}

fn show(hwnd: HWND, draft: Draft, key: &str, text: &str) {
    let at = with(|a| {
        a.state.texts.extend([(KEY, key.to_string()), (TEXT, text.to_string())]);
        let place = draft.place(a.state.entries(LIST));
        a.state.template = draft;
        let at = place.and_then(|p| a.state.shown(LIST).iter().position(|i| *i == p));
        if let Some(n) = at {
            a.rows_at.insert(LIST, n as u32);
        }
        at
    })
    .flatten();
    refresh(hwnd);
    fill_fields();
    if let Some(n) = at {
        reveal(row(n as u32));
    }
    // The counter and the buttons follow what the fields hold.
    refresh(hwnd);
}

/// After the table was read again: the open entry as it is now.
pub fn follow() {
    let moved = with(|a| {
        let (key, text) = a.state.typed_template();
        let table = a.state.entries(LIST).to_vec();
        let Macro(key, text, _) = a.state.template.follow(&table, &key, &text)?;
        a.state.texts.extend([(KEY, key), (TEXT, text)]);
        Some(())
    });
    if moved.flatten().is_some() {
        fill_fields();
    }
}

/// Saves what was changed. False when something stays unsaved; `say`: with a message why.
pub fn commit(hwnd: HWND, say: bool) -> bool {
    let Some((draft, key, text)) = state() else { return true };
    if !draft.changed(&key, &text) {
        return true;
    }
    let mut problem = None;
    // On the table as stored now: the one shown may be older, or could not be read.
    let saved = in_turn(|| {
        let table = store::macro_table(&User)?;
        problem = draft.problem(&table, &key, &text);
        if problem.is_some() {
            return Ok(None);
        }
        let (next, entry) = draft.put(&table, &key, &text);
        store::save_macros(&mut User, &next).map(|c| Some((c, entry)))
    });
    if let Some(p) = problem {
        if say {
            // Without Undo, which would be of an earlier save.
            message(hwnd, &p.text, false);
        }
        return false;
    }
    let (changes, entry) = match saved {
        Ok(Some(done)) => done,
        Ok(None) => return false,
        Err(e) => return show_saved(hwnd, Err(e), "", REFUSED),
    };
    let first = with(|a| {
        a.state.template.saved = Some(entry.clone());
        a.undo.clone().filter(|_| draft.undoable)
    })
    .flatten();
    if changes.is_empty() {
        return true;
    }
    show_saved(hwnd, Ok(changes.clone()), &format!("Đã lưu mẫu “{}”.", entry.0), "");
    // One Undo for all that was changed since the entry was opened.
    with(|a| {
        a.undo = Some(first.map_or_else(|| changes.clone(), |f| store::join(&f, &changes)));
        a.state.template.undoable = true;
    });
    true
}

/// The box for when it expands: saved at once, as leaving a field is.
pub fn pick_scope(hwnd: HWND, scope: Scope) {
    with(|a| a.state.template.scope = scope);
    // Why it cannot be saved yet is already told under the text.
    commit(hwnd, false);
    refresh(hwnd);
}

/// Before another entry is opened: saves this one, or stays on it.
fn leave(hwnd: HWND) -> bool {
    if commit(hwnd, true) {
        return true;
    }
    let key = with(|a| a.state.template_problem().is_none_or(|p| p.in_key)) == Some(true);
    focus(hwnd, Act { kind: Kind::Edit, id: if key { KEY } else { TEXT }, row: 0 }, false);
    false
}

fn open(hwnd: HWND, key: &str) -> bool {
    let entry = with(|a| {
        let all = a.state.entries(LIST);
        find(all, key).map(|i| all[i].clone())
    })
    .flatten();
    let Some(entry) = entry else { return false };
    show(hwnd, Draft::of(&entry), &entry.0, &entry.1);
    true
}

fn to_page(hwnd: HWND) {
    lists::clear_field("template-find");
    with(|a| {
        a.state.texts.remove("template-find");
        a.state.search(LIST);
    });
    if !here() {
        open_page(hwnd, 1, Some(LIST));
    }
    fill_fields();
}

fn to_field(hwnd: HWND, id: Id) {
    let ring = with(|a| a.ring) == Some(true);
    focus(hwnd, Act { kind: Kind::Edit, id, row: 0 }, ring);
}

/// A new entry; the page opens on it.
pub fn add(hwnd: HWND) {
    to_page(hwnd);
    if leave(hwnd) {
        show(hwnd, Draft::default(), "", "");
        to_field(hwnd, KEY);
    }
}

/// Opens the page at an entry, from the table on the page before.
pub fn open_at(hwnd: HWND, key: &str) {
    to_page(hwnd);
    if leave(hwnd) && open(hwnd, key) {
        to_field(hwnd, TEXT);
    }
}

/// A row of the list was chosen; choosing the open one goes on to its text.
pub fn pick(hwnd: HWND, n: u32) {
    let key = with(|a| a.row_key(LIST, n)).unwrap_or_default();
    let open_now = |key: &str| {
        with(|a| a.state.template.saved.as_ref().is_some_and(|p| crate::macros::same_key(&p.0, key))) == Some(true)
    };
    if open_now(&key) {
        return to_field(hwnd, TEXT);
    }
    if leave(hwnd) && open(hwnd, &key) {
        let ring = with(|a| a.ring) == Some(true);
        focus(hwnd, row(n), ring);
    }
}

pub fn delete(hwnd: HWND) {
    let Some(Some(key)) = with(|a| a.state.template.saved.as_ref().map(|p| p.0.clone())) else { return };
    let at = with(|a| a.rows_at.get(LIST).copied()).flatten().unwrap_or(0);
    let saved = in_turn(|| {
        let table = store::macro_table(&User)?;
        store::save_macros(&mut User, &without(&table, &key))
    });
    if saved.is_ok() {
        show(hwnd, Draft::default(), "", "");
    }
    if !show_saved(hwnd, saved, &format!("Đã xoá mẫu “{key}”."), REFUSED) {
        return;
    }
    // On to the entry now in its place.
    let next = with(|a| {
        let rows = a.state.shown(LIST).len() as u32;
        (rows > 0).then(|| (at.min(rows - 1), a.row_key(LIST, at.min(rows - 1))))
    });
    match next.flatten() {
        Some((n, key)) if open(hwnd, &key) => focus(hwnd, row(n), with(|a| a.ring) == Some(true)),
        _ => to_field(hwnd, KEY),
    }
}

/// Puts the fields back to what is saved.
pub fn drop_changes(hwnd: HWND) {
    let Some((mut draft, ..)) = state() else { return };
    let Macro(key, text, scope) = draft.saved.clone().unwrap_or_default();
    draft.scope = scope;
    show(hwnd, draft, &key, &text);
    to_field(hwnd, KEY);
}

/// Enter in the abbreviation's field: it is taken, and the text is next.
pub fn key_done(hwnd: HWND) {
    to_field(hwnd, TEXT);
}

/// Text pasted into the page's own field.
pub fn paste(hwnd: HWND, field: HWND) -> bool {
    let Some(text) = sys::clipboard_text(hwnd) else { return false };
    let text = wide(&clean(&text).replace('\n', "\r\n"));
    unsafe { SendMessageW(field, EM_REPLACESEL, 1, text.as_ptr() as isize) };
    true
}

/// Text pasted into the field of one line on the page before. Several lines go on to this page with
/// what the two fields hold.
pub fn paste_outside(hwnd: HWND, field: HWND) -> bool {
    let Some(text) = sys::clipboard_text(hwnd) else { return false };
    let lines = match pasted(&text) {
        Pasted::Line(line) => {
            unsafe { SendMessageW(field, EM_REPLACESEL, 1, wide(&line).as_ptr() as isize) };
            return true;
        }
        Pasted::Lines(lines) => lines,
    };
    // An entry that waits here must not be lost; what was copied can be pasted again.
    if !commit(hwnd, false) {
        to_page(hwnd);
        leave(hwnd);
        return true;
    }
    let (mut from, mut to) = (0u32, 0u32);
    unsafe { SendMessageW(field, EM_GETSEL, &mut from as *mut _ as _, &mut to as *mut _ as _) };
    let Some((key, was, editing, scope)) = with(|a| {
        let key = a.state.text("macro-key").trim().to_string();
        (key, a.field_text("macro-text"), a.state.editing.clone(), a.state.scope)
    }) else {
        return true;
    };
    let units: Vec<u16> = was.encode_utf16().collect();
    let part = |r: std::ops::Range<usize>| String::from_utf16_lossy(units.get(r).unwrap_or(&[]));
    let text = part(0..from as usize) + &lines + &part(to as usize..units.len());
    macros_page::empty_fields();
    to_page(hwnd);
    let entry: Option<Pair> = with(|a| {
        let all = a.state.entries(LIST);
        // Only the line being changed is changed: an abbreviation in use is said to be, not replaced.
        editing.as_deref().and_then(|e| find(all, e)).map(|i| all[i].clone()).filter(|p| !p.1.contains('\n'))
    })
    .flatten();
    let draft = Draft { scope, ..entry.as_ref().map_or_else(Draft::default, Draft::of) };
    show(hwnd, draft, &key, &text);
    to_field(hwnd, if key.is_empty() { KEY } else { TEXT });
    // The caret behind what was pasted, as after any paste.
    if let Some(h) = with(|a| a.field(TEXT)).flatten() {
        let end = text.replace('\n', "\r\n").encode_utf16().count() - (units.len() - to as usize);
        unsafe { SendMessageW(h, EM_SETSEL, end, end as isize) };
    }
    true
}

/// Ctrl+Z in a field of this page with nothing of its own to undo: only this entry's change may go.
pub fn holds_undo(field: HWND) -> bool {
    with(|a| {
        let ours = a.fields.iter().any(|f| f.1 == field && matches!(f.0, KEY | TEXT));
        ours && !a.state.template.undoable
    }) == Some(true)
}
