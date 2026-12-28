//! Macro keys with symbols or digits, as `>=` for ≥, `g.h` for GitHub or
//! `h2o`: a word ends at each of them, so the keys typed since a word start
//! are followed here, and Space or Enter after them asks for the text, as
//! punctuation does after a letter or digit (`ended_by`).
//! Only keys typed in turn count: a run is never read from the field, which
//! could show an old `>=` the caret was clicked behind. Where the caret may
//! have moved, the run starts again, and the field read when Space ends it
//! says whether it is at a word start (`at_word_start`).
//! While typing English no key goes through the engine, so words of letters
//! alone are followed here too (`set_plain`).

use crate::MAX_WORD_CHARS;
use crate::macros::{KEY_SYMBOLS, symbol_key_starts};
use crate::{Word, trailing_word};

/// A key, as the run sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunKey {
    /// A key that types this character, as the field shows it (a capital
    /// typed by auto capitals is one).
    Typed(char),
    /// Space, which ends a run.
    Space,
    /// Enter, which ends a run. The caret goes to another line or field.
    Enter,
    /// Tab: what follows starts a word.
    Break,
    /// Backspace with nothing selected: the keys of the last character shown
    /// are taken off (both of `aa`, shown as `â`).
    Back,
    /// Anything else: Backspace, Delete, arrows, a shortcut, a click, a key
    /// typed with Ctrl or Alt. What the field holds may have moved.
    Other,
}

/// The keys typed since a word start, while they may make a key.
/// `may_start`: no key since the run began rules a key out (a letter of
/// another word, a `/` starting a path).
#[derive(Clone, Debug)]
pub struct SymbolRun {
    run: String,
    may_start: bool,
    /// The run began, or would begin, right after a Space typed.
    after_space: bool,
    /// The run is known to begin a word, see `starts_word`.
    starts_word: bool,
    /// The field changed under the run, see `field_changed`.
    moved: bool,
    /// The field may not hold the run key for key, see `as_typed`.
    altered: bool,
    /// Typed in a composition, else in place: a digit may stay in one and
    /// change the word in the other (VIQR `i.e0`).
    composes: bool,
    /// Every key goes to the field as typed, see `set_plain`.
    plain: bool,
}

impl Default for SymbolRun {
    fn default() -> Self {
        Self { run: String::new(), may_start: true, after_space: false, starts_word: false, moved: false, altered: false, composes: false, plain: false }
    }
}

fn symbol(c: char) -> bool {
    KEY_SYMBOLS.contains(c)
}

impl SymbolRun {
    /// Follows one key. `raw_slash`: a word starting with `/` stays as
    /// typed, so a `/` with no letter before it in the run starts a path,
    /// not a key. Returns the run that Space or Enter ends, when it holds a
    /// symbol or a digit.
    pub fn key(&mut self, key: RunKey, raw_slash: bool) -> Option<String> {
        match key {
            RunKey::Typed(c) => {
                if self.begins() {
                    self.starts_word = self.after_space;
                    self.moved = false;
                    self.altered = false;
                }
                let fits = symbol(c) || c.is_ascii_alphanumeric();
                let path = c == '/' && raw_slash && !self.run.chars().any(|c| c.is_ascii_alphanumeric());
                let starts = self.may_start || !self.run.is_empty();
                // Symbols before the key (`(` of `(>=`) stay outside it: room
                // for as many as the key's own characters.
                if fits && !path && starts && self.run.chars().count() < 2 * MAX_WORD_CHARS {
                    self.run.push(c);
                } else {
                    self.run.clear();
                }
                self.may_start = false;
                None
            }
            RunKey::Space => {
                let run = std::mem::take(&mut self.run);
                self.may_start = true;
                self.after_space = true;
                self.may_be_key(run)
            }
            RunKey::Enter => {
                let run = std::mem::take(&mut self.run);
                self.forget();
                self.may_be_key(run)
            }
            // Tab may complete a word, or go to a field with text in it.
            RunKey::Break => self.forget(),
            RunKey::Back if !self.run.is_empty() => {
                // The keys left are worked out, not seen: the field tells
                // whether they begin a word.
                self.after_space = false;
                self.starts_word = false;
                self.altered = true;
                if self.plain {
                    self.run.pop();
                } else {
                    self.run.truncate(erased_to(&self.run, self.composes));
                }
                // Back where the run began: what was before it decides again.
                if self.run.is_empty() {
                    self.may_start = true;
                }
                None
            }
            RunKey::Back | RunKey::Other => self.forget(),
        }
    }

    fn may_be_key(&self, run: String) -> Option<String> {
        run.chars().any(|c| self.plain || symbol(c) || c.is_ascii_digit()).then_some(run)
    }

    /// The run that the punctuation `c`, not followed yet, ends: one whose
    /// last key is a letter or digit, as a word. After a symbol `c` may go on
    /// with it (`>` then `=`). In English not a mark found inside words and
    /// addresses (`don't`, `me@`).
    pub fn ended_by(&self, c: char) -> Option<String> {
        let mark = if self.plain { ".,;:!?)]}\"".contains(c) } else { c.is_ascii_punctuation() };
        let ends = mark && self.run.ends_with(|l: char| l.is_ascii_alphanumeric());
        ends.then(|| self.run.clone()).and_then(|run| self.may_be_key(run))
    }

    fn begins(&self) -> bool {
        self.run.is_empty() && self.may_start
    }

    /// Whether a character typed now begins a run and the keys do not tell
    /// that it begins a word: the field has to (`set_starts_word`).
    pub fn begins_unknown(&self) -> bool {
        self.begins() && !self.after_space
    }

    /// Whether the run is known to begin a word. Elsewhere letters the field
    /// held before may be part of the word it shows (`a` there, then `aw`,
    /// shows `ă` as `aw` alone does). Kept until the next run.
    pub fn starts_word(&self) -> bool {
        self.starts_word
    }

    /// What the field told before the key that began the run.
    pub fn set_starts_word(&mut self, on: bool) {
        self.starts_word = on;
    }

    /// Whether no key is followed: one typed now would start a run.
    pub fn is_empty(&self) -> bool {
        self.run.is_empty()
    }

    /// Whether one key is followed, or one behind symbols (`1` of `(1`): it
    /// may be the first of a macro key.
    pub fn only_key_after_symbols(&self) -> bool {
        let mut keys = self.run.chars().rev();
        keys.next().is_some() && keys.all(symbol)
    }

    /// Another field has the focus. An editor may put a new one in place of
    /// its own at the first character (Draft.js): a lone symbol or digit
    /// typed `just_now` is kept, and the field has to show it when the run
    /// ends. A letter is not: ones before it there could join its word.
    pub fn field_changed(&mut self, just_now: bool) {
        let mut keys = self.run.chars();
        if just_now && keys.next().is_some_and(|c| !c.is_alphabetic()) && keys.next().is_none() {
            self.moved = true;
        } else {
            self.forget();
        }
    }

    /// Follows typing in English, or in Vietnamese again.
    pub fn set_plain(&mut self, on: bool) {
        self.forget();
        self.plain = on;
    }

    /// How the next key is typed: in a composition, or in place.
    pub fn set_composes(&mut self, on: bool) {
        self.composes = on;
    }

    /// The composition that the run's last key ended wrote `text`, that key
    /// included: a macro or marks in it are not what was typed.
    pub fn wrote(&mut self, text: &str) {
        if let Some((at, _)) = self.run.char_indices().next_back()
            && text != &self.run[at - last_letters(&self.run[..at]).len()..]
        {
            self.altered = true;
        }
    }

    /// The same, for a composition that ended as it stood: the key went to the
    /// app behind it.
    pub fn wrote_as_shown(&mut self, shown: &str) {
        if let Some(last) = self.run.chars().next_back() {
            self.wrote(&format!("{shown}{last}"));
        }
    }

    /// The app ended the composition itself, with `shown` in it.
    pub fn cut_off(&mut self, shown: &str) {
        self.altered |= !self.run.is_empty() && shown != last_letters(&self.run);
    }

    /// The field's text was changed some other way.
    pub fn changed(&mut self) {
        self.altered = true;
    }

    /// Whether the field got `run`, the one just ended, key for key: one
    /// Backspace a key then erases it, and nothing before it. `composed`: the
    /// word in the composition still open. Not once Backspace took something
    /// off, nor for a run begun in another field.
    pub fn as_typed(&self, run: &str, composed: Option<&str>) -> bool {
        !self.moved && !self.altered && composed.is_none_or(|word| word == last_letters(run))
    }

    /// The caret may be anywhere (a click, an arrow, another field): the
    /// keys before are dropped, and the next ones start a run.
    pub fn forget(&mut self) -> Option<String> {
        self.run.clear();
        self.may_start = true;
        self.after_space = false;
        None
    }
}

/// Characters an editor that pairs them may step over rather than type
/// (a closing bracket or quote, `>` after `<`): typed there, they add nothing
/// to the field.
pub fn may_step_over(c: char) -> bool {
    matches!(c, ')' | ']' | '}' | '>' | '"' | '\'' | '`')
}

/// The keys to look up for a run, longest first: symbols before its first
/// letter may stay as typed, as `(` before `>=`; letters belong to the key.
pub fn candidates(run: &str) -> impl Iterator<Item = &str> {
    let first_letter = run.find(|c: char| c.is_ascii_alphanumeric()).unwrap_or(run.len());
    let last = first_letter.min(run.len().saturating_sub(1));
    run.char_indices().take_while(move |&(at, _)| at <= last).map(move |(at, _)| &run[at..])
}

/// What the field may show for a run: its letters make words between the
/// symbols and digits, so `aa1` shows as `â1` in Telex and `a1` as `á` in VNI.
/// Edits in place, a composition and an app that shows the plain keys differ
/// (VNI `1a2`), so each has its form. Typed again into words of their own,
/// which learn nothing and expand no macro: its text would not be the run.
pub fn shown_forms(run: &str) -> Vec<String> {
    let mut forms = vec![shown_in_place(run), shown_composed(run), run.to_string()];
    forms.dedup();
    forms
}

/// A run that a macro key was found for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SymbolMatch {
    /// How much of the run stands before the key and stays (`(` of `(>=`).
    pub lead: usize,
    pub text: String,
    /// What the field may show for the run (`shown_forms`).
    pub forms: Vec<String>,
    /// The run as the key was read from it: its keys, or what they show.
    read_as: String,
}

impl SymbolMatch {
    /// The text with what stands before the key.
    pub(crate) fn with_lead(&self) -> String {
        format!("{}{}", &self.read_as[..self.lead], self.text)
    }

    /// Whether `c`, typed next, may go on to a longer key (`h2o.vn`).
    pub fn may_go_on(&self, c: char) -> bool {
        candidates(&self.read_as).any(|k| symbol_key_starts(&format!("{k}{c}")))
    }
}

/// The macro for a run: of its keys, or else of what they show, where a mark
/// key typed twice left a plain letter (`#brieff` shows `#brief`). `text_of`
/// gives the text of a key.
pub fn symbol_match(run: &str, text_of: impl Fn(&str) -> Option<String>) -> Option<SymbolMatch> {
    let look_up = |s: &str| candidates(s).find_map(|k| text_of(k).map(|text| (s.len() - k.len(), text)));
    if let Some((lead, text)) = look_up(run) {
        return Some(SymbolMatch { lead, text, forms: shown_forms(run), read_as: run.into() });
    }
    // Numbers and lone symbols end here at every Space.
    if !run.contains(|c: char| c.is_ascii_alphabetic()) {
        return None;
    }
    // Only the form the key was read from may be replaced.
    shown_forms(run).into_iter().filter(|f| f.is_ascii() && f != run).find_map(|form| {
        let (lead, text) = look_up(&form)?;
        Some(SymbolMatch { lead, text, forms: vec![form.clone()], read_as: form })
    })
}

/// The letters `run` ends with, which a composition holds.
fn last_letters(run: &str) -> &str {
    &run[run.trim_end_matches(|c: char| c.is_ascii_alphabetic()).len()..]
}

/// How much of `run` is left once Backspace takes off the last character it
/// shows: the keys that show the rest. None of it when no keys do (`chaof`
/// without its `o` is not a start of what was typed).
fn erased_to(run: &str, composes: bool) -> usize {
    let shown = if composes { shown_composed } else { shown_in_place };
    let mut left = shown(run);
    left.pop();
    run.char_indices().rev().map(|(at, _)| at).find(|&at| shown(&run[..at]) == left).unwrap_or(0)
}

/// `form` as an app shows it that gives a sentence's first letter a capital
/// while the run is typed (Word's AutoCorrect: `h2o` as `H2o`). None when
/// that changes nothing.
pub fn with_capital(form: &str) -> Option<String> {
    let (at, first) = form.char_indices().find(|(_, c)| c.is_alphabetic())?;
    let capital: String = first.to_uppercase().collect();
    let after = &form[at + first.len_utf8()..];
    (!first.is_uppercase()).then(|| format!("{}{capital}{after}", &form[..at]))
}

pub(crate) fn builds_words(word: &mut Word, c: char) -> bool {
    c.is_alphabetic() || word.composes_with(c)
}

fn shown_in_place(run: &str) -> String {
    let mut word = Word::new();
    let mut doc = String::new();
    for c in run.chars() {
        // Words joined to others expand no macro.
        word.set_joined(true);
        word.sync(trailing_word(&doc).unwrap_or(""));
        let changes = if builds_words(&mut word, c) {
            word.would_change(c)
        } else {
            // A digit that builds no word goes to the app.
            word.is_word_end(c) && word.end_changes(c)
        };
        if changes {
            let before = trailing_word(&doc).unwrap_or("").to_string();
            let new = word.type_key(c, &before).to_string();
            doc.truncate(doc.len() - before.len());
            doc.push_str(&new);
        } else {
            doc.push(c);
        }
    }
    doc
}

fn shown_composed(run: &str) -> String {
    let mut word = Word::new();
    let mut done = String::new();
    for c in run.chars() {
        // Words joined to others expand no macro.
        word.set_joined(true);
        if builds_words(&mut word, c) {
            let before = word.shown().to_owned();
            word.type_key(c, &before);
        } else {
            done.push_str(&word.end_word(c));
            word.reset();
        }
    }
    done + word.shown()
}

/// Whether `before`, the text before the caret, ends with `run` typed at a
/// word start: nothing before it, a space, or a character some web editors keep
/// unseen in an empty line (U+200B, U+FEFF).
pub fn at_word_start(before: &str, run: &str) -> bool {
    !run.is_empty()
        && before.ends_with(run)
        && before[..before.len() - run.len()].chars().next_back().is_none_or(crate::slash::breaks_word)
}

/// Whether `before`, what the field shows before the open composition, is the
/// lone `_` of Google Docs, which takes text out of its input field at once.
/// An empty field or a space is no sign: a field may have refused the keys.
pub fn keeps_no_text(before: &str) -> bool {
    before == "_"
}

/// The one of `forms` that the text before the caret shows, or is about to:
/// an app that reports its text late may miss the last keys. With several
/// forms only the last key may be missing, as less does not tell them apart.
pub fn shown_late<'a>(before: &str, forms: &'a [String]) -> Option<&'a str> {
    let shows = |part: &str| !part.is_empty() && at_word_start(before, part);
    let missing = |form: &str, n: usize| form.char_indices().nth_back(n - 1).is_some_and(|(i, _)| shows(&form[..i]));
    let most = if let [form] = forms { form.chars().count() } else { 1 };
    let whole = forms.iter().find(|f| shows(f));
    whole.or_else(|| forms.iter().find(|f| (1..=most).any(|n| missing(f, n)))).map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(run: &mut SymbolRun, keys: &str) -> Option<String> {
        let mut out = None;
        for c in keys.chars() {
            out = run.key(if c == ' ' { RunKey::Space } else { RunKey::Typed(c) }, true);
        }
        out
    }

    #[test]
    fn space_after_a_run_with_a_symbol_gives_it() {
        let mut run = SymbolRun::default();
        assert_eq!(typed(&mut run, ">= "), Some(">=".into()));
        assert_eq!(typed(&mut run, "g.h "), Some("g.h".into()));
        assert_eq!(typed(&mut run, "(c) "), Some("(c)".into()));
        assert_eq!(typed(&mut run, "c/o "), Some("c/o".into()));
        assert_eq!(typed(&mut run, "1iqios "), Some("1iqios".into()));
        assert_eq!(typed(&mut run, "h2o "), Some("h2o".into()));
        // Letters alone are the engine's.
        assert_eq!(typed(&mut run, "vn "), None);
    }

    #[test]
    fn enter_and_punctuation_end_a_run_too() {
        let mut run = SymbolRun::default();
        typed(&mut run, "x h2o");
        assert_eq!(run.ended_by(','), Some("h2o".into()));
        assert_eq!(run.ended_by('p'), None);
        assert_eq!(run.key(RunKey::Enter, true), Some("h2o".into()));
        // The caller still asks whether it began a word.
        assert!(run.starts_word() && run.begins_unknown());
        typed(&mut run, "vn");
        assert_eq!((run.ended_by('.'), run.key(RunKey::Enter, true)), (None, None));
        // A symbol may go on with symbols.
        typed(&mut run, ">");
        assert_eq!(run.ended_by('='), None);
        assert_eq!(run.key(RunKey::Enter, true), Some(">".into()));
        assert_eq!(run.key(RunKey::Enter, true), None);
    }

    #[test]
    fn a_run_starts_only_at_a_word_start() {
        let mut run = SymbolRun::default();
        assert_eq!(typed(&mut run, "x>= "), Some("x>=".into()));
        // Vietnamese letters end it.
        assert_eq!(typed(&mut run, "đ.t "), None);
        // Any other key drops the keys before it; the field decides.
        typed(&mut run, ">");
        run.key(RunKey::Other, true);
        assert_eq!(typed(&mut run, "= "), Some("=".into()));
        assert_eq!(typed(&mut run, ">= "), Some(">=".into()));
        run.key(RunKey::Break, true);
        assert_eq!(typed(&mut run, "+- "), Some("+-".into()));
    }

    #[test]
    fn only_a_space_tells_that_a_run_begins_a_word() {
        let mut run = SymbolRun::default();
        assert!(run.begins_unknown());
        typed(&mut run, "x");
        assert!(!run.begins_unknown() && !run.starts_word());
        typed(&mut run, " ");
        assert!(!run.begins_unknown());
        assert_eq!(typed(&mut run, "aw1 "), Some("aw1".into()));
        assert!(run.starts_word());
        for key in [RunKey::Break, RunKey::Other] {
            typed(&mut run, "x ");
            run.key(key, true);
            assert!(run.begins_unknown());
        }
    }

    #[test]
    fn backspace_leaves_the_word_start_unknown() {
        // `a aa`: one Backspace takes `â` off, the next one the Space.
        let mut run = SymbolRun::default();
        typed(&mut run, "a aa");
        run.key(RunKey::Back, true);
        run.key(RunKey::Back, true);
        assert!(run.begins_unknown());
        assert_eq!(typed(&mut run, "aw1 "), Some("aw1".into()));
        assert!(!run.starts_word());
        // With keys still followed, too.
        typed(&mut run, "baas");
        run.key(RunKey::Back, true);
        assert_eq!(typed(&mut run, "w1 "), Some("bw1".into()));
        assert!(!run.starts_word());
        // The field tells where a new run begins.
        run.forget();
        typed(&mut run, "a");
        run.set_starts_word(true);
        assert_eq!(typed(&mut run, "a1 "), Some("aa1".into()));
        assert!(run.starts_word());
    }

    #[test]
    fn backspace_takes_the_last_key_off() {
        let mut run = SymbolRun::default();
        typed(&mut run, ">x");
        run.key(RunKey::Back, true);
        assert_eq!(typed(&mut run, "= "), Some(">=".into()));
        // With no key left, the next ones start a run.
        typed(&mut run, "x");
        run.key(RunKey::Back, true);
        assert_eq!(typed(&mut run, ">= "), Some(">=".into()));
        typed(&mut run, ">");
        run.key(RunKey::Back, true);
        run.key(RunKey::Back, true);
        assert_eq!(typed(&mut run, ">= "), Some(">=".into()));
    }

    #[test]
    fn a_word_with_marks_erased_leaves_no_key_behind() {
        // The field shows fewer letters than keys typed: one Backspace a letter.
        for (word, letters) in [("chafo", 4), ("ddi", 2), ("tieengs", 5), ("aa1", 2), ("xin", 3)] {
            let mut run = SymbolRun::default();
            typed(&mut run, word);
            for _ in 0..letters {
                run.key(RunKey::Back, true);
            }
            assert!(run.begins_unknown(), "{word}: {run:?}");
            assert_eq!(typed(&mut run, "#brief "), Some("#brief".into()), "{word}");
        }
        // Some of it erased: the keys of what is left.
        let mut run = SymbolRun::default();
        typed(&mut run, "aa1");
        run.key(RunKey::Back, true);
        assert_eq!(typed(&mut run, "2 "), Some("aa2".into()));
    }

    #[test]
    fn a_run_is_erased_unseen_only_as_typed() {
        // Types `keys`; `wrote`: what each composition ended by a key wrote.
        let as_typed = |keys: &str, wrote: &[&str], open: Option<&str>| {
            let mut run = SymbolRun::default();
            let mut wrote = wrote.iter();
            for c in keys.chars() {
                let ends = !c.is_alphabetic() && run.run.ends_with(char::is_alphabetic);
                run.key(RunKey::Typed(c), true);
                if ends {
                    run.wrote(wrote.next().unwrap());
                }
            }
            let ended = run.key(RunKey::Space, true).unwrap();
            // Space ends the run before its word is written.
            run.wrote("X ");
            run.as_typed(&ended, open)
        };
        assert!(as_typed("#brief", &[], Some("brief")));
        assert!(as_typed("h2o", &["h2"], Some("o")));
        assert!(as_typed("abc.d", &["abc."], Some("d")));
        assert!(as_typed("a1", &["a1"], None));
        // `abc` expanded at the full stop, to an ending of its own too.
        assert!(!as_typed("abc.d", &["X."], Some("d")));
        assert!(!as_typed("abc.d", &["c."], Some("d")));
        // Marks take fewer characters than keys.
        assert!(!as_typed("aa1", &["\u{e2}1"], None));
        assert!(!as_typed("#aa", &[], Some("\u{e2}")));

        let mut run = SymbolRun::default();
        typed(&mut run, "aa1x");
        run.key(RunKey::Back, true);
        let ended = typed(&mut run, " ").unwrap();
        assert!(!run.as_typed(&ended, None));
        // All of it erased, the next run is a new one.
        typed(&mut run, "x");
        run.key(RunKey::Back, true);
        assert_eq!(typed(&mut run, "#dc "), Some("#dc".into()));
        assert!(run.as_typed("#dc", Some("dc")));

        typed(&mut run, "#abc");
        run.wrote_as_shown("ab");
        assert!(run.as_typed("#abc", Some("abc")));
        run.cut_off("abc");
        assert!(run.as_typed("#abc", None));
        run.cut_off("X");
        assert!(!run.as_typed("#abc", None));
        typed(&mut run, " #--");
        assert!(run.as_typed("#--", None));
        run.changed();
        assert!(!run.as_typed("#--", None));
    }

    #[test]
    fn a_slash_starting_a_word_is_a_path() {
        let mut run = SymbolRun::default();
        assert_eq!(typed(&mut run, "/x.y "), None);
        // One after a letter is in the key.
        assert_eq!(typed(&mut run, "c/o "), Some("c/o".into()));
        let mut off = SymbolRun::default();
        for c in "/>".chars() {
            off.key(RunKey::Typed(c), false);
        }
        assert_eq!(off.key(RunKey::Space, false), Some("/>".into()));
    }

    #[test]
    fn a_long_run_is_no_key() {
        let mut run = SymbolRun::default();
        let long = ">".repeat(2 * MAX_WORD_CHARS + 1);
        assert_eq!(typed(&mut run, &format!("{long} ")), None);
        // A key as long as allowed after a bracket.
        let most = format!("({}", ">".repeat(MAX_WORD_CHARS));
        assert_eq!(typed(&mut run, &format!("{most} ")), Some(most));
    }

    #[test]
    fn closing_marks_may_be_stepped_over() {
        assert!(")]}>\"'`".chars().all(may_step_over));
        assert!(!"(<=.g".chars().any(may_step_over));
    }

    #[test]
    fn candidates_drop_leading_symbols_only() {
        assert_eq!(candidates("(>=").collect::<Vec<_>>(), ["(>=", ">=", "="]);
        assert_eq!(candidates("(g.h").collect::<Vec<_>>(), ["(g.h", "g.h"]);
        assert_eq!(candidates("g.h").collect::<Vec<_>>(), ["g.h"]);
    }

    #[test]
    fn the_run_must_be_at_a_word_start_in_the_field() {
        assert!(at_word_start(">=", ">="));
        assert!(at_word_start("a >=", ">="));
        assert!(at_word_start("a\u{a0}>=", ">="));
        assert!(at_word_start("dòng\n>=", ">="));
        assert!(at_word_start("\u{200b}#brief", "#brief") && at_word_start("\u{feff}#brief", "#brief"));
        assert!(!at_word_start("a>=", ">="));
        assert!(!at_word_start("≥", ">="));
        assert!(!at_word_start("", ""));
    }

    #[test]
    fn a_field_replaced_at_the_first_symbol_keeps_the_run() {
        let mut run = SymbolRun::default();
        let mut typed = |before: &str, just_now, after: &str| {
            run.forget();
            before.chars().for_each(|c| drop(run.key(RunKey::Typed(c), false)));
            // The focus changes twice.
            run.field_changed(just_now);
            run.field_changed(just_now);
            after.chars().for_each(|c| drop(run.key(RunKey::Typed(c), false)));
            (run.key(RunKey::Space, false), run.moved)
        };
        assert_eq!(typed("#", true, "brief"), (Some("#brief".to_owned()), true));
        assert_eq!(typed("#", false, "brief"), (None, false));
        assert_eq!(typed("#b", true, "rief"), (None, false));
        assert_eq!(typed("h", true, "2o"), (Some("2o".to_owned()), false));
        assert_eq!(typed("", true, "#dc"), (Some("#dc".to_owned()), false));
    }

    #[test]
    fn only_the_mark_of_google_docs_tells_a_field_that_keeps_no_text() {
        assert!(keeps_no_text("_"));
        for before in ["", " ", "\u{200b}", "\n", "a_", "__", "xin "] {
            assert!(!keeps_no_text(before), "{before:?}");
        }
    }

    #[test]
    fn a_run_shown_late() {
        let one = ["mau1".to_owned()];
        assert_eq!(shown_late("gui mau1", &one), Some("mau1"));
        assert_eq!(shown_late("gui mau", &one), Some("mau1"));
        assert_eq!(shown_late("m", &one), Some("mau1"));
        // Nothing of it, or another word: the caret may be elsewhere.
        assert_eq!(shown_late("", &one), None);
        assert_eq!(shown_late("gui ", &one), None);
        assert_eq!(shown_late("xmau1", &one), None);
        assert_eq!(shown_late("xmau", &one), None);
        // `aa1`, where the `a` of `aa` is no sign of how many to delete.
        let two = ["aa1".to_owned(), "\u{e2}1".to_owned()];
        assert_eq!(shown_late("\u{e2}1", &two), Some("\u{e2}1"));
        assert_eq!(shown_late("\u{e2}", &two), Some("\u{e2}1"));
        assert_eq!(shown_late("a", &two), None);
    }
}
