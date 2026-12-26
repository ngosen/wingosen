//! Typing out in a legacy charset (TCVN3, VNI Windows) for documents set in
//! old fonts. Its own process: the settings are global, so the tests take
//! turns.

use std::sync::{Mutex, PoisonError};

use wingosen_typing::{TypingSettings, Word, set_settings, trailing_word};

static TURN: Mutex<()> = Mutex::new(());
/// Chat abbreviations are on or off for the whole process too.
static CHAT: Mutex<()> = Mutex::new(());

/// Types `keys` as the in-place route does, with `charset` set.
fn typed(charset: &str, keys: &str) -> String {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings { output_charset: charset.to_string(), ..TypingSettings::default() });
    let mut w = Word::new();
    let mut doc = String::new();
    type_into(&mut w, &mut doc, keys);
    set_settings(TypingSettings::default());
    doc
}

/// Types `keys` with the word `w` at the end of `doc`, in place.
fn type_into(w: &mut Word, doc: &mut String, keys: &str) {
    for ch in keys.chars() {
        let before = trailing_word(doc).unwrap_or("").to_string();
        let end = w.is_word_end(ch);
        w.set_gives_back(end);
        let rewrite = if end { w.end_changes(ch) } else { w.would_change(ch) };
        if rewrite {
            let new = w.type_key(ch, &before).to_string();
            doc.truncate(doc.len() - before.len());
            doc.push_str(&new);
        } else {
            doc.push(ch);
        }
        w.sync(trailing_word(doc).unwrap_or(""));
    }
}

/// Types `keys` as a composition route does (Word, Chromium): each word is
/// composed, a word end commits what `end_word` leaves.
fn composed(charset: &str, keys: &str) -> String {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings { output_charset: charset.to_string(), ..TypingSettings::default() });
    let mut w = Word::new();
    let mut doc = String::new();
    for ch in keys.chars() {
        let shown = w.shown().to_string();
        let kept: String = doc.chars().take(doc.chars().count() - shown.chars().count()).collect();
        if ch == ' ' || ch.is_ascii_punctuation() {
            let ended = w.end_word(ch);
            doc = format!("{kept}{ended}");
            w.reset_word();
        } else {
            let new = w.type_key(ch, &shown).to_string();
            doc = format!("{kept}{new}");
        }
    }
    set_settings(TypingSettings::default());
    doc
}

// Expected strings are what UniKey 4.6 types for the same keys on Windows.

#[test]
fn tcvn3_words() {
    assert_eq!(typed("TCVN3 (ABC)", "ddoongf "), "\u{ae}\u{e5}ng ");
    assert_eq!(typed("TCVN3 (ABC)", "trais "), "tr\u{b8}i ");
    assert_eq!(typed("TCVN3 (ABC)", "nuwowcs "), "n\u{ad}\u{ed}c ");
    assert_eq!(typed("TCVN3 (ABC)", "ddoongf trais nuwowcs "), "\u{ae}\u{e5}ng tr\u{b8}i n\u{ad}\u{ed}c ");
}

#[test]
fn vni_words() {
    assert_eq!(typed("VNI Windows", "ddoongf "), "\u{f1}o\u{e0}ng ");
    assert_eq!(typed("VNI Windows", "trais "), "tra\u{f9}i ");
    assert_eq!(typed("VNI Windows", "nuwowcs "), "n\u{f6}\u{f4}\u{f9}c ");
    assert_eq!(typed("VNI Windows", "ddoongf trais nuwowcs "), "\u{f1}o\u{e0}ng tra\u{f9}i n\u{f6}\u{f4}\u{f9}c ");
}

#[test]
fn unicode_unchanged() {
    assert_eq!(typed("Unicode", "ddoongf trais nuwowcs "), "đồng trái nước ");
}

#[test]
fn capitals() {
    assert_eq!(typed("TCVN3 (ABC)", "DDOONGF "), "\u{a7}\u{e5}NG ");
    assert_eq!(typed("VNI Windows", "DDOONGF "), "\u{d1}O\u{c0}NG ");
}

#[test]
fn composed_words() {
    assert_eq!(composed("TCVN3 (ABC)", "ddoongf trais nuwowcs "), "\u{ae}\u{e5}ng tr\u{b8}i n\u{ad}\u{ed}c ");
    assert_eq!(composed("VNI Windows", "ddoongf trais nuwowcs "), "\u{f1}o\u{e0}ng tra\u{f9}i n\u{f6}\u{f4}\u{f9}c ");
}

#[test]
fn legacy_charsets_make_no_edit_backspace_cannot_undo() {
    // The core takes nothing back in a legacy charset: a chat abbreviation
    // expanded at Space would stay, so it is not expanded.
    let _chat = CHAT.lock().unwrap_or_else(PoisonError::into_inner);
    wingosen_typing::set_chat_shorthand(true, None);
    let legacy = typed("TCVN3 (ABC)", "ko ");
    let unicode = typed("Unicode", "ko ");
    wingosen_typing::set_chat_shorthand(false, None);
    assert_eq!(unicode, "không ", "the abbreviation expands in Unicode");
    assert_eq!(legacy, "ko ");
}

#[test]
fn sentences_are_not_followed_in_legacy_charsets() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings { output_charset: "VNI Windows".to_string(), ..TypingSettings::default() });
    let dir = std::env::temp_dir().join(format!("wingosen-charset-guess-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = wingosen_typing::Store::open_shared(std::sync::Arc::new(include_bytes!("data/tiny.timsen").to_vec()), &[], dir.join("learned")).unwrap();
    let mut w = Word::new();
    w.set_guess(Some(&store));
    w.type_key('a', "");
    let follows = w.follows_sentence();
    set_settings(TypingSettings::default());
    assert!(!follows);
}

#[test]
fn a_word_keeps_its_charsets_letters_until_it_reloads() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings { output_charset: "TCVN3 (ABC)".to_string(), ..TypingSettings::default() });
    let mut w = Word::new();
    w.type_key('a', "");
    // Another thread switches back; this thread's word still writes TCVN3.
    std::thread::spawn(|| set_settings(TypingSettings::default())).join().unwrap();
    let kept = wingosen_typing::is_word_char('\u{ad}');
    // A word built for Unicode does not count TCVN3's code points.
    let mut u = Word::new();
    u.reset();
    drop(w);
    let mut fresh = Word::new();
    fresh.type_key('a', "");
    let copyright = wingosen_typing::is_word_char('\u{a9}');
    drop(u);
    set_settings(TypingSettings::default());
    assert!(kept, "U+00AD stays a letter for the TCVN3 word");
    assert!(!copyright, "U+00A9 is no letter for a Unicode word");
}

#[test]
fn a_reload_splits_words_as_the_new_charset_does() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings { output_charset: "TCVN3 (ABC)".to_string(), ..TypingSettings::default() });
    let mut w = Word::new();
    w.type_key('a', "");
    set_settings(TypingSettings::default());
    w.reload();
    // Before any key builds the next engine: the caret may be read first.
    let copyright = wingosen_typing::is_word_char('\u{a9}');
    assert!(!copyright);
}

#[test]
fn no_chat_abbreviation_reaches_a_word_switched_to_a_legacy_charset() {
    let _chat = CHAT.lock().unwrap_or_else(PoisonError::into_inner);
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    wingosen_typing::set_chat_shorthand(true, None);
    set_settings(TypingSettings::default());
    let mut w = Word::new();
    let mut doc = String::new();
    type_into(&mut w, &mut doc, "ko ");
    set_settings(TypingSettings { output_charset: "TCVN3 (ABC)".to_string(), ..TypingSettings::default() });
    w.reload();
    let mut switched = String::new();
    type_into(&mut w, &mut switched, "ddky");
    let mut fresh_word = Word::new();
    let mut fresh = String::new();
    type_into(&mut fresh_word, &mut fresh, "ddky");
    wingosen_typing::set_chat_shorthand(false, None);
    set_settings(TypingSettings::default());
    assert_eq!(doc, "không ");
    assert_eq!(switched, fresh);
}
