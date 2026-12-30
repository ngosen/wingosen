//! Converting the text in the clipboard: what one press of the tray menu's item does with it.

use crate::convert::{ConvertSettings, convert, not_in_source};
use std::hash::{DefaultHasher, Hash, Hasher};

/// The clipboard as the last conversion left it. A second press would read its result as text in the
/// source charset again and spoil it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    length: usize,
    /// Not the text: it would stay in memory after the clipboard moved on.
    hash: u64,
    settings: ConvertSettings,
}

impl Written {
    pub fn new(text: &str, settings: &ConvertSettings) -> Self {
        Self { length: text.len(), hash: hash(text), settings: settings.clone() }
    }

    fn is_still(&self, text: &str) -> bool {
        self.length == text.len() && self.hash == hash(text)
    }

    /// Changing only the letter case can go on changing its own result: "ßeta", "SSeta", "Sseta".
    fn repeats(&self, settings: &ConvertSettings) -> bool {
        self.settings.to != settings.from || self.settings == *settings
    }
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Copied {
    Converted(String),
    NoText,
    /// The same in both charsets.
    Same,
    /// It has letters the source charset never writes.
    NotInSource,
    /// The last conversion's result, picked again.
    AlreadyConverted,
}

/// What to put in the clipboard for `text`. `ours`: nothing was copied since `last` was written. The
/// clipboard's sequence number does not tell: Windows 11 moves it with nothing copied.
pub fn convert_copied(text: &str, ours: bool, settings: &ConvertSettings, last: Option<&Written>) -> Copied {
    if text.is_empty() {
        return Copied::NoText;
    }
    if last.is_some_and(|l| ours && l.repeats(settings) && l.is_still(text)) {
        return Copied::AlreadyConverted;
    }
    if not_in_source(text, settings) {
        return Copied::NotInSource;
    }
    match convert(text, settings) {
        Some(new) if new != text => Copied::Converted(new),
        _ => Copied::Same,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convert::convert_settings;

    fn settings(from: &str, to: &str) -> ConvertSettings {
        convert_settings(Some(from), Some(to), None, None)
    }

    #[test]
    fn converts_from_the_chosen_charset() {
        let s = settings("TCVN3 (ABC)", "Unicode");
        assert_eq!(convert_copied("Céng hoµ x· héi", false, &s, None), Copied::Converted("Cộng hoà xã hội".into()));
        let s = settings("Unicode", "TCVN3 (ABC)");
        assert_eq!(convert_copied("Cộng hoà xã hội", false, &s, None), Copied::Converted("Céng hoµ x· héi".into()));
    }

    #[test]
    fn says_why_nothing_was_converted() {
        let s = settings("TCVN3 (ABC)", "Unicode");
        assert_eq!(convert_copied("", false, &s, None), Copied::NoText);
        assert_eq!(convert_copied("plan A-101", false, &s, None), Copied::Same);
        assert_eq!(convert_copied("Cộng hoà xã hội", false, &s, None), Copied::NotInSource);
    }

    #[test]
    fn a_second_press_leaves_the_result_alone() {
        let s = settings("Unicode", "TCVN3 (ABC)");
        let last = Written::new("cã", &s);
        // Read as Unicode once more it would change again.
        assert!(matches!(convert_copied("cã", true, &s, None), Copied::Converted(_)));
        assert_eq!(convert_copied("cã", true, &s, Some(&last)), Copied::AlreadyConverted);
    }

    #[test]
    fn a_new_copy_is_converted_even_with_the_same_text() {
        let s = settings("Unicode", "TCVN3 (ABC)");
        let last = Written::new("cã", &s);
        assert!(matches!(convert_copied("cã", false, &s, Some(&last)), Copied::Converted(_)));
        assert!(matches!(convert_copied("có", true, &s, Some(&last)), Copied::Converted(_)));
    }

    #[test]
    fn a_change_of_case_is_not_repeated() {
        let s = ConvertSettings { from: "Unicode".into(), to: "Unicode".into(), case: 4, strip_diacritics: false };
        let last = Written::new("SSeta", &s);
        assert!(matches!(convert_copied("SSeta", true, &s, None), Copied::Converted(_)));
        assert_eq!(convert_copied("SSeta", true, &s, Some(&last)), Copied::AlreadyConverted);
        let upper = ConvertSettings { case: 1, ..s };
        assert_eq!(convert_copied("SSeta", true, &upper, Some(&last)), Copied::Converted("SSETA".into()));
    }

    #[test]
    fn the_result_can_be_turned_back() {
        let last = Written::new("cã", &settings("Unicode", "TCVN3 (ABC)"));
        let back = settings("TCVN3 (ABC)", "Unicode");
        assert_eq!(convert_copied("cã", true, &back, Some(&last)), Copied::Converted("có".into()));
    }
}
