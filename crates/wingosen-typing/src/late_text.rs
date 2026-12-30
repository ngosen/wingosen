//! The text before the caret in a window that draws its own fields, some of
//! which answer with what their last frame showed (Opencode): read too soon,
//! the text lacks the last keys, and a rewrite counted on it would delete the
//! wrong letters. The keys tell what it must be by then.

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
            // A window does not go back to an earlier frame.
            self.states.drain(..shown);
            return self.states[self.states.len() - 1].clone();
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

    /// A key whose effect on the text is not known.
    pub fn forget(&mut self) {
        self.states.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(t: &mut LateText, now: u64, seen: &str) -> String {
        t.read(Some((1, 0)), now, seen.into())
    }

    #[test]
    fn a_window_a_frame_late_is_read_as_the_keys_left_it() {
        let mut t = LateText::default();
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
        let mut t = LateText::default();
        read(&mut t, 0, "12");
        // The field refused the letter.
        t.wrote(0, 0, "a");
        assert_eq!(read(&mut t, LATE_MS + 1, "12"), "12");
        assert_eq!(read(&mut t, LATE_MS + 2, "12"), "12");
    }

    #[test]
    fn another_text_or_window_is_taken_as_read() {
        let mut t = LateText::default();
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
        let mut t = LateText::default();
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
        let mut t = LateText::default();
        read(&mut t, 0, "được");
        t.wrote(0, 4, "");
        assert_eq!(read(&mut t, 1, "được"), "");
        read(&mut t, 2, "ab");
        t.wrote(2, 9, "c");
        assert_eq!(read(&mut t, 3, "ab"), "c");
    }

    #[test]
    fn long_texts_are_not_followed() {
        let mut t = LateText::default();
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
