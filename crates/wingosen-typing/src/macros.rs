//! The user's macros (gõ tắt): an abbreviation typed and ended with Space or
//! punctuation becomes its text. The settings window stores the table as
//! lines of "abbreviation<TAB>text"; this module decides which lines are
//! used, so the window and the input method agree.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};

use ngosen_bamboo::typing::Macros;

use crate::{MAX_WORD_CHARS, is_word_char};

/// Longest text an abbreviation may give, in characters; the same on Linux.
pub const MAX_TEXT_CHARS: usize = 2000;

/// Longest text a line of the table holds: versions up to 1.7 leave out a
/// longer one, and lose it when they save the table.
const MAX_LINE_CHARS: usize = 500;

/// A text longer than this, in UTF-16 units, is pasted: Telegram takes no
/// more than 256 at once from an input method.
const MAX_TYPED_UNITS: usize = 250;

/// Most lines the table may hold.
pub const MAX_ENTRIES: usize = 2000;

/// When a macro expands, as on Linux.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Scope {
    #[default]
    Both,
    Vietnamese,
    English,
}

/// A macro of the user's: the abbreviation, its text, and when it expands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Macro(pub String, pub String, pub Scope);

impl From<(String, String)> for Macro {
    fn from((key, text): (String, String)) -> Self {
        Macro(key, text, Scope::Both)
    }
}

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
/// them here, so such a key is replaced once Space ends it.
pub fn symbol_key(key: &str) -> bool {
    key.chars().any(|c| KEY_SYMBOLS.contains(c) || c.is_ascii_digit())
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

/// A text an abbreviation may give: no control characters but line feeds.
pub fn valid_text(text: &str) -> bool {
    let n = text.chars().count();
    (1..=MAX_TEXT_CHARS).contains(&n)
        && !text.chars().any(|c| c != '\n' && breaks_line(c))
        && text.chars().any(|c| c != '\n')
}

/// Whether a text goes in one piece through the clipboard. Typed, a line
/// break would send half a message in a chat and Telegram would cut a long
/// text.
pub fn pasted(text: &str) -> bool {
    text.contains('\n') || text.encode_utf16().count() > MAX_TYPED_UNITS
}

/// The table as it is stored, each part a list of its own. An earlier version
/// reads and saves only the parts it knows, so what it does not know outlives
/// it and never expands there in the wrong kind of typing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StoredTable {
    /// "abbreviation<TAB>text", for macros that expand while typing Vietnamese.
    pub lines: Vec<String>,
    /// Those of them with several lines or a long text, which versions up to
    /// 1.7 would drop: the place in the table, a tab and the line.
    pub apart: Vec<String>,
    /// Macros for typing English only, with their places too.
    pub english: Vec<String>,
    /// The abbreviations, in lower case, for typing Vietnamese only.
    pub vietnamese: Vec<String>,
}

pub fn split_table(table: &[Macro]) -> StoredTable {
    let mut stored = StoredTable::default();
    for (i, Macro(key, text, scope)) in table.iter().enumerate() {
        if *scope == Scope::Vietnamese {
            stored.vietnamese.push(key.to_lowercase());
        }
        if *scope == Scope::English {
            stored.english.push(format!("{i}\t{key}\t{text}"));
        } else if text.contains('\n') || text.chars().count() > MAX_LINE_CHARS {
            stored.apart.push(format!("{i}\t{key}\t{text}"));
        } else {
            stored.lines.push(format!("{key}\t{text}"));
        }
    }
    stored
}

/// The usable macros of the stored parts, in their order. An abbreviation an
/// earlier version added while one for English had it is the later choice.
pub fn stored_table(stored: StoredTable) -> Vec<Macro> {
    let StoredTable { lines, apart, mut english, vietnamese } = stored;
    let line_key = |line: &str| line.split_once('\t').map(|(key, _)| key.to_lowercase());
    let placed_key = |entry: &str| entry.split_once('\t').and_then(|(_, line)| line_key(line));
    let taken: HashSet<_> = lines.iter().filter_map(|l| line_key(l)).chain(apart.iter().filter_map(|e| placed_key(e))).collect();
    english.retain(|e| placed_key(e).is_some_and(|key| !taken.contains(&key)));
    let only_english: HashSet<_> = english.iter().filter_map(|e| placed_key(e)).collect();
    let only_vietnamese: HashSet<_> = vietnamese.into_iter().collect();
    parse_table(&join_table(lines, &[apart, english].concat()))
        .into_iter()
        .map(|(key, text)| {
            let small = key.to_lowercase();
            let scope = if only_english.contains(&small) {
                Scope::English
            } else if only_vietnamese.contains(&small) {
                Scope::Vietnamese
            } else {
                Scope::Both
            };
            Macro(key, text, scope)
        })
        .collect()
}

/// The macros that expand while typing English: those for it only, and with
/// `both` those for either.
pub fn english_table(stored: StoredTable, both: bool) -> Vec<(String, String)> {
    stored_table(stored)
        .into_iter()
        .filter(|m| m.2 == Scope::English || (both && m.2 == Scope::Both))
        .map(|m| (m.0, m.1))
        .collect()
}

/// The lines of the whole table from its two stored parts. Of two with one
/// key, as after an earlier version changed the lines, the one kept apart
/// stays: its text is the harder one to write again.
pub fn join_table(lines: Vec<String>, apart: &[String]) -> Vec<String> {
    let key_of = |line: &str| line.split_once('\t').map(|(key, _)| key.to_lowercase());
    let mut placed: Vec<(usize, &str)> = apart
        .iter()
        .filter_map(|entry| {
            let (place, line) = entry.split_once('\t')?;
            Some((place.parse().ok()?, line))
        })
        .collect();
    if placed.is_empty() {
        return lines;
    }
    placed.sort_by_key(|(place, _)| *place);
    let keys: HashSet<_> = placed.iter().filter_map(|(_, line)| key_of(line)).collect();
    let mut rest = lines.into_iter().filter(|line| key_of(line).is_none_or(|key| !keys.contains(&key)));
    let mut out: Vec<String> = Vec::new();
    for (place, line) in placed {
        while out.len() < place
            && let Some(next) = rest.next()
        {
            out.push(next);
        }
        out.push(line.to_string());
    }
    out.extend(rest);
    out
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
    /// The macros whose text is pasted (`pasted`).
    pastes: Option<Macros>,
    english: Option<English>,
}

/// The macros for typing English, all looked up by the keys typed.
struct English {
    table: Vec<(String, String)>,
    capitalize: bool,
    macros: Macros,
    /// Their keys, in lowercase.
    keys: Vec<String>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared { source: None, macros: None, symbols: None, symbol_keys: Vec::new(), pastes: None, english: None });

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
    let pastes: Vec<_> =
        table.iter().filter(|(_, text)| pasted(text)).map(|(key, text)| (paste_key(key), text.clone())).collect();
    shared.pastes = (source.on && !pastes.is_empty()).then(|| Macros::new(pastes, source.capitalize));
    // Without line breaks here, no route that types can send one.
    let (entries, symbols) = split_entries(table.into_iter().filter(|(_, text)| !text.contains('\n')).collect());
    shared.macros = (source.on && !entries.is_empty()).then(|| Macros::new(entries, source.capitalize));
    shared.symbols = (source.on && !symbols.is_empty()).then(|| Macros::new(symbols, source.capitalize));
    shared.source = Some(source);
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// Takes up the macros for typing English (`english_table`); none when off.
pub fn set_english_macros(capitalize: bool, table: Vec<(String, String)>) {
    let mut shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    let same = match &shared.english {
        Some(now) => now.capitalize == capitalize && now.table == table,
        None => table.is_empty(),
    };
    if same {
        return;
    }
    shared.english = (!table.is_empty()).then(|| English {
        capitalize,
        macros: Macros::new(table.iter().map(|(key, text)| (paste_key(key), text.clone())), capitalize),
        keys: table.iter().map(|(key, _)| key.to_lowercase()).collect(),
        table,
    });
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// Whether any macro may expand while typing English.
pub fn english_macros_on() -> bool {
    SHARED.lock().unwrap_or_else(PoisonError::into_inner).english.is_some()
}

/// `symbol_key_starts` for the macros for typing English.
pub fn english_key_starts(start: &str) -> bool {
    let start = start.to_lowercase();
    let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    shared.english.as_ref().is_some_and(|e| e.keys.iter().any(|key| key.starts_with(&start)))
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

/// A key the lookup engine takes for any abbreviation: a colon marks it, and
/// a Vietnamese letter, which it does not take, becomes a plain one of the
/// same case with its number behind a colon.
fn paste_key(key: &str) -> String {
    let mut out = String::new();
    for c in key.chars() {
        if c.is_ascii() {
            out.push(c);
        } else {
            let small = c.to_lowercase().next().unwrap_or(c);
            out.push(if c == small { 'x' } else { 'X' });
            out.push_str(&format!(":{}", small as u32));
        }
    }
    out + ":"
}

/// Whether any key with symbols or digits may be replaced.
pub fn symbol_keys_on() -> bool {
    !SHARED.lock().unwrap_or_else(PoisonError::into_inner).symbol_keys.is_empty()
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
    static LOOKUP: Lookup = const { std::cell::RefCell::new(None) };
    /// The same for the macros whose text is pasted.
    static PASTES: Lookup = const { std::cell::RefCell::new(None) };
    /// The same for the macros for typing English.
    static ENGLISH: Lookup = const { std::cell::RefCell::new(None) };
}

type Lookup = std::cell::RefCell<Option<(u64, crate::TypingSettings, ngosen_bamboo::typing::Typing)>>;

/// The text a key with symbols, as typed (`g.h`, `G.H`), gives: in the
/// case the key was typed in when the table says so, `$DATE` and `$TIME`
/// filled in. None when no such key is on.
pub fn symbol_text(key: &str) -> Option<String> {
    if !symbol_key(key) {
        return None;
    }
    look_up(&LOOKUP, |shared| shared.symbols.clone(), &lookup_key(key))
}

/// The text to paste for a word or a key with symbols as typed, as
/// `symbol_text` gives it. None when it has none, or a text that is typed.
pub fn paste_text(key: &str) -> Option<String> {
    look_up(&PASTES, |shared| shared.pastes.clone(), &paste_key(key))
}

/// The macro a run typed in English ends with: where its key starts, and its
/// text, `pasted` or not. Only an opening bracket or quote may stand before
/// the key: `@tysm` is a name and `#tysm` a tag.
pub fn english_macro(run: &str) -> Option<(usize, String)> {
    crate::symbol_candidates(run).find_map(|key| {
        let lead = run.len() - key.len();
        if !run[..lead].chars().all(|c| "([{\"'".contains(c)) {
            return None;
        }
        let text = look_up(&ENGLISH, |shared| shared.english.as_ref().map(|e| e.macros.clone()), &paste_key(key))?;
        Some((lead, text))
    })
}

fn look_up(
    engine: &'static std::thread::LocalKey<Lookup>,
    macros: impl Fn(&Shared) -> Option<Macros>,
    key: &str,
) -> Option<String> {
    // One snapshot: `set_macros` changes the table and its generation under
    // this lock.
    let (macros, generation) = {
        let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
        (macros(&shared)?, generation())
    };
    let settings = crate::settings();
    engine.with(|cell| {
        let mut cell = cell.borrow_mut();
        let fresh = cell.as_ref().is_some_and(|(g, s, _)| *g == generation && *s == settings);
        if !fresh {
            let mut typing = ngosen_bamboo::typing::Typing::new(&settings, &crate::lists::lists());
            typing.set_macros(Some(&macros));
            *cell = Some((generation, settings, typing));
        }
        cell.as_ref().and_then(|(_, _, typing)| typing.symbol_macro_text(key))
    })
}

/// Whether words have macros to expand or to paste.
pub fn word_macros_on() -> bool {
    let shared = SHARED.lock().unwrap_or_else(PoisonError::into_inner);
    shared.macros.is_some() || shared.pastes.is_some()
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
    fn the_english_table_holds_its_own_and_with_the_switch_those_for_both() {
        let mut all = macros(&[("vn", "Việt Nam"), ("ko", "không"), ("tysm", "Thank you")]);
        all[1].2 = Scope::Vietnamese;
        all[2].2 = Scope::English;
        let keys = |both| english_table(split_table(&all), both).into_iter().map(|m| m.0).collect::<Vec<_>>();
        assert_eq!(keys(false), ["tysm"]);
        assert_eq!(keys(true), ["vn", "tysm"]);
        let typed = split_table(&all);
        assert_eq!(join_table(typed.lines, &typed.apart), ["vn\tViệt Nam", "ko\tkhông"]);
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
            "# dc\tx",
            // Letters in a key with symbols are the plain keys typed.
            "đ.t\tđiện thoại",
            "ko dau\tkhông dấu",
            "dc\t",
            "nl\tdòng một\r\ndòng hai",
            "lf\t\n\n",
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

    fn table(all: &[(&str, &str)]) -> Vec<(String, String)> {
        all.iter().map(|(k, t)| (k.to_string(), t.to_string())).collect()
    }

    fn macros(all: &[(&str, &str)]) -> Vec<Macro> {
        table(all).into_iter().map(Macro::from).collect()
    }

    #[test]
    fn a_scope_is_stored_beside_the_lines_an_earlier_version_reads() {
        let mut all = macros(&[("tysm", "Thank you"), ("vn", "Việt Nam"), ("mau", "a\nb"), ("ty", "c\nd"), ("hn", "Hà Nội")]);
        all[0].2 = Scope::English;
        all[1].2 = Scope::Vietnamese;
        all[2].2 = Scope::Vietnamese;
        all[3].2 = Scope::English;
        let stored = split_table(&all);
        assert_eq!(stored.lines, ["vn\tViệt Nam", "hn\tHà Nội"]);
        assert_eq!((stored.apart.len(), stored.english.len()), (1, 2));
        assert_eq!(stored.vietnamese, ["vn", "mau"]);
        assert_eq!(stored_table(stored), all);
    }

    #[test]
    fn a_table_an_earlier_version_changed_keeps_the_scopes_it_did_not_know() {
        let mut all = macros(&[("tysm", "Thank you"), ("brb", "Be right back"), ("vn", "Việt Nam"), ("hn", "Hà Nội")]);
        all[0].2 = Scope::English;
        all[1].2 = Scope::English;
        all[2].2 = Scope::Vietnamese;
        let mut stored = split_table(&all);
        // It removed one, and added one for an abbreviation it did not show.
        stored.lines = lines(&["vn\tViệt Nam", "BRB\tbạn rảnh báo"]);
        let now = stored_table(stored);
        let want = [("tysm", "Thank you", Scope::English), ("vn", "Việt Nam", Scope::Vietnamese), ("BRB", "bạn rảnh báo", Scope::Both)];
        assert_eq!(now, want.map(|(k, t, s)| Macro(k.into(), t.into(), s)));
        // Without the parts it does not know, as up to 1.8.
        let old = StoredTable { lines: lines(&["vn\tViệt Nam"]), ..StoredTable::default() };
        assert_eq!(stored_table(old), macros(&[("vn", "Việt Nam")]));
    }

    #[test]
    fn the_stored_parts_give_the_table_back_in_its_order() {
        let long = "x".repeat(MAX_LINE_CHARS + 1);
        let all = macros(&[("m1", "a\nb"), ("vn", "Việt Nam"), ("dai", &long), ("m2", "\nc\n"), ("hn", "Hà Nội"), ("m3", "d\ne")]);
        let stored = split_table(&all);
        assert_eq!((stored.lines.len(), stored.apart.len()), (2, 4));
        assert_eq!(stored_table(stored), all);
        assert_eq!(join_table(vec!["a\tb".into()], &[]), ["a\tb"]);
    }

    #[test]
    fn what_an_earlier_version_saved_keeps_the_entries_kept_apart() {
        let StoredTable { apart, .. } = split_table(&macros(&[("a", "1"), ("b", "2"), ("mau", "x\ny"), ("c", "3")]));
        // It dropped lines, and took the key again for a line of its own.
        let joined = parse_table(&join_table(lines(&["a\t1", "MAU\tz"]), &apart));
        assert_eq!(joined, table(&[("a", "1"), ("mau", "x\ny")]));
        assert_eq!(join_table(lines(&["a\t1"]), &lines(&["no place", "x\ty\tz"])), ["a\t1"]);
    }

    #[test]
    fn a_text_is_pasted_when_it_has_lines_or_is_long() {
        assert!(!pasted("một dòng"));
        assert!(pasted("a\nb"));
        assert!(!pasted(&"a".repeat(250)) && pasted(&"a".repeat(251)));
        assert!(pasted(&"😀".repeat(126)));
        assert!(valid_text(&"a\n".repeat(1000)) && !valid_text(&"a".repeat(2001)));
    }

    #[test]
    fn a_key_may_be_symbols_mixed_with_plain_letters() {
        for key in [">=", "+-", "g.h", "c/o", "(c)", "a>b", "vn.com", "@gm", "G.H", "1/2", "->", "h2o", "1iqios", "123", "aa1", "#dc", ";;", "#", ";vn"] {
            assert!(valid_abbreviation(key), "{key}");
        }
        for key in ["v n", "a:b", "≥", "a\tb", "# dc", "#đc", "đ.t", "g.h ", "đ1", ""] {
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
