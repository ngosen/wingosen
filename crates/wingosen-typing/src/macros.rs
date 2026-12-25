//! The user's macros (gõ tắt): an abbreviation typed and ended with Space or
//! punctuation becomes its text. The settings window stores the table as
//! lines of "abbreviation<TAB>text"; this module decides which lines are
//! used, so the window and the input method agree.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use ngosen_bamboo::typing::Macros;

use crate::{MAX_WORD_CHARS, is_word_char};

/// Longest text an abbreviation may give, in characters.
pub const MAX_TEXT_CHARS: usize = 500;

/// Most lines the table may hold.
pub const MAX_ENTRIES: usize = 2000;

/// Whether `Macros` (a DWORD, unset meaning on, as on Linux) turns macros on.
pub fn macros_on(value: Option<u32>) -> bool {
    value != Some(0)
}

/// Whether `CapitalizeMacros` (a DWORD, unset meaning on, as on Linux) gives
/// the text the case the abbreviation was typed in.
pub fn capitalize_macros(value: Option<u32>) -> bool {
    value != Some(0)
}

/// Letters other than a to z that Vietnamese typing makes. The engine
/// matches the word as shown, so "đc" is typed as "ddc".
pub const VIETNAMESE_LETTERS: &str =
    "àáảãạăằắẳẵặâầấẩẫậđèéẻẽẹêềếểễệìíỉĩịòóỏõọôồốổỗộơờớởỡợùúủũụưừứửữựỳýỷỹỵ";

/// A letter the supported keyboard and input methods can type.
fn typable_letter(c: char) -> bool {
    c.is_ascii_alphabetic() || c.to_lowercase().all(|l| VIETNAMESE_LETTERS.contains(l))
}

/// Keyboard symbols a macro key may hold, as on Linux: not a space, which
/// ends the key, nor a colon, which parts key from text in macro files.
pub const KEY_SYMBOLS: &str = ",;.\"'!?<>=+-*/\\_~`@#$%^&(){}[]|";

/// A key with symbols or digits, as `>=` for ≥, `g.h` for GitHub or `h2o`:
/// maybe mixed with plain letters, the keys as typed. A word ends at each of
/// them here, so such a key is replaced once Space ends it. A line starting
/// with # or ; is a comment in macro files.
pub fn symbol_key(key: &str) -> bool {
    !key.starts_with(['#', ';'])
        && key.chars().any(|c| KEY_SYMBOLS.contains(c) || c.is_ascii_digit())
        && key.chars().all(|c| KEY_SYMBOLS.contains(c) || c.is_ascii_alphanumeric())
}

/// An abbreviation the input method can expand: letters that can be typed,
/// or a key with symbols or digits (`symbol_key`).
pub fn valid_abbreviation(key: &str) -> bool {
    let n = key.chars().count();
    (1..=MAX_WORD_CHARS).contains(&n)
        && (key.chars().all(|c| is_word_char(c) && typable_letter(c)) || symbol_key(key))
}

/// A control character, or the Unicode line and paragraph separators.
fn breaks_line(c: char) -> bool {
    c.is_control() || c == '\u{2028}' || c == '\u{2029}'
}

/// A text the input method may type: one line, no control characters. A
/// line break would run a half-typed command in a terminal.
pub fn valid_text(text: &str) -> bool {
    let n = text.chars().count();
    // Measurement build only: line feeds pass, to see what each app does with them.
    (1..=4 * MAX_TEXT_CHARS).contains(&n) && !text.chars().any(|c| c != '\n' && breaks_line(c))
}

/// The usable entries of the stored lines, in order. A line is the
/// abbreviation, a tab and the text; lines that are not valid are left out.
/// Abbreviations match without case, as in the engine: of two that differ
/// only in case the later line wins, as on Linux.
pub fn parse_table<S: AsRef<str>>(lines: &[S]) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    // Where each key, lower-cased, sits in `out`.
    let mut at: HashMap<String, usize> = HashMap::new();
    for line in lines.iter().take(MAX_ENTRIES) {
        let Some((key, text)) = line.as_ref().split_once('\t') else { continue };
        if !valid_abbreviation(key) || !valid_text(text) {
            continue;
        }
        let entry = (key.to_string(), text.to_string());
        match at.get(&key.to_lowercase()) {
            Some(&i) => out[i] = entry,
            None => {
                at.insert(key.to_lowercase(), out.len());
                out.push(entry);
            }
        }
    }
    out
}

/// The strings of a REG_MULTI_SZ value: UTF-16 strings, each ended by a nul,
/// the list ended by an empty one.
pub fn split_multi_sz(data: &[u16]) -> Vec<String> {
    data.split(|&c| c == 0)
        .take_while(|s| !s.is_empty())
        .map(String::from_utf16_lossy)
        .collect()
}

#[derive(Clone, PartialEq, Eq)]
struct Source {
    on: bool,
    capitalize: bool,
    lines: Vec<String>,
}

struct Shared {
    source: Option<Source>,
    macros: Option<Macros>,
    /// The keys with symbols or digits, looked up when Space ends one
    /// (`symbol_text`).
    symbols: Option<Macros>,
    /// Those keys, in lowercase.
    symbol_keys: Vec<String>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { source: None, macros: None, symbols: None, symbol_keys: Vec::new() });

/// Counts changes to the shared macros; a word compares it with the one it
/// last gave its engine.
static GENERATION: AtomicU64 = AtomicU64::new(1);

/// Takes up the table as read from the settings. Builds the macros again
/// only when something changed, so a setting saved elsewhere costs nothing.
pub fn set_macros(on: bool, capitalize: bool, lines: Vec<String>) {
    let source = Source { on, capitalize, lines };
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    if shared.source.as_ref() == Some(&source) {
        return;
    }
    let table = parse_table(&source.lines);
    shared.symbol_keys = table.iter().filter(|(key, _)| source.on && symbol_key(key)).map(|(key, _)| key.to_lowercase()).collect();
    let (entries, symbols) = split_entries(table);
    shared.macros = (source.on && !entries.is_empty()).then(|| Macros::new(entries, source.capitalize));
    shared.symbols = (source.on && !symbols.is_empty()).then(|| Macros::new(symbols, source.capitalize));
    shared.source = Some(source);
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// Tells every word to give its engine the expansions again.
pub(crate) fn bump() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

pub(crate) fn generation() -> u64 {
    GENERATION.load(Ordering::SeqCst)
}

/// The keys the words' engines get, and the keys with symbols or digits,
/// which only the lookup engine gets (`symbol_text`).
fn split_entries(entries: Vec<(String, String)>) -> (Vec<(String, String)>, Vec<(String, String)>) {
    let (symbols, words) = entries.into_iter().partition(|(key, _)| symbol_key(key));
    let symbols: Vec<(String, String)> = symbols;
    (words, symbols.into_iter().map(|(key, text)| (lookup_key(&key), text)).collect())
}

/// The lookup engine takes only keys that hold a symbol. A colon, which no
/// key may hold, marks one with digits alone, on both sides of the lookup.
fn lookup_key(key: &str) -> String {
    let marked = !key.chars().any(|c| KEY_SYMBOLS.contains(c));
    if marked { format!("{key}:") } else { key.into() }
}

/// Whether any key with symbols or digits may be replaced.
pub fn symbol_keys_on() -> bool {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner).symbols.is_some()
}

/// Whether a key with symbols or digits starts with `start`: more keys may
/// make it (`h2o.vn` where `h2o` is a key too).
pub fn symbol_key_starts(start: &str) -> bool {
    let start = start.to_lowercase();
    SHARED.lock().unwrap_or_else(PoisonError::into_inner).symbol_keys.iter().any(|key| key.starts_with(&start))
}

thread_local! {
    /// An engine for looking keys with symbols up, with only those keys:
    /// given to the words' engines they would hold back their fixes (a key
    /// `w.x` keeps `nguoif w` as typed). Remade when the settings or the
    /// table change.
    static LOOKUP: std::cell::RefCell<Option<(u64, crate::TypingSettings, ngosen_bamboo::typing::Typing)>> =
        const { std::cell::RefCell::new(None) };
}

/// The text a key with symbols, as typed (`g.h`, `G.H`), gives: in the
/// case the key was typed in when the table says so, `$DATE` and `$TIME`
/// filled in. None when no such key is on.
pub fn symbol_text(key: &str) -> Option<String> {
    if !symbol_key(key) {
        return None;
    }
    // One snapshot: `set_macros` changes the table and its generation under
    // this lock.
    let (symbols, generation) = {
        let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        (shared.symbols.clone()?, generation())
    };
    let settings = crate::settings();
    LOOKUP.with(|cell| {
        let mut cell = cell.borrow_mut();
        let fresh = cell.as_ref().is_some_and(|(g, s, _)| *g == generation && *s == settings);
        if !fresh {
            let mut typing = ngosen_bamboo::typing::Typing::new(&settings, &crate::lists::lists());
            typing.set_macros(Some(&symbols));
            *cell = Some((generation, settings, typing));
        }
        cell.as_ref().and_then(|(_, _, typing)| typing.symbol_macro_text(&lookup_key(key)))
    })
}

pub(crate) fn current() -> Option<Macros> {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner).macros.clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(all: &[&str]) -> Vec<String> {
        all.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn a_key_is_made_of_letters_the_keyboard_types() {
        assert!(valid_abbreviation("vn"));
        assert!(valid_abbreviation("đc"));
        assert!(valid_abbreviation("ĐT"));
        assert!(valid_abbreviation("bằng"));
        // Letters no supported input method makes from a US keyboard.
        assert!(!valid_abbreviation("ß"));
        assert!(!valid_abbreviation("naïve"));
        assert!(!valid_abbreviation("ñ"));
    }

    #[test]
    fn a_full_table_keeps_its_order() {
        let mut all: Vec<String> = (0..MAX_ENTRIES).map(|i| format!("{}\tt{i}", key_for(i))).collect();
        // The last line replaces the first, in its place.
        all[MAX_ENTRIES - 1] = format!("{}\tlast", key_for(0).to_uppercase());
        let table = parse_table(&all);
        assert_eq!(table.len(), MAX_ENTRIES - 1);
        assert_eq!(table[0], (key_for(0).to_uppercase(), "last".to_string()));
        assert_eq!(table[1].0, key_for(1));
    }

    /// A distinct key of letters for each number.
    fn key_for(mut i: usize) -> String {
        let mut key = String::new();
        loop {
            key.push((b'a' + (i % 26) as u8) as char);
            i /= 26;
            if i == 0 {
                return key;
            }
        }
    }

    #[test]
    fn lines_that_cannot_expand_are_left_out() {
        let table = parse_table(&lines(&[
            "vn\tViệt Nam",
            // A space ends the key.
            // A colon parts key from text in macro files; # and ; start comments.
            "a:b\tx",
            "#todo\tx",
            ";;\tx",
            // Letters in a key with symbols are the plain keys typed.
            "đ.t\tđiện thoại",
            "ko dau\tkhông dấu",
            "dc\t",
            // A line break would run a half-typed command in a terminal.
            "nl\tdòng một\ndòng hai",
            "ls\tdòng một\u{2028}dòng hai",
            "ps\tđoạn một\u{2029}đoạn hai",
            // The first tab splits; a second one is a control character.
            "tab\tmột\thai",
            "no tab here",
            "\tkhông có chữ tắt",
            // Letters with marks are letters.
            "đc\tđược",
        ]));
        let keys: Vec<&str> = table.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(keys, ["vn", "đc"]);
    }

    #[test]
    fn a_key_may_be_symbols_mixed_with_plain_letters() {
        for key in [">=", "+-", "g.h", "c/o", "(c)", "a>b", "vn.com", "@gm", "G.H", "1/2", "->", "h2o", "1iqios", "123", "aa1"] {
            assert!(valid_abbreviation(key), "{key}");
        }
        for key in ["v n", "a:b", "≥", "a\tb", "#todo", ";;", "đ.t", "g.h ", "đ1", ""] {
            assert!(!valid_abbreviation(key), "{key}");
        }
        assert!(valid_abbreviation(&">".repeat(MAX_WORD_CHARS)));
        assert!(!valid_abbreviation(&">".repeat(MAX_WORD_CHARS + 1)));
        let table = parse_table(&lines(&[">=\t≥", "g.h\tGitHub"]));
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn keys_with_symbols_go_to_the_lookup_engine_only() {
        let (words, symbols) = split_entries(parse_table(&lines(&["vn\tViệt Nam", "w.x\tX", "1w\tY"])));
        assert_eq!(words, [("vn".to_string(), "Việt Nam".to_string())]);
        assert_eq!(symbols.len(), 2);
    }

    #[test]
    fn of_two_keys_that_differ_in_case_the_later_wins_in_place() {
        let table = parse_table(&lines(&["vn\tViệt Nam", "hn\tHà Nội", "VN\tVIỆT NAM"]));
        let want = [("VN", "VIỆT NAM"), ("hn", "Hà Nội")].map(|(k, t)| (k.to_string(), t.to_string()));
        assert_eq!(table, want);
    }

    /// A distinct run of letters for each number.
    fn letters(mut n: usize) -> String {
        let mut s = String::new();
        loop {
            s.push((b'a' + (n % 26) as u8) as char);
            n /= 26;
            if n == 0 {
                return s;
            }
        }
    }

    #[test]
    fn limits_are_what_the_window_checks() {
        assert!(valid_abbreviation(&"a".repeat(MAX_WORD_CHARS)));
        assert!(!valid_abbreviation(&"a".repeat(MAX_WORD_CHARS + 1)));
        assert!(valid_text(&"ơ".repeat(MAX_TEXT_CHARS)));
        assert!(!valid_text(&"ơ".repeat(MAX_TEXT_CHARS + 1)));
        let many: Vec<String> = (0..MAX_ENTRIES + 5).map(|i| format!("{}\tx", letters(i))).collect();
        assert_eq!(parse_table(&many).len(), MAX_ENTRIES);
    }

    #[test]
    fn multi_sz_splits_at_each_nul_and_stops_at_the_empty_string() {
        let mut data: Vec<u16> = "vn\tViệt Nam".encode_utf16().collect();
        data.push(0);
        data.extend("hn\tHà Nội".encode_utf16());
        data.extend([0, 0]);
        data.extend("after the end".encode_utf16());
        assert_eq!(split_multi_sz(&data), ["vn\tViệt Nam", "hn\tHà Nội"]);
        assert!(split_multi_sz(&[0]).is_empty());
        assert!(split_multi_sz(&[]).is_empty());
    }
}
