//! Words that start with `/` through the word the service types. The option
//! and the typing settings are global, so the tests take turns.

use std::sync::{Mutex, PoisonError};

use wingosen_typing::{SlashRun, TypingSettings, Word, retyped, set_raw_after_slash, set_settings, trailing_word};

static TURN: Mutex<()> = Mutex::new(());

/// Types `keys` into an empty field as the in-place route does, the host
/// telling the word before each key whether it starts with `/`.
fn typed(keys: &str) -> String {
    let mut w = Word::new();
    let mut doc = String::new();
    let mut run = SlashRun::default();
    run.read("", true);
    for ch in keys.chars() {
        w.set_raw(run.raw());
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
        run.key(ch);
        w.sync(trailing_word(&doc).unwrap_or(""));
    }
    doc
}

#[test]
fn a_word_that_starts_with_a_slash_is_typed_as_it_is() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_raw_after_slash(true);
    for (keys, want) in [
        ("/dd ", "/dd "),
        ("./dd ", "./dd "),
        ("(/vieetj) ", "(/vieetj) "),
        ("/usr/share/dd ", "/usr/share/dd "),
        ("a /dd ", "a /dd "),
        ("/cost dd ", "/cost đ "),
        // A slash inside a word is Vietnamese text.
        ("vaf/hoawcj ", "và/hoặc "),
        ("x/dd ", "x/đ "),
        // English stays English at the end of a slash word too.
        ("/issue ", "/issue "),
    ] {
        assert_eq!(typed(keys), want, "{keys:?}");
    }
    set_raw_after_slash(false);
    assert_eq!(typed("/dd "), "/đ ");
    set_raw_after_slash(true);
}

#[test]
fn cuu_chu_leaves_a_slash_word_as_typed() {
    let _turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_raw_after_slash(true);
    assert_eq!(retyped("ddi ddaau"), Some("đi đâu".into()));
    // The command is not Vietnamese: nothing to retype.
    assert_eq!(retyped("/ddi ddaau"), None);
    set_raw_after_slash(false);
    assert_eq!(retyped("/ddi ddaau"), Some("/đi đâu".into()));
    set_raw_after_slash(true);
}
