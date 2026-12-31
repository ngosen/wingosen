//! A tone key typed with the caret inside a word (`nh|anh` and `s`): the
//! whole word takes the tone, as Ngó Sen on Linux does after a click into a
//! word. Only a change of tone mark counts: a key that would change a letter
//! (`aa`, `w`, `dd`) or leave the word unread is inserted as typed.

use ngosen_bamboo::typing::{Key, Typing};

use crate::{MAX_WORD_CHARS, lists, settings};

/// The vowels with their five tone marks, the base vowel first.
const TONED: [&str; 24] = [
    "aàáảãạ", "ăằắẳẵặ", "âầấẩẫậ", "eèéẻẽẹ", "êềếểễệ", "iìíỉĩị", "oòóỏõọ", "ôồốổỗộ", "ơờớởỡợ", "uùúủũụ",
    "ưừứửữự", "yỳýỷỹỵ", "AÀÁẢÃẠ", "ĂẰẮẲẴẶ", "ÂẦẤẨẪẬ", "EÈÉẺẼẸ", "ÊỀẾỂỄỆ", "IÌÍỈĨỊ", "OÒÓỎÕỌ", "ÔỒỐỔỖỘ",
    "ƠỜỚỞỠỢ", "UÙÚỦŨỤ", "ƯỪỨỬỮỰ", "YỲÝỶỸỴ",
];

fn toneless(c: char) -> char {
    TONED.iter().find(|row| row.contains(c)).and_then(|row| row.chars().next()).unwrap_or(c)
}

/// The place of the tone mark of `word` in a row of `TONED`; None without one.
pub(crate) fn tone_of(word: &str) -> Option<usize> {
    word.chars().find_map(|c| TONED.iter().find_map(|row| row.chars().position(|v| v == c)).filter(|&n| n > 0))
}

/// The same for the tone a Telex or VNI key types.
pub(crate) fn tone_of_key(key: char) -> Option<usize> {
    ["f2", "s1", "r3", "x4", "j5"].iter().position(|keys| keys.contains(key.to_ascii_lowercase())).map(|n| n + 1)
}

/// `word` without its tone mark, letters otherwise as they are.
fn without_tone(word: &str) -> String {
    word.chars().map(toneless).collect()
}

/// The word `key` gives typed onto `word`, when that changes only its tone
/// mark: `nhanh` and `s` give `nhánh`, `nhánh` and `z` give `nhanh`, and
/// in VNI `nhanh` and `1` give `nhánh`. A key is a letter or a digit the
/// input method types with; VIQR's punctuation marks stay as typed. None
/// for a key the word takes as a letter, a word the engine does not read as
/// written, and output in a legacy charset, whose letters are not one
/// character each. The word is typed in an engine of its own, with no
/// abbreviations or learning, and ended with Space, so a word that Space
/// restores to its keys is not taken either.
pub fn retone_in_word(word: &str, key: char) -> Option<String> {
    if word.is_empty() || word.chars().count() > MAX_WORD_CHARS || !(key.is_ascii_alphabetic() || key.is_ascii_digit()) {
        return None;
    }
    let settings = settings();
    if settings.output_charset != "Unicode" {
        return None;
    }
    let mut t = Typing::new(&settings, &lists::lists());
    if key.is_ascii_digit() && !t.composes_with(Key::Char(key)) {
        return None;
    }
    t.rebuild(word);
    // The engine may move the tone mark to the placement set (`hòa` as
    // `hoà`), but not change a letter.
    if t.preedit().chars().count() != word.chars().count() || without_tone(t.preedit()) != without_tone(word) {
        return None;
    }
    t.key(Key::Char(key));
    t.key(Key::Char(' '));
    let mut out = t.take_commit();
    if out.ends_with(' ') {
        out.pop();
    } else {
        // Space was left to the field: the word is what the engine shows.
        out = t.preedit().to_owned();
    }
    (out != word && out.chars().count() == word.chars().count() && without_tone(&out) == without_tone(word)).then_some(out)
}

/// What a tone key does to the word around the caret, see `retone_around`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Around {
    /// The parts of the word before and after the caret, as the field has them.
    pub before: String,
    pub after: String,
    pub new: String,
    /// The caret in `new`, in characters.
    pub caret: usize,
    /// For the same key again; None when this one took the tone back.
    pub retoned: Option<Retoned>,
}

/// Plans `key` typed between `before` and `after`, the text on either side of
/// the caret: a change of the word's tone mark, or the tone `last` gave taken
/// back. None leaves the key as typed: at either end of a word, in a code
/// with digits, or where the key means a letter.
pub fn retone_around(before: &str, after: &str, key: char, last: Option<&Retoned>) -> Option<Around> {
    let head = crate::trailing_word(before).filter(|w| !w.is_empty())?;
    let end = after.char_indices().find(|&(_, c)| !crate::is_word_char(c)).map_or(after.len(), |(i, _)| i);
    let tail = &after[..end];
    if tail.is_empty() {
        return None;
    }
    let prev = before[..before.len() - head.len()].chars().next_back();
    let next = after[end..].chars().next();
    // A combining mark beside the word belongs to its letters.
    if prev.is_some_and(crate::joins_word) || next.is_some_and(crate::joins_word) || digit_beside_digits(key, prev, next) {
        return None;
    }
    let word = format!("{head}{tail}");
    if word.chars().count() > MAX_WORD_CHARS {
        return None;
    }
    let caret = head.chars().count();
    let (new, caret, retoned) = match last.and_then(|l| l.again(key, &word, caret)) {
        Some(old) => (old, caret + 1, None),
        None => {
            let new = retone_in_word(&word, key)?;
            (new.clone(), caret, Some(Retoned { key, old: word.clone(), new, caret }))
        }
    };
    Some(Around { before: head.to_owned(), after: tail.to_owned(), new, caret, retoned })
}

/// Whether a digit `key` goes into a word that touches digits, `before` and
/// `after` being the characters next to it: a code such as `TAN01`, where
/// the user means the digit, not a tone.
pub fn digit_beside_digits(key: char, before: Option<char>, after: Option<char>) -> bool {
    key.is_ascii_digit() && (before.is_some_and(|c| c.is_ascii_digit()) || after.is_some_and(|c| c.is_ascii_digit()))
}

/// A word retoned in place, kept so that the same key again takes it back
/// and types the letter, as Ngó Sen on Linux does: `nh|anh` and `s` give
/// `nh|ánh`, `s` again gives `nhs|anh`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Retoned {
    pub key: char,
    /// The word before the key.
    pub old: String,
    /// The word as the key left it.
    pub new: String,
    /// Characters of the word before the caret.
    pub caret: usize,
}

impl Retoned {
    /// What `key` does to `word`, with `caret` characters before the caret,
    /// right after this retone: the old word with the key's letter at the
    /// caret, or None when that is not this word or key.
    pub fn again(&self, key: char, word: &str, caret: usize) -> Option<String> {
        if !key.eq_ignore_ascii_case(&self.key) || word != self.new || caret != self.caret {
            return None;
        }
        let at = self.old.char_indices().nth(caret).map_or(self.old.len(), |(i, _)| i);
        Some(format!("{}{key}{}", &self.old[..at], &self.old[at..]))
    }

    /// Whether a field that shows this retone a little after it was sent
    /// may show `word` with `caret` characters before the caret: the word as
    /// it was or as it is now, the caret in the same place.
    pub fn shown_as(&self, word: &str, caret: usize) -> bool {
        caret == self.caret && (word == self.old || word == self.new)
    }
}

/// Keys that rewrite a word around the caret where the field takes no edit
/// after it (web content): Backspaces and Deletes, the text typed, then
/// steps left to where the caret was. The steps come last: a page that takes
/// the arrow keys for itself is left with the right text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyEdit {
    pub backspaces: usize,
    pub deletes: usize,
    pub insert: String,
    pub left: usize,
}

/// The keys that turn `old` into `new`, of the same length, the caret staying
/// `caret` characters into it. None when nothing changes, or for text whose
/// characters are not one caret step and one unit each.
pub fn key_edit(old: &str, new: &str, caret: usize) -> Option<KeyEdit> {
    let plain = |s: &str| s.chars().all(|c| c.len_utf16() == 1 && !('\u{300}'..='\u{36F}').contains(&c));
    if !plain(old) || !plain(new) || old.chars().count() != new.chars().count() {
        return None;
    }
    let e = crate::one_edit(old, new)?;
    let (start, end) = (e.start.min(caret), (e.start + e.len).max(caret));
    Some(KeyEdit {
        backspaces: caret - start,
        deletes: end - caret,
        insert: new.chars().skip(start).take(end - start).collect(),
        left: end - caret,
    })
}

/// Clicks as the host counts them, `(watch starts, presses)`: a pair that
/// differs from an earlier one tells that a click may have moved the caret.
pub type Clicks = (u32, u32);

/// Clicks when the host cannot watch them: they match no other.
pub const CLICKS_UNKNOWN: Clicks = (u32::MAX, u32::MAX);

/// Whether the caret was put where it is, by a navigation key or a click,
/// since text was last typed: a tone key inside a word retones it only
/// then. Typed on at the same spot, the letter is meant (`li|t` and `s`
/// for "list").
#[derive(Clone, Copy, Debug, Default)]
pub struct CaretGate {
    typed_at: Option<Clicks>,
}

impl CaretGate {
    /// Text was typed, with `clicks` as they stand.
    pub fn typed(&mut self, clicks: Clicks) {
        self.typed_at = Some(clicks);
    }

    /// A key moved the caret.
    pub fn moved(&mut self) {
        self.typed_at = None;
    }

    /// Whether the caret was placed, with `now` the clicks as they stand. A
    /// press inside a window may only scroll; Ngó Sen on Linux counts it as
    /// a move too.
    pub fn placed(&self, now: Clicks) -> bool {
        match self.typed_at {
            None => true,
            // A watch started again may have missed a click: unknown.
            Some(at) => at != CLICKS_UNKNOWN && now != CLICKS_UNKNOWN && now.0 == at.0 && now.1 != at.1,
        }
    }
}

/// Tells the rest of a suggestion shown after the caret from text the user
/// put the caret into, in a field that shows both the same way.
#[derive(Clone, Copy, Debug, Default)]
pub struct AfterCaret {
    moved: bool,
    inside: bool,
}

impl AfterCaret {
    /// The user put the caret where it is.
    pub fn moved(&mut self) {
        self.moved = true;
    }

    /// Whether the caret is inside a word, given whether a letter follows
    /// it. That holds from a move that put the caret before a letter until
    /// none follows; a letter that shows up while typing is a suggestion's.
    pub fn inside_word(&mut self, letter_follows: bool) -> bool {
        if std::mem::take(&mut self.moved) || !letter_follows {
            self.inside = letter_follows;
        }
        self.inside
    }
}

/// Whether the key with virtual-key code `vk`, with Ctrl and Shift as held,
/// changes the text at the caret without typing it: Ctrl+V, X, Y, Z,
/// Shift+Insert and Delete. Text written there is typed, as by a letter.
pub fn shortcut_edits(vk: usize, ctrl: bool, shift: bool) -> bool {
    match vk {
        0x56 | 0x58 | 0x59 | 0x5A => ctrl,
        0x2D => shift && !ctrl,
        0x2E => true,
        _ => false,
    }
}

/// Whether the key with virtual-key code `vk` moves the caret, whatever the
/// modifiers: Page Up/Down, End, Home and the arrows. Shortcuts such as
/// Ctrl+C leave it where it is.
pub fn moves_caret(vk: usize) -> bool {
    (0x21..=0x28).contains(&vk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_key_is_planned_from_the_text_around_the_caret() {
        let plan = |before: &str, after: &str, key| retone_around(before, after, key, None);
        let p = plan("xin ti", "êng, em", 's').unwrap();
        assert_eq!((p.before.as_str(), p.after.as_str(), p.new.as_str(), p.caret), ("ti", "êng", "tiếng", 2));
        // The same key again takes it back and types the letter.
        let p = retone_around("nh", "anh", 's', None).unwrap();
        let again = retone_around("nh", "ánh", 's', p.retoned.as_ref()).unwrap();
        assert_eq!((again.new.as_str(), again.caret, again.retoned), ("nhsanh", 3, None));
        // Elsewhere, or after another key, it is a tone key as any other.
        assert_eq!(retone_around("nhá", "nh", 's', p.retoned.as_ref()), None);
        assert_eq!(retone_around("nh", "ánh", 'f', p.retoned.as_ref()).unwrap().new, "nhành");
        // Either end of a word, a letter, a word that is not Vietnamese.
        for (before, after, key) in [("xin ", "anh", 's'), ("nhanh", " em", 's'), ("nh", "nh", 'a'), ("te", "st", 's'), ("", "", 's')] {
            assert_eq!(plan(before, after, key), None, "{before}|{after} + {key}");
        }
        // A letter with its mark apart is not one character.
        assert_eq!(plan("nh", "a\u{301}nh", 's'), None);
    }

    #[test]
    fn a_suggestion_is_not_a_word_the_caret_is_inside() {
        let mut after = AfterCaret::default();
        // A new field: the caret counts as placed, nothing follows it.
        after.moved();
        assert!(!after.inside_word(false));
        // The suggestion shows up while typing, goes and comes back.
        assert!(!after.inside_word(true));
        assert!(!after.inside_word(false));
        assert!(!after.inside_word(true));
    }

    #[test]
    fn a_caret_moved_into_a_word_stays_inside_it() {
        let mut after = AfterCaret::default();
        after.moved();
        assert!(after.inside_word(true));
        assert!(after.inside_word(true), "typing on at the same spot");
        // Moved to the end, where a suggestion shows up.
        after.moved();
        assert!(!after.inside_word(false));
        assert!(!after.inside_word(true));
    }

    #[test]
    fn a_tone_key_retones_the_word() {
        assert_eq!(retone_in_word("nhanh", 's').as_deref(), Some("nhánh"));
        assert_eq!(retone_in_word("tôi", 'j').as_deref(), Some("tội"));
        assert_eq!(retone_in_word("lam", 'f').as_deref(), Some("làm"));
        // Space ends the word, and a word that is not one goes back to its keys.
        assert_eq!(retone_in_word("toi", 'j'), None);
        assert_eq!(retone_in_word("viêt", 'j').as_deref(), Some("việt"));
        assert_eq!(retone_in_word("NHANH", 'S').as_deref(), Some("NHÁNH"));
        assert_eq!(retone_in_word("Nhanh", 's').as_deref(), Some("Nhánh"));
        assert_eq!(retone_in_word("đang", 'f').as_deref(), Some("đàng"));
    }

    #[test]
    fn another_tone_replaces_the_one_there() {
        assert_eq!(retone_in_word("nhánh", 'f').as_deref(), Some("nhành"));
        assert_eq!(retone_in_word("nhánh", 'z').as_deref(), Some("nhanh"));
    }

    #[test]
    fn keys_that_change_letters_are_letters() {
        for (word, key) in [("nhanh", 'a'), ("nhanh", 'w'), ("dang", 'd'), ("tieng", 'e'), ("nhanh", 'z'), ("nhanh", 'k')] {
            assert_eq!(retone_in_word(word, key), None, "{word} + {key}");
        }
    }

    #[test]
    fn the_same_tone_again_is_a_letter() {
        assert_eq!(retone_in_word("nhánh", 's'), None);
    }

    #[test]
    fn words_that_are_not_vietnamese_stay() {
        for word in ["test", "nhsanh", "abc", "string"] {
            assert_eq!(retone_in_word(word, 's'), None, "{word}");
        }
    }

    #[test]
    fn non_letters_never_retone() {
        assert_eq!(retone_in_word("nhanh", '1'), None);
        assert_eq!(retone_in_word("", 's'), None);
    }

    #[test]
    fn a_digit_into_a_code_stays_a_digit() {
        assert!(digit_beside_digits('2', None, Some('0')));
        assert!(digit_beside_digits('1', Some('9'), Some(' ')));
        assert!(!digit_beside_digits('1', Some(' '), None));
        assert!(!digit_beside_digits('s', None, Some('0')));
    }

    #[test]
    fn tones_are_read_off_each_vowel() {
        assert_eq!(without_tone("Nhánh Việt ĐƯỢC"), "Nhanh Viêt ĐƯƠC");
    }

    #[test]
    fn a_caret_move_opens_the_gate() {
        let mut g = CaretGate::default();
        assert!(g.placed((1, 0)), "nothing typed yet");
        g.typed((1, 0));
        assert!(!g.placed((1, 0)), "typed on at the same spot");
        assert!(g.placed((1, 1)), "a click since");
        assert!(!g.placed((2, 1)), "the watch started again: a click may be missed");
        assert!(!g.placed(CLICKS_UNKNOWN));
        g.moved();
        assert!(g.placed((1, 0)));
        g.typed(CLICKS_UNKNOWN);
        assert!(!g.placed((1, 1)), "clicks not watched when typed");
    }

    #[test]
    fn only_navigation_keys_move_the_caret() {
        for vk in [0x21, 0x22, 0x23, 0x24, 0x25, 0x26, 0x27, 0x28] {
            assert!(moves_caret(vk), "{vk:#x}");
        }
        // C (Ctrl+C), Escape, Delete, Enter, Tab, F5.
        for vk in [0x43, 0x1B, 0x2E, 0x0D, 0x09, 0x74] {
            assert!(!moves_caret(vk), "{vk:#x}");
        }
    }

    /// What a field shows after `key_edit`'s keys, the caret as `|`.
    fn press(old: &str, new: &str, caret: usize) -> String {
        let e = key_edit(old, new, caret).unwrap();
        let mut text: Vec<char> = old.chars().collect();
        text.splice(caret - e.backspaces..caret + e.deletes, e.insert.chars());
        text.insert(caret - e.backspaces + e.insert.chars().count() - e.left, '|');
        text.into_iter().collect()
    }

    #[test]
    fn keys_rewrite_the_word_and_put_the_caret_back() {
        assert_eq!(press("nhanh", "nhánh", 1), "n|hánh");
        assert_eq!(press("nhanh", "nhánh", 2), "nh|ánh");
        assert_eq!(press("nhanh", "nhánh", 3), "nhá|nh");
        assert_eq!(press("nhánh", "nhanh", 4), "nhan|h");
        // The mark moves to the other vowel, the caret between them too.
        assert_eq!(press("hòa", "hoá", 1), "h|oá");
        assert_eq!(press("hòa", "hoá", 2), "ho|á");
        // No arrow key with the letter before the caret.
        assert_eq!(key_edit("nhanh", "nhánh", 4).map(|e| (e.backspaces, e.deletes, e.left)), Some((2, 0, 0)));
        assert_eq!(key_edit("nhanh", "nhanh", 2), None);
        assert_eq!(key_edit("nhanh", "nhsanh", 2), None);
        assert_eq!(key_edit("a\u{301}n", "ann", 1), None);
    }

    #[test]
    fn a_late_field_shows_the_old_or_the_new_word() {
        let r = Retoned { key: 's', old: "nhanh".into(), new: "nhánh".into(), caret: 2 };
        assert!(r.shown_as("nhanh", 2) && r.shown_as("nhánh", 2));
        assert!(!r.shown_as("nhanh", 3) && !r.shown_as("nhnh", 2) && !r.shown_as("thanh", 2));
    }

    #[test]
    fn editing_shortcuts_type() {
        for vk in [0x56, 0x58, 0x59, 0x5A] {
            assert!(shortcut_edits(vk, true, false), "Ctrl+{vk:#x}");
            assert!(!shortcut_edits(vk, false, true), "Shift+{vk:#x} types a capital");
        }
        assert!(shortcut_edits(0x2D, false, true), "Shift+Insert");
        assert!(!shortcut_edits(0x2D, true, false), "Ctrl+Insert copies");
        assert!(shortcut_edits(0x2E, false, false), "Delete");
        // C (Ctrl+C), A (Ctrl+A), F (Ctrl+F).
        for vk in [0x43, 0x41, 0x46] {
            assert!(!shortcut_edits(vk, true, false), "{vk:#x}");
        }
    }

    #[test]
    fn either_tone_placement_is_read() {
        // Telex settings place the mark old or new; the word is read either way.
        let got = retone_in_word("hòa", 's');
        assert!(matches!(got.as_deref(), Some("hóa" | "hoá")), "{got:?}");
        let got = retone_in_word("hoà", 's');
        assert!(matches!(got.as_deref(), Some("hóa" | "hoá")), "{got:?}");
    }

    #[test]
    fn the_same_key_again_takes_the_tone_back() {
        let r = Retoned { key: 's', old: "nhanh".into(), new: "nhánh".into(), caret: 2 };
        assert_eq!(r.again('s', "nhánh", 2).as_deref(), Some("nhsanh"));
        assert_eq!(r.again('S', "nhánh", 2).as_deref(), Some("nhSanh"));
        assert_eq!(r.again('f', "nhánh", 2), None);
        assert_eq!(r.again('s', "nhánh", 3), None);
        assert_eq!(r.again('s', "nhành", 2), None);
        let end = Retoned { key: 'j', old: "toi".into(), new: "tọi".into(), caret: 3 };
        assert_eq!(end.again('j', "tọi", 3).as_deref(), Some("toij"));
    }
}
