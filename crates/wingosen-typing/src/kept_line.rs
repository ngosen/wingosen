//! The text before the caret in an app that takes changes as keys (Zalo), kept from the keys: the
//! app tells its text late. The engine hears each word end through it, so that it follows the
//! sentence, and Backspace right after a word end can take it back.

use std::time::Duration;

use crate::{ConsoleTail, Word, is_word_char, trailing_word};

/// An app that has not shown a key by then has turned it away.
const LATE: Duration = Duration::from_millis(200);

/// Whether a field that shows the word `text` may only be late. `seen` is what the keys made of
/// the word, oldest first, and how long ago. False once `text` was typed on for longer than an
/// app takes to tell it: a full field turned the letters away.
pub fn shows_soon<'a>(seen: impl Iterator<Item = (&'a str, Duration)>, text: &str) -> bool {
    let mut next = None;
    let mut found = false;
    for (word, age) in seen {
        if word == text {
            (found, next) = (true, None);
        } else if next.is_none() {
            next = Some(age);
        }
    }
    found && next.is_none_or(|age| age < LATE)
}

#[derive(Default)]
pub struct KeptLine {
    text: ConsoleTail,
    /// What the last key wrote in place of the word; empty when the app typed that key.
    written: String,
}

impl KeptLine {
    /// The caret moved, or something else changed the text.
    pub fn reset(&mut self) {
        self.text.reset();
        self.written.clear();
    }

    /// Brings `word` in step before a key, `shown` being the word before the caret.
    pub fn follow(&mut self, word: &mut Word, shown: &str) {
        // A key of the input method the app typed as it is (VNI's digits): only the word is known.
        if !shown.chars().all(is_word_char) {
            self.reset();
            shown.chars().for_each(|c| self.text.push(c));
            return word.sync(shown);
        }
        if self.text.word() != shown {
            self.text.found(shown);
        }
        word.sync_text(self.text.text());
    }

    /// The app types the letter `c` itself.
    pub fn typed(&mut self, c: char) {
        self.text.push(c);
        self.written.clear();
    }

    /// The app types `end` itself after the word `shown`; None when that word is not known.
    pub fn app_ended(&mut self, word: &mut Word, shown: Option<&str>, end: char) {
        let Some(shown) = shown else {
            self.reset();
            return word.moved();
        };
        self.follow(word, shown);
        if shown.is_empty() {
            word.app_typed_end(end);
        } else if !word.is_word_end(end) || word.end_changes(end) {
            // Not written, so the engine must not go on from it.
            word.moved();
        } else {
            word.type_key(end, shown);
        }
        self.text.push(end);
        self.written.clear();
    }

    /// `old`, the word before the caret, was rewritten to `new`.
    pub fn wrote(&mut self, old: &str, new: &str) {
        // With digits in it (VNI), it is no word to the text, see `follow`.
        if self.text.word() == old || (!old.is_empty() && self.text.text() == old) {
            self.text.replace_end(old, new);
            self.written = new.to_owned();
        } else {
            self.reset();
        }
    }

    /// The app erases the character before the caret.
    pub fn back(&mut self) {
        self.text.back();
        self.written.clear();
    }

    /// The text before the caret that `take_back` may replace.
    fn last(&self) -> &str {
        if self.written.is_empty() { self.text.word() } else { &self.written }
    }

    /// Whether `field`, the text read before the caret, ends with all that `take_back` may
    /// replace. It may not: the app tells its text late, or a full field took only a part, and
    /// keys sent then would erase what was there before.
    pub fn shown_in(&self, field: &str) -> bool {
        let same = |a: char, b: char| a == b || (a == ' ' && b == '\u{a0}');
        let mut read = field.chars().rev();
        !self.last().is_empty() && self.last().chars().rev().all(|c| read.next().is_some_and(|r| same(c, r)))
    }

    /// The word before the caret after each character that `take_back` may erase.
    pub fn words_while_erased(&self) -> Vec<String> {
        let text = self.text.text();
        let ends = text.char_indices().rev().take(self.last().chars().count());
        ends.map(|(i, _)| trailing_word(&text[..i]).unwrap_or("").to_owned()).collect()
    }

    /// What Backspace right after a key takes back: how many characters to delete before the caret
    /// and the text to type there. None leaves the Backspace to the app.
    pub fn take_back(&mut self, word: &mut Word) -> Option<(usize, String)> {
        let old = self.text.text().to_owned();
        let most = self.last().chars().count();
        if old.is_empty() {
            return None;
        }
        let (delete, insert) = word.take_back(&old)?;
        if delete > most {
            self.reset();
            word.moved();
            return None;
        }
        let keep = old.char_indices().rev().take(delete).last().map_or(old.len(), |(i, _)| i);
        self.text.replace_end(&old, &format!("{}{insert}", &old[..keep]));
        self.written.clear();
        Some((delete, insert))
    }

    /// The word before the caret.
    pub fn word(&self) -> &str {
        self.text.word()
    }
}
