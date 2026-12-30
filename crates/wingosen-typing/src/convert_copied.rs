//! Converting the text in the clipboard: what one press of the tray menu's item does with it.

use crate::convert::{ConvertSettings, convert, join_shapes, not_in_source};
use crate::detect_charset::detect_charset;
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
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Copied {
    Converted {
        text: String,
        /// The charset it was read in: the chosen one, or another it surely is in.
        from: String,
    },
    NoText,
    /// The same in both charsets.
    Same,
    /// It has letters the source charset never writes.
    NotInSource,
    /// The last conversion's result, picked again.
    AlreadyConverted,
    /// It is in the target charset as it is.
    InTarget,
}

/// What to put in the clipboard for `text`. `ours`: nothing was copied since `last` was written. The
/// clipboard's sequence number does not tell: Windows 11 moves it with nothing copied.
pub fn convert_copied(text: &str, ours: bool, settings: &ConvertSettings, last: Option<&Written>) -> Copied {
    if text.is_empty() {
        return Copied::NoText;
    }
    let mut settings = settings.clone();
    let mut in_target = false;
    if let Some(last) = last.filter(|l| ours && l.is_still(text)) {
        // The chosen source no longer matters: the result is in the charset it was written in.
        settings.from = last.settings.from.clone();
        if last.settings == settings || last.settings.to == settings.to && !settings.changes_letters() {
            return Copied::AlreadyConverted;
        }
        settings.from = last.settings.to.clone();
    } else if let Some(found) = detect_charset(text, &settings.from) {
        settings.from = found;
        in_target = settings.from == settings.to && !settings.changes_letters();
    }
    if not_in_source(text, &settings) {
        return Copied::NotInSource;
    }
    // Text with some marks apart may have others joined.
    if in_target && settings.from != "Unicode tổ hợp" {
        return Copied::InTarget;
    }
    let joined = (settings.from == "Unicode tổ hợp").then(|| join_shapes(text));
    match convert(joined.as_deref().unwrap_or(text), &settings) {
        Some(new) if new != text => Copied::Converted { text: new, from: settings.from },
        _ if in_target => Copied::InTarget,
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

    fn converted(text: &str, from: &str) -> Copied {
        Copied::Converted { text: text.into(), from: from.into() }
    }

    #[test]
    fn a_text_surely_in_another_charset_is_read_in_it() {
        let s = settings("TCVN3 (ABC)", "Unicode");
        assert_eq!(convert_copied("Coäng hoaø xaõ hoäi", false, &s, None), converted("Cộng hoà xã hội", "VNI Windows"));
        // "có" in VNI, "cú" in TCVN3: as chosen.
        assert_eq!(convert_copied("có", false, &s, None), converted("cú", "TCVN3 (ABC)"));
    }

    #[test]
    fn a_text_already_in_the_target_is_left_alone() {
        let s = settings("Unicode", "TCVN3 (ABC)");
        assert_eq!(convert_copied("Céng hoµ x· héi", false, &s, None), Copied::InTarget);
    }

    #[test]
    fn unicode_letters_followed_by_marks_are_joined() {
        let s = settings("Unicode tổ hợp", "Unicode");
        let apart = convert("Cộng hoà xã hội", &settings("Unicode", "Unicode tổ hợp")).unwrap();
        assert_eq!(convert_copied(&apart, false, &s, None), converted("Cộng hoà xã hội", "Unicode tổ hợp"));
        let s = settings("TCVN3 (ABC)", "VNI Windows");
        assert_eq!(convert_copied(&apart, false, &s, None), converted("Coäng hoaø xaõ hoäi", "Unicode tổ hợp"));
    }

    #[test]
    fn converts_from_the_chosen_charset() {
        let s = settings("TCVN3 (ABC)", "Unicode");
        assert_eq!(convert_copied("Céng hoµ x· héi", false, &s, None), converted("Cộng hoà xã hội", "TCVN3 (ABC)"));
        let s = settings("Unicode", "TCVN3 (ABC)");
        assert_eq!(convert_copied("Cộng hoà xã hội", false, &s, None), converted("Céng hoµ x· héi", "Unicode"));
    }

    #[test]
    fn says_why_nothing_was_converted() {
        let s = settings("TCVN3 (ABC)", "Unicode");
        assert_eq!(convert_copied("", false, &s, None), Copied::NoText);
        assert_eq!(convert_copied("plan A-101", false, &s, None), Copied::Same);
        assert_eq!(convert_copied("Cộng hoà xã hội", false, &s, None), Copied::InTarget);
        assert_eq!(convert_copied("Phở 24", false, &s, None), Copied::NotInSource);
    }

    #[test]
    fn a_second_press_leaves_the_result_alone() {
        let s = settings("Unicode", "TCVN3 (ABC)");
        let last = Written::new("cã", &s);
        // Read as Unicode once more it would change again.
        assert!(matches!(convert_copied("cã", true, &s, None), Copied::Converted { .. }));
        assert_eq!(convert_copied("cã", true, &s, Some(&last)), Copied::AlreadyConverted);
    }

    #[test]
    fn a_new_copy_is_converted_even_with_the_same_text() {
        let s = settings("Unicode", "TCVN3 (ABC)");
        let last = Written::new("cã", &s);
        assert!(matches!(convert_copied("cã", false, &s, Some(&last)), Copied::Converted { .. }));
        assert!(matches!(convert_copied("có", true, &s, Some(&last)), Copied::Converted { .. }));
    }

    #[test]
    fn a_change_of_case_is_not_repeated() {
        let s = ConvertSettings { from: "Unicode".into(), to: "Unicode".into(), case: 4, strip_diacritics: false };
        let last = Written::new("SSeta", &s);
        assert!(matches!(convert_copied("SSeta", true, &s, None), Copied::Converted { .. }));
        assert_eq!(convert_copied("SSeta", true, &s, Some(&last)), Copied::AlreadyConverted);
        let source_only = ConvertSettings { from: "VNI Windows".into(), ..s.clone() };
        assert_eq!(convert_copied("SSeta", true, &source_only, Some(&last)), Copied::AlreadyConverted);
        let upper = ConvertSettings { case: 1, ..s };
        assert_eq!(convert_copied("SSeta", true, &upper, Some(&last)), converted("SSETA", "Unicode"));
    }

    #[test]
    fn every_mark_apart_is_joined_in_either_order() {
        let s = settings("TCVN3 (ABC)", "VNI Windows");
        // "Xin chào, không lạnh, Mặt" as a Mac writes it: the dot stands before the breve.
        let mac = "Xin cha\u{300}o, kho\u{302}ng la\u{323}nh, Ma\u{323}\u{306}t";
        assert_eq!(convert_copied(mac, false, &s, None), converted("Xin chaøo, khoâng laïnh, Maët", "Unicode tổ hợp"));
    }

    #[test]
    fn marks_partly_apart_are_all_put_apart() {
        let s = settings("TCVN3 (ABC)", "Unicode tổ hợp");
        let apart = convert("Cộng hoà xã hội chủ nghĩa", &settings("Unicode", "Unicode tổ hợp")).unwrap();
        let mixed = "Cộng hoà xã hội chu\u{309} nghĩa";
        assert_eq!(convert_copied(mixed, false, &s, None), converted(&apart, "Unicode tổ hợp"));
        assert_eq!(convert_copied(&apart, false, &s, None), Copied::InTarget);
    }

    #[test]
    fn a_text_in_two_charsets_is_refused() {
        let s = settings("Unicode", "TCVN3 (ABC)");
        assert_eq!(convert_copied("Céng hoµ x· héi — Việt Nam", false, &s, None), Copied::NotInSource);
    }

    #[test]
    fn a_change_of_case_reads_the_text_in_its_own_charset() {
        let s = ConvertSettings { case: 1, ..settings("Unicode", "Unicode") };
        let copied = convert_copied("Coäng hoaø xaõ hoäi", false, &s, None);
        assert_eq!(copied, converted("CỘNG HOÀ XÃ HỘI", "VNI Windows"));
    }

    #[test]
    fn the_result_can_go_on_to_another_charset() {
        let last = Written::new("Cộng hoà xã hội", &settings("TCVN3 (ABC)", "Unicode"));
        let s = settings("TCVN3 (ABC)", "VNI Windows");
        let copied = convert_copied("Cộng hoà xã hội", true, &s, Some(&last));
        assert_eq!(copied, converted("Coäng hoaø xaõ hoäi", "Unicode"));
    }

    #[test]
    fn a_text_in_the_target_still_changes_case() {
        let s = ConvertSettings { case: 1, ..settings("TCVN3 (ABC)", "Unicode") };
        assert_eq!(convert_copied("Cộng hoà xã hội", false, &s, None), converted("CỘNG HOÀ XÃ HỘI", "Unicode"));
        assert_eq!(convert_copied("CỘNG HOÀ XÃ HỘI", false, &s, None), Copied::Same);
    }

    #[test]
    fn the_result_can_be_turned_back() {
        let last = Written::new("cã", &settings("Unicode", "TCVN3 (ABC)"));
        let back = settings("TCVN3 (ABC)", "Unicode");
        assert_eq!(convert_copied("cã", true, &back, Some(&last)), converted("có", "TCVN3 (ABC)"));
    }
}
