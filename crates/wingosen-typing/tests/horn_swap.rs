//! w (7 in VNI) on a word in ông or ôc makes it ưng or ưc, tone kept, in the
//! word being typed and in one reached again by Backspace. Its own process:
//! the settings are global.

use wingosen_typing::{TypingSettings, Word, set_settings, trailing_word};

/// Types `keys` into an empty field; `<` is Backspace, left to the app.
fn typed(keys: &str) -> String {
    let mut w = Word::new();
    let mut doc = String::new();
    for ch in keys.chars() {
        let before = trailing_word(&doc).unwrap_or("").to_string();
        if ch == '<' {
            doc.pop();
        } else if if ch == ' ' { w.end_changes(ch) } else { w.would_change(ch) } {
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
fn a_horn_turns_ong_into_ung() {
    set_settings(TypingSettings::default());
    for (keys, text) in [
        ("coongw", "cưng"),
        ("coongjw", "cựng"),
        ("coongjws", "cứng"),
        ("coong <w", "cưng"),
        ("coongj <ws", "cứng"),
        ("coong ban<<<<w", "cưng"),
    ] {
        assert_eq!(typed(keys), text, "{keys}");
    }
    set_settings(TypingSettings { input_method: "VNI".into(), ..TypingSettings::default() });
    for (keys, text) in [("co6ng7", "cưng"), ("co6ng571", "cứng"), ("co6ng <7", "cưng")] {
        assert_eq!(typed(keys), text, "{keys}");
    }
}
