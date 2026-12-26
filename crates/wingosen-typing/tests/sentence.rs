//! With neither Đoán dấu nor typo fixing on, there is no word store, and the
//! engine still has to follow the sentence: a word right after an English one
//! stays as typed. Typed the way the in-place route does, the text read
//! before and after each key. Its own process: the settings and macros are
//! global, so the tests take turns.

use std::sync::{Mutex, MutexGuard, PoisonError};

use wingosen_typing::{TypingSettings, Word, set_macros, set_settings, trailing_word};

static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_macros(false, false, vec![]);
    turn
}

/// Types `keys` after `doc`; `<` is Backspace, offered to the word first.
fn type_in(w: &mut Word, doc: &mut String, keys: &str) {
    for ch in keys.chars() {
        w.sync_text(doc);
        if ch == '<' {
            if let Some((del, insert)) = w.can_take_back().then(|| w.take_back(doc)).flatten() {
                let keep: String = doc.chars().take(doc.chars().count() - del).collect();
                *doc = keep + &insert;
            } else {
                doc.pop();
            }
            w.sync_text(doc);
            continue;
        }
        w.expire_take_back();
        let before = trailing_word(doc).unwrap_or("").to_string();
        let end = w.is_word_end(ch);
        w.set_drop_tail(end);
        w.set_gives_back(end);
        if if end { w.end_changes(ch) && !before.is_empty() } else { w.would_change(ch) } {
            let new = w.type_key(ch, &before).to_string();
            doc.truncate(doc.len() - before.len());
            doc.push_str(&new);
        } else {
            doc.push(ch);
        }
        w.sync_text(doc);
    }
}

fn typed(keys: &str) -> String {
    let mut doc = String::new();
    type_in(&mut Word::new(), &mut doc, keys);
    doc
}

#[test]
fn a_word_after_an_english_one_stays_as_typed() {
    let _turn = turn();
    for (keys, text) in [
        ("I think this ", "I think this "),
        ("check has ", "check has "),
        // The Space before rewrote its word.
        ("issue this ", "issue this "),
        // Not after a Vietnamese word, nor on its own.
        ("tooi this ", "tôi thí "),
        ("this ", "thí "),
        // A sentence of Vietnamese is left as it was.
        ("hoom nay trowif ddepj ", "hôm nay trời đẹp "),
    ] {
        assert_eq!(typed(keys), text, "{keys}");
    }
}

#[test]
fn another_place_in_the_text_is_another_sentence() {
    let _turn = turn();
    let mut w = Word::new();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "I think ");
    // A click into other text, or a new field.
    let mut doc = "tôi ".to_string();
    type_in(&mut w, &mut doc, "this ");
    assert_eq!(doc, "tôi thí ");
    w.moved();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "I think ");
    w.moved();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "this ");
    assert_eq!(doc, "thí ");
}

#[test]
fn macros_still_expand_along_a_sentence() {
    let _turn = turn();
    set_macros(true, true, vec!["vn\tViệt Nam".into(), "hn\tHà Nội".into()]);
    let got = typed("vn hn think vn. hn ");
    set_macros(false, false, vec![]);
    assert_eq!(got, "Việt Nam Hà Nội think Việt Nam. Hà Nội ");
}

#[test]
fn a_chat_abbreviation_taken_back_stays_as_typed() {
    let _turn = turn();
    wingosen_typing::set_chat_shorthand(true, None);
    let got = [typed("ko "), typed("ko < "), typed("anh ko bieets ko ")];
    wingosen_typing::set_chat_shorthand(false, None);
    assert_eq!(got, ["không ", "ko ", "anh không biết không "]);
}

#[test]
fn a_name_and_a_mix_up_inside_a_sentence() {
    let _turn = turn();
    let mut w = Word::new();
    w.set_fix_misspellings(true);
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "cho toi choor ");
    assert_eq!(doc, "cho toi chỗ ");
    type_in(&mut w, &mut doc, "nay Choor ");
    assert_eq!(doc, "cho toi chỗ nay Chổ ");
}

#[test]
fn new_dictionary_words_reach_a_sentence_in_progress() {
    let _turn = turn();
    // Published before `later` is typed; the sentence goes on.
    for (first, later, text) in [
        ("tooi", ". rose ", "tôi. roé "),
        ("tooi ", "rose ", "tôi roé "),
        ("I think ", "this ", "I think this "),
        ("I think", " this ", "I think this "),
        // A comma ends the run of English words, new list or not.
        ("I think, ", "this ", "I think, thí "),
        ("tooi ", "this ", "tôi thí "),
    ] {
        wingosen_typing::set_dictionary_words(&[]);
        let mut w = Word::new();
        let mut doc = String::new();
        type_in(&mut w, &mut doc, first);
        std::thread::spawn(|| wingosen_typing::set_dictionary_words(&["roé".to_string()])).join().unwrap();
        type_in(&mut w, &mut doc, later);
        assert_eq!(doc, text, "{first:?} then {later:?}");
    }
    wingosen_typing::set_dictionary_words(&[]);
}

#[test]
fn a_field_erased_to_nothing_begins_again() {
    let _turn = turn();
    let mut w = Word::new();
    w.set_fix_misspellings(true);
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "a <<Choor ");
    assert_eq!(doc, "Chỗ ");
}

#[test]
fn a_space_chromium_shows_as_a_no_break_space_is_one() {
    let _turn = turn();
    let mut w = Word::new();
    let mut doc = String::new();
    for word in ["I ", "think ", "this "] {
        type_in(&mut w, &mut doc, word);
        for _ in 0..2 {
            w.sync_text(&doc.replacen(' ', "\u{a0}", 3).replace("\u{a0}t", " t"));
        }
    }
    assert_eq!(doc, "I think this ");
}

#[test]
fn a_word_taken_back_after_a_no_break_space_keeps_its_keys() {
    let _turn = turn();
    for space in [' ', '\u{a0}'] {
        let mut w = Word::new();
        let mut doc = format!("xin{space}");
        type_in(&mut w, &mut doc, "dduowjcd <<f");
        assert_eq!(doc, format!("xin{space}dduowjcf"));
    }
}

#[test]
fn a_macro_text_with_a_no_break_space_keeps_the_sentence() {
    let _turn = turn();
    set_macros(true, false, vec!["xx\ta\u{a0}think".into()]);
    let mut w = Word::new();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "xx ");
    w.sync_text(&doc);
    assert_eq!(w.lead_note(), "");
    set_macros(false, false, vec![]);
}
