//! The page that edits macros of several lines saves by itself: what is open there, what a save writes,
//! and why it waits.

use crate::macros::{Pair, find, same_key};
use crate::words::count;
use wingosen_typing::{MAX_ENTRIES, MAX_TEXT_CHARS, Macro, Scope, valid_abbreviation, valid_text};

/// The entry open on the page. What its fields hold is kept with the other fields' texts.
#[derive(Default, Clone, Debug, PartialEq)]
pub struct Draft {
    /// The entry as it was when opened; None for a new one.
    pub opened: Option<Pair>,
    /// The entry as last saved.
    pub saved: Option<Pair>,
    /// The window's Undo is of this entry, since it was opened.
    pub undoable: bool,
    /// When it expands, as picked on the page.
    pub scope: Scope,
}

/// Why the entry is not saved yet.
#[derive(Clone, Debug, PartialEq)]
pub struct Problem {
    pub text: String,
    /// Only something still to be typed.
    pub unfinished: bool,
    /// It is about the abbreviation, not the text.
    pub in_key: bool,
}

impl Draft {
    pub fn of(entry: &Pair) -> Draft {
        Draft { opened: Some(entry.clone()), saved: Some(entry.clone()), undoable: false, scope: entry.2 }
    }

    pub fn changed(&self, key: &str, text: &str) -> bool {
        match &self.saved {
            Some(p) => p.0 != key || p.1 != text || p.2 != self.scope,
            None => !key.is_empty() || !text.is_empty(),
        }
    }

    /// Its place in the table.
    pub fn place(&self, table: &[Pair]) -> Option<usize> {
        self.saved.as_ref().and_then(|p| find(table, &p.0))
    }

    pub fn problem(&self, table: &[Pair], key: &str, text: &str) -> Option<Problem> {
        if !self.changed(key, text) {
            return None;
        }
        let say = |text: String, unfinished, in_key| Some(Problem { text, unfinished, in_key });
        let place = self.place(table);
        let long = text.chars().count();
        if long > MAX_TEXT_CHARS {
            let (long, most) = (count(long), count(MAX_TEXT_CHARS));
            say(format!("Chưa lưu: mẫu dài {long} ký tự, tối đa {most}."), false, false)
        } else if key.is_empty() {
            say("Chưa lưu: mẫu chưa có chữ tắt.".into(), true, true)
        } else if !valid_abbreviation(key) {
            let rule = "chữ tắt chỉ gồm chữ cái, hoặc số và ký hiệu trộn chữ không dấu, không có dấu cách hay dấu hai chấm, tối đa 32 ký tự";
            say(format!("Chưa lưu: {rule}."), false, true)
        } else if let Some(i) = find(table, key).filter(|i| Some(*i) != place) {
            say(format!("Chưa lưu: chữ tắt “{}” đã dùng cho một gõ tắt khác.", table[i].0), false, true)
        } else if !valid_text(text) {
            say("Chưa lưu: mẫu chưa có nội dung.".into(), true, false)
        } else if place.is_none() && table.len() >= MAX_ENTRIES {
            say(format!("Chưa lưu: bảng đã đủ {} gõ tắt.", count(MAX_ENTRIES)), false, true)
        } else {
            None
        }
    }

    /// The table with the entry in it, and the entry. Only what was changed here is taken: the rest may
    /// be newer in the table.
    pub fn put(&self, table: &[Pair], key: &str, text: &str) -> (Vec<Pair>, Pair) {
        let mut next = table.to_vec();
        let mut entry = Macro(key.to_string(), text.to_string(), self.scope);
        match (self.place(table), &self.saved) {
            (Some(i), Some(was)) => {
                if was.2 == entry.2 {
                    entry.2 = next[i].2;
                }
                if was.0 == entry.0 {
                    entry.0.clone_from(&next[i].0);
                }
                if was.1 == entry.1 {
                    entry.1.clone_from(&next[i].1);
                }
                next[i] = entry.clone();
            }
            _ => next.push(entry.clone()),
        }
        (next, entry)
    }

    /// Follows a table changed elsewhere, by an Undo or a file: what the fields should hold now, when
    /// that is something else. What was typed and not saved stays.
    pub fn follow(&mut self, table: &[Pair], key: &str, text: &str) -> Option<Pair> {
        let saved = self.saved.clone()?;
        if let Some(i) = find(table, &saved.0) {
            let now = &table[i];
            let show = |typed: &str, was: &str, now: &str| if typed == was { now } else { typed }.to_string();
            let shown = Macro(show(key, &saved.0, &now.0), show(text, &saved.1, &now.1), now.2);
            if self.scope == saved.2 {
                self.scope = now.2;
            }
            self.saved = Some(now.clone());
            return (shown.0 != key || shown.1 != text).then_some(shown);
        }
        if self.changed(key, text) {
            *self = Draft::default();
            return None;
        }
        // Renamed here, and the new name undone.
        let back = self.opened.as_ref().and_then(|p| find(table, &p.0)).map(|i| table[i].clone());
        *self = back.as_ref().map_or_else(Draft::default, Draft::of);
        Some(back.unwrap_or_default())
    }
}

/// The table without an entry.
pub fn without(table: &[Pair], key: &str) -> Vec<Pair> {
    table.iter().filter(|p| !same_key(&p.0, key)).cloned().collect()
}

/// Pasted text as a macro may hold it: every kind of line break as a line feed, a tab as a space.
pub fn clean(text: &str) -> String {
    text.replace("\r\n", "\n")
        .chars()
        .filter_map(|c| match c {
            '\r' | '\u{b}' | '\u{c}' | '\u{85}' | '\u{2028}' | '\u{2029}' => Some('\n'),
            '\t' => Some(' '),
            '\n' => Some(c),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// What pasting into the field of one line gives.
#[derive(Debug, PartialEq)]
pub enum Pasted {
    Line(String),
    /// Line breaks remain inside: it belongs on the page for several lines.
    Lines(String),
}
pub fn pasted(text: &str) -> Pasted {
    let text = clean(text);
    let text = text.trim_matches('\n');
    if text.contains('\n') { Pasted::Lines(text.into()) } else { Pasted::Line(text.into()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(k: &str, t: &str) -> Pair {
        Pair::from((k.to_string(), t.to_string()))
    }
    fn table() -> Vec<Pair> {
        vec![pair("bg", "Báo giá\nnhé"), pair("stk", "123"), pair("vn", "Việt Nam")]
    }

    #[test]
    fn an_entry_is_saved_in_its_place_and_a_new_one_at_the_end() {
        let t = table();
        let d = Draft::of(&t[1]);
        assert_eq!(d.problem(&t, "stk", "123"), None);
        assert!(!d.changed("stk", "123"));
        assert_eq!(d.problem(&t, "tk", "1\n2"), None);
        assert_eq!(d.put(&t, "tk", "1\n2"), (vec![t[0].clone(), pair("tk", "1\n2"), t[2].clone()], pair("tk", "1\n2")));
        let new = Draft::default();
        assert_eq!(new.put(&t, "xl", "Xin lỗi").0[3], pair("xl", "Xin lỗi"));
    }

    #[test]
    fn what_cannot_be_saved_says_why() {
        let t = table();
        let d = Draft::of(&t[1]);
        let why = |d: &Draft, key: &str, text: &str| d.problem(&t, key, text).unwrap();
        assert!(why(&d, "BG", "123").text.contains("“bg” đã dùng"));
        assert_eq!(d.problem(&t, "STK", "123"), None, "its own abbreviation in capitals");
        assert!(why(&d, "stk", &"x".repeat(2001)).text.contains("2.001 ký tự, tối đa 2.000"));
        assert!(why(&d, "a b", "x").in_key && !why(&d, "a b", "x").unfinished);
        assert!(why(&d, "", "x").unfinished && why(&d, "stk", "").unfinished && why(&d, "stk", "\n").unfinished);
        let new = Draft::default();
        assert_eq!(new.problem(&t, "", ""), None, "an empty new entry is nothing to lose");
        assert!(why(&new, "xl", "").unfinished);
        let full = vec![pair("x", "y"); MAX_ENTRIES];
        assert!(new.problem(&full, "xl", "a").unwrap().text.contains("đã đủ"));
        assert_eq!(Draft::of(&full[0]).problem(&full, "x", "z"), None);
    }

    #[test]
    fn a_new_abbreviation_does_not_put_an_old_text_back() {
        let mut t = table();
        let d = Draft::of(&t[0]);
        t[0].1 = "Mới\nhơn".into();
        assert_eq!(d.put(&t, "gia", "Báo giá\nnhé").1, pair("gia", "Mới\nhơn"));
    }

    #[test]
    fn a_table_changed_elsewhere_is_followed() {
        let mut t = table();
        let mut d = Draft::of(&t[0]);
        assert_eq!(d.follow(&t, "bg", "Báo giá\nnhé"), None);
        // Untouched here: the fields show the new text, and nothing is left to save.
        t[0].1 = "Khác".into();
        assert_eq!(d.follow(&t, "bg", "Báo giá\nnhé"), Some(pair("bg", "Khác")));
        assert!(!d.changed("bg", "Khác"));
        // A typed abbreviation stays, over the newer text.
        t[0].1 = "Khác nữa".into();
        assert_eq!(d.follow(&t, "a b", "Khác"), Some(pair("a b", "Khác nữa")));
        // Gone: what was typed becomes a new entry, what was not goes too.
        let mut typed = d.clone();
        assert_eq!(typed.follow(&t[1..], "a b", "Khác nữa"), None);
        assert_eq!(typed, Draft::default());
        d.opened = None;
        assert_eq!(d.follow(&t[1..], "bg", "Khác nữa"), Some(pair("", "")));
        assert_eq!(d, Draft::default());
    }

    #[test]
    fn undoing_a_new_name_goes_back_to_the_old_one() {
        let t = table();
        let mut d = Draft::of(&t[0]);
        d.saved = Some(pair("gia", "x"));
        assert_eq!(d.follow(&t, "gia", "x"), Some(t[0].clone()));
        assert_eq!(d, Draft::of(&t[0]));
    }

    #[test]
    fn pasted_lines_are_told_from_one_line() {
        assert_eq!(pasted("\r\nHà Nội\r\n"), Pasted::Line("Hà Nội".into()));
        assert_eq!(pasted("a\tb\r\n\r\nc\u{b}d\n"), Pasted::Lines("a b\n\nc\nd".into()));
        assert_eq!(clean("a\u{2028}b\u{7}\n"), "a\nb\n");
    }
    #[test]
    fn picking_when_an_entry_expands_changes_it() {
        let t = [pair("tysm", "Thank you"), pair("tk", "1")];
        let mut d = Draft::of(&t[0]);
        d.scope = Scope::English;
        assert!(d.changed("tysm", "Thank you") && d.problem(&t, "tysm", "Thank you").is_none());
        let (next, entry) = d.put(&t, "tysm", "Thank you");
        assert_eq!((next[0].2, next[1].2), (Scope::English, Scope::Both));
        d.saved = Some(entry);
        assert!(!d.changed("tysm", "Thank you"));
        // The text changed here, the scope on the page before.
        let mut other = next.clone();
        other[0].2 = Scope::Vietnamese;
        assert_eq!(d.put(&other, "tysm", "Thanks").1, Macro("tysm".into(), "Thanks".into(), Scope::Vietnamese));
        d.follow(&other, "tysm", "Thank you");
        assert_eq!(d.scope, Scope::Vietnamese);
        // A new entry is one only once something is typed.
        let new = Draft { scope: Scope::English, ..Draft::default() };
        assert!(!new.changed("", ""));
        assert_eq!(new.put(&t, "omw", "On my way").0[2].2, Scope::English);
    }
}
