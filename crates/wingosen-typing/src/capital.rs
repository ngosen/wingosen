//! Auto capitalization, as on Linux and off by default there, in two
//! options: the first letter after `. ! ?` and a Space or Enter is typed as a
//! capital; so is the first one of a line, after Enter or where the field
//! shows that nothing is before it.

/// Which capitals are on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CapitalOptions {
    pub after_punctuation: bool,
    pub start_of_text: bool,
}

impl CapitalOptions {
    pub fn any(self) -> bool {
        self.after_punctuation || self.start_of_text
    }
}

/// The options the settings give: AutoCapitalizeAfterPunctuation and
/// CapitalizeLineStart, each on at 1. An account whose settings were saved
/// before the second was there has one switch for both, on when either
/// AutoCapitalizeAfterPunctuation or the older CapitalizeStartOfText is 1.
pub fn capital_options(
    after_punctuation: Option<u32>,
    line_start: Option<u32>,
    old_line_start: Option<u32>,
) -> CapitalOptions {
    if line_start.is_some() {
        return CapitalOptions { after_punctuation: after_punctuation == Some(1), start_of_text: line_start == Some(1) };
    }
    let on = after_punctuation == Some(1) || old_line_start == Some(1);
    CapitalOptions { after_punctuation: on, start_of_text: on }
}

/// A key as the tracker sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapitalKey {
    /// A key that types this character, with no Ctrl, Alt or Win.
    Typed(char),
    Enter,
    /// A mark the input method takes into the word (VIQR's `.` and `?` after
    /// a word that takes the tone): not a sentence end.
    Composing,
    /// Any other key: an arrow, Backspace, a shortcut, a click.
    Other,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Capitalizer {
    pending: bool,
    after_mark: bool,
    after_letter: bool,
}

impl Capitalizer {
    /// Follows one key. Some(true) when the key is a lowercase ASCII letter
    /// to type as a capital; Some(false) when it is a letter that starts a
    /// word and the caller should check whether it starts the text or a line
    /// (`start_of_line`) to capitalize it; None otherwise.
    pub fn key(&mut self, key: CapitalKey, options: CapitalOptions) -> Option<bool> {
        if !options.any() {
            *self = Self::default();
            return None;
        }
        let letter = matches!(key, CapitalKey::Typed(c) if c.is_ascii_lowercase());
        let word_start = letter && !self.after_letter;
        self.after_letter = matches!(key, CapitalKey::Typed(c) if c.is_alphabetic()) || key == CapitalKey::Composing;
        let mut answer = None;
        let ended = self.pending || self.after_mark;
        if self.pending {
            if letter {
                answer = Some(true);
                self.pending = false;
            } else if key != CapitalKey::Typed(' ') {
                self.pending = false;
            }
        } else if word_start && options.start_of_text {
            answer = Some(false);
        }
        match key {
            CapitalKey::Typed('.' | '!' | '?') => self.after_mark = options.after_punctuation,
            CapitalKey::Enter => {
                self.pending = options.start_of_text || ended;
                self.after_mark = false;
            }
            CapitalKey::Typed(' ') if self.after_mark => {
                self.pending = true;
                self.after_mark = false;
            }
            _ => self.after_mark = false,
        }
        answer
    }

    /// A sentence was ended for the user (two Spaces gave ". ").
    pub fn sentence_ended(&mut self, options: CapitalOptions) {
        if options.after_punctuation {
            self.pending = true;
            self.after_mark = false;
        }
    }

    /// The caret moved, or the field changed.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

/// Whether `before`, the text before the caret, puts it at the start of the
/// text or of a line: nothing but Spaces and tabs since the last line break.
pub fn start_of_line(before: &str) -> bool {
    let trimmed = before.trim_end_matches([' ', '\t']);
    trimmed.is_empty() || trimmed.ends_with(['\n', '\r', '\u{2029}', '\u{0b}'])
}

#[cfg(test)]
mod tests {
    use super::*;

    const AFTER: CapitalOptions = CapitalOptions { after_punctuation: true, start_of_text: false };

    fn run(keys: &str, options: CapitalOptions) -> String {
        let mut c = Capitalizer::default();
        keys.chars()
            .map(|ch| {
                let key = if ch == '\n' { CapitalKey::Enter } else { CapitalKey::Typed(ch) };
                if c.key(key, options) == Some(true) { ch.to_ascii_uppercase() } else { ch }
            })
            .collect()
    }

    #[test]
    fn after_a_sentence_mark_and_a_space() {
        assert_eq!(run("xong. roi! sao? vay", AFTER), "xong. Roi! Sao? Vay");
        assert_eq!(run("a.  b", AFTER), "a.  B");
    }

    #[test]
    fn after_enter() {
        let lines = CapitalOptions { after_punctuation: false, start_of_text: true };
        assert_eq!(run("a\nb\n  c. d", lines), "a\nB\n  C. d");
        // With sentences only, a line goes on with the one before unless that ended.
        assert_eq!(run("a\nb.\nc. \n\nd", AFTER), "a\nb.\nC. \n\nD");
    }

    #[test]
    fn not_without_the_space_or_after_other_marks() {
        assert_eq!(run("1.5 lan, a.b; c: d", AFTER), "1.5 lan, a.b; c: d");
        assert_eq!(run("a. 1b", AFTER), "a. 1b");
    }

    #[test]
    fn a_capital_typed_or_another_key_ends_it() {
        assert_eq!(run("a. Bc", AFTER), "a. Bc");
        let mut c = Capitalizer::default();
        c.key(CapitalKey::Typed('.'), AFTER);
        c.key(CapitalKey::Typed(' '), AFTER);
        c.key(CapitalKey::Other, AFTER);
        assert_eq!(c.key(CapitalKey::Typed('b'), AFTER), None);
    }

    #[test]
    fn off_by_default() {
        assert_eq!(run("a. b\nc", CapitalOptions::default()), "a. b\nc");
    }

    #[test]
    fn start_of_text_asks_at_word_starts_only() {
        let opts = CapitalOptions { after_punctuation: false, start_of_text: true };
        let mut c = Capitalizer::default();
        assert_eq!(c.key(CapitalKey::Typed('a'), opts), Some(false));
        assert_eq!(c.key(CapitalKey::Typed('b'), opts), None);
        assert_eq!(c.key(CapitalKey::Typed(' '), opts), None);
        assert_eq!(c.key(CapitalKey::Typed('c'), opts), Some(false));
        // After Enter it is known without asking.
        assert_eq!(c.key(CapitalKey::Enter, opts), None);
        assert_eq!(c.key(CapitalKey::Typed('d'), opts), Some(true));
    }

    #[test]
    fn two_spaces_turned_into_a_period_end_a_sentence() {
        let mut c = Capitalizer::default();
        c.key(CapitalKey::Typed('a'), AFTER);
        c.key(CapitalKey::Typed(' '), AFTER);
        c.sentence_ended(AFTER);
        assert_eq!(c.key(CapitalKey::Typed('b'), AFTER), Some(true));
    }

    #[test]
    fn a_tone_mark_is_not_a_sentence_end() {
        let mut c = Capitalizer::default();
        for ch in "ca".chars() {
            c.key(CapitalKey::Typed(ch), AFTER);
        }
        c.key(CapitalKey::Composing, AFTER);
        c.key(CapitalKey::Typed(' '), AFTER);
        assert_eq!(c.key(CapitalKey::Typed('n'), AFTER), None);
    }

    #[test]
    fn line_starts() {
        assert!(start_of_line(""));
        assert!(start_of_line("  \t"));
        assert!(start_of_line("abc\n  "));
        assert!(start_of_line("abc\r"));
        assert!(!start_of_line("abc "));
        assert!(!start_of_line("abc. "));
    }
}
