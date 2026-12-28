//! Macros while typing English: the keys go to the field as typed.

use wingosen_typing::{
    RunKey, SymbolRun, english_key_starts, english_macros_on, english_text, set_english_macros, set_macros, symbol_candidates,
};

/// The text of the macro the last of `keys` ends, with what it replaces.
fn ended(keys: &str) -> Option<(String, String)> {
    let mut run = SymbolRun::default();
    run.set_plain(true);
    let mut out = None;
    for c in keys.chars() {
        let key = match c {
            ' ' => RunKey::Space,
            '\n' => RunKey::Enter,
            '<' => RunKey::Back,
            c => RunKey::Typed(c),
        };
        let by_mark = if let RunKey::Typed(c) = key { run.ended_by(c) } else { None };
        out = by_mark.or(run.key(key, true));
    }
    let run = out?;
    symbol_candidates(&run).find_map(|k| Some((k.to_string(), english_text(k)?)))
}

fn text(keys: &str) -> Option<String> {
    ended(keys).map(|e| e.1)
}

#[test]
fn a_macro_expands_by_the_keys_typed_in_english() {
    // Those for Vietnamese are another table.
    set_macros(true, true, vec!["vn\tViệt Nam".into()]);
    assert!(!english_macros_on() && text("vn ").is_none());
    let table = [("tysm", "Thank you so much"), ("as", "a s"), ("h2o", "nước"), ("sig", "a\nb"), ("don", "đơn")];
    set_english_macros(true, table.map(|(k, t)| (k.into(), t.into())).to_vec());
    assert!(english_macros_on());
    assert_eq!(text("vn "), None);

    // Keys Telex would read as a tone or a mark.
    assert_eq!(text("tysm ").as_deref(), Some("Thank you so much"));
    assert_eq!(text("tysm\n").as_deref(), Some("Thank you so much"));
    assert_eq!(text("ok as,").as_deref(), Some("a s"));
    assert_eq!(text("h2o ").as_deref(), Some("nước"));
    assert_eq!(text("sig ").as_deref(), Some("a\nb"));
    assert_eq!(text("TYSM ").as_deref(), Some("THANK YOU SO MUCH"));
    // One key a Backspace.
    assert_eq!(text("tysnn<<m ").as_deref(), Some("Thank you so much"));
    assert_eq!(ended("(tysm "), Some(("tysm".into(), "Thank you so much".into())));

    // Inside a word, an address or a path.
    for keys in ["xtysm ", "tysmx ", "don'", "tysm@", "tysm-", "/tysm ", "a.tysm ", "tysm", "éas "] {
        assert_eq!(text(keys), None, "{keys}");
    }
    assert!(english_key_starts("H2") && !english_key_starts("vn"));

    set_english_macros(true, vec![]);
    assert!(!english_macros_on() && text("tysm ").is_none());
}
