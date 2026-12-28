//! A macro key with digits or symbols (`h2o`) kept whole in one composition
//! until the key that ends it. For Excel's cell editor, which takes composed
//! text late: deleting a key already typed there loses letters.

use crate::macros::{symbol_key_starts, symbol_text};
use crate::symbol_run::{builds_words, candidates, symbol_match};
use crate::{MAX_WORD_CHARS, Word, joins_word, raw_after_slash_on, trailing_word};

/// The keys typed and what they show: words between digits and symbols, as a
/// composition on its own shows them (`aa1` as `â1`).
pub struct HeldKey {
    /// None once Backspace left something the keys do not spell.
    keys: Option<String>,
    /// What stands before the word being typed.
    lead: String,
    word: Word,
}

impl HeldKey {
    pub fn from_keys(keys: &str) -> Self {
        // Joined to others: the words between expand no macro of their own.
        let mut held = Self { keys: Some(String::new()), lead: String::new(), word: Word::new() };
        for c in keys.chars() {
            held.push(c);
        }
        held
    }

    /// Whether `c`, typed next, is kept too: a letter, or a character with
    /// which the keys may still make a macro key.
    pub fn takes(&mut self, c: char) -> bool {
        builds_words(&mut self.word, c)
            || !self.starts_path(c)
                && self.keys.as_ref().is_some_and(|k| {
                    k.chars().count() < 2 * MAX_WORD_CHARS && candidates(&format!("{k}{c}")).any(symbol_key_starts)
                })
    }

    /// Whether `c` is a `/` that starts a word kept as typed (`/temp`), as
    /// `SymbolRun` tells it.
    fn starts_path(&self, c: char) -> bool {
        c == '/' && raw_after_slash_on() && self.keys.as_ref().is_some_and(|k| !k.chars().any(char::is_alphanumeric))
    }

    pub fn push(&mut self, c: char) {
        self.word.set_joined(true);
        if builds_words(&mut self.word, c) {
            let before = self.word.shown().to_owned();
            self.word.type_key(c, &before);
        } else {
            self.lead.push_str(&self.word.end_word(c));
            self.word.reset();
        }
        if let Some(keys) = &mut self.keys {
            keys.push(c);
        }
    }

    pub fn shown(&self) -> String {
        format!("{}{}", self.lead, self.word.shown())
    }

    /// Backspace: takes the last character shown off.
    pub fn back(&mut self) {
        let mut shown = self.shown();
        shown.pop();
        // One character may have taken several keys (`aa` for `â`).
        while let Some(keys) = &mut self.keys
            && keys.pop().is_some()
        {
            let again = Self::from_keys(keys);
            if again.shown() == shown {
                *self = again;
                return;
            }
        }
        self.keys = None;
        let word = trailing_word(&shown).unwrap_or("").to_owned();
        self.word.reset();
        self.word.sync(&word);
        shown.truncate(shown.len() - word.len());
        self.lead = shown;
    }

    /// The keys, when they are plain letters: a word like any other.
    pub fn letters(&self) -> Option<&str> {
        self.keys.as_deref().filter(|k| !k.is_empty() && k.chars().all(char::is_alphabetic))
    }

    /// The macro text for the keys, ended by `end` (None for Enter):
    /// punctuation ends only a key whose last character is a letter or digit.
    pub fn text(&self, end: Option<char>) -> Option<String> {
        let keys = self.keys.as_deref()?;
        let ends = end.is_none_or(|c| c == ' ' || (c.is_ascii_punctuation() && keys.ends_with(|l: char| l.is_ascii_alphanumeric())));
        // Symbols before the key stay as typed (`(` of `(>=`).
        ends.then(|| symbol_match(keys, symbol_text).map(|m| m.with_lead())).flatten()
    }

    /// What is written when the keys are no such macro key, the character
    /// that ended them included: each word as it ends when typed on its own,
    /// its macro expanded (`vn.` where `vn.co` is a key too). `joined`: the
    /// first word goes on from text before the composition.
    pub fn ended(&mut self, end: Option<char>, joined: bool) -> String {
        self.replayed(joined, |word| match end {
            Some(c) => word.end_word(c),
            None => word.end_line(),
        })
    }

    /// What is written when another key (Tab, an arrow) ends the keys: the
    /// last word stays as shown.
    pub fn left(&mut self, joined: bool) -> String {
        self.replayed(joined, |word| word.shown().to_owned())
    }

    fn replayed(&mut self, joined: bool, finish: impl FnOnce(&mut Word) -> String) -> String {
        let Some(keys) = &self.keys else {
            self.word.set_joined(true);
            return format!("{}{}", self.lead, finish(&mut self.word));
        };
        let (mut out, mut word) = (String::new(), Word::new());
        let joins = |out: &str| out.chars().next_back().map_or(joined, joins_word);
        for c in keys.chars() {
            word.set_joined(joins(&out));
            if builds_words(&mut word, c) {
                let before = word.shown().to_owned();
                word.type_key(c, &before);
            } else {
                out.push_str(&word.end_word(c));
                word.reset();
            }
        }
        word.set_joined(joins(&out));
        out + &finish(&mut word)
    }
}

/// Whether text that ends with `before` leaves a macro key typed next at a
/// word start: symbols may stand between (`(h2o`).
pub fn key_may_follow(before: &str) -> bool {
    let rest = before.trim_end_matches(|c| crate::KEY_SYMBOLS.contains(c));
    rest.chars().next_back().is_none_or(char::is_whitespace)
}

/// Whether a cell that holds `text` is a formula, or will be with `first`
/// typed into it when empty; `/` there opens the menu keys.
pub fn formula(text: &str, first: char) -> bool {
    match text.chars().next() {
        Some(c) => "=+-@".contains(c),
        None => "=+-@/".contains(first),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formulas_and_word_starts() {
        assert!(formula("=A1", '>') && formula("", '-') && formula("", '/'));
        assert!(!formula("", '1') && !formula("a - b", '-'));
        assert!(key_may_follow("") && key_may_follow("nước (") && key_may_follow("a "));
        assert!(!key_may_follow("x") && !key_may_follow("x("));
    }
}
