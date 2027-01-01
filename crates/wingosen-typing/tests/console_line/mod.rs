//! A shell's command line, typed the way the console route types.

use std::sync::Arc;

use wingosen_typing::{ConsoleTail, Store, Word};

const TINY: &[u8] = include_bytes!("../data/tiny.timsen");

pub fn store(name: &str) -> Store {
    let dir = std::env::temp_dir().join(format!("wingosen-command-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Store::open_shared(Arc::new(TINY.to_vec()), &[], dir.join("learned")).unwrap()
}

/// Types `keys`: `<` is Backspace, `\n` Enter and `^` an arrow key.
pub fn typed(store: Option<&Store>, keys: &str) -> String {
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
        tail.set_digits_in_words(w.digits_in_words());
        let end = !ch.is_alphabetic() && !w.composes_with(ch);
        let word = tail.word().to_owned();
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
