//! The text before the caret in an app that takes changes as keys (Zalo), kept from the keys: the
//! app tells its text late. The engine hears each word end through it, so that it follows the
//! sentence, and Backspace right after a word end can take it back.

use crate::{ConsoleTail, Word, is_word_char};

#[derive(Default)]
pub struct KeptLine {
    text: ConsoleTail,
}

impl KeptLine {
    /// The caret moved, or something else changed the text.
    pub fn reset(&mut self) {
        self.text.reset();
    }

    /// Brings `word` in step before a key, `shown` being the word before the caret.
    pub fn follow(&mut self, word: &mut Word, shown: &str) {
        // A key of the input method the app typed as it is (VNI's digits): only the word is known.
        if !shown.chars().all(is_word_char) {
            self.reset();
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
    }

    /// `old`, the word before the caret, was rewritten to `new`.
    pub fn wrote(&mut self, old: &str, new: &str) {
        if self.text.word() == old {
            self.text.replace_word(new);
        } else {
            self.reset();
        }
    }

    /// The app erases the character before the caret.
    pub fn back(&mut self) {
        self.text.back();
    }

    /// What Backspace right after a key takes back: how many characters to delete before the caret
    /// and the text to type there. None leaves the Backspace to the app.
    pub fn take_back(&mut self, word: &mut Word) -> Option<(usize, String)> {
        let old = self.text.text().to_owned();
        if old.is_empty() {
            return None;
        }
        let (delete, insert) = word.take_back(&old)?;
        let keep = old.char_indices().rev().take(delete).last().map_or(old.len(), |(i, _)| i);
        self.text.replace_end(&old, &format!("{}{insert}", &old[..keep]));
        Some((delete, insert))
    }

    /// The word before the caret.
    pub fn word(&self) -> &str {
        self.text.word()
    }
}
