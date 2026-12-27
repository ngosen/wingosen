//! Words that start with `/`, such as a chat command or a path, typed as they
//! are: the Linux option "Type a word that starts with / as is"
//! (RawWordAfterSlash). The rule is the core's (`raw_word.rs`): a `/` at the
//! start of a word, after any of `. ~ ` ( " '`, starts such a word, and
//! printable ASCII keeps it going. `km/h` and `và/hoặc` still get marks.
//!
//! The core follows the keys, but the host resets its engine at every word
//! end, click and route change. So the host keeps the run of text from the
//! last word break to the caret here, built from the keys it sees and read
//! from the field when the keys no longer tell.

use std::sync::atomic::{AtomicBool, Ordering};

static ON: AtomicBool = AtomicBool::new(true);

/// RawWordAfterSlash, on unless the host reads 0.
pub fn set_raw_after_slash(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

pub fn raw_after_slash_on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// The longest run kept. A longer one has lost its start, so it is unknown:
/// long enough for a deep path.
const MAX_RUN: usize = 512;

/// Breaks between words as fields show them: the keys that end a word (Space,
/// Tab, Enter) and what apps put in their place (a no-break space in rich
/// text, a vertical tab for Word's line break, zero-width spaces in chat
/// boxes, an object's stand-in).
pub fn breaks_word(c: char) -> bool {
    c.is_whitespace() || c.is_control() || matches!(c, '\u{200b}' | '\u{feff}' | '\u{fffc}')
}

/// May come before the `/` of a path or command: `./x`, `../x`, `~/x`,
/// `` `/cost` ``, `(/x)`.
fn leads_word(c: char) -> bool {
    matches!(c, '.' | '~' | '`' | '(' | '"' | '\'')
}

/// Whether `run`, the text from a word break to the caret, is a word that
/// starts with `/`: the next key is typed as it is.
pub fn starts_with_slash(run: &str) -> bool {
    let rest = run.trim_start_matches(leads_word);
    rest.starts_with('/') && run.chars().all(|c| c > ' ' && c < '\u{7f}')
}

/// The run of `text` after its last word break. None when `text` has none and
/// may not reach back to the field's start (`whole` false): the run's start is
/// then unknown.
pub fn run_in(text: &str, whole: bool) -> Option<&str> {
    match text.char_indices().rev().find(|&(_, c)| breaks_word(c)) {
        Some((i, c)) => Some(&text[i + c.len_utf8()..]),
        None if whole => Some(text),
        None => None,
    }
}

/// The text from the last word break to the caret, as far as the host knows it.
#[derive(Clone, Debug, Default)]
pub struct SlashRun {
    /// None while unknown: after a click, an arrow or a shortcut, until the
    /// host reads the field or a key breaks a word.
    run: Option<String>,
    /// Printable ASCII keys past `MAX_RUN`: they keep what the run is, so a
    /// long path stays as typed without being held whole.
    extra: usize,
}

impl SlashRun {
    /// Whether the word being typed starts with `/` and the option is on.
    pub fn raw(&self) -> bool {
        raw_after_slash_on() && self.run.as_deref().is_some_and(starts_with_slash)
    }

    /// Whether the run is unknown, so a read of the field would tell.
    pub fn unknown(&self) -> bool {
        self.run.is_none()
    }

    /// A key that typed `c`.
    pub fn key(&mut self, c: char) {
        if breaks_word(c) {
            self.run = Some(String::new());
            self.extra = 0;
        } else if let Some(run) = &mut self.run {
            if run.len() < MAX_RUN {
                run.push(c);
            } else if c > ' ' && c < '\u{7f}' {
                self.extra += 1;
            } else {
                self.moved();
            }
        }
    }

    /// Backspace. A word typed as it is shows its keys, so the run loses its
    /// last one. Any other word shows what the engine made of them (`dd` is
    /// `đ`), and past the run's start the text before it is not known: the
    /// run is unknown then.
    pub fn back(&mut self) {
        if self.extra > 0 {
            self.extra -= 1;
            return;
        }
        let raw = self.run.as_deref().is_some_and(starts_with_slash);
        match &mut self.run {
            Some(run) if raw => {
                run.pop();
            }
            _ => self.moved(),
        }
    }

    /// The caret may be anywhere now.
    pub fn moved(&mut self) {
        self.run = None;
        self.extra = 0;
    }

    /// The field reads `text` before the caret, from its start when `whole`.
    /// A read that does not reach back to a word break keeps what the keys
    /// told, if anything.
    pub fn read(&mut self, text: &str, whole: bool) {
        if let Some(run) = run_in(text, whole) {
            self.run = Some(run.to_owned());
            self.extra = 0;
        }
    }
}
