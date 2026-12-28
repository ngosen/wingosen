//! The pages of words: what was learned, and the user's own. The learned words are read and forgotten
//! on a thread of their own, as their files may be locked by an app that is saving.
use super::*;
use crate::dll::{self, Problem};
use crate::mine;
use crate::store::Area;
use std::sync::{Mutex, PoisonError};

/// What came of work done aside, for the window to pick up. DONE only says there is some: any app can
/// send a message, so it carries no pointer.
static CAME: Mutex<Vec<Done>> = Mutex::new(Vec::new());

enum Done {
    Read {
        turn: u32,
        words: Result<Vec<String>, Problem>,
        quiet: bool,
    },
    Forgot {
        word: String,
        done: Result<(), Problem>,
    },
    ForgotAll(Result<(), Problem>),
    /// Something to go on with in the window.
    Then(Box<dyn FnOnce(HWND) + Send>),
}

fn aside(hwnd: HWND, work: impl FnOnce() -> Done + Send + 'static) {
    let to = hwnd as usize;
    std::thread::spawn(move || {
        let done = work();
        CAME.lock().unwrap_or_else(PoisonError::into_inner).push(done);
        unsafe { PostMessageW(to as HWND, DONE, 0, 0) };
    });
}

/// Does `work` aside, then `then` with what it gave, in the window.
pub fn work<T: Send + 'static>(
    hwnd: HWND,
    work: impl FnOnce() -> T + Send + 'static,
    then: impl FnOnce(HWND, T) + Send + 'static,
) {
    aside(hwnd, move || {
        let got = work();
        Done::Then(Box::new(move |hwnd| then(hwnd, got)))
    });
}

/// `quiet`: after forgetting a word, whose message says it.
pub fn read_learned(hwnd: HWND, quiet: bool) {
    // An older read ending later is dropped.
    let Some(turn) = with(|a| {
        a.reading += 1;
        a.reading
    }) else {
        return;
    };
    aside(hwnd, move || Done::Read { turn, words: dll::learned_words(), quiet });
}

/// On DONE. Taken out first: going on may wait in a dialog while more work ends.
pub fn done(hwnd: HWND) {
    let came = std::mem::take(&mut *CAME.lock().unwrap_or_else(PoisonError::into_inner));
    for done in came {
        take(hwnd, done);
    }
}

fn take(hwnd: HWND, done: Done) {
    match done {
        Done::Read { turn, words, quiet } => {
            if with(|a| a.reading) == Some(turn) {
                show_learned(hwnd, words, quiet);
            }
        }
        Done::Then(go_on) => go_on(hwnd),
        Done::Forgot { word, done } => {
            // After a failure too: the word may have left the files before it.
            if matches!(done, Ok(()) | Err(Problem::Failed)) {
                tsf::settings_changed();
            }
            with(|a| a.forgetting_word = false);
            read_learned(hwnd, true);
            let undo = with(|a| a.can_undo()) == Some(true);
            match done {
                Ok(()) => message(hwnd, &format!("Đã quên “{word}”."), false),
                // Forgotten or faded meanwhile in an app: gone, as was asked.
                Err(Problem::NotThere) => message(hwnd, &format!("“{word}” không còn trong những chữ đã học."), false),
                Err(Problem::Elevated) => message(
                    hwnd,
                    "Không quên được khi cửa sổ này chạy bằng quyền quản trị. Đóng lại rồi mở Ngó Sen từ menu Start.",
                    undo,
                ),
                Err(Problem::OldBuild) => message(hwnd, "Bộ gõ đang cài là bản cũ. Cài bản mới rồi thử lại.", undo),
                Err(_) => message(
                    hwnd,
                    &format!("Không quên được “{word}”: tệp đang bận hoặc không ghi được. Thử lại sau."),
                    undo,
                ),
            }
        }
        Done::ForgotAll(done) => {
            // Apps already open read the files again now, not at their next focus change.
            if done.is_ok() {
                tsf::settings_changed();
            }
            with(|a| a.state.forgetting = false);
            read_learned(hwnd, true);
            let undo = with(|a| a.can_undo()) == Some(true);
            match done {
                Ok(()) => message(hwnd, "Đã quên hết những gì Đoán dấu đã học.", false),
                Err(Problem::NotInstalled) => {
                    message(hwnd, "Không quên được: chưa thấy Ngó Sen được cài trên máy này.", undo)
                }
                Err(_) => message(
                    hwnd,
                    "Không quên hết được. Thử lại sau, hoặc gửi “Chép thông tin máy” ở trang Kiểm tra máy.",
                    undo,
                ),
            }
        }
    }
}

fn show_learned(hwnd: HWND, words: Result<Vec<String>, Problem>, quiet: bool) {
    let said = with(|a| {
        let before = (a.state.learned_problem, a.state.entries.get("learned").map(Vec::len));
        match words {
            Ok(words) => {
                a.state.learned_problem = None;
                fill(a, "learned", alone(words));
            }
            Err(why) => {
                a.state.learned_problem = Some(match why {
                    Problem::NotInstalled => "Chưa thấy Ngó Sen được cài trên máy này.",
                    Problem::OldBuild => {
                        "Bộ gõ đang cài là bản cũ nên chưa xem được. Cài bản mới rồi mở lại cửa sổ này."
                    }
                    Problem::Elevated => {
                        "Chưa xem được khi cửa sổ này chạy bằng quyền quản trị. Đóng lại rồi mở Ngó Sen từ menu Start."
                    }
                    Problem::Damaged => "Tệp chữ đã học bị hỏng nên chữ mới học không lưu lại được. Bấm Quên hết để học lại từ đầu.",
                    _ => "Chưa đọc được những chữ đã học. Mở lại trang này để thử lại.",
                });
                a.state.entries.remove("learned");
                a.state.shown.remove("learned");
            }
        }
        let now = (a.state.learned_problem, a.state.entries.get("learned").map(Vec::len));
        (now != before && !quiet && a.sub == Some("learned")).then(|| match now {
            (Some(why), _) => why.to_string(),
            (_, n) => format!("Đã học {} chữ mới.", words::count(n.unwrap_or(0))),
        })
    });
    refresh(hwnd);
    keep_focus(hwnd, "learned");
    if let Some(Some(text)) = said {
        access::announce(hwnd, &text);
    }
}

fn alone(words: Vec<String>) -> Vec<(String, String)> {
    words.into_iter().map(|w| (w, String::new())).collect()
}

/// Gives a list its words. The row that has the focus stays on its word, or on the one now in its place.
pub fn fill(a: &mut App, list: Id, entries: Vec<impl Into<crate::macros::Pair>>) {
    let on = a.focus.filter(|f| list_of(f.id) == Some(list)).map(|f| (f, a.row_key(list, f.row)));
    a.state.fill(list, entries);
    a.measured.remove(list);
    if let Some((f, word)) = on {
        let same = a.state.shown(list).iter().position(|&i| a.state.entries(list)[i].0 == word);
        a.focus = Some(Act { row: same.map_or(f.row, |n| n as u32), ..f });
    }
}

/// After a list changed: a focus past its end goes to the last row, or out of it when nothing is left.
pub fn keep_focus(hwnd: HWND, list: Id) {
    let to = with(|a| {
        let f = a.focus.filter(|f| list_of(f.id) == Some(list))?;
        let rows = a.state.shown(list).len() as u32;
        let empty = a.state.entries(list).is_empty();
        let field = match list {
            "learned" => "find-word",
            "mine" => "mine-word",
            _ if empty => "macro-key",
            _ => "macro-find",
        };
        Some(if rows > 0 {
            Act { row: f.row.min(rows - 1), ..f }
        } else if list != "learned" || !empty {
            Act { kind: Kind::Edit, id: field, row: 0 }
        } else {
            push("forget")
        })
    });
    if let Some(Some(act)) = to {
        let ring = with(|a| a.ring) == Some(true);
        focus(hwnd, act, ring);
    }
}

/// The saved words of the user's own, read again.
pub fn read_mine() {
    let words = store::list(&User, Area::Main, mine::NAME);
    with(|a| {
        if a.state.mine() != words {
            fill(a, "mine", alone(words))
        }
    });
}

/// Another text in a field: what is found or allowed changes with it.
pub fn typed(id: Id) {
    with(|a| {
        let text = a.field_text(id);
        // Windows' field ends its lines with both characters; a macro is stored with line feeds.
        a.state.texts.insert(id, if id == "template-text" { crate::templates::clean(&text) } else { text });
        match id {
            "find-word" => {
                a.state.search("learned");
                a.lists_at.remove("learned");
                a.rows_at.remove("learned");
            }
            "macro-find" => {
                a.state.search("macros");
                a.lists_at.remove("macros");
                a.rows_at.remove("macros");
            }
            "template-find" => {
                a.state.search("templates");
                a.lists_at.remove("templates");
                a.rows_at.remove("templates");
            }
            "mine-word" => a.state.refused_paste = None,
            _ => {}
        }
    });
}

/// Two clicks on a line of the macro table, beside its buttons: opens it with room for its text.
pub fn open_row(hwnd: HWND, x: i32, y: i32) -> bool {
    let key = with(|a| {
        let l = a.lists.iter().find(|l| l.id == "macros")?;
        let inside = |r: &RECT| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
        if a.dialog.is_some() || !a.state.enabled("macro-edit") || !inside(&l.rect) || !inside(&a.view) {
            return None;
        }
        let on_other = a.hits.iter().any(|h| inside(&h.rect) && inside(&h.clip))
            || a.bars.iter().any(|b| b.of != Bar::Page && inside(&b.thumb));
        let row = l.tops.partition_point(|t| *t <= y - l.rect.top + l.scroll).checked_sub(1)?;
        (!on_other).then(|| a.row_key("macros", row as u32)).filter(|k| !k.is_empty())
    })
    .flatten();
    if let Some(key) = &key {
        templates_page::open_at(hwnd, key);
    }
    key.is_some()
}

pub fn clear_field(id: &str) -> bool {
    let field = with(|a| if a.state.text(id).is_empty() { None } else { a.field(id) }).flatten();
    if let Some(h) = field {
        unsafe { SetWindowTextW(h, w!("")) };
    }
    field.is_some()
}

pub fn forget_word(hwnd: HWND, row: u32) {
    // No question first: the word is learned again if it is typed on. One at a time.
    let word =
        with(|a| (!std::mem::replace(&mut a.forgetting_word, true)).then(|| a.row_key("learned", row))).flatten();
    if let Some(word) = word {
        aside(hwnd, move || {
            let done = dll::forget_word(&word);
            Done::Forgot { word, done }
        });
    }
}

pub fn forget_all(hwnd: HWND) {
    with(|a| a.state.forgetting = true);
    refresh(hwnd);
    aside(hwnd, || Done::ForgotAll(dll::forget_all()));
}

pub fn add_mine(hwnd: HWND) {
    let Some(Ok(word)) = with(|a| a.state.candidate()) else { return };
    let words = mine::with(&store::list(&User, Area::Main, mine::NAME), &word);
    if save_mine(hwnd, &words, &format!("Đã thêm “{word}” vào Chữ của tôi.")) {
        clear_field("mine-word");
    }
}

pub fn delete_mine(hwnd: HWND, row: u32) {
    let Some(word) = with(|a| a.row_key("mine", row)) else { return };
    let mut words = store::list(&User, Area::Main, mine::NAME);
    words.retain(|w| *w != word);
    save_mine(hwnd, &words, &format!("Đã xoá “{word}” khỏi Chữ của tôi."));
    keep_focus(hwnd, "mine");
}

fn save_mine(hwnd: HWND, words: &[String], done: &str) -> bool {
    let saved = in_turn(|| store::save_list(&mut User, Area::Main, mine::NAME, words));
    show_saved(hwnd, saved, done, "Không lưu được Chữ của tôi: Windows không cho ghi cài đặt.")
}

/// A paste of several lines is refused whole: the field would keep the first and drop the rest.
/// True when it was dealt with here.
pub fn paste_word(hwnd: HWND, field: HWND) -> bool {
    let Some(text) = sys::clipboard_text(hwnd) else { return false };
    if !text.contains(['\r', '\n']) {
        return false;
    }
    let line = text.trim();
    if line.contains(['\r', '\n']) {
        let why = "Chỉ dán một chữ mỗi lần.";
        with(|a| a.state.refused_paste = Some(why));
        refresh(hwnd);
        access::announce(hwnd, why);
    } else {
        // A word copied with its line break: the word alone goes in.
        unsafe { SendMessageW(field, EM_REPLACESEL, 1, wide(line).as_ptr() as isize) };
    }
    true
}
