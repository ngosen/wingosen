//! Guessing and typo fixing in an app that takes changes as keys, typed the way that route types:
//! the app types what does not change the word, and the text is kept from the keys.

#[allow(dead_code)]
mod console_line;

use console_line::store;
use std::time::Duration;

use wingosen_typing::{Fixing, GuessOptions, KeptLine, Store, Word, ends_word, shows_soon};

/// Types `keys`: `<` is Backspace and `^` an arrow key.
fn typed(store: Option<&Store>, options: GuessOptions, keys: &str) -> String {
    let (mut w, mut line, mut screen) = (Word::new(), KeptLine::default(), String::new());
    w.set_guess(store);
    w.set_guess_options(options);
    w.set_moves(false, false);
    for ch in keys.chars() {
        if ch == '^' {
            w.expire_take_back();
            w.reset();
            line.reset();
            continue;
        }
        if ch == '<' {
            w.backspace();
            if let Some((del, insert)) = (w.can_take_back() && line.shown_in(&screen)).then(|| line.take_back(&mut w)).flatten() {
                screen = screen.chars().take(screen.chars().count() - del).chain(insert.chars()).collect();
            } else {
                w.expire_take_back();
                line.back();
                screen.pop();
            }
            continue;
        }
        let word = wingosen_typing::trailing_word(&screen).unwrap().to_owned();
        let end = !ch.is_alphabetic();
        line.follow(&mut w, &word);
        w.set_drop_tail(end);
        w.set_gives_back(end);
        w.set_guess_writes(end);
        let rewrites = if end { ends_word(ch) && !word.is_empty() && w.end_changes(ch) } else { w.would_change(ch) };
        w.expire_take_back();
        if rewrites {
            let new = w.type_key(ch, &word).to_owned();
            line.wrote(&word, &new);
            screen.truncate(screen.len() - word.len());
            screen.push_str(&new);
        } else {
            if end { line.app_ended(&mut w, Some(&word), ch) } else { line.typed(ch) }
            screen.push(ch);
        }
    }
    screen
}

const FIX: GuessOptions = GuessOptions { marks: false, fixing: Fixing::Strong };

#[test]
fn slips_are_fixed_and_backspace_gives_them_back() {
    let s = store("kept-fix");
    for (keys, text) in [
        ("quys khahcs ", "quý khách "),
        ("quys khahcs <", "quý khahcs"),
        ("quys khahcs < ", "quý khahcs "),
        ("quys khahcs <<", "quý khahc"),
        ("quys khahcs xin ", "quý khách xin "),
        ("xin dduowjcd ", "xin được "),
        ("xin dduowjcd <", "xin đượcd"),
        // Moved away: nothing to give back.
        ("quys khahcs ^<", "quý khách"),
        ("xin banj ", "xin bạn "),
        ("xin  banj ", "xin  bạn "),
        ("xin, banj <<", "xin, bạ"),
    ] {
        assert_eq!(typed(Some(&s), FIX, keys), text, "{keys}");
    }
}

#[test]
fn a_sentence_is_guessed_across_words_the_app_ended() {
    let s = store("kept-marks");
    for (keys, text) in [
        ("nha cua toi ", "nha cửa tôi "),
        ("nha cua toi <", "nha cửa toi"),
        ("nha cua toi < ", "nha cửa toi "),
        ("nha cua toi <<", "nha cửa to"),
        ("nha cua toik< ", "nha cửa tôi "),
    ] {
        assert_eq!(typed(Some(&s), GuessOptions::MARKS, keys), text, "{keys}");
    }
}

#[test]
fn a_tone_key_the_word_refused_is_given_back_too() {
    assert_eq!(typed(None, FIX, "dduowcjf<"), "được");
}

#[test]
fn a_digit_erased_again_leaves_the_word_its_keys() {
    for (keys, text) in [("issue1< ", "issue "), ("issue1 ", "isue1 "), ("dduowcj1<f<", "được"), ("issue1 issue ", "isue1 issue ")] {
        assert_eq!(typed(None, FIX, keys), text, "{keys}");
    }
}

#[test]
fn without_a_store_nothing_is_fixed() {
    assert_eq!(typed(None, FIX, "quys khahcs "), "quý khahcs ");
    assert_eq!(typed(None, GuessOptions::MARKS, "toi di hoc "), "toi di hoc ");
}

#[test]
fn nothing_is_taken_back_from_a_field_that_does_not_show_it() {
    let s = store("kept-full");
    let (mut w, mut line) = (Word::new(), KeptLine::default());
    w.set_guess(Some(&s));
    w.set_guess_options(FIX);
    for c in "xin ".chars() {
        line.typed(c);
    }
    line.follow(&mut w, "");
    line.wrote("", "được ");
    assert!(line.shown_in("xin được "));
    assert!(line.shown_in("xin được\u{a0}"));
    assert_eq!(line.words_while_erased(), ["được", "đượ", "đư", "đ", ""]);
    // A full field took a part, or the app is yet to tell the rest.
    assert!(!line.shown_in("xin đượ"));
    assert!(!line.shown_in("xin được"));
    assert!(!line.shown_in(""));
    line.back();
    assert!(!line.shown_in("xin "));
}

#[test]
fn a_field_that_turned_letters_away_is_not_late() {
    let seen = [("", 900), ("k", 500), ("kh", 420), ("kho", 90)].map(|(w, ms)| (w, Duration::from_millis(ms)));
    let soon = |text| shows_soon(seen.into_iter(), text);
    assert!(soon("kho"));
    // Typed after a pause: late by the last letter only.
    assert!(soon("kh"));
    assert!(!soon("k"));
    assert!(!soon(""));
    assert!(!soon("xin"));
}
