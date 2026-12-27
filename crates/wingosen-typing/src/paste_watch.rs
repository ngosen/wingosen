//! Tells when a macro's text pasted into a field shows there. A busy app may
//! paste long after it was asked to, and until then the clipboard has to hold
//! the text.

use crate::slash::breaks_word;

/// Characters kept from before the abbreviation, on top of the text's own
/// length: with a copy of the text just before it, the new one still shows.
const LEAD: usize = 40;

/// The field as it was before the abbreviation is erased and the text pasted.
#[derive(Clone, Debug)]
pub struct PasteWatch {
    /// The text before the abbreviation, spaces and line breaks left out: a
    /// web editor may show them its own way.
    lead: String,
    key: String,
    /// `lead` goes back to the start of the field.
    whole: bool,
    /// The text's last line, for editors that show input methods the caret's
    /// line only (VS Code). None when it stood in the field already.
    last_line: Option<String>,
}

fn bare(text: &str) -> String {
    text.chars().filter(|&c| !breaks_word(c)).collect()
}

impl PasteWatch {
    /// UTF-16 units to read before the caret, here and at `shows`.
    pub fn units(key: &str, text: &str) -> usize {
        let len = |s: &str| s.encode_utf16().count();
        2 * len(text) + len(key) + 4 * LEAD
    }

    /// `before`: the text before the caret, the abbreviation at its end. None
    /// when it is not there: the field does not tell what it shows.
    pub fn new(before: &str, key: &str, text: &str) -> Option<Self> {
        let whole = before.encode_utf16().count() < Self::units(key, text);
        let mut lead = bare(before.strip_suffix(key)?);
        let most = bare(text).chars().count() + LEAD;
        let extra = lead.chars().count().saturating_sub(most);
        if extra > 0 {
            lead = lead.chars().skip(extra).collect();
        }
        let last_line = text.lines().map(bare).rfind(|line| !line.is_empty()).filter(|line| !bare(before).contains(line.as_str()));
        Some(Self { lead, key: bare(key), whole: whole && extra == 0, last_line })
    }

    /// Whether `before`, the text before the caret now, holds more than what
    /// is left of the abbreviation while it is erased.
    pub fn shows(&self, before: &str) -> bool {
        let now = bare(before);
        if self.last_line.as_ref().is_some_and(|line| now.contains(line.as_str())) {
            return true;
        }
        let rest = if self.whole {
            now.strip_prefix(&self.lead)
        } else {
            now.rfind(&self.lead).map(|at| &now[at + self.lead.len()..])
        };
        rest.is_some_and(|rest| !self.key.starts_with(rest))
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
