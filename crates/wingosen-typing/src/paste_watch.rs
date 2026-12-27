//! Tells when a macro's text pasted into a field shows there. A busy app may
//! paste long after it was asked to, and until then the clipboard has to hold
//! the text.

use crate::slash::breaks_word;

/// Characters kept from before the abbreviation, on top of the text's own
/// length: with a copy of the text just before it, the new one still shows.
const LEAD: usize = 40;
/// Characters a last line needs to tell the text by itself: fewer may be what
/// the user typed meanwhile.
const LAST_LINE: usize = 4;

/// The field as it was before the abbreviation is erased and the text pasted.
#[derive(Clone, Debug)]
pub struct PasteWatch {
    /// The text before the abbreviation, spaces and line breaks left out: a
    /// web editor may show them its own way.
    lead: String,
    key: String,
    /// The text pasted, the same way.
    text: String,
    /// `lead` goes back to the start of the field.
    whole: bool,
    /// The text's last line, for editors that show input methods the caret's
    /// line only (VS Code) or change the text. None when it stood in the field
    /// already.
    last_line: Option<String>,
    /// UTF-16 units before the caret where the last line counts. An older copy
    /// that was out of reach stays outside when the abbreviation goes.
    near: usize,
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

/// The end of `text`, at most `most` UTF-16 units.
fn tail(text: &str, most: usize) -> &str {
    let mut left = most;
    let start = text.char_indices().rev().take_while(|(_, c)| {
        let fits = c.len_utf16() <= left;
        left = left.saturating_sub(c.len_utf16());
        fits
    });
    &text[start.last().map_or(text.len(), |(at, _)| at)..]
}

fn bare(text: &str) -> String {
    text.chars().filter(|&c| !breaks_word(c)).collect()
}

impl PasteWatch {
    /// UTF-16 units to read before the caret, here and at `shows`.
    pub fn units(key: &str, text: &str) -> usize {
        2 * units(text) + units(key) + 4 * LEAD
    }

    /// `before`: the text before the caret, the abbreviation at its end. None
    /// when it is not there: the field does not tell what it shows.
    pub fn new(before: &str, key: &str, text: &str) -> Option<Self> {
        let whole = units(before) < Self::units(key, text);
        let mut lead = bare(before.strip_suffix(key)?);
        let bare_text = bare(text);
        let most = bare_text.chars().count() + LEAD;
        let extra = lead.chars().count().saturating_sub(most);
        if extra > 0 {
            lead = lead.chars().skip(extra).collect();
        }
        let last_line = text
            .lines()
            .map(bare)
            .rfind(|line| !line.is_empty())
            .filter(|line| line.chars().count() >= LAST_LINE && !bare(before).contains(line.as_str()));
        Some(Self { lead, key: bare(key), text: bare_text, whole: whole && extra == 0, last_line, near: 2 * units(text) + 2 * LEAD })
    }

    /// Whether `before`, the text before the caret now, holds the text pasted.
    /// Not just anything new: a key typed meanwhile may come first.
    pub fn shows(&self, before: &str) -> bool {
        if self.last_line.as_ref().is_some_and(|line| bare(tail(before, self.near)).contains(line.as_str())) {
            return true;
        }
        let now = bare(before);
        let rest = if self.whole {
            now.strip_prefix(&self.lead)
        } else {
            now.rfind(&self.lead).map(|at| &now[at + self.lead.len()..])
        };
        // What is left of the abbreviation may hold a short text too.
        rest.is_some_and(|rest| !self.text.is_empty() && !self.key.starts_with(rest) && rest.contains(self.text.as_str()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "Dòng một\n\nDòng ba";

    fn watch(before: &str) -> PasteWatch {
        PasteWatch::new(before, "#brief", TEXT).unwrap()
    }

    #[test]
    fn the_abbreviation_being_erased_is_not_the_text() {
        for lead in ["", "Chào anh, ", "a\u{a0}", "\u{200b}"] {
            let w = watch(&format!("{lead}#brief"));
            for left in ["#brief", "#brie", "#", ""] {
                assert!(!w.shows(&format!("{lead}{left}")), "{lead:?} {left:?}");
            }
            assert!(w.shows(&format!("{lead}{TEXT}")), "{lead:?}");
            // With keys typed since, and line breaks the editor's own way.
            assert!(w.shows(&format!("{lead}Dòng một\r\n\r\nDòng ba anh nhé")));
        }
    }

    #[test]
    fn a_space_the_editor_changes_or_drops_is_not_the_text() {
        let w = watch("a #brief");
        assert!(!w.shows("a\u{a0}") && !w.shows("a"));
        // Less than before: the user or the app took text away.
        assert!(!watch("abc #brief").shows("ab"));
    }

    #[test]
    fn a_second_copy_of_the_text_shows() {
        let before = format!("{TEXT} ");
        let w = watch(&format!("{before}#brief"));
        assert!(!w.shows(&before));
        assert!(w.shows(&format!("{before}{TEXT}")));
        // In a long field, where only its end is read.
        let long = "x y ".repeat(200) + &before;
        let units = PasteWatch::units("#brief", TEXT);
        let end = |s: &str| s.chars().rev().take(units).collect::<Vec<_>>().into_iter().rev().collect::<String>();
        let w = PasteWatch::new(&end(&format!("{long}#brief")), "#brief", TEXT).unwrap();
        assert!(!w.shows(&end(&long)) && !w.shows(&end(&format!("{long}#br"))));
        assert!(w.shows(&end(&format!("{long}{TEXT}"))));
    }

    #[test]
    fn a_key_typed_before_the_text_is_not_the_text() {
        let w = watch("Intro #brief");
        assert!(!w.shows("Intro .") && !w.shows("Intro Dòng một"));
        assert!(w.shows(&format!("Intro .{TEXT}")));
        // A last line this short is no sign of the text.
        assert!(!PasteWatch::new("#brief", "#brief", "Dòng một\n.").unwrap().shows("."));
    }

    #[test]
    fn text_that_begins_the_abbreviation_is_not_taken_for_it() {
        for text in ["a\nb", "\n", " \n "] {
            let w = PasteWatch::new("Intro abc", "abc", text).unwrap();
            for left in ["abc", "ab", "a", "", "."] {
                assert!(!w.shows(&format!("Intro {left}")), "{text:?} {left:?}");
            }
        }
        assert!(PasteWatch::new("abc", "abc", "a\nbx").unwrap().shows("a\nbx"));
    }

    #[test]
    fn an_older_copy_coming_into_reach_is_not_the_text() {
        let units = PasteWatch::units("#brief", TEXT);
        let end = |s: &str| s.chars().skip(s.chars().count().saturating_sub(units)).collect::<String>();
        // Its first letter is just out of reach until the abbreviation goes.
        let lead = format!("Dòng ba{}", "x".repeat(units - "òng ba#brief".chars().count()));
        let w = PasteWatch::new(&end(&format!("{lead}#brief")), "#brief", TEXT).unwrap();
        assert!(end(&lead).contains("Dòng ba"));
        assert!(!w.shows(&end(&lead)));
        assert!(w.shows(&end(&format!("{lead}{TEXT}"))));
    }

    #[test]
    fn an_editor_that_changes_the_text_still_shows_its_last_line() {
        let w = PasteWatch::new("a #brief", "#brief", "- một\n- hai ba").unwrap();
        assert!(w.shows("a • một\n- hai ba"));
    }

    #[test]
    fn an_editor_may_show_the_last_line_only() {
        let w = watch("a #brief");
        assert!(w.shows("Dòng ba ") && !w.shows("Dòng"));
        // One that stood there before tells nothing.
        assert!(!watch("Dòng ba #brief").shows("Dòng ba "));
    }

    #[test]
    fn a_field_that_does_not_show_the_abbreviation_is_not_watched() {
        assert!(PasteWatch::new("", "#brief", TEXT).is_none());
        assert!(PasteWatch::new("brief", "#brief", TEXT).is_none());
    }
}
