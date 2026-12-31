//! The core's word lists, built once per process. Building them takes about
//! 40 ms and 7 MiB (measured on Linux), so the service starts it on a thread
//! when it activates and the first key rarely waits. Words the user adds to
//! the dictionary give new lists that share the English and keep lists.

use std::sync::{Mutex, OnceLock, PoisonError};

use ngosen_bamboo::typing::{LetterCase, Lists, convert_text};

// From ngosen/ngosen data/ at the pinned commit; tools/word-lists.sh refreshes them.
const ENGLISH: &str = include_str!("../data/english-common.txt");

/// Whether `word` is on the list of common English words.
pub(crate) fn is_common_english(word: &str) -> bool {
    ENGLISH.lines().any(|line| line.eq_ignore_ascii_case(word))
}
const KEEP: &str = include_str!("../data/keep-words.txt");

static BUILT_IN: OnceLock<Lists> = OnceLock::new();

/// The lists with the user's words, the words, and a number that changes
/// with them. None until words are first given.
static EDITED: Mutex<Option<(Lists, Vec<String>, u64)>> = Mutex::new(None);

fn built_in() -> &'static Lists {
    BUILT_IN.get_or_init(|| Lists::new(ENGLISH, KEEP))
}

/// The lists, built now if no thread has finished building them yet.
pub fn lists() -> Lists {
    snapshot().0
}

/// The lists and their `lists_generation`, read together: a word records
/// the number of the lists it was built with.
pub(crate) fn snapshot() -> (Lists, u64) {
    if let Some((lists, _, g)) = EDITED.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        return (lists.clone(), *g);
    }
    (built_in().clone(), 0)
}

/// Changes each time `set_dictionary_words` is given other words: a word
/// typed with older lists is built again.
pub fn lists_generation() -> u64 {
    EDITED.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(0, |(_, _, g)| *g)
}

/// Most words the dictionary takes: a mistaken paste stays cheap to build.
/// The settings window refuses more.
pub const MAX_DICTIONARY_WORDS: usize = 10_000;

/// Longest word the dictionary takes; the longest syllable, "nghiêng", has 7.
pub const MAX_DICTIONARY_WORD_CHARS: usize = 10;

/// A word as the dictionary keeps it: trimmed, composed (a pasted `e` plus
/// U+0301 is `é`) and lowercase; None unless it is a-z and Vietnamese
/// letters only, at most MAX_DICTIONARY_WORD_CHARS. The settings window
/// checks the same way.
pub fn dictionary_word(raw: &str) -> Option<String> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let word = composed_lowercase(raw);
    let letter = |c: char| c.is_ascii_lowercase() || crate::VIETNAMESE_LETTERS.contains(c);
    (word.chars().count() <= MAX_DICTIONARY_WORD_CHARS && word.chars().all(letter)).then_some(word)
}

/// Vietnamese text in lowercase with each letter in one piece, however its marks were typed.
pub fn composed_lowercase(text: &str) -> String {
    convert_text(&compose_vowel_marks(text), "Unicode tổ hợp", "Unicode", LetterCase::Lower, false)
        .unwrap_or_else(|| text.to_lowercase())
}

/// Joins a vowel with a following combining circumflex, breve or horn
/// (`e` + U+0302 is `ê`), as NFC does: the decoder then takes the tone
/// mark that may follow (`roe` U+0302 U+0301 is `roế`).
fn compose_vowel_marks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let joined = match (out.chars().last(), c) {
            (Some(b), '\u{302}') => "aâAÂeêEÊoôOÔ".chars().collect::<Vec<_>>().chunks(2).find(|p| p[0] == b).map(|p| p[1]),
            (Some(b), '\u{306}') => "aăAĂ".chars().collect::<Vec<_>>().chunks(2).find(|p| p[0] == b).map(|p| p[1]),
            (Some(b), '\u{31b}') => "oơOƠuưUƯ".chars().collect::<Vec<_>>().chunks(2).find(|p| p[0] == b).map(|p| p[1]),
            _ => None,
        };
        match joined {
            Some(j) => {
                out.pop();
                out.push(j);
            }
            None => out.push(c),
        }
    }
    out
}

/// The stored words as the dictionary takes them: each through
/// `dictionary_word`, sorted, once each, at most MAX_DICTIONARY_WORDS.
pub fn dictionary_words(stored: &[String]) -> Vec<String> {
    let mut words: Vec<String> = stored.iter().filter_map(|w| dictionary_word(w)).collect();
    words.sort();
    words.dedup();
    words.truncate(MAX_DICTIONARY_WORDS);
    words
}

/// The user's own words (EnableDictionary on), counted as Vietnamese on top
/// of the built-in list and never fixed into another word. The same words again change
/// nothing.
pub fn set_dictionary_words(words: &[String]) {
    set_dictionary_words_from(|| words.to_vec());
}

/// Held from reading the words to publishing their lists, so two threads
/// reloading at once cannot put older words back over newer ones. Typing
/// never waits on it: EDITED is held only to swap the finished lists.
static WRITER: Mutex<()> = Mutex::new(());

/// As `set_dictionary_words`, with the words read under the writers' lock.
pub fn set_dictionary_words_from(read: impl FnOnce() -> Vec<String>) {
    let _writer = WRITER.lock().unwrap_or_else(PoisonError::into_inner);
    let words = read();
    let (same, generation) = match EDITED.lock().unwrap_or_else(PoisonError::into_inner).as_ref() {
        Some((_, old, g)) => (*old == words, *g),
        None => (words.is_empty(), 0),
    };
    if same {
        return;
    }
    let lists = if words.is_empty() {
        built_in().clone()
    } else {
        // In the dictionary alone, a word no Vietnamese syllable starts like
        // (`tbong`) is still fixed as a slip.
        let added = words.join("\n");
        built_in().with_dictionary_edits(&added, "").with_kept_words(&added)
    };
    *EDITED.lock().unwrap_or_else(PoisonError::into_inner) = Some((lists, words, generation + 1));
}

/// Builds the lists on a thread of their own, then the lists with the words
/// `read` gives. Called at each activation and settings change, so typing
/// never waits for them; a word takes them up at its next reset (a focus
/// change or a click), not in the middle of a sentence.
pub fn preload_lists(read: impl FnOnce() -> Vec<String> + Send + 'static) {
    let _ = std::thread::Builder::new().name("wingosen-lists".into()).spawn(|| {
        built_in();
        set_dictionary_words_from(read);
    });
}
