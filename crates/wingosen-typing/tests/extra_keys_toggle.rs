//! DropExtraKeys through the word the service types. Its own process: the typing settings are global.

use wingosen_typing::{TypingSettings, Word, set_settings, trailing_word};

/// Types `keys` where Space may drop keys and Backspace gives the word back.
fn typed(keys: &str) -> String {
    let mut w = Word::new();
    let mut doc = String::new();
    for ch in keys.chars() {
        let before = trailing_word(&doc).unwrap_or("").to_string();
        let end = w.is_word_end(ch);
        w.set_gives_back(end);
        w.set_drop_tail(end);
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

#[test]
fn extra_keys_stay_only_while_the_switch_is_off() {
    // Changed back and forth, as in an app that stays open.
    for on in [true, false, true] {
        set_settings(TypingSettings { drops_extra_keys: on, ..TypingSettings::default() });
        for (keys, dropped, kept) in [
            ("tieengs ", "tiếng ", "tiếng "),
            ("visd ", "ví ", "víd "),
            ("dduowcjd ", "được ", "đượcd "),
            ("coongty ", "công ty ", "côngty "),
            ("google ", "google ", "google "),
            ("rose ", "rose ", "rose "),
            // A sentence's end, whatever the switch says; an address keeps it (tests/command_line.rs).
            ("barre.com ", "bare.com ", "bare.com "),
        ] {
            assert_eq!(typed(keys), if on { dropped } else { kept }, "{keys} on={on}");
        }
    }
}
