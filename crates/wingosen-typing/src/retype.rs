//! Cứu chữ: the keys typed while Vietnamese was off, typed again with marks
//! when it is switched on, as on Linux. Windows has no box yet to say that
//! Esc puts them back, so only text that is surely Vietnamese
//! changes: every word takes marks and none is a common English word. On
//! 10,000 English words weighted by use, 0.6% would still change (13% with
//! Linux's rule alone), while 78% of one-word and 63% of two-word runs from
//! Vietnamese comments are rescued (79% and 64% with Linux's rule).

use std::collections::HashSet;
use std::sync::OnceLock;

use ngosen_bamboo::typing::{Key, Typing};

use crate::{TypingSettings, lists, settings};

/// Most keys kept, about a sentence; older ones are dropped a word at a time.
pub const MAX_KEPT: usize = 200;

// SCOWL's most common English words (size 10), see its .license file.
const COMMON_ENGLISH: &str = include_str!("../data/common-english.txt");

fn common_english() -> &'static HashSet<&'static str> {
    static SET: OnceLock<HashSet<&'static str>> = OnceLock::new();
    SET.get_or_init(|| COMMON_ENGLISH.lines().filter(|l| !l.is_empty()).collect())
}

/// The keys typed into one field while Vietnamese was off, as far as they
/// are known to be the text before the caret.
#[derive(Debug, Default)]
pub struct KeptKeys {
    keys: String,
    field: Option<usize>,
}

impl KeptKeys {
    /// `ch` was typed into `field`. Only printable ASCII is kept: any other
    /// character starts over, as does a key in another field.
    pub fn typed(&mut self, field: usize, ch: char) {
        if self.field != Some(field) {
            self.clear();
            self.field = Some(field);
        }
        if !(ch == ' ' || ch.is_ascii_graphic()) {
            self.clear();
            return;
        }
        self.keys.push(ch);
        if self.keys.len() > MAX_KEPT {
            // Whole words go, so what is kept still starts a word.
            let from = self.keys.len() - MAX_KEPT;
            match self.keys[from..].find(' ') {
                Some(i) => drop(self.keys.drain(..from + i + 1)),
                None => self.clear(),
            }
        }
    }

    /// Backspace in `field` took the last key back.
    pub fn back(&mut self, field: usize) {
        if self.field == Some(field) {
            self.keys.pop();
        } else {
            self.clear();
        }
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    pub fn clear(&mut self) {
        self.keys.clear();
        self.field = None;
    }

    /// The keys kept for `field`, if any, forgetting them.
    pub fn take(&mut self, field: usize) -> Option<String> {
        let kept = self.field.take() == Some(field);
        let keys = std::mem::take(&mut self.keys);
        (kept && !keys.is_empty()).then_some(keys)
    }
}

/// What `keys` become typed with the current settings, when every word of
/// the result has marks, even once the word ends (the engine brings English
/// words back then), and no word typed is a common English word. No macros,
/// chat abbreviations or Đoán dấu: only the keys as typed.
pub fn retyped(keys: &str) -> Option<String> {
    retyped_with(keys, &settings())
}

fn retyped_with(keys: &str, settings: &TypingSettings) -> Option<String> {
    // VIQR's marks are punctuation (`no?yes`, `cat.txt`): English typed with
    // them cannot be told from Vietnamese.
    if settings.input_method.contains("VIQR") {
        return None;
    }
    let english = runs(keys, |c| c.is_ascii_alphanumeric())
        .any(|w| common_english().contains(w.to_ascii_lowercase().as_str()));
    // Microsoft layout types ă â ê ô from the digits: a number is left as typed.
    let numbers = keys.split_whitespace().any(|w| !w.contains(|c: char| c.is_ascii_alphabetic()));
    if english || numbers {
        return None;
    }
    // The words as the engine typed them, split where it split them and
    // where it committed them: a word left without marks fails (`#456` in
    // Microsoft layout commits `Ê4`, then `56` as typed).
    let commits = type_keys(keys, settings);
    let marked = {
        let mut words = commits.iter().flat_map(|c| runs(c, char::is_alphanumeric)).peekable();
        words.peek().is_some() && words.all(|w| !w.is_ascii())
    };
    marked.then(|| commits.concat())
}

/// The runs of `text` made of characters that are `in_word`: punctuation
/// between words is checked on each side (`http://test.com` holds `test`).
fn runs(text: &str, in_word: impl Fn(char) -> bool) -> impl Iterator<Item = &str> {
    text.split(move |c: char| !in_word(c)).filter(|w| !w.is_empty())
}

/// `keys` typed into an empty field, as the engine commits it, the last
/// word ended as at a Space.
fn type_keys(keys: &str, settings: &TypingSettings) -> Vec<String> {
    // A pure run of keys: the core follows words that start with `/` itself.
    let settings = TypingSettings { raw_after_slash: crate::raw_after_slash_on(), ..settings.clone() };
    let mut t = Typing::new(&settings, &lists());
    let mut out = Vec::new();
    for ch in keys.chars() {
        let took = t.key(Key::Char(ch));
        let commit = t.take_commit();
        // A key the engine leaves to the field (a word that starts with `/`)
        // is typed as it is after what it committed.
        out.push(if took { commit } else { format!("{commit}{ch}") });
    }
    if !keys.ends_with(' ') {
        t.key(Key::Char(' '));
        let mut last = t.take_commit();
        last.pop();
        out.push(last);
    }
    out.retain(|c| !c.is_empty());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn telex(keys: &str) -> Option<String> {
        retyped_with(keys, &TypingSettings::default())
    }

    fn vni(keys: &str) -> Option<String> {
        retyped_with(keys, &TypingSettings { input_method: "VNI".into(), ..TypingSettings::default() })
    }

    #[test]
    fn vietnamese_typed_while_off_is_retyped() {
        assert_eq!(telex("tieengs vieetj").as_deref(), Some("tiếng việt"));
        assert_eq!(telex("tieengs vieetj ").as_deref(), Some("tiếng việt "));
        assert_eq!(telex("Tieengs Vieetj").as_deref(), Some("Tiếng Việt"));
        assert_eq!(telex("ddi ddaau, vieetj.").as_deref(), Some("đi đâu, việt."));
        assert_eq!(vni("tie61ng vie65t").as_deref(), Some("tiếng việt"));
    }

    #[test]
    fn words_inside_punctuation_are_checked_too() {
        assert_eq!(telex("http://test.com"), None);
        assert_eq!(telex("this/tieengs"), None);
        assert_eq!(telex("vieetj/nam"), None);
        assert_eq!(telex("vieetj/nawm").as_deref(), Some("việt/năm"));
    }

    #[test]
    fn words_are_split_where_the_engine_splits_them() {
        let ms = TypingSettings { input_method: "Microsoft layout".into(), ..settings() };
        assert_eq!(retyped_with("c]m", &ms).as_deref(), Some("cơm"));
        assert_eq!(retyped_with("#456", &ms), None);
        assert_eq!(retyped_with("1", &ms), None);
        assert_eq!(retyped_with("c]m 2026", &ms), None);
    }

    #[test]
    fn viqr_is_left_alone() {
        for method in ["VIQR", "Telex + VNI + VIQR"] {
            let viqr = TypingSettings { input_method: method.into(), ..settings() };
            for keys in ["to^i", "no?yes", "cat.txt", "tieengs\\vieetj"] {
                assert_eq!(retyped_with(keys, &viqr), None, "{method}: {keys}");
            }
        }
        let both = TypingSettings { input_method: "Telex + VNI".into(), ..settings() };
        assert_eq!(retyped_with("tieengs vie65t", &both).as_deref(), Some("tiếng việt"));
    }

    #[test]
    fn a_change_without_marks_is_no_rescue() {
        // Telex takes the second `s` as undoing the first: `tiengs`, no mark.
        assert_eq!(telex("tiesngs"), None);
    }

    #[test]
    fn common_english_stays() {
        // Each of these takes marks in Telex: `thí`, `tét`, `í`, `há`.
        for keys in ["this", "check this", "test", "is", "has", "this."] {
            assert_eq!(telex(keys), None, "{keys}");
        }
    }

    #[test]
    fn a_word_without_marks_leaves_all_as_typed() {
        // Words the engine brings back to English once they end.
        assert_eq!(telex("less"), None);
        assert_eq!(telex("tieengs less"), None);
        // A number takes no marks.
        assert_eq!(telex("nawm 2026"), None);
        assert_eq!(telex("toi vieetj"), None);
        assert_eq!(telex(""), None);
        assert_eq!(telex("   "), None);
    }

    #[test]
    fn keys_are_kept_per_field() {
        let mut k = KeptKeys::default();
        for c in "vieetx".chars() {
            k.typed(1, c);
        }
        k.back(1);
        k.typed(1, 'j');
        assert_eq!(k.take(1).as_deref(), Some("vieetj"));
        assert_eq!(k.take(1), None);

        // A key in another field starts over.
        k.typed(1, 'a');
        k.typed(2, 'b');
        assert_eq!(k.take(1), None);
        k.typed(1, 'a');
        k.typed(2, 'b');
        assert_eq!(k.take(2).as_deref(), Some("b"));

        // Backspace in another field, or a key that is not ASCII, forgets.
        k.typed(1, 'a');
        k.back(2);
        assert_eq!(k.take(1), None);
        k.typed(1, 'a');
        k.typed(1, 'é');
        assert_eq!(k.take(1), None);
    }

    #[test]
    fn too_many_keys_drop_whole_words() {
        let mut k = KeptKeys::default();
        let word = "abcdefghi ";
        for _ in 0..(MAX_KEPT / word.len() + 1) {
            for c in word.chars() {
                k.typed(1, c);
            }
        }
        let kept = k.take(1).unwrap();
        assert!(kept.len() <= MAX_KEPT);
        assert!(kept.starts_with("abc"), "{kept}");

        // One word longer than the limit is dropped whole.
        for _ in 0..=MAX_KEPT {
            k.typed(1, 'a');
        }
        assert_eq!(k.take(1), None);
    }
}
