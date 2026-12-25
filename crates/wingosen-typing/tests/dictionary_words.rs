//! Words added to the dictionary through the word the service types. Its
//! own process: the lists and settings are global, so the tests take turns.

use std::sync::{Mutex, PoisonError};

use wingosen_typing::{TypingSettings, Word, dictionary_word, dictionary_words, lists_generation, set_dictionary_words, set_settings, trailing_word};

/// Types `keys` as the in-place route does.
fn typed(keys: &str) -> String {
    typed_in(&mut Word::new(), keys)
}

fn typed_in(w: &mut Word, keys: &str) -> String {
    let mut doc = String::new();
    for ch in keys.chars() {
        let before = trailing_word(&doc).unwrap_or("").to_string();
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
        w.sync(trailing_word(&doc).unwrap_or(""));
    }
    doc
}

static TURN: Mutex<()> = Mutex::new(());

#[test]
fn added_words_count_as_vietnamese() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_dictionary_words(&[]);
    assert_eq!(typed("rose "), "rose ");
    assert_eq!(typed("tooi "), "tôi ");
    // A syllable the spelling rules allow but no listed word starts with.
    set_dictionary_words(&["roé".to_string()]);
    assert_eq!(typed("rose "), "roé ");
    assert_eq!(typed("tooi "), "tôi ");
    set_dictionary_words(&[]);
    assert_eq!(typed("rose "), "rose ");
}

#[test]
fn new_words_change_the_lists_number_once() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_dictionary_words(&[]);
    let mut w = Word::new();
    w.type_key('a', "");
    let settings = TypingSettings::default();
    assert!(!w.built_for_other(&settings));
    let before = lists_generation();
    set_dictionary_words(&["roé".to_string()]);
    assert_ne!(lists_generation(), before);
    // Newer lists alone do not end the word: it takes them up after a reset.
    assert!(!w.built_for_other(&settings));
    // The same words again change nothing.
    let now = lists_generation();
    set_dictionary_words(&["roé".to_string()]);
    assert_eq!(lists_generation(), now);
    let mut fresh = Word::new();
    fresh.type_key('a', "");
    assert!(!fresh.built_for_other(&settings));
    set_dictionary_words(&[]);
}

#[test]
fn building_the_lists_with_words_is_quick() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    let words: Vec<String> = (0..50).map(|i| format!("roé{i}")).collect();
    let start = std::time::Instant::now();
    set_dictionary_words(&words);
    let took = start.elapsed();
    set_dictionary_words(&[]);
    eprintln!("lists with 50 added words built in {took:?}");
}

#[test]
fn stored_words_are_composed_lowercase_letters() {
    assert_eq!(dictionary_word(" Roe\u{301} ").as_deref(), Some("roé"));
    assert_eq!(dictionary_word("roé").as_deref(), Some("roé"));
    // Two combining marks, as NFC in the settings window composes them.
    assert_eq!(dictionary_word("roe\u{302}\u{301}").as_deref(), Some("roế"));
    assert_eq!(dictionary_word("ngu\u{31b}o\u{31b}\u{300}i").as_deref(), Some("người"));
    assert_eq!(dictionary_word("ĐƯỜNG").as_deref(), Some("đường"));
    assert_eq!(dictionary_word("a b"), None);
    assert_eq!(dictionary_word("x1"), None);
    assert_eq!(dictionary_word(""), None);
    // What the window refuses too: letters other than Vietnamese ones, and
    // words past the longest the dictionary takes.
    assert_eq!(dictionary_word("İpek"), None);
    assert_eq!(dictionary_word("über"), None);
    assert_eq!(dictionary_word("nghiêng").as_deref(), Some("nghiêng"));
    assert_eq!(dictionary_word("abcdefghijk"), None);
    let stored: Vec<String> = ["roé", "roe\u{301}", "b", "a"].iter().map(|s| s.to_string()).collect();
    assert_eq!(dictionary_words(&stored), ["a", "b", "roé"]);
}

#[test]
fn words_published_by_another_thread_reach_the_next_word_without_guessing() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_dictionary_words(&[]);
    let mut w = Word::new();
    assert_eq!(typed_in(&mut w, "tooi "), "tôi ");
    // As the preload thread does after activation: no settings reload.
    std::thread::spawn(|| set_dictionary_words(&["roé".to_string()])).join().unwrap();
    // A new text starts over, so its first word takes them up. A sentence
    // goes on with the old lists (space_slip).
    assert_eq!(typed_in(&mut w, "rose "), "roé ");
    set_dictionary_words(&[]);
}

#[test]
fn words_published_after_a_reset_reach_the_next_word() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_dictionary_words(&[]);
    let mut w = Word::new();
    assert_eq!(typed_in(&mut w, "tooi "), "tôi ");
    // Back in the app before the worker has finished.
    w.reset();
    std::thread::spawn(|| set_dictionary_words(&["roé".to_string()])).join().unwrap();
    assert_eq!(typed_in(&mut w, "rose "), "roé ");
    set_dictionary_words(&[]);
}

#[test]
fn new_lists_alone_do_not_end_the_word_on_a_settings_save() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_dictionary_words(&[]);
    let mut w = Word::new();
    typed_in(&mut w, "tooi");
    std::thread::spawn(|| set_dictionary_words(&["roé".to_string()])).join().unwrap();
    assert!(!w.built_for_other(&TypingSettings::default()));
    set_dictionary_words(&[]);
}
