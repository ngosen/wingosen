//! Short typing (`khoog` for không, `zi` for đi) through the word the text
//! service types: the field is read before each letter and again after each
//! edit, as its change notice does. What the keys mean is the core's, tested there. Its own
//! process: the typing settings are global, so the tests take turns.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use wingosen_typing::{BracketMode, TypingSettings, Store, Word, set_chat_shorthand, set_dictionary_words, set_macros, set_settings, trailing_word};

static TURN: Mutex<()> = Mutex::new(());

fn turn() -> MutexGuard<'static, ()> {
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_macros(false, false, Vec::new());
    set_chat_shorthand(false, None);
    turn
}

fn both(method: &str) -> TypingSettings {
    TypingSettings { input_method: method.into(), short_finals: true, short_onsets: true, ..TypingSettings::default() }
}

/// Types `keys` after `doc`; `<` is Backspace, offered to the word first, and
/// `|` a tap of the lock key.
fn typed_after(doc: &str, keys: &str) -> String {
    let mut w = Word::new();
    let mut doc = doc.to_string();
    for ch in keys.chars() {
        if ch == '<' {
            if let Some((del, insert)) = w.can_take_back().then(|| w.take_back(&doc)).flatten() {
                let keep: String = doc.chars().take(doc.chars().count() - del).collect();
                doc = keep + &insert;
            } else {
                doc.pop();
            }
        } else if ch == '|' {
            w.sync_text(&doc);
            if let Some((del, insert)) = w.tap_lock() {
                let keep: String = doc.chars().take(doc.chars().count() - del).collect();
                doc = keep + &insert;
            }
        } else {
            w.forget_broken();
            w.sync_text(&doc);
            w.expire_take_back();
            let before = trailing_word(&doc).unwrap_or("").to_string();
            let end = w.is_word_end(ch);
            w.set_gives_back(end);
            if if end { w.end_changes(ch) } else { w.would_change(ch) } {
                let new = w.type_key(ch, &before).to_string();
                doc.truncate(doc.len() - before.len());
                doc.push_str(&new);
            } else {
                doc.push(ch);
            }
        }
        w.sync_text(&doc);
    }
    doc
}

/// As a composition: the word is written whole after each key, Backspace
/// takes its last character.
fn composed(keys: &str) -> String {
    let mut w = Word::new();
    for ch in keys.chars() {
        let mut shown = w.shown().to_string();
        if ch == '<' {
            if !w.can_take_back() || w.take_back(&shown).is_none() {
                shown.pop();
                w.sync(&shown);
            }
        } else {
            w.type_key(ch, &shown);
        }
    }
    w.shown().to_string()
}

fn check(settings: TypingSettings, cases: &[(&str, &str, &str)]) {
    set_settings(settings.clone());
    let wrong: Vec<_> = (cases.iter().map(|&(doc, keys, want)| (doc, keys, want, typed_after(doc, keys))))
        .filter(|(_, _, want, got)| want != got)
        .collect();
    assert!(wrong.is_empty(), "{}: (field, keys, want, got) {wrong:#?}", settings.input_method);
}

#[test]
fn each_switch_types_its_own_part() {
    let _turn = turn();
    let off = TypingSettings::default();
    check(off.clone(), &[("", "khoog ", "khôg "), ("", "zi ", "zi ")]);
    check(TypingSettings { short_finals: true, ..off.clone() }, &[("", "khoog ", "không "), ("", "saks ", "sách "), ("", "zi ", "zi ")]);
    check(TypingSettings { short_onsets: true, ..off }, &[("", "khoog ", "khôg "), ("", "zi ", "đi "), ("", "fair ", "phải ")]);
    check(both("Telex"), &[("", "zuowcj ", "được "), ("", "khoong ", "không "), ("", "zalo facebook ", "zalo facebook ")]);
    check(both("VNI"), &[("", "kho6g ", "không "), ("", "fai3 ", "phải "), ("", "zu7o7c5 ", "được ")]);
    // Other input methods have none of it.
    check(both("VIQR"), &[("", "ah ", "ah ")]);
}

#[test]
fn a_short_word_goes_on_after_backspace() {
    let _turn = turn();
    check(
        both("Telex"),
        &[
            ("", "khoog<", "khôn"),
            ("", "khoog<g ", "không "),
            ("", "khoog<<i ", "khôi "),
            ("", "fair<", "phả"),
            ("", "fair<i ", "phải "),
        ],
    );
    check(both("VNI"), &[("", "kho6g<g ", "không "), ("", "fai3<i ", "phải ")]);
}

#[test]
fn backspace_brings_back_the_short_word_a_stray_key_broke() {
    let _turn = turn();
    check(
        both("Telex"),
        &[
            ("", "fairb", "fairb"),
            ("", "fairb<", "phải"),
            ("xin ", "Fairb< ", "xin Phải "),
            ("", "zuowcjb< ", "được "),
            ("", "jowfb< ", "giờ "),
            ("", "caskg< ", "cách "),
            // The word goes on as before the stray key.
            ("", "fairb<<", "phả"),
            ("", "fairb<<i ", "phải "),
            ("", "casv<kg< ", "cách "),
            ("", "fairb<b", "fairb"),
            ("", "fairn<ness", "fairness"),
            // The second key was no short word's: the app deletes.
            ("", "fairbb<", "fairb"),
            // Nothing to bring back.
            ("", "zalo<", "zal"),
            ("", "phair<", "phả"),
            // Typed in full, the word kept its marks past the stray key.
            ("", "phairb<", "phải"),
        ],
    );
    check(both("VNI"), &[("", "fai39< ", "phải "), ("", "ca1b<kg< ", "cách ")]);
    // Off, Backspace is the app's as before.
    check(TypingSettings::default(), &[("", "fairb<", "fair"), ("", "phairb<", "phải")]);
}

#[test]
fn backspace_after_keys_that_undo_a_mark_is_the_apps_as_before() {
    let _turn = turn();
    let rows = [
        ("Telex", &["aass<", "ass<", "ooo<", "ddd<", "caass<", "vieetjj<", "dduowcjj<", "tieengss<", "phairr<"][..]),
        ("VNI", &["a611<", "a11<", "o66<", "ca611<", "vie65t5<", "phai33<"]),
    ];
    for (method, words) in rows {
        for keys in words {
            set_settings(TypingSettings { input_method: method.into(), ..TypingSettings::default() });
            let off = (typed_after("", keys), composed(keys));
            set_settings(both(method));
            assert_eq!((typed_after("", keys), composed(keys)), off, "{method} {keys}");
        }
    }
}

/// `keys` then a stray b, with `between` run just before the b.
fn broken_word(keys: &str, between: impl FnOnce()) -> (Word, String) {
    let mut w = Word::new();
    let mut doc = String::new();
    for ch in keys.chars() {
        doc = w.type_key(ch, &doc).to_string();
    }
    between();
    doc = w.type_key('b', &doc).to_string();
    (w, doc)
}

#[test]
fn a_reset_forgets_the_word_a_stray_key_broke() {
    let _turn = turn();
    set_settings(both("Telex"));
    let (mut w, doc) = broken_word("fair", || {});
    assert_eq!((doc.as_str(), w.can_take_back()), ("fairb", true));
    assert!(!w.can_take_back_space(), "a letter broke it, not a Space");
    w.reset();
    assert!(!w.can_take_back());
    w.sync_text("xin");
    assert_eq!(w.shown(), "xin");
}

#[test]
fn other_text_before_the_word_forgets_the_one_broken() {
    let _turn = turn();
    set_settings(both("Telex"));
    let (mut w, doc) = broken_word("fair", || {});
    w.sync_text(&doc);
    assert!(w.can_take_back());
    w.sync_text(&format!("x{doc}"));
    assert!(!w.can_take_back());
}

#[test]
fn backspace_brings_back_a_short_word_after_a_bracket() {
    let _turn = turn();
    check(TypingSettings { brackets: BracketMode::NonStart, ..both("Telex") }, &[("", "x[[fairb<", "x[phải")]);
    // The word and the bracket before it are one composition.
    assert_eq!(composed("x[[fairb<"), "x[phải");
}

#[test]
fn a_bracket_typed_twice_keeps_the_marks_after_it_with_a_store() {
    let _turn = turn();
    set_settings(TypingSettings { brackets: BracketMode::NonStart, ..both("Telex") });
    let dir = std::env::temp_dir().join(format!("wingosen-bracket-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let store = Store::open_shared(Arc::new(include_bytes!("data/tiny.timsen").to_vec()), &[], dir.join("learned")).unwrap();
    let mut w = Word::new();
    w.set_guess(Some(&store));
    let mut doc = String::new();
    for ch in "x[[fair".chars() {
        doc = w.type_key(ch, &doc).to_string();
    }
    assert_eq!(doc, "x[phải");
}

#[test]
fn a_dictionary_change_inside_a_word_still_brings_it_back() {
    let _turn = turn();
    set_settings(both("Telex"));
    set_dictionary_words(&[]);
    let (mut w, doc) = broken_word("fair", || set_dictionary_words(&["fair".to_string()]));
    let back = w.take_back(&doc);
    set_dictionary_words(&[]);
    assert_eq!((doc.as_str(), back.is_some(), w.shown()), ("fairb", true, "phải"));
}

#[test]
fn a_word_read_from_the_field_takes_a_short_final() {
    let _turn = turn();
    check(both("Telex"), &[("khô", "g ", "không "), ("xin a", "h ", "xin anh "), ("sá", "k ", "sách ")]);
    check(both("VNI"), &[("khô", "g ", "không ")]);
}

#[test]
fn the_lock_key_swaps_a_short_word_and_its_keys() {
    let _turn = turn();
    // The first tap keeps the word as shown, the next ones swap it.
    check(both("Telex"), &[("", "khoog|", "không"), ("", "khoog| ", "không "), ("", "khoog||", "khoog"), ("", "khoog|||", "không")]);
}

#[test]
fn a_composition_types_the_same() {
    let _turn = turn();
    for (method, cases) in [
        ("Telex", &[("khoog", "không"), ("zuowcj", "được"), ("khoog<", "khôn"), ("khoog<g", "không"), ("fairb<", "phải"), ("fairb<<", "phả")][..]),
        ("VNI", &[("kho6g", "không"), ("fai3", "phải"), ("kho6g<", "khôn"), ("kho6g<g", "không")]),
    ] {
        set_settings(both(method));
        for &(keys, want) in cases {
            assert_eq!(composed(keys), want, "{method} {keys}");
        }
    }
}

#[test]
fn macros_and_chat_abbreviations_come_before_short_typing() {
    let _turn = turn();
    set_macros(true, false, vec!["ah\tanh Hai".into(), "zz\tdừng".into()]);
    check(both("Telex"), &[("", "ah ", "anh Hai "), ("", "zz ", "dừng "), ("", "khoog ", "không ")]);
    set_macros(false, false, Vec::new());
    set_chat_shorthand(true, None);
    check(both("Telex"), &[("", "ko ", "không "), ("", "dc ", "được "), ("", "khoog ", "không ")]);
}

#[test]
fn a_legacy_charset_types_a_short_word_as_the_full_one() {
    let _turn = turn();
    for charset in ["TCVN3 (ABC)", "VNI Windows"] {
        set_settings(TypingSettings { output_charset: charset.into(), ..both("Telex") });
        for (short, full) in [("khoog ", "khoong "), ("zuowcj ", "dduowcj "), ("saks ", "sachs ")] {
            assert_eq!(typed_after("", short), typed_after("", full), "{charset} {short}");
        }
    }
}
