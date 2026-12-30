//! The text before the caret in a window that draws its own fields, some of
//! which answer with what their last frame showed (Opencode): read too soon,
//! the text lacks the last keys, and a rewrite counted on it would delete the
//! wrong letters. The keys tell what it must be by then. A field that refused
//! a key looks the same, so the keys are trusted only once a window was late
//! and then showed what they made.

/// A text older than the last key is the window being late for this long
/// after that key; later it is what the field holds.
const LATE_MS: u64 = 150;
/// Keys a window may be behind.
const MAX_STATES: usize = 16;
/// Longer texts are not followed: each key keeps a copy.
const MAX_BYTES: usize = 16 * 1024;

#[derive(Default, Debug)]
pub struct LateText {
    /// The window, and the clicks seen there: one may move the caret.
    place: Option<(usize, u32)>,
    /// What the field held after each key, oldest first, from the last text
    /// the window is known to have shown.
    states: Vec<String>,
    /// When the last key went to the window.
    at: u64,
    /// The window last answered with an earlier text.
    behind: bool,
    /// It then showed the keys: this app's windows are late.
    proven: bool,
    /// It showed an edit at once: no need to ask after the next ones.
    prompt: bool,
}

impl LateText {
    /// The text before the caret, given what the window answers now.
    /// `place` is the window and the count of clicks, None when clicks cannot
    /// be seen.
    pub fn read(&mut self, place: Option<(usize, u32)>, now: u64, seen: String) -> String {
        if place.is_some()
            && place == self.place
            && let Some(shown) = self.states.iter().rposition(|s| *s == seen)
            && (shown + 1 == self.states.len() || now.saturating_sub(self.at) <= LATE_MS)
        {
            self.proven |= self.behind && shown > 0;
            // A window does not go back to an earlier frame.
            self.states.drain(..shown);
            self.behind = self.states.len() > 1;
            return if self.proven { self.states[self.states.len() - 1].clone() } else { seen };
        }
        self.behind = false;
        if self.place.is_some_and(|(window, _)| place.is_some_and(|(now, _)| now != window)) {
            self.proven = false;
            self.prompt = false;
        }
        self.place = place;
        self.states.clear();
        if seen.len() <= MAX_BYTES {
            self.states.push(seen.clone());
        }
        seen
    }

    /// The field was given `insert` in place of `delete` characters before
    /// the caret.
    pub fn wrote(&mut self, now: u64, delete: usize, insert: &str) {
        let Some(last) = self.states.last() else { return };
        let kept = last.char_indices().rev().nth(delete.wrapping_sub(1)).map_or(if delete == 0 { last.len() } else { 0 }, |(i, _)| i);
        if kept + insert.len() > MAX_BYTES {
            self.forget();
            return;
        }
        let next = format!("{}{insert}", &last[..kept]);
        self.states.push(next);
        self.at = now;
        if self.states.len() > MAX_STATES {
            self.states.remove(0);
        }
    }

    /// Whether the text last read may lack the last keys: the window answered
    /// with an earlier one and is not known to be late.
    pub fn unsure(&self) -> bool {
        self.behind && !self.proven
    }

    /// Whether to ask the window right after an edit (`asked`): one that is
    /// late does not show it yet, and is known for it at the next key.
    pub fn asks(&self) -> bool {
        !self.proven && !self.prompt && self.states.len() > 1
    }

    /// The window was read right after an edit.
    pub fn asked(&mut self) {
        self.prompt = !self.behind && !self.states.is_empty();
    }

    /// A key whose effect on the text is not known.
    pub fn forget(&mut self) {
        self.states.clear();
        self.behind = false;
    }

    /// Whether no text is known to count the next keys from.
    pub fn is_empty(&self) -> bool {
        self.states.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(t: &mut LateText, now: u64, seen: &str) -> String {
        t.read(Some((1, 0)), now, seen.into())
    }

    /// One whose window was late before.
    fn proven() -> LateText {
        LateText { proven: true, ..LateText::default() }
    }

    #[test]
    fn a_window_is_trusted_to_be_late_once_it_caught_up() {
        let mut t = LateText::default();
        read(&mut t, 0, "t");
        t.wrote(0, 0, "r");
        assert_eq!(read(&mut t, 20, "t"), "t");
        assert!(t.unsure());
        t.wrote(20, 0, "u");
        assert_eq!(read(&mut t, 40, "tr"), "tru");
        assert!(!t.unsure());
        t.forget();
        read(&mut t, 50, "a");
        t.wrote(50, 0, "b");
        assert_eq!(read(&mut t, 60, "a"), "ab");
        // Another window is not known yet.
        assert_eq!(t.read(Some((2, 0)), 70, "x".into()), "x");
        t.wrote(70, 0, "y");
        assert_eq!(t.read(Some((2, 0)), 80, "x".into()), "x");
        assert!(t.unsure());
    }

    #[test]
    fn asked_after_an_edit_a_late_window_is_known_by_the_next_key() {
        let mut t = LateText::default();
        assert!(!t.asks());
        read(&mut t, 0, "tie");
        t.wrote(0, 1, "ê");
        assert!(t.asks());
        assert_eq!(read(&mut t, 1, "tie"), "tie");
        t.asked();
        assert!(t.asks());
        assert_eq!(read(&mut t, 60, "tiê"), "tiê");
        assert!(!t.asks());
        t.wrote(60, 0, "n");
        assert_eq!(read(&mut t, 80, "tiê"), "tiên");

        let mut t = LateText::default();
        read(&mut t, 0, "tie");
        t.wrote(0, 1, "ê");
        read(&mut t, 1, "tiê");
        t.asked();
        assert!(!t.asks());
    }

    #[test]
    fn a_text_from_before_a_backspace_is_not_sure() {
        let mut t = LateText::default();
        read(&mut t, 0, "x vn");
        t.wrote(0, 1, "");
        read(&mut t, 20, "x vn");
        assert!(t.unsure());
        assert_eq!(read(&mut t, 40, "x v"), "x v");
        assert!(!t.unsure());
    }

    #[test]
    fn a_field_that_refuses_keys_is_taken_as_read() {
        let mut t = LateText::default();
        read(&mut t, 0, "x ");
        for i in 0..5 {
            t.wrote(i * 40, 0, "a");
            assert_eq!(read(&mut t, i * 40 + 20, "x "), "x ");
        }
        // Text read at once proves nothing either.
        t.forget();
        read(&mut t, 300, "a");
        t.wrote(300, 0, "b");
        assert_eq!(read(&mut t, 310, "ab"), "ab");
        t.wrote(310, 0, "c");
        assert_eq!(read(&mut t, 320, "ab"), "ab");
    }

    #[test]
    fn a_window_a_frame_late_is_read_as_the_keys_left_it() {
        let mut t = proven();
        assert_eq!(read(&mut t, 0, "x tie"), "x tie");
        t.wrote(0, 1, "ê");
        // `1` comes before the window shows the ê.
        assert_eq!(read(&mut t, 60, "x tie"), "x tiê");
        t.wrote(60, 2, "íê");
        assert_eq!(read(&mut t, 120, "x tiê"), "x tíê");
        assert_eq!(read(&mut t, 130, "x tíê"), "x tíê");
        // Shown once, an earlier text is the field's own.
        assert_eq!(read(&mut t, 140, "x tie"), "x tie");
    }

    #[test]
    fn a_text_that_stays_is_what_the_field_holds() {
        let mut t = proven();
        read(&mut t, 0, "12");
        // The field refused the letter.
        t.wrote(0, 0, "a");
        assert_eq!(read(&mut t, LATE_MS + 1, "12"), "12");
        assert_eq!(read(&mut t, LATE_MS + 2, "12"), "12");
    }

    #[test]
    fn another_text_or_window_is_taken_as_read() {
        let mut t = proven();
        read(&mut t, 0, "a");
        t.wrote(0, 0, "(");
        // The app closed the bracket or completed a word itself.
        assert_eq!(read(&mut t, 10, "a()"), "a()");
        t.wrote(10, 0, "b");
        assert_eq!(t.read(Some((2, 0)), 20, "a()".into()), "a()");
        t.wrote(20, 0, "c");
        t.forget();
        assert_eq!(t.read(Some((2, 0)), 30, "a()".into()), "a()");
    }

    #[test]
    fn a_click_may_have_moved_the_caret_back() {
        let mut t = proven();
        assert_eq!(t.read(Some((1, 0)), 0, "t".into()), "t");
        t.wrote(0, 0, "e");
        assert_eq!(t.read(Some((1, 1)), 20, "t".into()), "t");
        t.wrote(20, 0, "a");
        // Clicks no longer seen.
        assert_eq!(t.read(None, 30, "t".into()), "t");
        t.wrote(30, 0, "b");
        assert_eq!(t.read(None, 40, "t".into()), "t");
    }

    #[test]
    fn deleting_counts_characters() {
        let mut t = proven();
        read(&mut t, 0, "được");
        t.wrote(0, 4, "");
        assert_eq!(read(&mut t, 1, "được"), "");
        read(&mut t, 2, "ab");
        t.wrote(2, 9, "c");
        assert_eq!(read(&mut t, 3, "ab"), "c");
    }

    #[test]
    fn long_texts_are_not_followed() {
        let mut t = proven();
        let long = "a".repeat(MAX_BYTES + 1);
        assert_eq!(read(&mut t, 0, &long), long);
        t.wrote(0, 0, "b");
        assert_eq!(read(&mut t, 1, &long), long);
        // Nor one that grows too long.
        let near = "a".repeat(MAX_BYTES);
        read(&mut t, 2, &near);
        t.wrote(2, 0, "b");
        assert_eq!(read(&mut t, 3, &near), near);
    }
}
