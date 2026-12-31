//! Typo fixing on a shell's command line, typed the way the console route types: what was typed on
//! the line is all it knows, the shell types what does not change the word, and Backspace right
//! after a fix gives the keys back.

use std::sync::Arc;

use wingosen_typing::{ConsoleTail, Store, Word};

const TINY: &[u8] = include_bytes!("data/tiny.timsen");

fn store(name: &str) -> Store {
    let dir = std::env::temp_dir().join(format!("wingosen-command-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Store::open_shared(Arc::new(TINY.to_vec()), &[], dir.join("learned")).unwrap()
}

/// Types `keys`: `<` is Backspace, `\n` Enter and `^` an arrow key.
fn typed(store: Option<&Store>, keys: &str) -> String {
    let mut w = Word::new();
    w.set_command_line(store);
    w.set_dot_joins(true);
    let mut tail = ConsoleTail::default();
    let mut screen = String::new();
    for ch in keys.chars() {
        if ch == '<' {
            w.backspace();
            let old = tail.text().to_owned();
            if let Some((del, insert)) = w.console_takes_back().then(|| w.take_back(&old)).flatten() {
                let cut = |s: &str| s.chars().take(s.chars().count() - del).chain(insert.chars()).collect::<String>();
                tail.replace_end(&old, &cut(&old));
                screen = cut(&screen);
            } else {
                w.expire_take_back();
                tail.back();
                screen.pop();
            }
            continue;
        }
        if ch == '^' {
            w.expire_take_back();
            tail.moved();
            continue;
        }
        let word = tail.word().to_owned();
        let end = !ch.is_alphabetic();
        let rewrites = (!end || !word.is_empty()) && ch != '\n' && {
            if store.is_some() { w.sync_text(tail.text()) } else { w.sync(&word) }
            if end { w.end_changes(ch) } else { w.would_change(ch) }
        };
        w.expire_take_back();
        if rewrites {
            let new = w.type_key(ch, &word).to_owned();
            tail.replace_word(&new);
            screen.truncate(screen.len() - word.len());
            screen.push_str(&new);
            continue;
        }
        if ch == ' ' && w.on_command_line() {
            w.command_word_ended(&word);
        }
        if ch == '\n' { tail.new_line() } else { tail.push(ch) }
        screen.push(ch);
    }
    screen
}

/// After the words before it the table takes `nhahn` for nhanh.
const SLIP: &str = "toi go rat nhahn";

#[test]
fn a_slip_is_fixed_after_a_word_and_only_where_asked() {
    let s = store("fixed");
    assert_eq!(typed(Some(&s), &format!("{SLIP} ")), "toi go rat nhanh ");
    assert_eq!(typed(None, &format!("{SLIP} ")), "toi go rat nhahn ");
}

#[test]
fn backspace_gives_the_keys_back_for_good() {
    let s = store("back");
    for (then, text) in [
        (" <", "toi go rat nhahn"),
        (" < ", "toi go rat nhahn "),
        (" <<", "toi go rat nhah"),
        // Only right after the Space.
        (" b<<", "toi go rat nhanh"),
    ] {
        assert_eq!(typed(Some(&s), &format!("{SLIP}{then}")), text, "{then:?}");
    }
}

#[test]
fn commands_and_a_line_run_stay_as_typed() {
    let s = store("commands");
    for line in ["git status ", "ls -la ", "cd barre.com ", "toi go rat nhahn\n"] {
        assert_eq!(typed(Some(&s), line), line);
    }
}

#[test]
fn a_new_line_or_a_moved_caret_leaves_no_word_before() {
    let s = store("moved");
    // Alone it stays; after the words before it, it does not.
    assert_eq!(typed(Some(&s), "nhahn "), "nhahn ");
    assert_eq!(typed(Some(&s), "toi go rat \nnhahn "), "toi go rat \nnhahn ");
    assert_eq!(typed(Some(&s), "toi go rat ^nhahn "), "toi go rat nhahn ");
}

#[test]
fn a_word_gone_back_to_keeps_its_keys() {
    let s = store("reopened");
    for (keys, text) in [("ddaay <s ", "đấy "), ("xin chaof <", "xin chào"), ("tieengs vieetj ", "tiếng việt ")] {
        assert_eq!(typed(Some(&s), keys), text, "{keys}");
        assert_eq!(typed(None, keys), text, "{keys}, off");
    }
}

#[test]
fn a_second_space_leaves_no_word_before_as_in_the_core() {
    let s = store("spaces");
    assert_eq!(typed(Some(&s), "toi go rat  nhahn "), "toi go rat  nhahn ");
    assert_eq!(typed(Some(&s), &format!("{SLIP}  <")), "toi go rat nhanh ");
}

#[test]
fn a_word_typed_on_after_its_space_was_erased_stays() {
    let s = store("glued");
    assert_eq!(typed(Some(&s), "toi go rat <nhahn "), "toi go ratnhahn ");
}

#[test]
fn backspace_gives_back_the_word_a_wrong_tone_key_broke() {
    let s = store("broken");
    for (keys, text) in [
        ("dduowcjf", "dduowcjf"),
        ("dduowcjf<", "được"),
        ("dduowcjf< ", "được "),
        ("dduowcjf<<", "đượ"),
        ("xin nguowifs<", "xin người"),
        // Only right after that key.
        ("dduowcjfx<<", "dduowcj"),
        ("dduowcjf^<", "dduowcj"),
        ("major<", "majo"),
    ] {
        assert_eq!(typed(Some(&s), keys), text, "{keys}");
        assert_eq!(typed(None, keys), text, "{keys}, off");
    }
}

/// Types `line` the way a code editor's terminal gets it: each word is composed and committed with
/// the Space that ends it, and the field shows nothing back.
fn composed(store: Option<&Store>, line: &str) -> (Word, String) {
    let mut w = Word::new();
    w.set_command_line(store);
    w.set_dot_joins(true);
    let mut left = String::new();
    for word in line.split_inclusive(' ') {
        let mut shown = String::new();
        for ch in word.trim_end().chars() {
            shown = w.type_key(ch, &shown).to_owned();
        }
        w.set_guess_writes(true);
        let changes = w.end_changes(' ');
        let ended = w.type_key(' ', &shown).to_owned();
        left = if changes { ended } else { format!("{shown} ") };
    }
    (w, left)
}

#[test]
fn a_terminal_that_shows_no_text_fixes_and_gives_back_too() {
    let s = store("composed");
    let (mut w, left) = composed(Some(&s), &format!("{SLIP} "));
    assert_eq!(left, "nhanh ");
    assert!(w.can_take_back());
    let (delete, insert) = w.take_back(&left).unwrap();
    let kept = left.chars().take(left.chars().count() - delete).chain(insert.chars()).collect::<String>();
    assert_eq!(kept, "nhahn");
    assert_eq!(composed(None, &format!("{SLIP} ")).1, "nhahn ");
}
