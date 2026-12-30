//! Converting the text in the clipboard: what one press of the tray menu's item does with it.

use crate::convert::{ConvertSettings, convert, not_in_source};
use std::hash::{DefaultHasher, Hash, Hasher};

/// The clipboard as the last conversion left it. A second press would read its result as text in the
/// source charset again and spoil it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    sequence: u32,
    length: usize,
    /// Not the text: it would stay in memory after the clipboard moved on.
    hash: u64,
    charset: String,
}

impl Written {
    /// `sequence`: the clipboard's number right after `text` was put there, 0 when Windows gives none.
    pub fn new(sequence: u32, text: &str, settings: &ConvertSettings) -> Self {
        Self { sequence, length: text.len(), hash: hash(text), charset: settings.to.clone() }
    }

    fn is_still(&self, sequence: u32, text: &str) -> bool {
        self.sequence != 0 && self.sequence == sequence && self.length == text.len() && self.hash == hash(text)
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
    /// The last conversion's result, which is not in the source charset.
    AlreadyConverted,
}

/// What to put in the clipboard for `text`, copied under the number `sequence`.
pub fn convert_copied(text: &str, sequence: u32, settings: &ConvertSettings, last: Option<&Written>) -> Copied {
    if text.is_empty() {
        return Copied::NoText;
    }
    if last.is_some_and(|l| l.charset != settings.from && l.is_still(sequence, text)) {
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
        assert_eq!(convert_copied("Céng hoµ x· héi", 1, &s, None), Copied::Converted("Cộng hoà xã hội".into()));
        let s = settings("Unicode", "TCVN3 (ABC)");
        assert_eq!(convert_copied("Cộng hoà xã hội", 1, &s, None), Copied::Converted("Céng hoµ x· héi".into()));
    }

    #[test]
    fn says_why_nothing_was_converted() {
        let s = settings("TCVN3 (ABC)", "Unicode");
        assert_eq!(convert_copied("", 1, &s, None), Copied::NoText);
        assert_eq!(convert_copied("plan A-101", 1, &s, None), Copied::Same);
        assert_eq!(convert_copied("Cộng hoà xã hội", 1, &s, None), Copied::NotInSource);
    }

    #[test]
    fn a_second_press_leaves_the_result_alone() {
        let s = settings("Unicode", "TCVN3 (ABC)");
        let Copied::Converted(new) = convert_copied("có", 4, &s, None) else { panic!() };
        // Read as Unicode once more it would change again.
        assert!(matches!(convert_copied(&new, 9, &s, None), Copied::Converted(_)));
        let last = Written::new(6, &new, &s);
        assert_eq!(convert_copied(&new, 6, &s, Some(&last)), Copied::AlreadyConverted);
    }

    #[test]
    fn a_new_copy_is_converted_even_with_the_same_text() {
        let s = settings("Unicode", "TCVN3 (ABC)");
        let last = Written::new(6, "cã", &s);
        assert!(matches!(convert_copied("cã", 7, &s, Some(&last)), Copied::Converted(_)));
        // Another program wrote between our write and the reading of the number.
        assert!(matches!(convert_copied("có", 6, &s, Some(&last)), Copied::Converted(_)));
        // Windows gives no number: nothing can be told from it.
        let last = Written::new(0, "cã", &s);
        assert!(matches!(convert_copied("cã", 0, &s, Some(&last)), Copied::Converted(_)));
    }

    #[test]
    fn the_result_can_be_turned_back() {
        let last = Written::new(6, "cã", &settings("Unicode", "TCVN3 (ABC)"));
        let back = settings("TCVN3 (ABC)", "Unicode");
        assert_eq!(convert_copied("cã", 6, &back, Some(&last)), Copied::Converted("có".into()));
    }
}
