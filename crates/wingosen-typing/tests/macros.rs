//! The user's macros, typed the way the text service types: `sync` with the
//! field, `would_change` or `end_changes`, then `type_key`. The macros are
//! process-wide, so the tests here take turns.

use std::sync::Mutex;

use wingosen_typing::{TypingSettings, Word, set_macros, set_settings, trailing_word};

static TURN: Mutex<()> = Mutex::new(());

fn table() -> Vec<String> {
    ["vn\tViệt Nam", "hn\tHà Nội", "ngay\t$DATE", "k\tkhông", "đc\tđược"].iter().map(|s| s.to_string()).collect()
}

/// Types `keys` into an empty field; `|` is a tap of the lock key, `\n` is
/// Enter: the word is rewritten first, then the app types the line break.
fn type_keys(w: &mut Word, keys: &str) -> String {
    let mut doc = String::new();
    for ch in keys.chars() {
        if ch == '|' {
            w.lock();
            continue;
        }
        if ch == '\n' {
            let before = trailing_word(&doc).unwrap_or("").to_string();
            if w.line_end_changes() {
                let new = w.type_line_end(&before).to_string();
                doc.truncate(doc.len() - before.len());
                doc.push_str(&new);
            }
            doc.push('\n');
            w.sync(trailing_word(&doc).unwrap_or(""));
            continue;
        }
        let before = trailing_word(&doc).unwrap_or("").to_string();
        let rewrite = if ch == ' ' || ch.is_ascii_punctuation() { w.end_changes(ch) } else { w.would_change(ch) };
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

fn typed(keys: &str) -> String {
    type_keys(&mut Word::new(), keys)
}

#[test]
fn an_abbreviation_takes_the_case_it_was_typed_in() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    assert_eq!(typed("vn "), "Việt Nam ");
    assert_eq!(typed("Vn "), "Việt Nam ");
    assert_eq!(typed("VN "), "VIỆT NAM ");
    assert_eq!(typed("vn."), "Việt Nam.");
    // A lower-case abbreviation keeps the text as written; a capital first
    // letter or all capitals set its case, as on Linux.
    assert_eq!(typed("hn "), "Hà Nội ");
    assert_eq!(typed("Hn "), "Hà Nội ");
    // Other words still type as usual.
    assert_eq!(typed("vieetj "), "việt ");
    // A key with Vietnamese letters matches the word as shown.
    assert_eq!(typed("ddc "), "được ");
}

#[test]
fn without_capitalizing_the_text_stays_as_written() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, false, table());
    assert_eq!(typed("vn "), "Việt Nam ");
    assert_eq!(typed("HN "), "Hà Nội ");
}

#[test]
fn macros_turned_off_or_left_out_do_nothing() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(false, true, table());
    assert_eq!(typed("vn "), "vn ");
    set_macros(true, true, Vec::new());
    assert_eq!(typed("vn "), "vn ");
}

#[test]
fn a_change_reaches_a_word_already_made_and_one_reloaded() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, Vec::new());
    let mut w = Word::new();
    assert_eq!(type_keys(&mut w, "vn "), "vn ");
    // Saved from the window: the next word expands without a reload.
    set_macros(true, true, table());
    assert_eq!(type_keys(&mut w, "vn "), "Việt Nam ");
    w.reload();
    assert_eq!(type_keys(&mut w, "vn "), "Việt Nam ");
    set_macros(true, true, vec!["vn\tViệt Nam".to_string()]);
    assert_eq!(type_keys(&mut w, "Vn "), "Việt Nam ");
    assert_eq!(type_keys(&mut w, "hn "), "hn ");
}

#[test]
fn enter_expands_a_macro_before_the_line_break() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    assert_eq!(typed("vn\n"), "Việt Nam\n");
    assert_eq!(typed("Vn\n"), "Việt Nam\n");
    assert_eq!(typed("xin vn\nhn "), "xin Việt Nam\nHà Nội ");
    // An English word comes back as at Space.
    assert_eq!(typed("issue\n"), "issue\n");
    // Other words, a locked one, and a word rebuilt from the field stay.
    assert_eq!(typed("vieetj\n"), "việt\n");
    assert_eq!(typed("a|vn\n"), "avn\n");
    let mut w = Word::new();
    w.sync("vn");
    assert!(!w.line_end_changes());
    assert_eq!(w.type_line_end("vn"), "vn");
    // Turned off, nothing expands.
    set_macros(false, true, table());
    assert_eq!(typed("vn\n"), "vn\n");
}

#[test]
fn only_a_whole_typed_word_expands() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    // After a lock the field shows "avn", not the abbreviation.
    assert_eq!(typed("a|vn "), "avn ");
    // A word rebuilt from the field's text (pasted, or come back to) stays.
    let mut w = Word::new();
    w.sync("vn");
    assert!(!w.end_changes(' '));
    // The lock does not leave macros off for the next word.
    let mut w = Word::new();
    assert_eq!(type_keys(&mut w, "a|vn "), "avn ");
    assert_eq!(type_keys(&mut w, "vn "), "Việt Nam ");
}

#[test]
fn a_word_composed_after_a_locked_one_stays() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    // Composition hosts end the composition at the lock and start a new
    // word after it; the field shows "avn".
    let mut w = Word::new();
    w.set_joined(true);
    assert_eq!(type_keys(&mut w, "vn "), "vn ");
    // A new word after the boundary is gone expands again.
    w.set_joined(false);
    assert_eq!(type_keys(&mut w, "vn "), "Việt Nam ");
}

#[test]
fn a_word_after_a_start_the_engine_committed_at_a_mark_expands() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    // With the Microsoft layout "fileư" is no word: the engine commits
    // "file[" and goes on with "vn", a word of its own after the bracket.
    set_settings(TypingSettings { input_method: "Microsoft layout".into(), ..TypingSettings::default() });
    let mut w = Word::new();
    for ch in "file[vn".chars() {
        let shown = w.shown().to_owned();
        w.type_key(ch, &shown);
    }
    let ended = w.end_word(' ');
    set_settings(TypingSettings::default());
    assert_eq!(ended, "file[Việt Nam ");
}

#[test]
fn a_letter_the_engine_typed_is_not_taken_for_the_apps() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, ["d\tdòng".to_string()].to_vec());
    // "dd" is "đ": the second d goes through the engine. Space, then
    // Backspace takes it back to "đ"... and a plain "d" a later read shows
    // was not typed by the user.
    let mut w = Word::new();
    assert!(!w.would_change('d'));
    w.sync("d");
    assert!(w.would_change('d'));
    assert_eq!(w.type_key('d', "d"), "đ");
    w.sync("");
    w.sync("d");
    assert!(!w.end_changes(' '));
}

#[test]
fn a_word_after_a_decomposed_letter_stays() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    // "á" written as "a" and U+0301: "vn" after it is the end of "ávn".
    for (field, expands) in [("a\u{301}", false), ("a ", true)] {
        let mut w = Word::new();
        w.sync_text(field);
        assert!(!w.would_change('v'));
        w.sync_text(&format!("{field}v"));
        assert!(!w.would_change('n'));
        w.sync_text(&format!("{field}vn"));
        assert_eq!(w.end_changes(' '), expands, "{field:?}");
    }
}

#[test]
fn a_letter_the_app_turned_away_vouches_for_nothing() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    // The field holds "k " and refuses more (at its length limit): "k" is
    // asked about but never shown. Backspace then shows the old "k".
    let mut w = Word::new();
    w.sync("");
    assert!(!w.would_change('k'));
    w.sync("");
    w.sync("k");
    assert!(!w.end_changes(' '));
}

#[test]
fn a_one_letter_word_already_in_the_field_stays() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    // Typed, it expands.
    assert_eq!(typed("k "), "không ");
    // The caret lands after a "k" that was there: no key made it.
    let mut w = Word::new();
    w.moved();
    w.sync("k");
    assert!(!w.end_changes(' '));
    // Nor when a key is typed after it.
    let mut w = Word::new();
    w.moved();
    w.sync("v");
    assert!(!w.would_change('n'));
    w.sync("vn");
    assert!(!w.end_changes(' '));
    // An English word typed after a click still comes back ("isue" is
    // "issue"): only macros wait for a typed key.
    let mut w = Word::new();
    w.moved();
    assert_eq!(type_keys(&mut w, "issue "), "issue ");
}

#[test]
fn date_becomes_today() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    let out = typed("ngay ");
    let date = out.trim_end();
    let parts: Vec<&str> = date.split('/').collect();
    assert_eq!(parts.len(), 3, "{out:?}");
    assert!(parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit())), "{out:?}");
}

#[test]
fn a_word_taken_back_keeps_a_start_found_in_the_field() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, vec!["đượcd\tX".to_string()]);
    // Control: typed whole, the abbreviation expands.
    assert_eq!(typed("dduowjcd "), "X ");
    // Started from a letter already in the field, it does not, and Space
    // drops the extra key instead.
    let mut w = Word::new();
    w.set_drop_tail(true);
    let mut doc = String::from("đ");
    w.sync(&doc);
    for ch in "uowjcd".chars() {
        let before = trailing_word(&doc).unwrap_or("").to_string();
        if w.would_change(ch) {
            let new = w.type_key(ch, &before).to_string();
            doc.truncate(doc.len() - before.len());
            doc.push_str(&new);
        } else {
            doc.push(ch);
        }
        w.sync(trailing_word(&doc).unwrap_or(""));
    }
    assert_eq!(doc, "đượcd");
    assert!(w.end_changes(' '));
    let before = doc.clone();
    doc = w.type_key(' ', &before).to_string();
    assert_eq!(doc, "được ");
    // A composition ends with the word reset, as the text service does.
    w.reset();
    // Backspace brings the key back; Space right after keeps the word as it
    // is, still not the abbreviation.
    let (del, insert) = w.take_back(&doc).expect("take back");
    let keep: String = doc.chars().take(doc.chars().count() - del).collect();
    doc = format!("{keep}{insert}");
    assert_eq!(doc, "đượcd");
    let before = doc.clone();
    let ended = if w.end_changes(' ') { w.type_key(' ', &before).to_string() } else { format!("{before} ") };
    assert_eq!(ended, "đượcd ");
}

#[test]
fn a_word_taken_back_keeps_letters_joined_before_it() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, vec!["côngty\tX".to_string()]);
    // Control: typed alone, the abbreviation expands.
    assert_eq!(typed("coongty "), "X ");
    // Joined to letters before it (a locked word), it does not, and Space
    // splits it instead.
    let mut w = Word::new();
    w.set_drop_tail(true);
    w.set_joined(true);
    let mut doc = String::new();
    for ch in "coongty".chars() {
        let before = doc.clone();
        if w.would_change(ch) {
            doc = w.type_key(ch, &before).to_string();
        } else {
            doc.push(ch);
        }
        w.sync(&doc);
    }
    assert_eq!(doc, "côngty");
    assert!(w.end_changes(' '));
    let before = doc.clone();
    doc = w.type_key(' ', &before).to_string();
    assert_eq!(doc, "công ty ");
    // The composition ends: the word is reset and the host's lock let go.
    w.reset();
    w.set_joined(false);
    let (del, insert) = w.take_back(&doc).expect("take back");
    let keep: String = doc.chars().take(doc.chars().count() - del).collect();
    doc = format!("{keep}{insert}");
    assert_eq!(doc, "côngty");
    // The host holds the lock again, then Space keeps the word as typed.
    w.set_joined(true);
    let before = doc.clone();
    let ended = if w.end_changes(' ') { w.type_key(' ', &before).to_string() } else { format!("{before} ") };
    assert_eq!(ended, "côngty ");
}

#[test]
fn a_terminal_line_end_brings_english_back_without_macros() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    let mut w = Word::new();
    w.set_line_macros(false);
    assert_eq!(type_keys(&mut w, "less\n"), "less\n");
    let mut w = Word::new();
    w.set_line_macros(false);
    assert_eq!(type_keys(&mut w, "diff\n"), "diff\n");
    let mut w = Word::new();
    w.set_line_macros(false);
    assert_eq!(type_keys(&mut w, "vn\n"), "vn\n");
    // Space still expands them.
    let mut w = Word::new();
    w.set_line_macros(false);
    assert_eq!(type_keys(&mut w, "vn \n"), "Việt Nam \n");
    // Elsewhere Enter expands them as before.
    assert_eq!(typed("vn\n"), "Việt Nam\n");
}

/// Types `keys` as the console route does: the word is synced from the
/// text before each key, and Enter is planned then typed, with macros off.
fn console_line(keys: &str) -> (bool, String) {
    let mut w = Word::new();
    let mut tail = String::new();
    for ch in keys.chars() {
        w.sync(&tail);
        if w.would_change(ch) {
            tail = w.type_key(ch, &tail).to_string();
        } else {
            tail.push(ch);
        }
    }
    w.sync(&tail);
    w.set_line_macros(false);
    let changes = w.line_end_restores();
    w.set_line_macros(true);
    w.set_line_macros(false);
    let new = w.type_line_end(&tail).to_string();
    w.set_line_macros(true);
    (changes, new)
}

#[test]
fn a_console_line_end_brings_english_back() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    assert_eq!(console_line("less"), (true, "less".to_string()));
    assert_eq!(console_line("diff"), (true, "diff".to_string()));
    assert_eq!(console_line("vn"), (false, "vn".to_string()));
    // A tone moved to its place at the word end is no English word coming
    // back: a command keeps `peks` as shown.
    assert!(!console_line("peks").0);
}

#[test]
fn a_field_that_writes_abbreviations_expands_none() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_macros(true, true, table());
    let mut w = Word::new();
    w.set_macros_here(false);
    assert_eq!(type_keys(&mut w, "vn.hn\n"), "vn.hn\n");
    // Vietnamese still types.
    assert_eq!(type_keys(&mut Word::new(), "ddc "), "được ");
    let mut w = Word::new();
    w.set_macros_here(false);
    assert_eq!(type_keys(&mut w, "ddc "), "đc ");
}

fn shown_after(keys: &str) -> Word {
    let mut w = Word::new();
    type_keys(&mut w, keys);
    w
}

#[test]
fn a_text_with_lines_is_only_ever_pasted() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let long = "dài ".repeat(70);
    let lines = ["mtn\tdòng một\ndòng hai", "mau1\tmột\nhai", "đc\ta\nb", "vn\tViệt Nam", &format!("dai\t{long}")];
    set_macros(true, true, lines.iter().map(|s| s.to_string()).collect());
    // Whatever types the word end leaves the abbreviation as it is.
    for end in [' ', '.', ',', '\n'] {
        assert_eq!(typed(&format!("mtn{end}")), format!("mtn{end}"));
    }
    assert_eq!(wingosen_typing::symbol_text("mau1"), None);
    assert!(wingosen_typing::symbol_keys_on() && wingosen_typing::symbol_key_starts("mau1"));
    assert_eq!(wingosen_typing::paste_text("mau1").as_deref(), Some("một\nhai"));

    assert_eq!(shown_after("mtn").end_pastes().as_deref(), Some("dòng một\ndòng hai"));
    assert_eq!(shown_after("Mtn").end_pastes().as_deref(), Some("Dòng một\ndòng hai"));
    assert_eq!(shown_after("ddc").end_pastes().as_deref(), Some("a\nb"));
    assert_eq!(shown_after("DDC").end_pastes().as_deref(), Some("A\nB"));
    assert_eq!(shown_after("dc").end_pastes(), None);
    assert_eq!(shown_after("vn").end_pastes(), None);
    // Long and on one line: pasted where that can be done, typed elsewhere.
    assert_eq!(shown_after("dai").end_pastes(), Some(long.clone()));
    assert_eq!(typed("dai "), format!("{long} "));

    let mut w = shown_after("mtn");
    w.set_joined(true);
    assert_eq!(w.end_pastes(), None);
    let mut w = shown_after("mtn");
    w.set_macros_here(false);
    assert_eq!(w.end_pastes(), None);
    set_macros(false, true, vec!["mtn\ta\nb".into()]);
    assert_eq!(shown_after("mtn").end_pastes(), None);
}

#[test]
fn a_word_end_that_expands_a_macro_is_told_from_other_changes() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, table());
    let ends = |keys: &str, end| {
        let mut w = Word::new();
        type_keys(&mut w, keys);
        let expands = w.end_expands(end);
        // The word is as it was: it still ends the same way.
        assert_eq!(w.end_expands(end), expands, "{keys}");
        expands
    };
    assert!(ends("vn", Some(' ')));
    assert!(ends("vn", Some('.')));
    assert!(ends("vn", None));
    // An English word brought back is a change, but no macro.
    let mut w = Word::new();
    type_keys(&mut w, "less");
    assert!(w.end_changes(' ') && !w.end_expands(Some(' ')));
    assert!(!ends("nam", Some(' ')));
    assert!(!ends("", Some(' ')));
    let mut w = Word::new();
    type_keys(&mut w, "vn");
    w.set_macros_here(false);
    assert!(!w.end_expands(Some(' ')));
    w.set_macros_here(true);
    assert_eq!(w.type_key(' ', "vn"), "Việt Nam ");
    set_macros(false, true, Vec::new());
}
