//! Tracks the word left of the caret and decides what the text service does
//! with a letter key. The document is the source of truth: the host reports
//! the word before the caret after every edit (`sync`), and this type keeps the
//! engine in step with it.

use std::sync::{Mutex, PoisonError};

use ngosen_bamboo::typing::{Guessing, Key, Typing};

mod cell_text;
mod app_rules;
mod coming_back;
mod convert;
mod convert_copied;
mod detect_charset;
mod guess;
mod held_key;
mod kept_line;
mod key_steps;
mod late_text;
pub mod hotkey;
mod learning;
mod lists;
mod macros;
mod overwrite;
mod paste_watch;
pub mod language_list;
pub mod own_mode;
mod profile;
mod capital;
mod quick;
mod retone;
mod sent;
mod retype;
mod shorthand;
mod slash;
mod symbol_run;
mod tap;
mod terminal;
mod us_keys;
pub mod typing_log;
pub use app_rules::{
    AppRule, MAX_APP_RULES, app_exe, app_rule, console_procs, is_console_exe, webview_host, with_app_rule, without_app_rule,
};
pub use coming_back::ComingBack;
pub use paste_watch::PasteWatch;
pub use convert::{
    ConvertKey, ConvertMiss, ConvertSettings, Edit, OBJECT, apply_edits, charset, charsets, convert, convert_key, convert_settings,
    copied_without_selection, in_place_edits, letter_edits, made_dibv5, not_in_source, one_edit,
};
pub use convert_copied::{Copied, Written, convert_copied};
pub use detect_charset::detect_charset;
pub use guess::{Fixing, GuessOptions, Opened, SharedTable, Store, StoreFiles, fix_misspellings, guess_options, preload_store, store};
pub use learning::{Applied, forget_all, forget_word, is_damaged, keep_after, is_code_editor, learn_on, learning_on, leave_files_alone, new_words, reload_soon, save_and_wait, save_if_due, save_now, set_learning, learned_text, take_in_learned};
pub use lists::{
    MAX_DICTIONARY_WORD_CHARS, MAX_DICTIONARY_WORDS, composed_lowercase, dictionary_word, dictionary_words, lists, lists_generation, preload_lists, set_dictionary_words,
    set_dictionary_words_from,
};
pub use macros::{
    KEY_SYMBOLS, MAX_ENTRIES, MAX_TEXT_CHARS, Macro, Scope, StoredTable, VIETNAMESE_LETTERS, capitalize_macros, english_key_starts, english_macros_on, english_macro, english_table, join_table, macros_on, parse_table, paste_text, pasted, set_english_macros, set_macros, split_table, split_multi_sz, stored_table, symbol_key, symbol_key_starts,
    symbol_keys_on, symbol_text, valid_abbreviation, valid_text, word_macros_on,
};
pub use ngosen_bamboo::typing::{BracketMode, INPUT_METHODS, Settings as TypingSettings, W2uMode};
pub use capital::{CapitalKey, CapitalOptions, Capitalizer, capital_options, start_of_line};
pub use late_text::LateText;
pub use held_key::{HeldKey, formula, key_may_follow};
pub use cell_text::{CaretMove, CellText};
pub use quick::{QuickEdit, QuickOptions, QuickPunct};
pub use retone::{AfterCaret, Around, CLICKS_UNKNOWN, CaretGate, Clicks, KeyEdit, Retoned, digit_beside_digits, key_edit, moves_caret, retone_around, retone_in_word, shortcut_edits};
pub use symbol_run::{RunKey, SymbolMatch, SymbolRun, at_word_start, candidates as symbol_candidates, may_step_over, shown_forms as symbol_run_forms, symbol_match, shown_late, keeps_no_text, with_capital};
pub use kept_line::{KeptLine, shows_soon};
pub use key_steps::{KeySteps, key_steps};
pub use sent::{KeyFrom, KeyGoes, KeysInOrder, SentKeys};
pub use retype::{KeptKeys, MAX_KEPT, retyped};
pub use shorthand::{chat_shorthand_on, set_chat_shorthand};
pub use slash::{SlashRun, raw_after_slash_on, run_in, set_raw_after_slash, starts_with_slash, breaks_word};
pub use overwrite::{Overwrite, OverwriteKey};
pub use profile::{ENGLISH_PROFILE_LANGUAGES, VIETNAMESE_PROFILE_LANGUAGE};
pub use tap::{MAX_TAP_MS, ModifierTap, Tap, TapKey, button_only, lock_word_key, mode_button_blank, mode_button_wanted, pack_version, tray_hidden, tray_letters, unpack_version};
pub use terminal::{TERMINAL_READ, TerminalCheck};
pub use us_keys::{is_stock_vietnamese, us_char};

static SETTINGS: Mutex<Option<TypingSettings>> = Mutex::new(None);

/// No longer offered, to keep the list short. Still typed for those who chose
/// one before.
const RETIRED_INPUT_METHODS: [&str; 3] = ["Telex + VNI + VIQR", "VIQR", "Microsoft layout"];

/// The input methods a saved setting may name (`settings/keys.tsv`): the
/// core's, less the French VNI preset, whose é, è, ç, à the US layout the
/// profile keeps never types.
pub fn input_methods() -> impl Iterator<Item = &'static str> {
    INPUT_METHODS.iter().copied().filter(|m| !m.starts_with("VNI B"))
}

/// The input methods to choose from in the settings window and the menus.
/// The one in use is there even if retired, so that the list can mark it.
pub fn offered_input_methods(current: &str) -> impl Iterator<Item = &'static str> {
    let retired = |m: &&str| RETIRED_INPUT_METHODS.contains(m);
    input_methods().filter(move |m| !retired(m)).chain(input_methods().filter(move |m| retired(m) && *m == current))
}

/// The input method a stored `InputMethod` names, in any case; None when it
/// names none, which types Telex.
pub fn input_method(stored: &str) -> Option<&'static str> {
    input_methods().find(|m| m.eq_ignore_ascii_case(stored))
}

/// Charsets typing can write out in: Unicode, and the two legacy ones old
/// documents still use (fonts such as .VnTime and VNI-Times). The core knows
/// more; converting text covers those.
pub const OUTPUT_CHARSETS: [&str; 3] = ["Unicode", "TCVN3 (ABC)", "VNI Windows"];

/// The offered charset a stored `OutputCharset` names, in any case; None for
/// any other, which types Unicode.
pub fn output_charset(stored: &str) -> Option<&'static str> {
    OUTPUT_CHARSETS.iter().copied().find(|c| c.eq_ignore_ascii_case(stored))
}

/// Where `w` types `ư` (W2U) and `[ ]` type `ơ ư` (BracketTransform): the
/// names the Linux options store, without case. None for any other value.
fn where_mode(stored: &str) -> Option<u8> {
    match stored.to_ascii_lowercase().as_str() {
        "disabled" => Some(0),
        "non-start" => Some(1),
        "everywhere" => Some(2),
        _ => None,
    }
}

/// Whether `ch` composes only inside a word, so that it is a letter or not
/// by the word before it: brackets that type ơ ư except at a word start.
/// A route that reads the word a key late must read it before asking.
pub fn composes_inside_words_only(ch: char) -> bool {
    matches!(ch, '[' | ']' | '{' | '}') && settings().brackets == BracketMode::NonStart
}

/// The W2U value as the core's mode; None for a value it does not name.
pub fn w2u_mode(stored: &str) -> Option<W2uMode> {
    where_mode(stored).map(|m| [W2uMode::Disabled, W2uMode::NonStart, W2uMode::Everywhere][m as usize])
}

/// The BracketTransform value as the core's mode; None for a value it does
/// not name.
pub fn bracket_mode(stored: &str) -> Option<BracketMode> {
    where_mode(stored).map(|m| [BracketMode::Disabled, BracketMode::NonStart, BracketMode::Everywhere][m as usize])
}

/// The input method and tone place new words are typed with. A `Word` picks
/// them up at its next `reload`.
pub fn set_settings(settings: TypingSettings) {
    set_legacy_letters(&settings.output_charset);
    *SETTINGS.lock().unwrap_or_else(PoisonError::into_inner) = Some(settings);
}

/// Characters a legacy charset writes Vietnamese letters with that are not
/// letters themselves (TCVN3 writes đ as `®`, ư as U+00AD): empty for
/// Unicode. Read on every character the tracker looks at, so kept apart
/// from SETTINGS.
static LEGACY_LETTERS: std::sync::RwLock<Vec<char>> = std::sync::RwLock::new(Vec::new());

thread_local! {
    /// The letters of the charset this thread's word engine was built with,
    /// once built: a word another thread built for an earlier charset keeps
    /// its boundaries while the settings change, and a Unicode word never
    /// counts TCVN3's `©` as a letter.
    static WORD_LETTERS: std::cell::RefCell<Option<Vec<char>>> = const { std::cell::RefCell::new(None) };
}

fn set_legacy_letters(charset: &str) {
    *LEGACY_LETTERS.write().unwrap_or_else(PoisonError::into_inner) = legacy_letters(charset);
}

fn legacy_letters(charset: &str) -> Vec<char> {
    let mut extra = Vec::new();
    if charset != "Unicode" {
        let letters: String = macros::VIETNAMESE_LETTERS.chars().flat_map(|c| [c, c.to_uppercase().next().unwrap_or(c)]).collect();
        let written = ngosen_bamboo::typing::convert_text(&letters, "Unicode", charset, ngosen_bamboo::typing::LetterCase::Keep, false)
            .unwrap_or_default();
        extra.extend(written.chars().filter(|c| !c.is_alphabetic() && !c.is_ascii()));
        extra.sort_unstable();
        extra.dedup();
    }
    extra
}

fn settings() -> TypingSettings {
    SETTINGS.lock().unwrap_or_else(PoisonError::into_inner).clone().unwrap_or_default()
}

/// Longest word the engine can hold (its transformation buffer).
pub const MAX_WORD_CHARS: usize = 32;

/// Characters before the word that tell one word from another that reads
/// the same, see `Word::sync_text`.
pub const LEAD_CHARS: usize = 32;

pub struct Word {
    /// Ngo Sen's typing engine, made at first use so the word lists can be
    /// built on another thread meanwhile.
    typing: Option<Typing>,
    /// The settings `typing` was made with.
    built_with: Option<TypingSettings>,
    /// The word lists `typing` was made with.
    lists_with: Option<ngosen_bamboo::typing::Lists>,
    /// `lists_generation()` when the engine was built.
    /// A reset since the last key: newer lists may replace the engine.
    at_reset: bool,
    lists_built: u64,
    /// The macros generation `typing` was last given, whether they were on
    /// (a locked start turns them off, see `typing`), and whether the chat
    /// abbreviations were.
    macros_given: Option<(u64, bool, bool)>,
    /// Text of the current word as it stands before the caret. Never drops
    /// text the field shows: a composition ends with it.
    shown: String,
    /// What `type_key` last returned.
    out: String,
    /// Start of `shown` the engine committed while the word goes on (an
    /// input method that gives up on a word mid-way, "file[" in Microsoft
    /// layout). It stays as it is; the engine holds only what follows.
    committed: String,
    /// `committed` was fixed with the engine reset after it (a lock, the end
    /// of a literal run): `keys` hold only what follows it, so Backspace
    /// within that part replays them.
    fixed_start: bool,
    /// The word cannot be rebuilt as written (a pasted "café"): its keys are
    /// typed as they are until the word ends.
    literal: bool,
    /// The engine's word was rebuilt from the field's text rather than typed
    /// (pasted, or come back to with Backspace): ending it leaves it as it
    /// is, so a pasted "Tuán" does not lose its mark.
    rebuilt: bool,
    /// The letter last asked about with `would_change`: the one the user is
    /// typing, which the field then shows.
    announced: Option<char>,
    /// The word's first letter came from the field, not from a typed key
    /// (the caret landed after it): it may not expand as an abbreviation.
    found_start: bool,
    /// The field has letters right before or after this word that the word
    /// does not hold (a locked word, a composition inside a word): set by
    /// the host, kept through `reset`.
    joined: bool,
    /// The word starts with `/` and is typed as it is (`SlashRun`): set by
    /// the host before each key, kept through `reset`. The engine is not
    /// given its keys, so Đoán dấu and learning never see it.
    raw: bool,
    /// Keys the engine replays since the word started over: the core
    /// replays them all on each peek, so Backspace keeps them only up to
    /// `MAX_STEPS`.
    steps: usize,
    /// The last `LEAD_CHARS` before the word, reversed, see `sync_text`.
    lead: String,
    /// The text before a word not begun yet, for the engine to hear at its next use.
    before: Option<String>,
    /// Whether mixed-up hỏi and ngã are put right, see `set_fix_misspellings`.
    misspellings: bool,
    misspellings_given: Option<bool>,
    /// The keys typed into the engine since it was last reset, when they are
    /// all it was given (not rebuilt from text): Backspace replays them.
    keys: Option<Vec<Key>>,
    /// Space may drop keys typed after a word or split a kept word: only
    /// where the host can rewrite the word, and bring it back on Backspace.
    drop_tail: bool,
    /// Backspace right after a word end here brings the word back, see
    /// `set_gives_back`.
    gives_back: bool,
    /// Whether chat abbreviations expand, as `gives_back` was at the last
    /// word end. Kept until the next one: changing it counts an expansion
    /// waiting to be taken back as kept.
    chat: bool,
    /// The field asks not to be learned from, see `set_private`.
    private: bool,
    /// Whether macros expand at Enter, see `set_line_macros`.
    line_macros: bool,
    /// Whether macros expand in this field, see `set_macros_here`.
    macros_here: bool,
    /// Set while Enter ends the word: macros stay off where `line_macros`
    /// is not set.
    ending_line: bool,
    /// What the last word end dropped, until the next key. Kept here: the
    /// host syncs with the field after the word end, which resets the engine.
    back: Option<TakeBack>,
    /// `reset` left the engine as the word end left it, for `take_back`:
    /// resetting it counts an abbreviation it expanded as kept, so two
    /// take-backs in a row would never keep it as typed. Its next other use
    /// resets it first.
    held: bool,
    /// The word the lock key last kept, which another tap swaps between its
    /// keys and its marks (`tap_lock`). Any key or edit ends it.
    locked: Option<Locked>,
    /// The Đoán dấu store the host wants here, see `set_guess`.
    guess: Option<Store>,
    /// What Đoán dấu does with that store, see `set_guess_options`.
    options: GuessOptions,
    /// See `set_command_line`.
    command_line: Option<Store>,
    /// See `set_dot_joins`.
    dot_joins: bool,
    /// Whether the engine was last told it is on a command line.
    command_line_given: bool,
    /// The options the engine was last given.
    options_given: Option<GuessOptions>,
    /// The word end last peeked for this word: when the field then shows it
    /// after the word, the app typed it and the engine takes it too.
    end_peeked: Option<char>,
    /// The last word end gave a word Đoán dấu's marks: Backspace right after
    /// it brings back the word as typed.
    fixed: bool,
    /// Why the last `sync_text` that found other text before the word did
    /// what it did, for the log.
    lead_note: &'static str,
    lead_counts: String,
    /// A word end the app typed between compositions, until the next word.
    app_typed: Option<char>,
    /// The word the last word end left, for Backspace over that end to type on from its keys
    /// (`reopens`). Gone with the next word or a reset.
    ended: Option<Ended>,
    /// The word was taken up again with its keys (`reopens`), and no key came since.
    reopened: bool,
    /// Backspace was pressed since the last word end (`backspace`).
    erased: bool,
    /// The app typed the end of a reopened word itself (`app_typed_end`): its text may show the
    /// word without that end for a while.
    app_ended: bool,
    /// What the last word end peeked found Đoán dấu would do, for the log.
    end_note: &'static str,
    /// The next word end may be rewritten with Đoán dấu's marks, see
    /// `set_guess_writes`.
    guess_writes: bool,
    /// The host can rewrite the text before the word, see `set_moves`.
    moves: bool,
    /// It can after any key too, not only at a word end.
    moves_at_once: bool,
    /// The last `end_word` moved a key back across the Space before the word.
    end_reaches: bool,
    /// What that word end commits without the move, see `end_without_move`.
    end_unmoved: String,
    /// What the engine was last told of `moves`: telling it again would
    /// end the Backspace that puts a move back.
    moves_given: Option<(bool, bool)>,
    /// Whether fixing reaches words two or three keys off, see
    /// `set_wide_fixing`, and what the engine was last given.
    wide: bool,
    wide_given: Option<bool>,
    /// Characters before the replaced word the last `type_key` result also
    /// replaces, see `take_reach`.
    reach: usize,
    /// The text before the caret it replaces then, see `take_replaced`.
    replaced: String,
    /// The last key moved a key back across a Space: Backspace right after
    /// puts the words back as typed.
    slipped: bool,
    /// The word the last key broke by showing its keys, "phải" before the b
    /// of "fairb", or of "duơcf": Backspace right after brings it back, see `note_broken`.
    broken: Option<String>,
    /// What the field shows if the host cannot write that move and keeps
    /// the key as typed: the text before the word, reversed, and the word.
    unslipped: Option<(String, String)>,
    /// The host saw no click or caret key since the last key, for the next
    /// `sync_text` (`set_caret_stayed`).
    caret_stayed: bool,
    /// Word ends left before keys move again: one ended without writes
    /// (Shift+Space) is a boundary, and so is the end of the word after it.
    walled: u8,
}

/// A finished word as the field shows it, see `Word::ended`.
#[derive(Debug, Clone)]
struct Ended {
    /// What the engine held of it, without the key that ended it.
    word: String,
    /// The start of the word before that, and what was known of it (`Word::committed`).
    start: String,
    fixed_start: bool,
    found_start: bool,
    joined: bool,
    /// What stood before the word, as `Word::lead`.
    lead: String,
    /// The word is not the one its keys typed (a macro's text), or was read from the field: no
    /// macro of its own expands from it.
    rewritten: bool,
}

/// A word kept by the lock key in both its forms, see `Word::tap_lock`.
#[derive(Debug, Clone)]
struct Locked {
    /// The start of the word the engine did not hold (an earlier lock): it
    /// stays as it is.
    start: String,
    /// The keys typed for the rest ("tieengs").
    keys: String,
    /// The marks they make ("tiếng").
    composed: String,
    /// The field shows `composed`, else `keys`.
    shows_composed: bool,
}

/// What Backspace right after a word end brings back.
#[derive(Debug, Clone)]
struct TakeBack {
    /// The engine's part of the word as it was shown before the word end.
    dropped: String,
    /// What the word end left in the field in its place.
    left: String,
    /// `committed` and `fixed_start` before the word end: a locked start
    /// stays as it is when the rest comes back.
    start: String,
    fixed_start: bool,
    /// `keys` before the word end: Backspace after the take-back replays
    /// them as it would have before the word end.
    keys: Option<Vec<Key>>,
    /// `found_start` and `joined` before the word end: a word started from
    /// the field's text, or joined to letters before it, still may not
    /// expand as an abbreviation.
    found_start: bool,
    joined: bool,
}

/// Steps kept through Backspace before the word is rebuilt instead.
const MAX_STEPS: usize = 24;

impl Default for Word {
    fn default() -> Self {
        Self::new()
    }
}

impl Word {
    pub fn new() -> Self {
        Self {
            typing: None,
            built_with: None,
            lists_with: None,
            lists_built: 0,
            at_reset: false,
            macros_given: None,
            shown: String::new(),
            out: String::new(),
            committed: String::new(),
            fixed_start: false,
            literal: false,
            rebuilt: false,
            announced: None,
            found_start: false,
            joined: false,
            raw: false,
            steps: 0,
            lead: String::new(),
            before: None,
            misspellings: false,
            misspellings_given: None,
            keys: Some(Vec::new()),
            drop_tail: false,
            gives_back: false,
            line_macros: true,
            macros_here: true,
            ending_line: false,
            chat: false,
            private: false,
            back: None,
            held: false,
            locked: None,
            guess: None,
            end_peeked: None,
            fixed: false,
            lead_note: "",
            lead_counts: String::new(),
            app_typed: None,
            ended: None,
            reopened: false,
            erased: false,
            app_ended: false,
            end_note: "",
            guess_writes: true,
            moves: false,
            moves_at_once: false,
            end_reaches: false,
            end_unmoved: String::new(),
            moves_given: None,
            wide: true,
            wide_given: None,
            reach: 0,
            replaced: String::new(),
            slipped: false,
            broken: None,
            unslipped: None,
            walled: 0,
            caret_stayed: false,
            options: GuessOptions::default(),
            command_line: None,
            dot_joins: false,
            command_line_given: false,
            options_given: None,
        }
    }

    /// At the first key after a reset, where the engine has forgotten the
    /// sentence anyway: lists another thread published since (the words read
    /// at activation, or changed in the settings) are taken up.
    ///
    /// Inside a sentence too with no store: there the sentence only tells
    /// which words are English, and the word before is enough for that.
    fn take_up_new_lists(&mut self) {
        // Only while no word was read back into the engine since: one at the
        // caret (a click into a word) lives in that engine and must stay.
        let at_reset = std::mem::take(&mut self.at_reset);
        if (at_reset || self.guess.is_none())
            && !self.can_take_back()
            && self.shown.is_empty()
            && self.committed.is_empty()
            && self.typing.is_some()
            && self.lists_built != lists::lists_generation()
        {
            self.typing = None;
            if !at_reset {
                self.give_word_before();
            }
        }
    }

    /// Gives a new engine the word before the caret and what ended it, as
    /// the field shows them.
    fn give_word_before(&mut self) {
        let before: String = self.lead.chars().rev().collect();
        let ends: Vec<char> = self.lead.chars().take_while(|c| !is_word_char(*c)).collect();
        let word: String = {
            let word: Vec<char> = self.lead.chars().skip(ends.len()).take_while(|c| is_word_char(*c)).collect();
            word.into_iter().rev().collect()
        };
        if word.is_empty() || ends.is_empty() {
            self.before = Some(before);
            return;
        }
        let t = self.typing();
        // Nothing expands or is counted: the field has the word already.
        t.set_macros(None);
        t.set_shorthand(None);
        t.rebuild(&word);
        for end in ends.into_iter().rev() {
            t.key(Key::Char(end));
            t.take_commit();
            t.take_dropped_word();
            if t.take_change().is_some() {
                t.edit_dropped();
            }
            t.end_word();
        }
        self.macros_given = None;
        self.before = Some(before);
    }

    fn typing(&mut self) -> &mut Typing {
        if self.typing.is_none() {
            let settings = settings();
            let (lists, generation) = lists::snapshot();
            self.lists_built = generation;
            self.typing = Some(Typing::new(&settings, &lists));
            let letters = legacy_letters(&settings.output_charset);
            WORD_LETTERS.with(|w| *w.borrow_mut() = Some(letters));
            self.built_with = Some(settings);
            self.lists_with = Some(lists);
            self.macros_given = None;
            self.options_given = None;
            self.moves_given = None;
            self.wide_given = None;
            self.misspellings_given = None;
            self.command_line_given = false;
            self.held = false;
        }
        if std::mem::take(&mut self.held) {
            self.typing.as_mut().expect("made above").reset();
        }
        // After a lock the field shows more than the engine's word ("a" then
        // "vn" shows "avn"): an abbreviation there is not what was typed. A
        // start the engine committed at a non-letter ("file[") is a boundary.
        let whole = !self.committed.chars().next_back().is_some_and(is_word_char)
            && !self.lead.chars().next().is_some_and(joins_word);
        let line = self.macros_here && (self.line_macros || !self.ending_line);
        let legacy = self.legacy();
        // A word end armed before a switch to a legacy charset must not
        // carry chat abbreviations into the new engine.
        let want = (macros::generation(), whole && !self.found_start && !self.joined && line, self.chat && !legacy);
        let typing = self.typing.as_mut().expect("made above");
        if self.options_given != Some(self.options) {
            // Punctuation or Enter after a word's Space leaves the word as the
            // Space did: only the key right after a word is written over it.
            // New options do not end the sentence being guessed.
            typing.set_guessing(Guessing {
                adds_marks: self.options.marks,
                fixing: self.options.fixing,
                space_settles: true,
                ..Guessing::default()
            });
            self.options_given = Some(self.options);
        }
        // The same store again keeps the sentence being guessed.
        // A legacy charset cannot give keys back (the core refuses), so
        // nothing that Backspace would have to undo runs there.
        typing.set_store(if legacy { None } else { self.guess.as_ref() });
        let command_line = self.command_line.as_ref().filter(|_| !legacy && !self.private);
        typing.set_command_line_fixing(command_line);
        if self.command_line_given != command_line.is_some() {
            self.command_line_given = command_line.is_some();
            typing.set_correcting(command_line.is_none());
        }
        typing.set_dot_joins_words(self.dot_joins);
        // The core moves nothing with fixing off or without a store. At once
        // too: the in-place route writes the change after any key.
        // Nor across a word end that may not be written over (Shift+Space):
        // a move the field drops stays open in the engine for the next end.
        let moves = self.moves && self.guess_writes && self.walled == 0 && !legacy;
        let given = (moves, moves && self.moves_at_once);
        // A private field keeps its words as typed, as on Linux.
        let misspellings = self.misspellings && !self.private;
        if self.misspellings_given != Some(misspellings) {
            typing.set_fixing_misspellings(misspellings);
            self.misspellings_given = Some(misspellings);
        }
        // A capital inside a sentence begins a name, which keeps its spelling.
        if let Some(before) = self.before.take() {
            typing.note_text_before(&before);
        }
        if self.wide_given != Some(self.wide) {
            typing.set_wide_fixing(self.wide);
            self.wide_given = Some(self.wide);
        }
        if self.moves_given != Some(given) {
            typing.set_moving_slipped_keys(given.0);
            typing.set_moving_keys_at_once(given.1);
            self.moves_given = Some(given);
        }
        if self.macros_given != Some(want) {
            let current = if want.1 { macros::current() } else { None };
            typing.set_macros(current.as_ref());
            // The chat abbreviations go by the same rule as the user's
            // macros, and only where Backspace can take them back.
            let chat = if want.1 && want.2 { shorthand::current() } else { None };
            typing.set_shorthand(chat.as_ref());
            self.macros_given = Some(want);
        }
        typing
    }

    /// Says whether the field asks not to be learned from, as an Incognito
    /// window's: chat abbreviations do not expand there, so their counts,
    /// kept in a file, learn nothing from it. Taken up at the next word end.
    pub fn set_private(&mut self, on: bool) {
        self.private = on;
        if on {
            self.ended = None;
        }
    }

    /// Lets Đoán dấu give marks to words ended here, with `store`; None stops
    /// it. Only where the host writes the word end itself and calls
    /// `take_back` on the Backspace right after, as in place. Changing it ends
    /// the sentence being guessed.
    pub fn set_guess(&mut self, store: Option<&Store>) {
        self.guess = store.cloned();
    }

    /// Lets Space on a shell's command line put right a word typed with two keys swapped or one too
    /// many, with `store`; None stops it. The host reads the line with `sync_text`, tells the word
    /// ends the shell types itself (`command_word_ended`), as the words before decide, and calls
    /// `take_back` on the Backspace right after.
    pub fn set_command_line(&mut self, store: Option<&Store>) {
        self.command_line = store.cloned();
    }

    /// Whether digits are part of a word on a command line, as in VNI, where they are keys: the
    /// shell types one that makes no mark itself (`hcao2`). For `ConsoleTail::set_digits_in_words`.
    pub fn digits_in_words(&mut self) -> bool {
        self.command_line.is_some() && self.composes_with('1')
    }

    /// Whether `set_command_line` gave a store.
    pub fn on_command_line(&self) -> bool {
        self.command_line.is_some()
    }

    /// The shell typed the Space that ends `word` itself.
    pub fn command_word_ended(&mut self, word: &str) {
        if word.is_empty() {
            return;
        }
        self.sync(word);
        if self.end_changes(' ') {
            // Not written, so the engine must not go on from it.
            return self.moved();
        }
        self.type_key(' ', word);
    }

    /// Whether a dot goes on an address or a file name here, as in an address bar or a terminal:
    /// `barre.com` then keeps both r, which a sentence's end drops (`barre.`).
    pub fn set_dot_joins(&mut self, on: bool) {
        self.dot_joins = on;
    }

    /// Whether fixing typos reaches words two or three keys off (Telex only).
    /// On by default, as on Linux (ngosen/ngosen#1421), where users have no
    /// switch for it; tests turn it off to pin an earlier behaviour.
    pub fn set_wide_fixing(&mut self, on: bool) {
        self.wide = on;
    }

    /// Lets Space turn a common mix-up of hỏi and ngã into the word meant ("chổ" -> "chỗ "), where
    /// it may drop keys (`set_drop_tail`); `take_back` gives the word back.
    pub fn set_fix_misspellings(&mut self, on: bool) {
        self.misspellings = on;
    }

    /// What Đoán dấu does where `set_guess` gives it a store: add marks, fix
    /// mistyped words, or both. Taken up at the next key.
    pub fn set_guess_options(&mut self, options: GuessOptions) {
        self.options = options;
    }

    /// Whether Đoán dấu has a store here.
    pub fn guesses(&self) -> bool {
        self.guess.is_some()
    }

    /// Whether the engine follows the sentence across word ends, with a store or without: the
    /// words before tell it whether the next one is English. It cannot in a legacy charset.
    pub fn follows_sentence(&self) -> bool {
        !self.legacy()
    }

    /// Whether this word's engine writes a legacy charset (TCVN3, VNI), which
    /// the core cannot take back from: guesses, moves, dropped keys and chat
    /// abbreviations stay off there.
    fn legacy(&self) -> bool {
        self.built_with.as_ref().is_some_and(|s| s.output_charset != "Unicode")
    }

    /// Whether the word end about to be peeked or typed may take Đoán dấu's
    /// marks: not where Backspace cannot take them back (a key queued
    /// behind an edit) or the key may be a command (Shift+Space). The
    /// sentence goes on either way. Set before each word end.
    pub fn set_guess_writes(&mut self, on: bool) {
        self.guess_writes = on;
    }

    /// Lets a key typed on the wrong side of a Space move back to its word
    /// (`truowc s` gives `trước `, `nguoif wddi ` gives `người đi `). Only
    /// where the host writes `type_key`'s result over `take_reach` more
    /// characters before the word and calls `take_back` on the Backspace
    /// right after. `at_once` moves a key as it is typed (`truowc s`), for a
    /// host that writes the result of any key; otherwise only a word end
    /// moves one. Set before each key; taken up at the next use.
    pub fn set_moves(&mut self, on: bool, at_once: bool) {
        self.moves = on;
        self.moves_at_once = at_once;
    }

    /// Whether the word end last given to `end_word` moves a key back across
    /// the Space before the word: what it returns then replaces text before
    /// the word too, as `take_reach` tells once the key is typed.
    pub fn end_moves_back(&self) -> bool {
        self.end_reaches
    }

    /// What the word end last given to `end_word` commits in place of the
    /// word when it moves a key back (`end_moves_back`): the word as the
    /// engine ends it, which may not be the word shown ("rôi" ends as
    /// "rooi "), with the key. The move then replaces that text.
    pub fn end_without_move(&self) -> &str {
        &self.end_unmoved
    }

    /// How many characters before the word given to the last `type_key` its
    /// result also replaces: a key moved back across a Space changed the
    /// word before it too. 0 otherwise.
    pub fn take_reach(&mut self) -> usize {
        std::mem::take(&mut self.reach)
    }

    /// The text the last `type_key` result replaces when it reaches before
    /// the word (`take_reach`): the field must still end with it, the key
    /// included. A host that did not read that text checks it. Empty
    /// otherwise.
    pub fn take_replaced(&mut self) -> String {
        std::mem::take(&mut self.replaced)
    }

    /// The host could not write the last `type_key` result that reached
    /// before the word and typed the key as it is: the engine hears the
    /// change was dropped, so it neither keeps the move nor learns it, and
    /// types on with the key, which can still move once its word ends.
    pub fn field_edit_failed(&mut self) {
        if !std::mem::take(&mut self.slipped) {
            return;
        }
        let t = self.typing();
        t.edit_dropped();
        let (preedit, keys) = (t.preedit().to_owned(), t.raw_text());
        match self.unslipped.take() {
            Some((lead, plain)) if plain == preedit => {
                self.lead = lead;
                self.back = None;
                self.fixed = false;
                self.resume(preedit, &keys);
            }
            // The engine's word is not what the field shows.
            _ => self.moved(),
        }
    }

    /// Whether typing `ch` with no word before the caret moves a key back
    /// across the Space before it: the host then types the key itself.
    pub fn moves_back(&mut self, ch: char) -> bool {
        if !self.moves || !self.moves_at_once || self.literal || self.raw || !self.shown.is_empty() {
            return false;
        }
        let peek = self.typing().peek(Key::Char(ch));
        let out = format!("{}{}{}", self.committed, peek.commit, peek.preedit);
        peek.took && peek.change.is_some_and(|(old, new)| self.reach_edit(&out, &old, &new).is_some())
    }

    /// The edit a change that does not fit in `out` makes when the text
    /// before the word (`lead`) ends with the rest of `old`: the characters
    /// before the word it replaces, and what replaces them with `out`.
    fn reach_edit(&self, out: &str, old: &str, new: &str) -> Option<(usize, String)> {
        if !self.moves || self.guess.is_none() || self.legacy() || !self.guess_writes {
            return None;
        }
        let lead: String = self.lead.chars().rev().collect();
        let field = format!("{lead}{out}");
        let start = field.len().checked_sub(old.len())?;
        if !field.ends_with(old) || start >= lead.len() {
            return None;
        }
        Some((lead[start..].chars().count(), new.to_owned()))
    }

    /// Takes up the settings last given to `set_settings`, forgetting the word.
    pub fn reload(&mut self) {
        self.reset();
        self.typing = None;
        self.built_with = None;
        self.macros_given = None;
        // Until the next engine is built, the word read at the caret splits
        // as the current settings do.
        WORD_LETTERS.with(|w| *w.borrow_mut() = None);
    }

    /// Whether this word types with settings other than `new`, or with lists
    /// from before the dictionary words changed. Each word
    /// compares with its own: another input thread in the process may have
    /// taken up `new` already. False before the first key.
    pub fn built_for_other(&self, new: &TypingSettings) -> bool {
        // Newer lists alone wait for the next reset: they do not end a word.
        self.built_with.as_ref().is_some_and(|s| s != new)
    }

    /// Whether the input method builds words with `ch` though it is not a
    /// letter, as VNI does with digits: such a key goes through `would_change`
    /// like a letter.
    pub fn composes_with(&mut self, ch: char) -> bool {
        !ch.is_alphabetic() && self.typing().composes_with(Key::Char(ch))
    }

    /// Brings the word in step with `text`, the text before the caret with
    /// at least `LEAD_CHARS` before the word when there are. A word with
    /// other text before it than last time is another word even when it
    /// reads the same (the caret moved to an identical word): the keys typed
    /// for one are not the other's.
    pub fn sync_text(&mut self, text: &str) {
        // Chromium shows a Space as U+00A0 until more text follows it.
        let plain;
        let text = if text.contains('\u{a0}') {
            plain = as_typed(text);
            &plain
        } else {
            text
        };
        if self.broken.is_some()
            && let Some(lead) = text.strip_suffix(self.shown.as_str())
            && lead.chars().rev().take(LEAD_CHARS).eq(self.lead.chars())
        {
            // As the key that broke the word left it. A digit in it ("fai39")
            // would read as the end of a word.
            return;
        }
        if self.reopens(text) {
            return;
        }
        let typed = self.app_typed;
        let digits = self.digits_in_words();
        let word = word_on_line(text, digits);
        let lead: String = text[..text.len() - word.len()].chars().rev().take(LEAD_CHARS).collect();
        // Reads after a word end the app typed (`app_typed_end`), until the
        // next word: the text before it was typed in compositions, which
        // may not have been read, and a read may come before the app shows
        // the separator. One right before the caret is enough.
        if lead != self.lead && word.is_empty() && typed.is_some_and(|c| lead.starts_with(c)) {
            self.lead_note = "word end typed by the app between compositions";
            self.lead = lead.clone();
        }
        let stayed = std::mem::take(&mut self.caret_stayed);
        if lead != self.lead && !self.app_ended_word(&lead) && stayed && self.changed_further_back(&lead) {
            // The app changed text further back itself (Word's AutoCorrect
            // gave the sentence a capital): the words typed since stand.
            self.lead_note = "text further back changed by the app, word kept";
            self.lead = lead;
            if let Some(ended) = &mut self.ended {
                let past = ended.start.chars().count() + ended.word.chars().count() + 1;
                ended.lead = text.chars().rev().skip(past).take(LEAD_CHARS).collect();
            }
        } else if lead != self.lead {
            // A word end the app typed is in `lead` already.
            let same = lead.chars().zip(self.lead.chars()).take_while(|(a, b)| a == b).count();
            self.lead_counts = format!(
                "read {} kept {} same {same}, word {}",
                lead.chars().count(),
                self.lead.chars().count(),
                word.chars().count()
            );
            self.reset();
            self.lead = lead;
        }
        self.sync(word);
        if word.is_empty() {
            self.before = Some(self.lead.chars().rev().collect());
        }
    }

    /// Tells the next `sync_text` that the caret stayed where the last key
    /// left it, as the host's click and caret watch shows: text read further
    /// back than the word a key could move back into may then differ (the app
    /// changed it, as Word's AutoCorrect does) without the word being read
    /// afresh. The same words near the caret elsewhere would read the same.
    pub fn set_caret_stayed(&mut self, on: bool) {
        self.caret_stayed = on;
    }

    /// Whether `lead`, read before the word, differs from the one kept only
    /// before the word a key could move back into and the character before
    /// that word.
    fn changed_further_back(&self, lead: &str) -> bool {
        let kept: Vec<char> = self.lead.chars().collect();
        let gap = kept.iter().take_while(|c| !is_word_char(**c)).count();
        let word = kept[gap..].iter().take_while(|c| is_word_char(**c)).count();
        if word == 0 {
            return false;
        }
        let near = (gap + word + 1).min(kept.len());
        lead.chars().take(near).eq(kept[..near].iter().copied())
    }

    /// Lengths behind the last lead note: no text, for the log.
    pub fn lead_counts(&mut self) -> String {
        std::mem::take(&mut self.lead_counts)
    }

    /// Whether the field now shows the word and the end last peeked after
    /// it, as `lead` reads: the app typed that key, so the engine types it
    /// too and goes on with the sentence. A change it would make now is not
    /// in the field: the engine hears that it was dropped.
    fn app_ended_word(&mut self, lead: &str) -> bool {
        self.lead_note = "other text before the word";
        let Some(end) = self.end_peeked.take() else { return false };
        if !self.follows_sentence() || self.literal || self.raw {
            self.lead_note = "word end not followed";
            return false;
        }
        let ended = format!("{}{end}", self.shown);
        let expected: String = ended.chars().rev().chain(self.lead.chars()).take(LEAD_CHARS).collect();
        if lead != expected {
            self.lead_note = "word end peeked, field shows other text";
            return false;
        }
        self.lead_note = "word end typed by the app";
        let part = format!("{}{end}", &self.shown[self.committed.len()..]);
        self.held = false;
        let t = self.typing();
        // The app typed the key as it is: nothing dropped, nothing expanded.
        // Checked before the key is typed: an abbreviation the engine would
        // expand counts as kept once typed, though the field never showed it.
        t.set_drop_kept_tail(false);
        if t.peek(Key::Char(end)).commit != part {
            self.lead_note = "word end typed by the app, engine committed other text";
            return false;
        }
        t.key(Key::Char(end));
        t.take_commit();
        let changed = t.take_change().is_some();
        t.take_dropped_word();
        if changed {
            t.edit_dropped();
            self.lead_note = "word end typed by the app, its change dropped";
        }
        let mut word = self.ended_word(&part, self.committed.clone(), self.fixed_start, self.found_start, self.joined);
        if let Some(word) = &mut word {
            word.rewritten = self.rebuilt;
        }
        self.word_ended(&ended);
        self.ended = word;
        true
    }

    /// What Backspace may reopen once `commit`, the engine's word and the key that ended it, is in
    /// the field after `start`. Not in a private field, whose keys are not kept.
    fn ended_word(&self, commit: &str, start: String, fixed_start: bool, found_start: bool, joined: bool) -> Option<Ended> {
        let (end, _) = commit.char_indices().next_back()?;
        let word = commit[..end].to_owned();
        let whole = !word.is_empty() && word.chars().all(is_word_char) && !self.private;
        let lead = self.lead.clone();
        whole.then_some(Ended { word, start, fixed_start, found_start, joined, lead, rewritten: false })
    }

    /// Backspace took the key that ended the last word off the field: the engine takes the word
    /// up again with the keys typed for it, so the next one goes on as if that key was never
    /// typed (`ddaay`, Space, Backspace, `s` gives `đấy`). False when `text` shows anything else;
    /// the word is then read from its letters.
    fn reopens(&mut self, text: &str) -> bool {
        if self.ended.is_none() || !self.shown.is_empty() {
            return false;
        }
        // Only the end is gone from what stood before the caret.
        if !text.chars().rev().take(LEAD_CHARS - 1).eq(self.lead.chars().skip(1)) {
            return false;
        }
        let Some(Ended { word, start, fixed_start, found_start, joined, lead, rewritten }) = self.ended.take() else {
            return false;
        };
        let shown = format!("{start}{word}");
        if trailing_word(text) != Some(shown.as_str()) {
            return false;
        }
        if !self.erased {
            // Nothing was erased: the caret is elsewhere, or the app is yet to show that end.
            if !self.app_ended {
                return false;
            }
            self.ended = Some(Ended { word, start, fixed_start, found_start, joined, lead, rewritten });
            return true;
        }
        // Set before the engine is used: a change to what decides the macros afterwards would
        // give them again and lose the word reopened.
        let before: String = text[..text.len() - shown.len()].chars().rev().take(LEAD_CHARS).collect();
        if before != lead {
            // The same word somewhere else.
            return false;
        }
        self.lead = before;
        self.before = None;
        self.shown = shown;
        self.committed = start;
        self.fixed_start = fixed_start;
        self.found_start = found_start;
        self.joined = joined;
        self.literal = false;
        self.rebuilt = rewritten;
        self.locked = None;
        self.announced = None;
        self.end_peeked = None;
        self.app_typed = None;
        self.keys = None;
        self.steps = 1;
        let t = self.typing();
        t.reopen_committed(&word);
        self.reopened = t.preedit() == word;
        if !self.reopened {
            let shown = std::mem::take(&mut self.shown);
            self.resync(&shown);
        }
        self.lead_note = "word end erased, word reopened";
        true
    }

    /// The engine committed `ended`, the word and the key that ended it, and
    /// the field shows it: the next word goes on with the sentence.
    fn word_ended(&mut self, ended: &str) {
        self.typing().end_word();
        self.walled = if self.guess_writes { self.walled.saturating_sub(1) } else { 1 };
        self.between_words(ended);
    }

    /// The field shows `ended` before the caret and no word after it.
    fn between_words(&mut self, ended: &str) {
        // As `sync_text` reads it: a macro's text may hold a no-break space.
        self.lead = as_typed(ended).chars().rev().chain(self.lead.chars()).take(LEAD_CHARS).collect();
        self.shown.clear();
        self.committed.clear();
        self.fixed_start = false;
        self.literal = false;
        self.rebuilt = false;
        self.found_start = false;
        self.steps = 0;
        self.keys = Some(Vec::new());
        self.locked = None;
        self.announced = None;
        self.end_peeked = None;
        self.app_typed = None;
        self.ended = None;
        self.reopened = false;
        self.erased = false;
        self.app_ended = false;
    }

    /// Whether the field has letters right before or after the word that it
    /// does not hold: a composition started after a locked word ("avn") or
    /// inside a word ("foovnbar"). Such a word is not an abbreviation.
    pub fn set_joined(&mut self, on: bool) {
        self.joined = on;
    }

    /// Whether the word being typed starts with `/` and is typed as it is.
    /// The engine starts over when this changes.
    pub fn set_raw(&mut self, on: bool) {
        if self.raw != on {
            self.raw = on;
            self.reset();
        }
    }

    /// The caret moved: the word it lands on was not typed with these keys.
    pub fn moved(&mut self) {
        self.back = None;
        self.fixed = false;
        self.slipped = false;
        self.broken = None;
        self.announced = None;
        self.reset();
        self.lead.clear();
    }

    /// The caret may have moved while a composition keeps the word: the
    /// word stays as it is, and the text before it is no longer known, so no
    /// key moves back across a Space into it.
    pub fn forget_lead(&mut self) {
        self.lead.clear();
    }

    /// Whether `ch` ends the word with this input method: Space or
    /// punctuation that does not compose (VIQR's marks, VNI's digits do).
    pub fn is_word_end(&mut self, ch: char) -> bool {
        ends_word(ch) && !self.composes_with(ch)
    }

    /// Why the last sync that found other text before the word did what it
    /// did. No text, for the log.
    pub fn lead_note(&mut self) -> &'static str {
        std::mem::take(&mut self.lead_note)
    }

    /// What the last word end peeked found Đoán dấu would do. No text, for
    /// the log.
    pub fn end_note(&mut self) -> &'static str {
        std::mem::take(&mut self.end_note)
    }

    /// Backspace goes to the app: only after one may a text without the last word's end mean
    /// that it was erased, not that the app is yet to show it.
    pub fn backspace(&mut self) {
        self.erased = true;
    }

    /// Whether Backspace went over the end of the last word and no text read has shown it gone.
    pub fn erase_unread(&self) -> bool {
        self.erased && self.ended.is_some()
    }

    /// Whether the word is `word`, taken up again with its keys: reading it afresh from the text
    /// would lose them.
    pub fn has_reopened(&self, word: &str) -> bool {
        self.reopened && self.shown == word
    }

    /// The word the last key broke, when Backspace right after it should bring it back.
    pub fn broken_word(&self) -> Option<&str> {
        self.broken.as_deref()
    }

    /// The word was read back from the text after Backspace mended it: a stray key may break it
    /// again, as one just taken up again with its keys.
    pub fn restored(&mut self) {
        self.reopened = !self.literal && !self.shown.is_empty() && self.keys.is_none();
    }

    /// The word the tracker believes is before the caret.
    pub fn shown(&self) -> &str {
        &self.shown
    }

    pub fn reset(&mut self) {
        if let Some(t) = &mut self.typing {
            if self.back.is_some() {
                self.held = true;
            } else {
                // Ends the sentence, which Đoán dấu learns from, before
                // newer lists replace the engine: here if they are ready,
                // before the word at the caret is read back into it.
                t.reset();
                self.at_reset = true;
                if self.lists_built != lists::lists_generation() {
                    self.typing = None;
                }
            }
        }
        // The engine forgets the words a move could reach.
        self.walled = 0;
        self.broken = None;
        self.shown.clear();
        self.committed.clear();
        self.fixed_start = false;
        self.literal = false;
        self.rebuilt = false;
        self.found_start = false;
        self.steps = 0;
        self.keys = Some(Vec::new());
        self.locked = None;
        self.end_peeked = None;
        self.app_typed = None;
        self.ended = None;
        self.reopened = false;
        self.erased = false;
        self.app_ended = false;
    }

    /// Forgets the word, as a composition ending or starting at the caret
    /// does, where nothing before it is read. Right after a word end while
    /// guessing, the sentence goes on: the engine holds no word, so there
    /// is nothing to forget. Otherwise as `reset`.
    pub fn reset_word(&mut self) {
        let between_words = self.follows_sentence()
            && self.shown.is_empty()
            && !self.held
            && self.typing.as_ref().is_some_and(|t| t.preedit().is_empty());
        if !between_words {
            return self.reset();
        }
        self.app_typed = None;
        self.committed.clear();
        self.fixed_start = false;
        self.literal = false;
        self.rebuilt = false;
        self.found_start = false;
        self.steps = 0;
        self.keys = Some(Vec::new());
        self.locked = None;
        self.end_peeked = None;
    }

    /// Whether typing `ch` would change the word beyond appending `ch`.
    /// When false the key can go to the app untouched. Leaves the engine as
    /// it was.
    pub fn would_change(&mut self, ch: char) -> bool {
        self.take_up_new_lists();
        self.back = None;
        self.fixed = false;
        self.slipped = false;
        self.broken = None;
        self.locked = None;
        self.announced = Some(ch);
        if self.literal || self.raw {
            return false;
        }
        let peek = self.typing().peek(Key::Char(ch));
        if !peek.took {
            return false;
        }
        let new = format!("{}{}{}", self.committed, peek.commit, peek.preedit);
        !is_append(&self.shown, &new, ch)
    }

    /// Whether `ch` would change the word rather than follow it, as
    /// `would_change` says, without announcing the key: VIQR's `.` is a tone
    /// after "ban" and a period after "xong" when the word cannot take it.
    pub fn takes_into_word(&mut self, ch: char) -> bool {
        if self.literal || self.raw {
            return false;
        }
        let peek = self.typing().peek(Key::Char(ch));
        peek.took && !is_append(&self.shown, &format!("{}{}{}", self.committed, peek.commit, peek.preedit), ch)
    }

    /// Lets Space drop the keys typed after a word ("đượcd" -> "được ") or
    /// split a kept word ("côngty" -> "công ty "). Turn it on only where the
    /// host rewrites the word at its end and calls `take_back` on the
    /// Backspace right after.
    pub fn set_drop_tail(&mut self, on: bool) {
        self.drop_tail = on;
    }

    /// Says whether the host brings the word back on the Backspace right
    /// after the word end being typed (`take_back`), as Space can. Chat
    /// abbreviations expand only there, as on Linux: a terminal or an app
    /// typed into with keys keeps "ko". Set before each word end; taken up
    /// when the word end is peeked or typed.
    pub fn set_gives_back(&mut self, on: bool) {
        self.gives_back = on;
    }

    /// Says whether Enter expands macros here. Terminals run the line as
    /// typed: there Enter only brings an English word back (`less`, not
    /// `les`), as Space does. Space and punctuation still expand them.
    pub fn set_line_macros(&mut self, on: bool) {
        self.line_macros = on;
    }

    /// Whether macros and chat abbreviations expand in this field: not where
    /// an abbreviation is itself written.
    pub fn set_macros_here(&mut self, on: bool) {
        self.macros_here = on;
    }

    /// The start of the word the engine no longer holds (`committed`): the
    /// rest is the part a composition shows.
    pub fn committed(&self) -> &str {
        &self.committed
    }

    /// Whether Space may drop keys here, see `set_drop_tail`.
    pub fn drops_tail(&self) -> bool {
        self.drop_tail && !self.legacy()
    }

    /// Tells the engine whether the word end `end` about to be peeked or
    /// typed may drop keys.
    fn arm_end(&mut self, end: Key) {
        // Which word ends expand a chat abbreviation is the engine's rule.
        self.chat = self.gives_back && !self.private && !self.legacy();
        let on = self.drop_tail && !self.legacy();
        self.typing().set_drop_kept_tail(on && end == Key::Char(' '));
    }

    /// For Backspace right after the Space that dropped keys or split a
    /// word, with `before` the text before the caret: brings the keys back as
    /// the word being typed and returns the edit that shows them, as the
    /// characters to delete before the caret and the text to put there.
    /// None when there is nothing to take back or the field no longer ends
    /// with what that Space left: the Backspace then goes on as usual.
    pub fn take_back(&mut self, before: &str) -> Option<(usize, String)> {
        // As `sync_text` reads it next.
        let before = &as_typed(before);
        self.locked = None;
        if std::mem::take(&mut self.slipped) {
            return self.undo_slip(before);
        }
        if std::mem::take(&mut self.fixed) {
            return self.undo_fix(before);
        }
        if let Some(word) = self.broken.take() {
            return self.undo_broken(word, before);
        }
        let TakeBack { dropped, left, start, fixed_start, keys, found_start, joined } = self.back.take()?;
        if dropped.is_empty() || !before.ends_with(&format!("{start}{left}")) {
            return None;
        }
        let (delete, insert) = suffix_edit(&left, &dropped);
        let insert = insert.to_owned();
        // The text before the word as the field will read after the edit, so
        // the next sync takes it for this word, not another.
        let keep = &before[..before.len() - left.len()];
        let field = format!("{keep}{dropped}");
        let rest = word_on_line(&field, self.digits_in_words());
        self.lead = field[..field.len() - rest.len()].chars().rev().take(LEAD_CHARS).collect();
        // The engine holds the word again as typed, from its keys, after the
        // start it had before the word end. Set before the engine is used:
        // a change to what decides the macros afterwards would give them
        // again and lose the word reopened.
        self.shown = format!("{start}{dropped}");
        self.committed = start;
        self.fixed_start = fixed_start;
        self.found_start = found_start;
        self.joined = joined;
        self.literal = false;
        self.rebuilt = false;
        self.steps = keys.as_ref().map_or(1, Vec::len);
        self.keys = keys;
        // As the word end left it, so an abbreviation taken back counts.
        self.held = false;
        let t = self.typing();
        t.reopen_committed(&dropped);
        // The engine may reopen the word in another form ("vàpb" as "vapb"):
        // Backspace still brings back what was shown, then typed as it is.
        let as_shown = t.preedit() != dropped;
        if as_shown {
            // Typed on as it is, after the start kept as it was.
            self.typing().reset();
            self.literal = true;
            self.keys = None;
        }
        Some((delete, insert))
    }

    /// Backspace right after a key that moved a key back across a Space: the
    /// words come back as typed, with the keys after the Space the word
    /// being typed. `before` must reach back over both words.
    fn undo_slip(&mut self, before: &str) -> Option<(usize, String)> {
        self.back = None;
        self.fixed = false;
        let t = self.typing();
        let Some((shown, typed)) = t.undo_space_slip() else {
            self.moved();
            return None;
        };
        let (preedit, keys) = (t.preedit().to_owned(), t.raw_text());
        if !before.ends_with(&shown) {
            self.moved();
            return None;
        }
        let insert = format!("{typed}{preedit}");
        let (delete, tail) = suffix_edit(&shown, &insert);
        let tail = tail.to_owned();
        let rest = format!("{}{typed}", &before[..before.len() - shown.len()]);
        self.lead = rest.chars().rev().take(LEAD_CHARS).collect();
        self.resume(preedit, &keys);
        Some((delete, tail))
    }

    /// Remembers `word` as shown before the last key, when that key put the
    /// word's keys in its place and Backspace should bring it back: a tone
    /// the word did not take ("dduowcjf"), or any stray key after a word short
    /// typing made ("fairb"), not a letter the app would delete just as well.
    /// Not the tone the word has: after "aass" the engine's Backspace gives
    /// "ấ" too, but the s was typed to undo it; nor a letter that made an
    /// English word ("beefy"). After a short word a repeated tone key
    /// ("fairr") is a stray key like any other, as on Linux. A word read from
    /// the field has no keys to tell by and is left alone; for one just
    /// `reopened` the engine knows.
    fn note_broken(&mut self, word: String, reopened: bool, key: char) {
        let one_less = self.shown.char_indices().last().map_or("", |(i, _)| &self.shown[..i]);
        if word.is_empty() || one_less == word || (self.keys.is_none() && !reopened) || self.legacy() {
            return;
        }
        let gives_back = || {
            let peek = self.typing.as_ref()?.peek(Key::Backspace);
            let same = peek.took && peek.commit.is_empty() && format!("{}{}", self.committed, peek.preedit) == word;
            Some(same && (reopened || self.was_short(&peek.preedit)))
        };
        if self.is_stray_tone(&word, key) || gives_back() == Some(true) {
            self.broken = Some(word);
        }
    }

    /// Whether the last key is a tone other than the one `word` has, and the word lost its own to
    /// it. The engine's Backspace gives some of these words back as keys ("nguowifs"). Not where
    /// the keys were meant: an English word ("major") and capitals with digits ("AT12").
    fn is_stray_tone(&self, word: &str, key: char) -> bool {
        // Its digits are other tones, and it is no longer offered.
        if self.built_with.as_ref().is_some_and(|s| s.input_method == "Microsoft layout") {
            return false;
        }
        let typed = retone::tone_of_key(key);
        let had = retone::tone_of(word);
        typed.is_some()
            && had.is_some()
            && typed != had
            && retone::tone_of(&self.shown).is_none()
            && (key.is_alphabetic() || word.chars().any(char::is_lowercase))
            && !lists::is_common_english(&self.shown)
    }

    /// Whether the keys before the last one make `word` with short typing on
    /// and something else with it off.
    fn was_short(&self, word: &str) -> bool {
        let (Some(settings), Some(lists)) = (&self.built_with, &self.lists_with) else { return false };
        if !settings.short_finals && !settings.short_onsets {
            return false;
        }
        let Some([keys @ .., _]) = self.keys.as_deref() else { return false };
        let typed = |settings: &TypingSettings| {
            let mut t = Typing::new(settings, lists);
            for &key in keys {
                t.key(key);
            }
            t.preedit().to_owned()
        };
        typed(settings) == word
            && typed(&TypingSettings { short_finals: false, short_onsets: false, ..settings.clone() }) != word
    }

    /// Backspace right after the key that broke `word`: the engine goes back
    /// to before that key.
    fn undo_broken(&mut self, word: String, before: &str) -> Option<(usize, String)> {
        if !before.ends_with(&self.shown) {
            return None;
        }
        let shown = self.shown.clone();
        let t = self.typing();
        t.key(Key::Backspace);
        let commit = t.take_commit();
        let preedit = t.preedit().to_owned();
        if commit.is_empty() && format!("{}{preedit}", self.committed) == word {
            match &mut self.keys {
                Some(keys) => _ = keys.pop(),
                None => self.reopened = true,
            }
        } else if self.keys.is_none() {
            // A word brought back before has no keys: it is read from its letters once more.
            self.resync(&word);
            self.restored();
        } else if !self.back(&word) {
            // The engine no longer holds what the field shows.
            self.resync(&shown);
            return None;
        }
        self.end_peeked = None;
        let (delete, insert) = suffix_edit(&shown, &word);
        let insert = insert.to_owned();
        self.shown = word;
        Some((delete, insert))
    }

    /// The field shows `preedit`, the engine's word, after `lead`.
    fn resume(&mut self, preedit: String, keys: &str) {
        self.committed.clear();
        self.fixed_start = false;
        self.literal = false;
        self.rebuilt = false;
        self.found_start = false;
        self.held = false;
        self.locked = None;
        self.end_peeked = None;
        // Backspace replays the keys only when the word shows them as typed.
        self.keys = (keys == preedit).then(|| preedit.chars().map(Key::Char).collect());
        self.steps = preedit.chars().count().max(1);
        self.shown = preedit;
    }

    /// Backspace right after a word end that gave the word Đoán dấu's marks:
    /// the word as typed comes back to type on.
    fn undo_fix(&mut self, before: &str) -> Option<(usize, String)> {
        self.back = None;
        let t = self.typing();
        let Some(shown) = t.undo_fix() else {
            self.moved();
            return None;
        };
        let typed = t.preedit().to_owned();
        if typed.is_empty() || !before.ends_with(&shown) {
            self.moved();
            return None;
        }
        let (delete, insert) = suffix_edit(&shown, &typed);
        let insert = insert.to_owned();
        let field = format!("{}{typed}", &before[..before.len() - shown.len()]);
        let rest = word_on_line(&field, self.digits_in_words());
        self.lead = field[..field.len() - rest.len()].chars().rev().take(LEAD_CHARS).collect();
        self.shown = typed;
        self.committed.clear();
        self.fixed_start = false;
        self.literal = false;
        self.rebuilt = false;
        // The word as typed is its keys when the engine reads it so, which
        // the lock key needs to show them again.
        let raw = self.typing().raw_text();
        self.keys = (raw == self.shown).then(|| self.shown.chars().map(Key::Char).collect());
        self.steps = 1;
        self.end_peeked = None;
        Some((delete, insert))
    }

    /// After `take_back`, when the host could not make its edit: the field
    /// still shows the word end.
    pub fn take_back_failed(&mut self) {
        self.moved();
    }

    /// A key other than Backspace came after a word end: Backspace no longer
    /// brings back what it dropped or changed. While guessing, the sentence
    /// goes on: the engine counts an abbreviation it expanded as kept at its
    /// next key or reset, so no reset is needed for that.
    pub fn expire_take_back(&mut self) {
        if !self.follows_sentence() {
            return self.forget_take_back();
        }
        self.fixed = false;
        self.slipped = false;
        self.broken = None;
        // A reset held for the take-back is still due at the next use.
        self.back = None;
    }

    /// Another key than Backspace is about to be planned: the word the last
    /// key broke stays broken, and the field is read as usual again.
    pub fn forget_broken(&mut self) {
        self.broken = None;
    }

    /// After a word end that may not take back what it dropped or expanded
    /// (punctuation in a composition): Backspace can still take back a guess
    /// it wrote, nothing else.
    pub fn forget_dropped(&mut self) {
        if self.back.is_some() || self.held {
            self.forget_take_back();
        }
    }

    /// A character the app typed by itself between words, outside a
    /// composition: a word end is typed into the engine too, so a sentence
    /// ends where the text does, and the text before the next word reads as
    /// expected. Nothing is written for it. Anything else (a digit) ends the
    /// sentence.
    pub fn app_typed_end(&mut self, end: char) {
        // A macro's text may still change in the engine, though not in the field.
        if self.reopened && !self.rebuilt && self.is_word_end(end) && !self.end_changes(end) {
            let shown = self.shown.clone();
            self.type_key(end, &shown);
            self.app_ended = true;
            return;
        }
        if !self.follows_sentence() || !self.shown.is_empty() || end.is_alphabetic() {
            return;
        }
        if !self.is_word_end(end) {
            return self.moved();
        }
        let t = self.typing();
        t.set_drop_kept_tail(false);
        t.key(Key::Char(end));
        t.take_commit();
        if t.take_change().is_some() {
            t.edit_dropped();
        }
        t.take_dropped_word();
        self.word_ended(&end.to_string());
        self.end_peeked = None;
        self.app_typed = Some(end);
    }

    /// Forgets what the last word end dropped: Backspace no longer brings it
    /// back (focus moved to another field).
    pub fn forget_take_back(&mut self) {
        // An abbreviation it expanded is kept now: left until the next key,
        // a focus change would never count it. Held by a sync or not (a
        // window route syncs only before the next key).
        self.fixed = false;
        self.slipped = false;
        self.broken = None;
        let pending = self.back.take().is_some();
        if (std::mem::take(&mut self.held) || pending)
            && let Some(t) = &mut self.typing
        {
            t.reset();
        }
    }

    /// Whether `take_back` may have something to bring back: the last key
    /// was a word end that dropped keys, or broke a short word.
    pub fn can_take_back(&self) -> bool {
        self.back.is_some() || self.fixed || self.slipped || self.broken.is_some()
    }

    /// `can_take_back` in a console: the word a stray key broke, as in any app, and what Space did
    /// on a command line it was let to fix.
    pub fn console_takes_back(&self) -> bool {
        self.broken.is_some() || (self.on_command_line() && self.can_take_back())
    }

    /// Whether `take_back` would put back a key moved across a Space: its
    /// edit then reaches before the word, and no word stays open after it
    /// when a word end moved the key.
    pub fn takes_back_move(&self) -> bool {
        self.slipped
    }

    /// Keeps the word as it is shown (the lock key, a tap of Ctrl): ending it
    /// changes nothing, and the next key starts a new engine word after it.
    pub fn lock(&mut self) {
        self.locked = None;
        if self.shown.is_empty() {
            return;
        }
        self.committed.clone_from(&self.shown);
        self.fixed_start = true;
        self.typing().reset();
        self.literal = false;
        self.rebuilt = false;
        self.steps = 0;
        self.keys = Some(Vec::new());
    }

    /// A tap of the lock key where the host can rewrite the word, as on
    /// Linux: the first tap keeps the word as shown, each further one swaps
    /// it between the keys typed and the marks they make ("tiếng" and
    /// "tieengs"). A word shown as its keys gets its marks at the first tap,
    /// since keeping the keys needs no lock. Returns the edit that shows the
    /// other form, as the characters to delete before the caret and the text
    /// to put there; None leaves the field as it is.
    pub fn tap_lock(&mut self) -> Option<(usize, String)> {
        if self.locked.is_some() {
            return self.swap_locked();
        }
        let forms = self.typed_forms();
        self.lock();
        let (start, keys, composed, preedit) = forms?;
        let shows_composed = preedit != keys;
        self.locked = Some(Locked { start, keys, composed, shows_composed });
        if shows_composed { None } else { self.swap_locked() }
    }

    /// A key that leaves the text alone (Esc, a shortcut) was pressed: the
    /// next tap of the lock key no longer swaps the word.
    pub fn forget_lock(&mut self) {
        self.locked = None;
    }

    /// The keys behind `shown`, the word as the field has it, when the engine
    /// made something else of them ("ư" from `w`). None where the keys are
    /// not known.
    pub fn keys_behind(&mut self, shown: &str) -> Option<String> {
        self.sync(shown);
        let (start, keys, composed, preedit) = self.typed_forms()?;
        (preedit == composed).then(|| format!("{start}{keys}"))
    }

    fn swap_locked(&mut self) -> Option<(usize, String)> {
        let locked = self.locked.as_mut()?;
        let (from, to) =
            if locked.shows_composed { (&locked.composed, &locked.keys) } else { (&locked.keys, &locked.composed) };
        if self.shown != format!("{}{from}", locked.start) {
            self.locked = None;
            return None;
        }
        let (delete, insert) = suffix_edit(from, to);
        let insert = insert.to_owned();
        let shown = format!("{}{to}", locked.start);
        locked.shows_composed = !locked.shows_composed;
        // Kept as the lock keeps a word: the next key starts a new one.
        self.committed.clone_from(&shown);
        self.shown = shown;
        Some((delete, insert))
    }

    /// The engine's part of the word in its two forms, when its keys alone
    /// typed it and the field shows one of them: the start before it, the
    /// keys, the marks they make and the form shown. Both forms must be
    /// letters, or the field's word would not read as either (VNI digits).
    fn typed_forms(&mut self) -> Option<(String, String, String, String)> {
        if self.literal || self.raw || self.rebuilt || self.shown.is_empty() {
            return None;
        }
        let typed: String =
            self.keys.as_ref()?.iter().map(|k| if let Key::Char(c) = k { Some(*c) } else { None }).collect::<Option<_>>()?;
        let start = self.committed.clone();
        let t = self.typing();
        let (keys, composed, preedit) = (t.raw_text(), t.composed_text(), t.preedit().to_owned());
        let usable = keys == typed
            && self.shown == format!("{start}{preedit}")
            && !composed.is_empty()
            && composed != keys
            && (preedit == keys || preedit == composed)
            && keys.chars().chain(composed.chars()).all(is_word_char)
            // Each form must fit in a word, or a swap could not come back.
            && start.chars().count() + keys.chars().count().max(composed.chars().count()) <= MAX_WORD_CHARS;
        usable.then_some((start, keys, composed, preedit))
    }

    /// What the word becomes when `end` (Space, punctuation) ends it, `end`
    /// included: an English word the engine gave marks to comes back
    /// ("isue" -> "issue "). Leaves the engine as it was.
    pub fn end_word(&mut self, end: char) -> String {
        self.end_reaches = false;
        self.back = None;
        self.fixed = false;
        self.slipped = false;
        self.locked = None;
        let plain = format!("{}{end}", self.shown);
        if self.raw {
            return plain;
        }
        if self.shown.is_empty() && !self.literal && self.is_word_end(end) {
            // Another Space or mark after a word end: the sentence goes on
            // once the field shows it.
            self.end_peeked = Some(end);
            return plain;
        }
        if self.literal || self.rebuilt || self.shown.is_empty() || !self.is_word_end(end) {
            return plain;
        }
        self.end_peeked = Some(end);
        self.arm_end(Key::Char(end));
        let peek = self.typing().peek(Key::Char(end));
        if !peek.took {
            return plain;
        }
        self.end_note = match (&self.guess, &peek.change) {
            (None, _) => "word end: no guessing here",
            (Some(_), None) => "word end: guessing changes nothing",
            (Some(_), Some(_)) => "word end: guessing changes the word",
        };
        let out = format!("{}{}{}", self.committed, peek.commit, peek.preedit);
        let change = peek.change.as_ref().filter(|_| self.guess_writes);
        // A key moved back across the Space before the word: what replaces
        // the word and the text the move reaches.
        if let Some((old, new)) = change
            && !out.ends_with(old.as_str())
            && let Some((_, whole)) = self.reach_edit(&out, old, new)
        {
            self.end_reaches = true;
            self.end_unmoved = out;
            return whole;
        }
        with_change(out, change)
    }

    /// The text to paste when a word end (Space, punctuation, Enter) follows
    /// the word: where a macro may expand, and only for the whole word.
    pub fn end_pastes(&self) -> Option<String> {
        let whole = !self.raw && !self.literal && !self.rebuilt && !self.found_start && !self.joined && self.committed.is_empty();
        if !whole || !self.macros_here || self.shown.is_empty() {
            return None;
        }
        macros::paste_text(&self.shown)
    }

    /// Whether ending the word with `end` changes it beyond adding `end`.
    pub fn end_changes(&mut self, end: char) -> bool {
        let plain = format!("{}{end}", self.shown);
        self.end_word(end) != plain
    }

    /// Whether ending the word with `end`, or with Enter for None, expands a
    /// macro: the one change made where a word end is otherwise left alone.
    pub fn end_expands(&mut self, end: Option<char>) -> bool {
        let changes = match end {
            Some(c) => self.end_changes(c),
            None => self.line_end_changes(),
        };
        // The engine is given the macros again only for a word that changes.
        if !self.macros_here || !changes {
            return false;
        }
        let ended = |w: &mut Self| match end {
            Some(c) => w.end_word(c),
            None => w.end_line(),
        };
        let with = ended(self);
        self.macros_here = false;
        let without = ended(self);
        self.macros_here = true;
        with != without
    }

    /// What the word becomes when Enter ends it, without the line break: the
    /// app types that. A macro expands as at Space. Leaves the engine as it
    /// was.
    pub fn end_line(&mut self) -> String {
        self.ending_line = true;
        let out = self.peek_line_end();
        self.ending_line = false;
        out
    }

    fn peek_line_end(&mut self) -> String {
        self.back = None;
        if self.literal || self.raw || self.rebuilt || self.shown.is_empty() {
            return self.shown.clone();
        }
        self.arm_end(Key::Enter);
        // The engine leaves Enter to the app and commits the word it ends.
        let peek = self.typing().peek(Key::Enter);
        if peek.commit.is_empty() {
            return self.shown.clone();
        }
        let out = format!("{}{}{}", self.committed, peek.commit, peek.preedit);
        with_change(out, peek.change.as_ref().filter(|_| self.guess_writes))
    }

    /// Whether ending the word with Enter changes it.
    pub fn line_end_changes(&mut self) -> bool {
        self.end_line() != self.shown
    }

    /// Whether Enter brings an English word back (`less` shown as `les`):
    /// the only change a terminal gets at Enter. A tone moved to its place
    /// (`peks` to `pék`) would change a command as shown.
    pub fn line_end_restores(&mut self) -> bool {
        // An English word comes back as the letters typed, all ASCII.
        let new = self.end_line();
        new != self.shown && new.is_ascii()
    }

    /// Ends the word with Enter before the app gets the key, and returns the
    /// word that should replace `before`. Enter cannot be taken back, and
    /// the line break starts a new word: the engine forgets this one.
    pub fn type_line_end(&mut self, before: &str) -> &str {
        self.sync(before);
        let new = self.end_line();
        if new != self.shown {
            let writes = self.guess_writes;
            self.ending_line = true;
            // Takes up the macros as Enter has them.
            self.typing();
            self.ending_line = false;
            let t = self.typing.as_mut().expect("made above");
            // Typed, not only peeked: an abbreviation kept counts as kept.
            t.key(Key::Enter);
            t.take_commit();
            // A change Enter's word does not hold (a key moved back across a
            // Space) is not written either.
            if t.take_change().is_some_and(|(_, to)| !writes || !new.ends_with(to.as_str())) {
                t.edit_dropped();
            }
            t.take_dropped_word();
        }
        self.moved();
        self.out = new;
        &self.out
    }

    /// Brings the engine in step with `before`, the word now left of the caret.
    pub fn sync(&mut self, before: &str) {
        // Good for the next read only: a letter the app turned away must not
        // vouch for one a later Backspace shows.
        let announced = self.announced.take();
        if before == self.shown {
            return;
        }
        // The field changed: the word locked is no longer the one shown.
        self.locked = None;
        self.broken = None;
        if self.raw {
            before.clone_into(&mut self.shown);
            return;
        }
        if before.is_empty() {
            if !self.erased_word() {
                self.reset();
            }
            return;
        }
        if let Some(ch) = single_appended(&self.shown, before) {
            if self.shown.is_empty() && announced != Some(ch) {
                self.found_start = true;
            }
            if self.literal {
                self.shown.push(ch);
                self.end_literal_at(ch);
                return;
            }
            if self.step(ch, before) {
                return;
            }
        }
        // One character taken off the end (Backspace): the engine takes it
        // back with the keys it had, so an English word still comes back.
        let own_part = self.committed.is_empty()
            || (self.fixed_start && before.starts_with(&self.committed));
        if !self.literal
            && self.steps < MAX_STEPS
            && own_part
            && self.shown.strip_prefix(before).is_some_and(|gone| gone.chars().count() == 1)
            && self.back(before)
        {
            return;
        }
        self.resync(before);
    }

    /// Backspace took the last letter of a word the engine holds alone: the
    /// engine's Backspace empties it, which keeps the sentence being guessed.
    /// False where there is no sentence to keep or the engine shows more.
    fn erased_word(&mut self) -> bool {
        if !self.follows_sentence() || self.literal || !self.committed.is_empty() || self.shown.chars().count() != 1 {
            return false;
        }
        // Nothing before the word: the next one begins the text.
        if self.guess.is_none() && self.lead.is_empty() {
            return false;
        }
        let t = self.typing();
        t.key(Key::Backspace);
        if !t.take_commit().is_empty() || !t.preedit().is_empty() {
            return false;
        }
        self.shown.clear();
        self.rebuilt = false;
        self.found_start = false;
        self.steps = 0;
        self.keys = Some(Vec::new());
        true
    }

    /// Backspace: the engine is given the keys typed so far less the ones
    /// that made the deleted character, the longest run of them that shows
    /// `before`. A Backspace key would leave a key behind where two made one
    /// character ("ss" makes "s" in "isue"); "i" + "h" must give "ih". Where
    /// no run shows `before` ("basx" less "x" is "bas", which "bas" types as
    /// "bá"), the engine's own Backspace after all the keys. False if that
    /// does not show `before` either. A word rebuilt from text has no keys:
    /// the engine's Backspace alone, which keeps the marks of what is left.
    fn back(&mut self, before: &str) -> bool {
        let part = before[self.committed.len()..].to_owned();
        let Some(mut keys) = self.keys.take() else {
            self.steps += 2;
            let t = self.typing();
            t.key(Key::Backspace);
            let commit = t.take_commit();
            if !commit.is_empty() || t.preedit() != part {
                return false;
            }
            self.shown.clear();
            self.shown.push_str(before);
            return true;
        };
        let follows = self.follows_sentence();
        let t = self.typing();
        let mut replay = |keys: &[Key]| {
            // Emptying the word keeps the sentence Đoán dấu guesses, which a
            // reset would end.
            if follows && !t.preedit().is_empty() {
                t.rebuild("");
            } else {
                t.reset();
            }
            let mut commit = String::new();
            for &k in keys {
                t.key(k);
                commit.push_str(&t.take_commit());
            }
            commit.is_empty() && t.preedit() == part
        };
        let found = (0..keys.len()).rev().find(|&n| replay(&keys[..n]));
        match found {
            Some(n) => keys.truncate(n),
            None => {
                keys.push(Key::Backspace);
                if !replay(&keys) {
                    return false;
                }
            }
        }
        self.steps = keys.len();
        self.keys = Some(keys);
        self.shown.clear();
        self.shown.push_str(before);
        true
    }

    /// Types the one key that took the word to `before`; false if the engine
    /// shows something else.
    fn step(&mut self, ch: char, before: &str) -> bool {
        self.steps += 1;
        let t = self.typing();
        let took = t.key(Key::Char(ch));
        let commit = t.take_commit();
        let preedit = t.preedit().to_owned();
        if !took || before != format!("{}{commit}{preedit}", self.committed) {
            return false;
        }
        if let Some(keys) = &mut self.keys {
            keys.push(Key::Char(ch));
        }
        if !commit.is_empty() {
            self.fixed_start = false;
        }
        self.committed.push_str(&commit);
        self.shown.clear();
        self.shown.push_str(before);
        true
    }

    /// Takes up `before` from scratch: what follows the committed start, else
    /// the whole word, else the word is typed literally from here on.
    fn resync(&mut self, before: &str) {
        let committed = std::mem::take(&mut self.committed);
        self.fixed_start = false;
        self.literal = false;
        self.rebuilt = true;
        self.shown.clear();
        self.shown.push_str(before);
        if !committed.is_empty() && before.starts_with(&committed) {
            if self.rebuilds(&before[committed.len()..]) {
                // The engine holds only what follows it.
                self.committed = committed;
                self.fixed_start = true;
            } else {
                // Rebuilding it whole would put the committed text back into
                // the engine, which then rewrites it on the next key: what
                // follows it is typed as it is, the start stays fixed.
                self.go_literal();
                self.committed = committed;
                self.fixed_start = true;
            }
        } else if !self.rebuilds(before) {
            self.go_literal();
        }
    }

    fn go_literal(&mut self) {
        self.typing().reset();
        self.committed.clear();
        self.fixed_start = false;
        self.literal = true;
        self.keys = None;
    }

    /// Starts the engine's word over as `word`; false if it cannot show it
    /// as written. Starting over matters: the core replays every step since
    /// the word began on each peek, and edits that never empty the word
    /// would otherwise pile up.
    fn rebuilds(&mut self, word: &str) -> bool {
        self.steps = 1;
        self.keys = None;
        self.reopened = false;
        let follows = self.follows_sentence();
        let t = self.typing();
        // Rebuilding the word being typed keeps the sentence being guessed.
        if !follows || word.is_empty() {
            t.reset();
        }
        if !word.is_empty() {
            t.rebuild(word);
        }
        t.preedit() == word
    }

    /// Types `ch` after `before` (the word left of the caret) and returns the
    /// new word that should replace `before`.
    pub fn type_key(&mut self, ch: char, before: &str) -> &str {
        self.take_up_new_lists();
        self.sync(before);
        let reopened = std::mem::take(&mut self.reopened);
        // The engine types this key: the field will not show it as the app's.
        self.announced = None;
        self.back = None;
        self.locked = None;
        self.out.clear();
        self.fixed = false;
        self.slipped = false;
        self.broken = None;
        self.reach = 0;
        self.replaced.clear();
        self.end_peeked = None;
        if self.raw {
            self.out = format!("{before}{ch}");
            self.shown.clone_from(&self.out);
            return &self.out;
        }
        let (start, fixed_start, keys_before) = (self.committed.clone(), self.fixed_start, self.keys.clone());
        let (found_start, joined, rebuilt) = (self.found_start, self.joined, self.rebuilt);
        if !self.literal {
            self.steps += 1;
            // Asked before the key: a bracket that undoes itself ends no word, though once
            // typed it no longer composes.
            let ends = self.is_word_end(ch);
            if ends {
                self.arm_end(Key::Char(ch));
            }
            let t = self.typing();
            let raw = if ends { t.raw_text() } else { String::new() };
            let took = t.key(Key::Char(ch));
            let commit = t.take_commit();
            let preedit = t.preedit().to_owned();
            let change = t.take_change();
            let left = t.take_back_shown().map(str::to_owned);
            let dropped = t.take_dropped_word();
            if let Some(left) = left
                && !dropped.is_empty()
            {
                self.back = Some(TakeBack { dropped, left, start: start.clone(), fixed_start, keys: keys_before, found_start, joined });
            }
            if took {
                if let Some(keys) = &mut self.keys {
                    keys.push(Key::Char(ch));
                }
                self.out.push_str(&self.committed);
                self.out.push_str(&commit);
                self.out.push_str(&preedit);
                if !commit.is_empty() {
                    self.fixed_start = false;
                }
                self.committed.push_str(&commit);
                if let Some((old, new)) = &change {
                    if self.guess_writes && self.out.ends_with(old.as_str()) {
                        self.out.truncate(self.out.len() - old.len());
                        self.out.push_str(new);
                        self.fixed = true;
                    } else if let Some((reach, whole)) =
                        self.reach_edit(&self.out, old, new).filter(|_| self.guess_writes && preedit.is_empty())
                    {
                        self.replaced.clone_from(old);
                        return self.moved_back(ch, reach, whole);
                    } else {
                        // The engine takes back what the change did, a key
                        // it moved too: the word shows the key as typed.
                        let t = self.typing();
                        t.edit_dropped();
                        let preedit = t.preedit().to_owned();
                        self.out = format!("{}{preedit}", self.committed);
                    }
                }
                if self.follows_sentence() && ends && self.typing().preedit().is_empty() {
                    let ended = std::mem::take(&mut self.out);
                    let word = ended.strip_prefix(start.as_str()).unwrap_or_default();
                    let mut word = self.ended_word(word, start.clone(), fixed_start, found_start, joined);
                    if let Some(word) = &mut word {
                        // An English word given back as typed (`issue`) is still its keys' word.
                        let typed = before.strip_prefix(start.as_str()) == Some(word.word.as_str()) || raw == word.word;
                        word.rewritten = rebuilt || !typed;
                    }
                    self.word_ended(&ended);
                    self.ended = word;
                    self.out = ended;
                    return &self.out;
                }
                // The engine's word, digits included: in a composition it is
                // what the next key's `before` will be.
                let word = std::mem::replace(&mut self.shown, self.out.clone());
                if commit.is_empty() && change.is_none() && !is_append(&word, &self.out, ch) && !ends {
                    self.note_broken(word, reopened, ch);
                }
                return &self.out;
            }
            // Left to the caller: from here the word is typed as it is.
            self.go_literal();
        }
        self.out.push_str(before);
        self.out.push(ch);
        self.shown.clone_from(&self.out);
        self.end_literal_at(ch);
        &self.out
    }

    /// `ch` moved a key back across the Space before the word: `whole`
    /// replaces the word and `reach` characters before it, and no word is
    /// open after it.
    fn moved_back(&mut self, ch: char, reach: usize, whole: String) -> &str {
        self.reach = reach;
        self.slipped = true;
        self.unslipped = (!self.is_word_end(ch)).then(|| (self.lead.clone(), format!("{}{ch}", self.shown)));
        self.lead = self.lead.chars().skip(reach).collect();
        if self.is_word_end(ch) {
            self.word_ended(&whole);
        } else {
            // The key went to the word before: the engine holds no word.
            self.between_words(&whole);
        }
        self.out = whole;
        &self.out
    }

    /// A punctuation mark ends the literal run: what is shown stays as it is
    /// and the next syllable starts a new engine word. A key the input
    /// method composes with (a VNI digit) is a mark, not punctuation.
    fn end_literal_at(&mut self, ch: char) {
        if self.literal && !ch.is_alphabetic() && !self.composes_with(ch) {
            self.literal = false;
            self.committed.clone_from(&self.shown);
            self.fixed_start = true;
            self.typing().reset();
            self.keys = Some(Vec::new());
        }
    }
}

/// A window as `is_command_box` needs it. The class is in lower case.
#[derive(Debug, Clone, Default)]
pub struct WindowInfo {
    pub class: String,
    pub title: String,
    pub style: u32,
}

/// Whether the focused window is where AutoCAD takes commands, from that
/// window and the ones around it, innermost first. AutoCAD 2027 has three:
/// the box at the cursor, the floating command bar and the docked one. Its
/// palettes and dialogs take names, which may be Vietnamese.
pub fn is_command_box(chain: &[WindowInfo]) -> bool {
    const WS_POPUP: u32 = 0x8000_0000;
    const WS_CAPTION: u32 = 0x00C0_0000;
    let Some((focused, around)) = chain.split_first() else { return false };
    if around.iter().any(|w| w.title == "CAcDynInputWndControl" || w.title == "CLI Palette") {
        return true;
    }
    // The floating bar has no name of its own. Palettes sit in a named frame,
    // dialogs have a title bar.
    focused.class.starts_with("hwndwrapper[")
        && focused.title.is_empty()
        && focused.style & WS_POPUP != 0
        && focused.style & WS_CAPTION != WS_CAPTION
        && around.first().is_some_and(|w| w.class.starts_with("afxmdiframe"))
}

/// Text typed into a console since its caret last moved in a way the input
/// method cannot follow. Consoles hand text to the shell and drop it from
/// the TSF context, so this is the only record of the word before the caret.
#[derive(Default)]
pub struct ConsoleTail {
    text: String,
    /// `text` starts where Enter left the caret, so nothing is before it.
    line_start: bool,
    /// A completion list may be open: Enter then picks from it and stays on
    /// the line.
    completing: bool,
    /// See `Word::digits_in_words`.
    digits: bool,
}

impl ConsoleTail {
    /// Enough for the word before the caret and a few characters before it.
    const MAX_CHARS: usize = 2 * MAX_WORD_CHARS;

    /// The word before the caret, empty when there is none or it is too long.
    pub fn word(&self) -> &str {
        word_on_line(&self.text, self.digits)
    }

    /// What was typed before the caret, as far as it is known.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether nothing is known of what is before the caret: it was moved, or
    /// Backspace went past what was typed.
    pub fn unknown(&self) -> bool {
        self.text.is_empty() && !self.line_start
    }

    /// The app told the word before the caret.
    pub fn found(&mut self, word: &str) {
        self.reset();
        self.text.push_str(word);
    }

    /// Whether the text ends with `run`, known to begin a word: a space or
    /// the start of the line is before it.
    pub fn ends_with_word(&self, run: &str) -> bool {
        !run.is_empty()
            && self.text.strip_suffix(run).is_some_and(|before| before.chars().next_back().map_or(self.line_start, char::is_whitespace))
    }

    /// The console typed `c` itself.
    pub fn push(&mut self, c: char) {
        // A space takes the pick and closes the list.
        self.completing &= c != ' ';
        self.text.push(c);
        let extra = self.text.chars().count().saturating_sub(Self::MAX_CHARS);
        if extra > 0 {
            let cut = self.text.char_indices().nth(extra).map_or(self.text.len(), |(i, _)| i);
            self.text.drain(..cut);
            self.line_start = false;
        }
    }

    /// See `Word::digits_in_words`.
    pub fn set_digits_in_words(&mut self, on: bool) {
        self.digits = on;
    }

    pub fn back(&mut self) {
        // Joined to the line before, or what a program put there.
        self.line_start &= self.text.pop().is_some();
    }

    pub fn reset(&mut self) {
        *self = Self { digits: self.digits, ..Self::default() };
    }

    /// An arrow or the like went to the console, maybe to an open list.
    pub fn moved(&mut self) {
        self.text.clear();
        self.line_start = false;
    }

    /// Tab or Ctrl+Space went to the console: it may open a list
    /// (PowerShell).
    pub fn complete(&mut self) {
        self.reset();
        self.completing = true;
    }

    /// Enter went to the console.
    pub fn new_line(&mut self) {
        self.text.clear();
        self.line_start = !std::mem::take(&mut self.completing);
    }

    /// `old`, just before the caret, was rewritten to `new`.
    pub fn replace_end(&mut self, old: &str, new: &str) {
        if let Some(keep) = self.text.strip_suffix(old).map(str::len) {
            self.text.truncate(keep);
        } else {
            self.reset();
        }
        new.chars().for_each(|c| self.push(c));
    }

    /// The word before the caret was rewritten to `new`.
    pub fn replace_word(&mut self, new: &str) {
        let keep = self.text.len() - self.word().len();
        self.text.truncate(keep);
        self.text.push_str(new);
    }
}

/// Whether the caret is right behind a word a stray key broke. `shown` is the word as that key
/// left it, which may end in the key itself (`hoc?` in VIQR). `late` is the word before the key,
/// given while the keys that rewrite it may still be on their way: the field then shows either
/// word, or a part of one, as they erase and type one character at a time.
pub fn behind_broken_word(before: &str, shown: &str, late: Option<&str>) -> bool {
    let behind = |word: &str| {
        before.strip_suffix(word).is_some_and(|rest| !rest.chars().next_back().is_some_and(joins_word))
    };
    let Some(word) = late else { return !shown.is_empty() && behind(shown) };
    let kept = shown.chars().zip(word.chars()).take_while(|(a, b)| a == b).count();
    [shown, word].into_iter().any(|w| {
        w.char_indices().map(|(at, _)| at).chain([w.len()]).skip(kept).any(|end| behind(&w[..end]))
    })
}

/// The character a console erases one character before the caret with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConsoleErase {
    /// DEL (0x7F): Windows Terminal turns it into Backspace, while 0x08
    /// would arrive as Ctrl+Backspace, which deletes a whole word.
    Del,
    /// 0x08: the classic console (conhost) passes characters on as they
    /// are; its line editors take 0x08 as Backspace, and cmd deletes a
    /// whole word on DEL.
    Backspace,
}

/// Whether a program carries what is typed to a Linux terminal: ssh, and
/// WSL through `wsl.exe` or a distribution's own launcher. A Linux terminal
/// erases with DEL and keeps 0x08 as text in programs that read whole lines.
fn passes_to_linux(exe: &str) -> bool {
    let exe = exe.to_ascii_lowercase();
    let Some(stem) = exe.strip_suffix(".exe") else { return false };
    matches!(stem, "ssh" | "wsl" | "debian" | "kali" | "alpine" | "opensuse-leap" | "opensuse-tumbleweed")
        || stem.strip_prefix("ubuntu").is_some_and(|v| v.bytes().all(|b| b.is_ascii_digit() || b == b'.'))
}

/// The erase character for the classic console, given the running
/// processes as (pid, parent pid, executable name) and `own`, this
/// console's conhost.exe. 0x08 for cmd and PowerShell, DEL while ssh or WSL
/// runs in this console.
///
/// Each console has a conhost.exe. Usually the program that made the
/// console is its parent; started as `conhost.exe cmd.exe`, the conhost is
/// cmd's parent instead, and has children. Walking up from a program
/// (itself included), the first process that is a conhost, is a conhost's
/// child or made exactly one childless conhost names its console: ssh
/// started with `start` from cmd makes its own window and is not cmd's. A
/// process that made several conhosts cannot tell which one is its own:
/// 0x08 then, as before.
pub fn classic_console_erase<'a>(procs: impl IntoIterator<Item = (u32, u32, &'a str)>, own: u32) -> ConsoleErase {
    if classic_console_remote(procs, own).is_some() { ConsoleErase::Del } else { ConsoleErase::Backspace }
}

/// The ssh or WSL program running in this classic console, if any: the
/// console erases with DEL until it ends. See `classic_console_erase`.
pub fn classic_console_remote<'a>(procs: impl IntoIterator<Item = (u32, u32, &'a str)>, own: u32) -> Option<u32> {
    let procs: Vec<_> = procs.into_iter().collect();
    let parent = |pid: u32| procs.iter().find(|p| p.0 == pid).map(|p| p.1);
    // (conhost, its parent)
    let hosts: Vec<(u32, u32)> =
        procs.iter().filter(|p| p.2.eq_ignore_ascii_case("conhost.exe")).map(|p| (p.0, p.1)).collect();
    let in_this_console = |mut pid: u32| {
        // A parent id may be reused after its process ends: the walk is
        // bounded, so a loop cannot hang it.
        for _ in 0..32 {
            if hosts.iter().any(|h| h.0 == pid) {
                return pid == own;
            }
            let up = parent(pid);
            if let Some(p) = up
                && hosts.iter().any(|h| h.0 == p)
            {
                return p == own;
            }
            // A conhost with children was started as `conhost.exe x`: it
            // is x's console, not the console of the process that ran it.
            let mut made = hosts.iter().filter(|h| h.1 == pid && !procs.iter().any(|p| p.1 == h.0));
            if let Some(&(host, _)) = made.next() {
                return made.next().is_none() && host == own;
            }
            match up {
                Some(p) if p != 0 && p != pid => pid = p,
                _ => return false,
            }
        }
        false
    };
    procs.iter().find(|&&(pid, _, exe)| passes_to_linux(exe) && in_this_console(pid)).map(|p| p.0)
}

/// What to send a console to turn `old` into `new`: one erase character
/// per character to remove, then the new tail.
pub fn console_rewrite(old: &str, new: &str, erase: ConsoleErase) -> String {
    let (dels, tail) = suffix_edit(old, new);
    let mut out = match erase {
        ConsoleErase::Del => "\u{7f}",
        ConsoleErase::Backspace => "\u{8}",
    }
    .repeat(dels);
    out.push_str(tail);
    out
}

fn is_append(shown: &str, out: &str, ch: char) -> bool {
    out.len() == shown.len() + ch.len_utf8() && out.starts_with(shown) && out.ends_with(ch)
}

fn single_appended(shown: &str, before: &str) -> Option<char> {
    let rest = before.strip_prefix(shown)?;
    let mut it = rest.chars();
    let ch = it.next()?;
    it.next().is_none().then_some(ch)
}

/// Keys whose end of a word may bring an English word back: Space and
/// punctuation. Digits are not (they may compose, or just follow a word).
pub fn ends_word(c: char) -> bool {
    c == ' ' || c.is_ascii_punctuation()
}

/// Letters the tracker treats as part of a word.
pub fn is_word_char(c: char) -> bool {
    c.is_alphabetic()
        || (!c.is_ascii()
            && WORD_LETTERS.with(|w| match &*w.borrow() {
                Some(letters) => letters.binary_search(&c).is_ok(),
                None => LEGACY_LETTERS.read().unwrap_or_else(PoisonError::into_inner).binary_search(&c).is_ok(),
            }))
}

/// Whether `c` belongs to the word next to it for macros: a letter, or a
/// combining mark (a decomposed "á" is "a" and U+0301).
pub fn joins_word(c: char) -> bool {
    is_word_char(c) || ('\u{0300}'..='\u{036F}').contains(&c)
}

/// The word that ends at the caret, from the text before it and the character
/// behind it. None inside a word: a tone there is a letter being typed.
pub fn word_behind_caret(before: &str, after: Option<char>) -> Option<&str> {
    if after.is_some_and(joins_word) {
        return None;
    }
    trailing_word(before).filter(|word| !word.is_empty())
}

/// The trailing word of `text` (letters only, at most [`MAX_WORD_CHARS`]).
/// Returns `None` when the run of letters is longer than that, since the
/// engine could not hold it.
/// Whether `field`, text read from a field, ends with `ours`, text we typed
/// there: Chromium's contenteditable reports a trailing space as U+00A0, so
/// one there matches a Space typed.
pub fn ends_as_typed(field: &str, ours: &str) -> bool {
    let mut read = field.chars().rev();
    ours.chars().rev().all(|c| read.next().is_some_and(|r| r == c || (c == ' ' && r == '\u{a0}')))
}

/// `field`, text read from a field, with the U+00A0 Chromium reports for a
/// space as the Space typed (`ends_as_typed`). Same length in characters.
pub fn as_typed(field: &str) -> String {
    field.replace('\u{a0}', " ")
}

/// The word `text` ends with, empty when there is none or it is too long. With `digits` it may hold
/// digits after its first letter.
fn word_on_line(text: &str, digits: bool) -> &str {
    if !digits {
        return trailing_word(text).unwrap_or("");
    }
    let before = text.trim_end_matches(|c: char| c.is_ascii_digit() || is_word_char(c));
    let word = text[before.len()..].trim_start_matches(|c: char| c.is_ascii_digit());
    if word.chars().count() > MAX_WORD_CHARS { "" } else { word }
}

pub fn trailing_word(text: &str) -> Option<&str> {
    let mut start = text.len();
    let mut count = 0;
    for (i, c) in text.char_indices().rev() {
        if !is_word_char(c) {
            break;
        }
        count += 1;
        if count > MAX_WORD_CHARS {
            return None;
        }
        start = i;
    }
    Some(&text[start..])
}

/// Minimal edit turning `old` into `new`: how many trailing chars of `old` to
/// replace, and with what. Keeps the shared prefix untouched so the app
/// redraws as little as possible.
/// `out` with Đoán dấu's `change` made: its end `old` becomes `new`. A
/// change that does not fit leaves `out` as it is.
fn with_change(mut out: String, change: Option<&(String, String)>) -> String {
    if let Some((old, new)) = change
        && out.ends_with(old.as_str())
    {
        out.truncate(out.len() - old.len());
        out.push_str(new);
    }
    out
}

pub fn suffix_edit<'a>(old: &str, new: &'a str) -> (usize, &'a str) {
    let mut prefix = 0;
    for ((i, a), b) in old.char_indices().zip(new.chars()) {
        if a != b {
            break;
        }
        prefix = i + a.len_utf8();
    }
    (old[prefix..].chars().count(), &new[prefix..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_input_method_in_any_case_but_not_the_french_preset() {
        assert_eq!(input_method("telex + vni"), Some("Telex + VNI"));
        assert_eq!(input_method("VNI"), Some("VNI"));
        assert_eq!(input_method("viqr"), Some("VIQR"));
        let french = INPUT_METHODS.iter().find(|m| m.starts_with("VNI B")).expect("core lists the French preset");
        assert_eq!(input_method(french), None);
        assert_eq!(input_method("Dvorak"), None);
    }

    #[test]
    fn a_retired_input_method_is_listed_only_while_in_use() {
        let list = |current| offered_input_methods(current).collect::<Vec<_>>();
        assert_eq!(list("VNI"), ["Telex", "VNI", "Telex + VNI"]);
        for retired in RETIRED_INPUT_METHODS {
            assert_eq!(list(retired), ["Telex", "VNI", "Telex + VNI", retired]);
        }
    }

    /// Types `keys` the way the host does: plain keys reach the document and
    /// are picked up by `sync`, changing keys go through `type_key`.
    fn type_through_host(keys: &str) -> String {
        type_into(Word::new(), keys)
    }

    /// A word typed with `input_method`, without touching the shared settings
    /// other tests run under.
    fn word_with(input_method: &str) -> Word {
        let settings = TypingSettings { input_method: input_method.into(), ..TypingSettings::default() };
        let mut w = Word::new();
        w.typing = Some(Typing::new(&settings, &lists()));
        w
    }

    fn type_into(w: Word, keys: &str) -> String {
        type_after(w, "", keys)
    }

    /// Types `keys` the host's way into a field that already holds `doc`.
    fn type_after(mut w: Word, doc: &str, keys: &str) -> String {
        let mut doc = doc.to_string();
        if let Some(word) = trailing_word(&doc) {
            w.sync(word);
        }
        for ch in keys.chars() {
            if ch == ' ' || ch == '.' {
                // Ends the word: rewritten when that changes it (English
                // restored), else left to the app.
                let before = trailing_word(&doc).unwrap().to_string();
                if w.end_changes(ch) {
                    let new = w.type_key(ch, &before).to_string();
                    doc.truncate(doc.len() - before.len());
                    doc.push_str(&new);
                } else {
                    doc.push(ch);
                }
                w.sync(trailing_word(&doc).unwrap());
                continue;
            }
            let before = trailing_word(&doc).unwrap().to_string();
            if w.would_change(ch) {
                let new = w.type_key(ch, &before).to_string();
                doc.truncate(doc.len() - before.len());
                doc.push_str(&new);
            } else {
                doc.push(ch);
            }
            w.sync(trailing_word(&doc).unwrap());
        }
        doc
    }

    /// Ngo Sen's engine typed directly, one word at a time: each Space goes
    /// to the engine too; the last word shows as it stands.
    fn type_with_engine(keys: &str) -> String {
        let mut out = String::new();
        let words: Vec<&str> = keys.split(' ').collect();
        for (i, word) in words.iter().enumerate() {
            let mut t = Typing::new(&settings(), &lists());
            for ch in word.chars() {
                t.key(Key::Char(ch));
                out.push_str(&t.take_commit());
            }
            if i + 1 < words.len() {
                t.key(Key::Char(' '));
                out.push_str(&t.take_commit());
            } else {
                out.push_str(t.preedit());
            }
        }
        out
    }

    const HOST_CASES: [&str; 32] = [
        "vieetj", "tieesng", "dduowcj", "nguowif", "khoong", "chuaw", "thuwr", "hoaf",
        "quas", "giaf", "mootj", "truwowngf", "xin chaof caacs banj", "test", "office",
        "aaa", "ass", "dd", "ddd", "uow", "thuow", "ruowifo", "Vieetj Nam", "DDUWOWNGF",
        "thiss", "issue", "google", "windows", "hoaf binhf", "thuyr", "status", "facebook",
    ];

    #[test]
    fn host_flow_matches_plain_engine() {
        for keys in HOST_CASES {
            assert_eq!(type_through_host(keys), type_with_engine(keys), "keys: {keys}");
        }
    }

    #[test]
    fn ngosen_rules_reach_the_host() {
        // English kept, the old tone place, as Ngo Sen types on Linux.
        assert_eq!(type_through_host("thiss"), "this");
        // Some English words only come back at Space ("isue" until then),
        // which the host still leaves to the app.
        assert_eq!(type_through_host("issue"), "isue");
        assert_eq!(type_through_host("hoaf"), "hoà");
        assert_eq!(type_through_host("vieetj nam"), "việt nam");
    }

    /// Types `keys` the way a composition does: every key goes through
    /// `type_key` with the tracker's own word as `before`, as the service's
    /// composition path passes it.
    fn type_composed(mut w: Word, keys: &str) -> String {
        let mut done = String::new();
        let mut comp = String::new();
        for ch in keys.chars() {
            if ch == ' ' {
                // Space ends the composition with the word it ends, as
                // commit_with does.
                done.push_str(&w.end_word(' '));
                comp.clear();
                w.reset();
                continue;
            }
            if ch == '<' {
                // Backspace, as composition_backspace does it.
                let mut shorter = w.shown().to_owned();
                shorter.pop();
                w.sync(&shorter);
                comp = shorter;
                continue;
            }
            let before = w.shown().to_owned();
            comp = w.type_key(ch, &before).to_string();
        }
        done + &comp
    }

    #[test]
    fn digits_stay_in_a_vni_composition() {
        assert_eq!(type_composed(word_with("VNI"), "12 "), "12 ");
        assert_eq!(type_composed(word_with("VNI"), "Vie65t 2026"), "Việt 2026");
        assert_eq!(type_composed(word_with("Telex"), "vieetj"), "việt");
    }

    #[test]
    fn engine_commit_inside_a_composition_is_kept() {
        // "fileư" is no word, so the engine commits "file[" with no preedit;
        // the composition still holds it when Space ends it.
        assert_eq!(type_composed(word_with("Microsoft layout"), "file[ "), "file[ ");
        // Typing on after the commit keeps it too.
        assert!(type_composed(word_with("Microsoft layout"), "file[ab ").starts_with("file["));
    }

    #[test]
    fn held_prefix_survives_backspace() {
        // '<' is Backspace. The engine commits "file[", then the word goes on.
        let w = || word_with("Microsoft layout");
        let typed = type_composed(w(), "file[ba8bb");
        let after = type_composed(w(), "file[ba8bb< ");
        let mut want = typed.clone();
        want.pop();
        want.push(' ');
        assert_eq!(after, want, "typed {typed:?}");
        assert!(after.starts_with("file["));
    }

    #[test]
    fn full_rebuild_is_tried_before_giving_up() {
        // After Backspace, "blô" alone rebuilds as "blo"; "file[blô" whole
        // does not need to. Either way the composition must keep its text.
        let w = || word_with("Microsoft layout");
        let typed = type_composed(w(), "file[bl4a");
        let after = type_composed(w(), "file[bl4a< ");
        let mut want = typed.clone();
        want.pop();
        want.push(' ');
        assert_eq!(after, want, "typed {typed:?}");
    }

    #[test]
    fn cafe_then_bar_stays_literal() {
        // No word boundary after a word the engine cannot hold: the rest of
        // it is typed as it is, not as a new syllable ("cafébả").
        assert_eq!(type_after(Word::new(), "café", "bar"), "cafébar");
        assert_eq!(type_after(Word::new(), "café", "bar vieetj"), "cafébar việt");
    }

    #[test]
    fn retyped_key_after_backspace_keeps_marks() {
        // "blô" after the committed "file[" cannot be rebuilt alone; putting
        // "file[" back into the engine would strip the circumflex.
        let w = || word_with("Microsoft layout");
        let typed = type_composed(w(), "file[bl4a");
        let mut want = typed.clone();
        want.pop();
        want.push_str("a ");
        assert_eq!(type_composed(w(), "file[bl4a<a "), want, "typed {typed:?}");
    }

    #[test]
    fn literal_ends_at_punctuation() {
        // After Backspace "file[blô" is typed literally; "-" ends that, so
        // the next syllable composes again. "[" would not: in Microsoft
        // layout it types ư, a key the input method composes with.
        let w = || word_with("Microsoft layout");
        let after_dash = type_composed(w(), "file[bl4a<-");
        assert_eq!(type_composed(w(), "file[bl4a<-ba8 "), format!("{after_dash}bá "));
        let after_bracket = type_composed(w(), "file[bl4a<[");
        assert_eq!(type_composed(w(), "file[bl4a<[ba8 "), format!("{after_bracket}ba8 "));
    }

    #[test]
    fn composing_digit_stays_literal() {
        // In VNI a digit is a mark, not punctuation: it does not end the run.
        let w = || word_with("VNI");
        let after_back = type_composed(w(), "blo6a<");
        assert_eq!(type_composed(w(), "blo6a<2ba1 "), format!("{after_back}2ba1 "));
    }

    #[test]
    fn english_comes_back_at_the_word_end() {
        assert_eq!(type_through_host("issue "), "issue ");
        assert_eq!(type_through_host("office."), "office.");
        assert_eq!(type_through_host("xin issue vieetj "), "xin issue việt ");
        // The VM's english suite (tools/vmtest/host/cases.py).
        assert_eq!(type_through_host("issue office "), "issue office ");
        assert_eq!(type_through_host("Mowr issue nayf. "), "Mở issue này. ");
        assert_eq!(type_through_host("Gui office cho banj. "), "Gui office cho bạn. ");
        // Words that only gain the key are left to the app.
        let mut w = Word::new();
        w.sync("việt");
        assert!(!w.end_changes(' '));
        // In a composition too.
        assert_eq!(type_composed(Word::new(), "issue "), "issue ");
    }

    /// Types `keys` after `doc` the way the host does, syncing with the
    /// whole text before the caret.
    fn type_text(w: &mut Word, doc: &str, keys: &str) -> String {
        let mut doc = doc.to_string();
        for c in keys.chars() {
            w.sync_text(&doc);
            let changes = if w.is_word_end(c) { w.end_changes(c) } else { w.would_change(c) };
            if changes {
                let before = trailing_word(&doc).unwrap_or("").to_string();
                let new = w.type_key(c, &before).to_string();
                doc.truncate(doc.len() - before.len());
                doc.push_str(&new);
            } else {
                doc.push(c);
            }
        }
        w.sync_text(&doc);
        doc
    }

    #[test]
    fn words_are_told_apart_by_the_text_before_them() {
        let mut w = Word::new();
        assert_eq!(type_text(&mut w, "", "issue office "), "issue office ");
        assert_eq!(type_text(&mut w, "Gui ", "office cho banj. "), "Gui office cho bạn. ");
        // Typed "issue", then the caret on a pasted "isue" elsewhere.
        let mut w = Word::new();
        assert_eq!(type_text(&mut w, "Subject: isue\nSubject: ", "issue"), "Subject: isue\nSubject: isue");
        w.sync_text("Subject: isue");
        assert_eq!(w.end_word(' '), "isue ");
        // Arrows that come back to the word: its keys are gone too.
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "issue");
        w.moved();
        w.sync_text(&doc);
        assert_eq!(w.end_word(' '), "isue ");
    }

    #[test]
    fn backspace_in_a_typed_word_keeps_its_keys() {
        let mut w = Word::new();
        let mut doc = String::new();
        for c in "issuek".chars() {
            if w.would_change(c) {
                doc = w.type_key(c, &doc).to_string();
            } else {
                doc.push(c);
            }
            w.sync(&doc);
        }
        doc.pop();
        w.sync(&doc);
        assert_eq!(doc, "isue");
        assert_eq!(w.end_word(' '), "issue ");
    }

    #[test]
    fn backspace_where_no_key_run_shows_the_word() {
        // "bassx" less "x" reads "bass", which no run of its keys types
        // ("bass" types "bass", "bas" types "bá"): the engine's own Backspace
        // still keeps the word for its end.
        let mut w = Word::new();
        let mut doc = String::new();
        for c in "bassx".chars() {
            if w.would_change(c) {
                doc = w.type_key(c, &doc).to_string();
            } else {
                doc.push(c);
            }
            w.sync(&doc);
        }
        let typed = doc.clone();
        doc.pop();
        w.sync(&doc);
        let mut fresh = Word::new();
        let mut plain = String::new();
        for c in "bassx".chars() {
            plain = fresh.type_key(c, &plain).to_string();
        }
        assert_eq!(typed, plain);
        assert_eq!(w.end_word(' '), "bass ", "typed {typed:?}, left {doc:?}");
    }

    #[test]
    fn backspace_in_a_rebuilt_word_uses_the_engine() {
        // A word taken up from the page has no keys to replay: Backspace goes
        // to the engine, which keeps the marks of the letters left.
        let mut w = Word::new();
        let mut doc = String::from("việt");
        w.sync(&doc);
        for c in "j".chars() {
            if w.would_change(c) {
                doc = w.type_key(c, &doc).to_string();
            } else {
                doc.push(c);
            }
            w.sync(&doc);
        }
        doc.pop();
        w.sync(&doc);
        let mut fresh = Word::new();
        fresh.sync(&doc);
        let want = if fresh.would_change('a') { fresh.type_key('a', &doc).to_string() } else { format!("{doc}a") };
        let got = if w.would_change('a') { w.type_key('a', &doc).to_string() } else { format!("{doc}a") };
        assert!(got.starts_with("viê"), "left {doc:?}, got {got:?}, fresh {want:?}");
    }

    fn windows(chain: &[(&str, &str, u32)]) -> Vec<WindowInfo> {
        let info = |&(class, title, style): &(&str, &str, u32)| WindowInfo { class: class.into(), title: title.into(), style };
        chain.iter().map(info).collect()
    }

    /// Read from AutoCAD 2027.
    #[test]
    fn autocad_command_boxes_are_told_from_its_other_boxes() {
        let frame = ("afxmdiframe140u", "Autodesk AutoCAD 2027 - [Drawing1.dwg]", 0x16cf0000);
        let wrapper = "hwndwrapper[defaultdomain;;3510c";
        let at_cursor = [("edit", "", 0x50000084), ("afx:00007ff622b00000:803:0000000", "CAcDynInputWndControl", 0x94000000), frame];
        let floating = [(wrapper, "", 0x96000000), frame];
        let docked = [
            (wrapper, "", 0x52000000),
            ("afxwnd140u", "CLI Palette", 0x50000000),
            ("afxwnd140u", "CLI PaletteSet", 0x5600f100),
            ("afxcontrolbar140u", "CLI PaletteSet", 0x56008000),
            frame,
        ];
        for chain in [&at_cursor[..], &floating, &docked] {
            assert!(is_command_box(&windows(chain)), "{chain:?}");
        }
        let canvas = [("afx:00007ff622b00000:28:00000000", "", 0x56000000), ("afx:00007ff622b00000:b:000000000", "Drawing1.dwg", 0x57c7c000), ("mdiclient", "", 0x56000001), frame];
        let one_line_text = [("afx:00007ff622b00000:8:000000000", "", 0x94000000), frame];
        let layer_search = [("edit", "", 0x50000080), ("windowsforms10.edit.app.0.3365a", "", 0x560100c0), ("afxwnd140u", "Layer Palette", 0x50000000), ("afxcontrolbar140u", "Layer", 0x54002000), frame];
        let help_search = [(wrapper, "InfoCenterHwndSource", 0xd2000000), frame];
        let dialog = [(wrapper, "", 0x96c80000), frame];
        let dialog_edit = [("edit", "", 0x50010080), ("#32770", "Rename", 0x96c80000), frame];
        for chain in [&canvas[..], &one_line_text, &layer_search, &help_search, &dialog, &dialog_edit, &[]] {
            assert!(!is_command_box(&windows(chain)), "{chain:?}");
        }
    }

    #[test]
    fn keys_behind_a_word_with_marks() {
        let behind = |keys: &str| {
            let mut w = Word::new();
            let mut doc = String::new();
            for c in keys.chars() {
                doc = w.type_key(c, &doc).to_string();
            }
            (w.keys_behind(&doc), doc)
        };
        assert_eq!(behind("aa"), (Some("aa".into()), "â".into()));
        assert_eq!(behind("os"), (Some("os".into()), "ó".into()));
        assert_eq!(behind("tr"), (None, "tr".into()));
        // A word this input method did not type has no keys to give back.
        assert_eq!(Word::new().keys_behind("ó"), None);
    }

    /// Types `keys` (`<` for Backspace) as the host does, syncing after each.
    fn type_with_backspaces(keys: &str) -> String {
        let mut w = Word::new();
        let mut doc = String::new();
        for c in keys.chars() {
            if c == '<' {
                doc.pop();
            } else if w.would_change(c) {
                doc = w.type_key(c, &doc).to_string();
            } else {
                doc.push(c);
            }
            w.sync(&doc);
        }
        w.end_word(' ')
    }

    /// Like an app that passes Backspace by: the word meets the text again at the next key only.
    fn type_unseen_backspaces(keys: &str) -> String {
        let mut w = Word::new();
        let mut doc = String::new();
        for c in keys.chars() {
            if c == '<' {
                doc.pop();
                continue;
            }
            w.sync(&doc);
            if w.would_change(c) {
                doc = w.type_key(c, &doc).to_string();
            } else {
                doc.push(c);
            }
        }
        doc
    }

    // A tone key too many after the retyped letters ("tuwowngf<<ngf") shows "tuơngf": the core
    // took back the fix for it (ngosen/ngosen#1607), which cost other rebuilt words their marks.
    #[test]
    fn a_word_shortened_unseen_is_typed_on() {
        assert_eq!(type_unseen_backspaces("tieengs<<ngs"), "tiêngs");
        assert_eq!(type_unseen_backspaces("tuwowngf<<ng"), "tường");
        assert_eq!(type_unseen_backspaces("teepje<"), "tệp");
    }

    /// Types `keys` after `lead` with hỏi and ngã put right, where Space may drop keys or not.
    fn type_fixing(lead: &str, keys: &str, drop: bool) -> (Word, String) {
        let mut w = Word::new();
        w.set_drop_tail(drop);
        w.set_fix_misspellings(true);
        let doc = type_text(&mut w, lead, keys);
        (w, doc)
    }

    #[test]
    fn space_puts_mixed_up_hoi_and_nga_right() {
        for (lead, keys, want) in [
            ("", "choor ", "chỗ "),
            ("toi ", "cuxa ", "toi của "),
            ("Xong. ", "Choor ", "Xong. Chỗ "),
            // A capital inside a sentence begins a name.
            ("toi ", "Choor ", "toi Chổ "),
            // Words spelt right, and other word ends.
            ("toi ", "nghir ", "toi nghỉ "),
            ("toi ", "choor.", "toi chổ."),
        ] {
            assert_eq!(type_fixing(lead, keys, true).1, want, "{lead}{keys}");
        }
        // Not where the host cannot give the word back, nor with the setting off.
        assert_eq!(type_fixing("", "choor ", false).1, "chổ ");
        let mut w = Word::new();
        w.set_drop_tail(true);
        assert_eq!(type_text(&mut w, "", "choor "), "chổ ");
        // Nor in a private field.
        let mut w = Word::new();
        w.set_drop_tail(true);
        w.set_fix_misspellings(true);
        w.set_private(true);
        assert_eq!(type_text(&mut w, "", "choor "), "chổ ");
    }

    #[test]
    fn backspace_gives_back_the_word_put_right() {
        let (mut w, doc) = type_fixing("toi ", "choor ", true);
        let edit = w.take_back(&doc).expect("Space changed the word");
        let doc = apply_take_back(&doc, edit);
        assert_eq!(doc, "toi chổ");
        // Given back, it stays at the next Space.
        assert_eq!(type_text(&mut w, &doc, " "), "toi chổ ");
    }

    #[test]
    fn backspace_keeps_the_keys_of_what_is_left() {
        // Seven Backspaces in a row keep the keys "issue" needs at its end.
        assert_eq!(type_with_backspaces("issuetracker<<<<<<<"), "issue ");
        // The two keys behind a letter that took a mark off, in either case.
        assert_eq!(type_with_backspaces("isS<h"), "ih ");
        // A tone typed and taken back before a deleted final consonant.
        assert_eq!(type_with_backspaces("testjs<h"), "tesh ");
    }

    #[test]
    fn space_drops_extra_keys_only_when_allowed() {
        let mut w = Word::new();
        assert_eq!(type_text(&mut w, "", "dduowjcd "), "đượcd ");
        let mut w = Word::new();
        w.set_drop_tail(true);
        assert_eq!(type_text(&mut w, "", "dduowjcd "), "được ");
        let mut w = Word::new();
        w.set_drop_tail(true);
        assert_eq!(type_text(&mut w, "", "coongty "), "công ty ");
    }

    #[test]
    fn backspace_after_the_space_takes_the_keys_back() {
        let mut w = Word::new();
        w.set_drop_tail(true);
        let doc = type_text(&mut w, "ok ", "dduowjcd ");
        assert_eq!(doc, "ok được ");
        assert_eq!(w.take_back(&doc), Some((1, "d".to_string())));
        assert_eq!(w.shown(), "đượcd");
        // Typing on goes on from the keys brought back.
        assert_eq!(type_text(&mut w, "ok đượcd", "a"), "ok đượcda");

        let mut w = Word::new();
        w.set_drop_tail(true);
        let doc = type_text(&mut w, "", "coongty ");
        assert_eq!(w.take_back(&doc), Some((4, "ty".to_string())));
    }

    #[test]
    fn a_word_taken_back_survives_the_sync_with_the_field() {
        for keys in ["dduowjcd ", "coongty "] {
            let mut synced = Word::new();
            synced.set_drop_tail(true);
            let doc = type_text(&mut synced, "ok ", keys);
            let (delete, insert) = synced.take_back(&doc).unwrap();
            let cut = doc.char_indices().rev().nth(delete - 1).map_or(0, |(i, _)| i);
            let back = format!("{}{insert}", &doc[..cut]);
            // The host reads the field again before the next key.
            synced.sync_text(&back);
            let mut unsynced = Word::new();
            unsynced.set_drop_tail(true);
            let doc = type_text(&mut unsynced, "ok ", keys);
            unsynced.take_back(&doc).unwrap();
            assert_eq!(synced.end_word(' '), unsynced.end_word(' '), "{keys}");
            assert_eq!(synced.end_word('y'), unsynced.end_word('y'), "{keys}");
        }
    }

    /// Applies the edit `take_back` returns to `doc`.
    fn apply_take_back(doc: &str, edit: (usize, String)) -> String {
        let (delete, insert) = edit;
        let cut = doc.char_indices().rev().nth(delete - 1).map_or(0, |(i, _)| i);
        format!("{}{insert}", &doc[..cut])
    }

    #[test]
    fn backspace_brings_back_the_word_as_it_was_shown() {
        let mut w = Word::new();
        w.set_drop_tail(true);
        let doc = type_text(&mut w, "", "thuwrb");
        assert_eq!(doc, "thửb");
        let doc = type_text(&mut w, &doc, " ");
        assert_eq!(doc, "thử ");
        let edit = w.take_back(&doc).expect("Space dropped a key");
        let doc = apply_take_back(&doc, edit);
        assert_eq!(doc, "thửb");
        // Typed on as it is: the next key does not take the mark off.
        assert_eq!(type_text(&mut w, &doc, "a"), "thửba");
    }

    #[test]
    fn a_take_back_after_a_lock_keeps_the_locked_letters() {
        // "thuwrb" comes back as shown, typed on as it is.
        for (keys, back) in [("coongty ", "dcôngty"), ("thuwrb ", "dthửb")] {
            let mut w = Word::new();
            w.set_drop_tail(true);
            let doc = type_text(&mut w, "", "d");
            w.lock();
            let doc = type_text(&mut w, &doc, keys);
            let edit = w.take_back(&doc).unwrap_or_else(|| panic!("nothing to take back from {doc:?}"));
            let mut doc = apply_take_back(&doc, edit);
            assert_eq!(doc, back);
            // Backspace one letter at a time back to the locked "d".
            while doc != "d" {
                doc.pop();
                w.sync_text(&doc);
            }
            assert_eq!(type_text(&mut w, &doc, "d"), "dd", "{keys}");
        }
    }

    #[test]
    fn backspace_after_a_take_back_goes_on_from_the_keys() {
        for keys in ["gieefgs", "dduowjcd", "coongty"] {
            // Deleting the last letter right away.
            let mut w = Word::new();
            w.set_drop_tail(true);
            let mut doc = type_text(&mut w, "", keys);
            doc.pop();
            w.sync_text(&doc);
            let direct = type_text(&mut w, &doc, " ");
            // The same after Space and the Backspace that takes it back.
            let mut w = Word::new();
            w.set_drop_tail(true);
            let doc = type_text(&mut w, "", &format!("{keys} "));
            let edit = w.take_back(&doc).expect("Space dropped keys");
            let mut doc = apply_take_back(&doc, edit);
            doc.pop();
            w.sync_text(&doc);
            w.set_drop_tail(true);
            assert_eq!(type_text(&mut w, &doc, " "), direct, "{keys}");
        }
    }

    #[test]
    fn a_word_taken_back_keeps_its_keys_on_the_next_space() {
        let mut got = Vec::new();
        for (keys, kept) in [("thaaysy ", "thấyy "), ("dduowjcd ", "đượcd "), ("coongty ", "côngty ")] {
            let mut w = Word::new();
            w.set_drop_tail(true);
            let doc = type_text(&mut w, "", keys);
            let (delete, insert) = w.take_back(&doc).unwrap();
            let cut = doc.char_indices().rev().nth(delete - 1).map_or(0, |(i, _)| i);
            let back = format!("{}{insert}", &doc[..cut]);
            // The host allows dropping again before every Space.
            w.set_drop_tail(true);
            got.push((type_text(&mut w, &back, " "), kept));
        }
        for (doc, kept) in &got {
            assert_eq!(doc, kept, "{got:?}");
        }
    }

    #[test]
    fn take_back_needs_the_field_to_end_with_the_word() {
        let mut w = Word::new();
        w.set_drop_tail(true);
        type_text(&mut w, "", "dduowjcd ");
        assert_eq!(w.take_back("được x"), None);
        // Nothing was dropped: Backspace is left to the app.
        let mut w = Word::new();
        w.set_drop_tail(true);
        let doc = type_text(&mut w, "", "issue ");
        assert_eq!(doc, "issue ");
        assert_eq!(w.take_back(&doc), None);
    }

    #[test]
    fn a_locked_word_stays_as_shown() {
        // "issue" shows "isue" until Space brings the English word back.
        let mut w = Word::new();
        assert_eq!(type_text(&mut w, "", "issue"), "isue");
        w.lock();
        assert_eq!(w.end_word(' '), "isue ");
        assert!(!w.end_changes(' '));
        // The next key starts a new word: "d" after a locked "d" is no "đ".
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "d");
        w.lock();
        assert_eq!(type_text(&mut w, &doc, "d"), "dd");
        // Marks land on the new word only.
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "tieng");
        w.lock();
        assert_eq!(type_text(&mut w, &doc, "as"), "tiengá");
    }

    #[test]
    fn backspace_after_a_lock_keeps_the_keys_of_the_new_word() {
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "d");
        w.lock();
        let mut doc = type_text(&mut w, &doc, "issuet");
        assert_eq!(doc, "disuet");
        doc.pop();
        w.sync(&doc);
        assert_eq!(w.end_word(' '), "dissue ");
    }

    #[test]
    fn backspace_back_to_a_lock_starts_the_new_word_afresh() {
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "d");
        w.lock();
        let mut doc = type_text(&mut w, &doc, "x");
        doc.pop();
        w.sync(&doc);
        let doc = type_text(&mut w, &doc, "issue");
        assert_eq!(doc, "disue");
        assert_eq!(w.end_word(' '), "dissue ");
    }

    /// Applies an edit (characters to delete before the caret, text to put
    /// there) to `doc`.
    fn apply_edit(doc: &str, (delete, insert): (usize, String)) -> String {
        let keep = doc.chars().count() - delete;
        let cut = doc.char_indices().nth(keep).map_or(doc.len(), |(i, _)| i);
        format!("{}{insert}", &doc[..cut])
    }

    /// A tap of the lock key where the host rewrites the word, as the
    /// in-place route does: synced with the field, the edit applied.
    fn tap(w: &mut Word, doc: &str) -> String {
        w.sync_text(doc);
        let Some(edit) = w.tap_lock() else { return doc.to_owned() };
        let doc = apply_edit(doc, edit);
        w.sync_text(&doc);
        doc
    }

    #[test]
    fn second_lock_tap_toggles_keys_and_marks() {
        let mut w = Word::new();
        let doc = type_text(&mut w, "ok ", "tieengs");
        assert_eq!(doc, "ok tiếng");
        let doc = tap(&mut w, &doc);
        assert_eq!(doc, "ok tiếng", "the first tap keeps the word");
        let doc = tap(&mut w, &doc);
        assert_eq!(doc, "ok tieengs", "the second tap shows the keys");
        let doc = tap(&mut w, &doc);
        assert_eq!(doc, "ok tiếng", "a third tap brings the marks back");
        let doc = tap(&mut w, &doc);
        assert_eq!(doc, "ok tieengs");
        // The word stays as it was left: Space adds only itself.
        assert!(!w.end_changes(' '));
        assert_eq!(type_text(&mut w, &doc, " "), "ok tieengs ");
    }

    #[test]
    fn first_lock_tap_marks_a_word_shown_as_its_keys() {
        // "kunx" shows its keys; keeping them needs no lock.
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "kunx");
        assert_eq!(doc, "kunx");
        let doc = tap(&mut w, &doc);
        assert_eq!(doc, "kũn");
        let doc = tap(&mut w, &doc);
        assert_eq!(doc, "kunx");
        assert_eq!(type_text(&mut w, &doc, " "), "kunx ");
    }

    #[test]
    fn lock_toggle_after_an_earlier_lock_keeps_its_start() {
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "d");
        let doc = tap(&mut w, &doc);
        let doc = type_text(&mut w, &doc, "tieengs");
        assert_eq!(doc, "dtiếng");
        let doc = tap(&mut w, &doc);
        assert_eq!(doc, "dtiếng");
        let doc = tap(&mut w, &doc);
        assert_eq!(doc, "dtieengs");
    }

    #[test]
    fn no_toggle_past_the_longest_word() {
        // 26 locked letters and "tiếng" fit in a word; "tieengs" does not,
        // so a swap to the keys could not be swapped back.
        let mut w = Word::new();
        let start = "bc".repeat(13);
        let doc = type_text(&mut w, "", &start);
        let doc = tap(&mut w, &doc);
        let doc = type_text(&mut w, &doc, "tieengs");
        assert_eq!(doc, format!("{start}tiếng"));
        let doc = tap(&mut w, &doc);
        let doc = tap(&mut w, &doc);
        assert_eq!(doc, format!("{start}tiếng"), "kept as shown, not swapped");
    }

    #[test]
    fn a_key_after_the_lock_ends_the_toggle() {
        // A letter starts a new word, which has nothing to swap.
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "tieengs");
        let doc = tap(&mut w, &doc);
        let doc = type_text(&mut w, &doc, "a");
        assert_eq!(tap(&mut w, &doc), "tiếnga");
        // A key that leaves the text alone (Esc) ends it too.
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "tieengs");
        let doc = tap(&mut w, &doc);
        w.forget_lock();
        assert_eq!(tap(&mut w, &doc), "tiếng");
        // So does a caret move.
        let mut w = Word::new();
        let doc = type_text(&mut w, "", "tieengs");
        let doc = tap(&mut w, &doc);
        w.moved();
        assert_eq!(tap(&mut w, &doc), "tiếng");
    }

    #[test]
    fn only_words_typed_in_letters_toggle() {
        // Taken up from the field: its keys are not known.
        let mut w = Word::new();
        let doc = tap(&mut w, "tiếng");
        assert_eq!(tap(&mut w, &doc), "tiếng");
        // Keys and marks the same, or no Vietnamese word.
        for (keys, shown) in [("tieng", "tieng"), ("issue", "isue")] {
            let mut w = Word::new();
            let doc = type_text(&mut w, "", keys);
            let doc = tap(&mut w, &doc);
            assert_eq!(tap(&mut w, &doc), shown, "{keys}");
        }
        // VNI keys hold digits, which the field would not show as the word.
        let mut w = word_with("VNI");
        let doc = type_text(&mut w, "", "tie6ng1");
        assert_eq!(doc, "tiếng");
        let doc = tap(&mut w, &doc);
        assert_eq!(tap(&mut w, &doc), "tiếng");
    }

    #[test]
    fn locking_nothing_changes_nothing() {
        let mut w = Word::new();
        w.lock();
        assert_eq!(type_text(&mut w, "", "dd"), "đ");
    }

    #[test]
    fn backspaces_do_not_bring_letters_back() {
        // "issue" shows "isue"; three Backspaces leave "i", and "h" makes "ih".
        let mut w = Word::new();
        let mut doc = String::new();
        for c in "issue".chars() {
            if w.would_change(c) {
                doc = w.type_key(c, &doc).to_string();
            } else {
                doc.push(c);
            }
            w.sync(&doc);
        }
        for _ in 0..3 {
            doc.pop();
            w.sync(&doc);
        }
        assert_eq!(doc, "i");
        if w.would_change('h') {
            doc = w.type_key('h', &doc).to_string();
        } else {
            doc.push('h');
        }
        assert_eq!(doc, "ih");
    }

    #[test]
    fn end_word_only_for_space_and_punctuation() {
        // A digit is no word end in Telex: "tuán1", not "tuans1".
        let mut w = Word::new();
        w.sync("tuán");
        assert_eq!(w.end_word('1'), "tuán1");
        assert!(ends_word(' ') && ends_word('.') && !ends_word('1') && !ends_word('a'));
        // VIQR's marks are punctuation that composes: no word end there.
        let mut q = word_with("VIQR");
        assert!(!q.is_word_end('\'') && !q.is_word_end('^') && q.is_word_end(' '));
        assert!(w.is_word_end('\''));
    }

    #[test]
    fn a_viqr_tone_mark_is_taken_into_the_word() {
        let mut v = word_with("VIQR");
        v.sync("ca");
        assert!(v.takes_into_word('?'));
        let mut t = word_with("Telex");
        t.sync("ca");
        assert!(!t.takes_into_word('?') && !t.takes_into_word('.'));
    }

    #[test]
    fn word_end_does_not_touch_held_or_literal_text() {
        let mut w = Word::new();
        w.sync("café");
        assert!(!w.end_changes(' '));
        assert_eq!(w.end_word('.'), "café.");
        // Text the engine did not see typed keeps its marks.
        let mut p = Word::new();
        p.sync("Tuán");
        assert_eq!(p.end_word(' '), "Tuán ");
        assert_eq!(type_after(Word::new(), "Tuán", " "), "Tuán ");
        // A word come back to with Backspace is not ended twice.
        assert_eq!(type_after(Word::new(), "hoa", "f "), "hoà ");
        // A VNI digit composes, it does not end the word.
        let mut v = word_with("VNI");
        v.sync("viet");
        assert!(!v.end_changes('6'));
    }

    #[test]
    fn type_key_keeps_a_word_the_engine_cannot_hold() {
        let mut w = Word::new();
        assert_eq!(w.type_key('s', "café"), "cafés");
        // The tracker forgot it, so the next key starts afresh.
        assert_eq!(w.type_key('a', ""), "a");
    }

    #[test]
    fn edits_that_keep_the_word_do_not_pile_up() {
        // Backspace back and forth: each resync starts the word over, so
        // peeks stay as cheap as for a fresh two-letter word.
        let mut w = Word::new();
        for _ in 0..2000 {
            w.sync("ba");
            w.sync("b");
        }
        w.sync("ba");
        let t = std::time::Instant::now();
        for _ in 0..100 {
            w.would_change('s');
        }
        assert!(t.elapsed().as_millis() < 200, "100 peeks took {:?}", t.elapsed());
        assert_eq!(w.type_key('s', "ba"), "bá");
    }

    #[test]
    fn vni_digits_compose() {
        let mut w = word_with("VNI");
        assert!(w.composes_with('6'));
        assert!(!w.composes_with('a'));
        assert!(!word_with("Telex").composes_with('6'));
        for (keys, want) in [
            ("Vie65t Nam", "Việt Nam"),
            ("d9u7o7ng2", "đường"),
            ("to6i", "tôi"),
            ("nguo7i2", "người"),
            ("hoa2", "hoà"),
            ("a61", "ấ"),
            // Not a syllable: the keys come back as typed.
            ("aa1", "aa1"),
        ] {
            assert_eq!(type_into(word_with("VNI"), keys), want, "keys: {keys}");
        }
    }

    #[test]
    fn rebuilt_word_the_engine_cannot_hold_is_left_alone() {
        let mut w = Word::new();
        w.sync("café");
        // The word is held as written, so the next letter only appends.
        assert_eq!(w.shown(), "café");
        assert!(!w.would_change('s'));
        assert!(!w.would_change('j'));
    }

    #[test]
    fn would_change_leaves_engine_untouched() {
        // Probing every letter before each real key must not alter the result.
        for keys in ["vieetj", "dduowcj", "truwowngf", "khoong", "aaas", "thuowr", "office"] {
            let mut probed = Word::new();
            let mut plain = Word::new();
            let mut doc = String::new();
            for ch in keys.chars() {
                for probe in 'a'..='z' {
                    probed.would_change(probe);
                }
                let before = doc.clone();
                let a = probed.type_key(ch, &before).to_string();
                let b = plain.type_key(ch, &before).to_string();
                assert_eq!(a, b, "keys: {keys}, at {ch}");
                doc = a;
            }
        }
    }

    #[test]
    fn plain_letters_do_not_change() {
        let mut w = Word::new();
        assert!(!w.would_change('v'));
        w.sync("v");
        assert!(!w.would_change('i'));
        w.sync("vi");
        assert!(!w.would_change('e'));
        w.sync("vie");
        assert!(w.would_change('e'));
    }

    #[test]
    fn tone_after_caret_moved_to_old_word() {
        // Caret placed after an existing "viêt": the next tone key fixes it.
        let mut w = Word::new();
        w.sync("abc");
        assert_eq!(w.type_key('j', "viêt"), "việt");
        assert_eq!(w.type_key('s', "ban"), "bán");
    }

    #[test]
    fn backspace_then_tone() {
        let mut w = Word::new();
        w.sync("v");
        w.sync("vi");
        w.sync("vie");
        assert_eq!(w.type_key('e', "vie"), "viê");
        w.sync("viêt");
        w.sync("viê"); // backspace
        w.sync("viêt");
        assert_eq!(w.type_key('j', "viêt"), "việt");
    }

    #[test]
    fn trailing_word_rules() {
        assert_eq!(trailing_word("xin chào"), Some("chào"));
        assert_eq!(trailing_word("abc "), Some(""));
        assert_eq!(trailing_word("a.b"), Some("b"));
        assert_eq!(trailing_word(&"a".repeat(33)), None);
        assert_eq!(trailing_word(&"a".repeat(32)), Some("a".repeat(32).as_str()));
    }

    #[test]
    fn a_word_is_behind_the_caret_only_at_its_end() {
        assert_eq!(word_behind_caret("xin ban", None), Some("ban"));
        assert_eq!(word_behind_caret("xin ban", Some(' ')), Some("ban"));
        assert_eq!(word_behind_caret("(đường", Some(')')), Some("đường"));
        assert_eq!(word_behind_caret("xin ba", Some('n')), None, "inside a word");
        assert_eq!(word_behind_caret("xin ", Some('b')), None, "at its start");
        assert_eq!(word_behind_caret("xin ", None), None);
        assert_eq!(word_behind_caret("", None), None);
        assert_eq!(word_behind_caret("ban", Some('\u{0301}')), None, "a mark of the last letter");
        assert_eq!(word_behind_caret("ba\u{0301}", None), None);
        assert_eq!(word_behind_caret(&"a".repeat(33), None), None, "longer than a word");
    }

    #[test]
    fn console_tail_takes_a_word_the_app_told() {
        let mut t = ConsoleTail::default();
        assert!(t.unknown());
        t.push('a');
        assert!(!t.unknown());
        t.moved();
        assert!(t.unknown());
        t.found("tieng");
        assert_eq!(t.word(), "tieng");
        assert!(!t.ends_with_word("tieng"), "what is before the word was not told");
        (0..5).for_each(|_| t.back());
        assert!(t.unknown());
        t.new_line();
        assert!(!t.unknown(), "nothing is before the caret after Enter");
    }

    #[test]
    fn console_tail_knows_a_word_start_only_from_the_keys() {
        let mut t = ConsoleTail::default();
        let push = |t: &mut ConsoleTail, s: &str| s.chars().for_each(|c| t.push(c));
        // The caret may be inside a word: a new window, an arrow, Tab.
        push(&mut t, "h2o");
        assert!(!t.ends_with_word("h2o"));
        push(&mut t, " h2o");
        assert!(t.ends_with_word("h2o"));
        assert!(!t.ends_with_word("2o"));
        t.replace_end("h2o", "Nước ");
        push(&mut t, "xh2o");
        assert!(!t.ends_with_word("h2o"));
        t.new_line();
        push(&mut t, "h2o");
        assert!(t.ends_with_word("h2o"));
        // Enter may only pick from a completion list; the next one runs.
        t.complete();
        t.moved();
        t.new_line();
        push(&mut t, "h2o");
        assert!(!t.ends_with_word("h2o"));
        t.complete();
        push(&mut t, "a ");
        t.new_line();
        push(&mut t, "h2o");
        assert!(t.ends_with_word("h2o"));
        // Not after a click or another window.
        t.complete();
        t.reset();
        t.new_line();
        push(&mut t, "h2o");
        assert!(t.ends_with_word("h2o"));
        t.new_line();
        push(&mut t, "h2o");
        assert!(t.ends_with_word("h2o"));
        // Backspace past the start of the line.
        (0..4).for_each(|_| t.back());
        push(&mut t, "h2o");
        assert!(!t.ends_with_word("h2o"));
        // The start is no longer kept.
        t.new_line();
        push(&mut t, &"a".repeat(ConsoleTail::MAX_CHARS));
        push(&mut t, "1");
        let all = t.text.clone();
        assert!(!t.ends_with_word(&all));
    }

    #[test]
    fn console_rewrite_uses_del() {
        let del = ConsoleErase::Del;
        assert_eq!(console_rewrite("viêt", "việt", del), "\u{7f}\u{7f}ệt");
        assert_eq!(console_rewrite("dd", "đ", del), "\u{7f}\u{7f}đ");
        assert_eq!(console_rewrite("", "a", del), "a");
        // 0x08 would reach the shell as Ctrl+Backspace (delete word).
        assert!(!console_rewrite("ab", "ác", del).contains('\u{8}'));
    }

    #[test]
    fn classic_console_erases_with_del_under_ssh_or_wsl() {
        let bs = ConsoleErase::Backspace;
        let del = ConsoleErase::Del;
        // cmd (10) made the console, whose conhost is 11; explorer (1)
        // started it.
        let base = [(1, 0, "explorer.exe"), (10, 1, "cmd.exe"), (11, 10, "conhost.exe")];
        let with = |extra: &[(u32, u32, &'static str)]| base.iter().chain(extra).copied().collect::<Vec<_>>();
        assert_eq!(classic_console_erase(with(&[]), 11), bs);
        assert_eq!(classic_console_erase(with(&[(20, 10, "ssh.exe")]), 11), del);
        // Deeper down: cmd -> PowerShell -> ssh.
        assert_eq!(classic_console_erase(with(&[(20, 10, "powershell.exe"), (21, 20, "SSH.EXE")]), 11), del);
        assert_eq!(classic_console_erase(with(&[(20, 10, "wsl.exe")]), 11), del);
        assert_eq!(classic_console_erase(with(&[(20, 10, "ubuntu2204.exe")]), 11), del);
        assert_eq!(classic_console_erase(with(&[(20, 10, "ubuntu.exe")]), 11), del);
        assert_eq!(classic_console_erase(with(&[(20, 10, "Alpine.exe")]), 11), del);
        assert_eq!(classic_console_erase(with(&[(20, 10, "ubuntutools.exe")]), 11), bs);
        // `start ssh` from cmd: ssh makes its own console (conhost 21) and
        // is not in cmd's...
        let started = [(20, 10, "ssh.exe"), (21, 20, "conhost.exe")];
        assert_eq!(classic_console_erase(with(&started), 11), bs);
        // ...and in ssh's own window it is.
        assert_eq!(classic_console_erase(with(&started), 21), del);
        // A shortcut that starts ssh straight into a new console.
        assert_eq!(classic_console_erase([(1, 0, "explorer.exe"), (5, 1, "ssh.exe"), (6, 5, "conhost.exe")], 6), del);
        // ssh in another console window does not count here.
        let other = [(30, 1, "powershell.exe"), (32, 30, "conhost.exe"), (31, 30, "ssh.exe")];
        assert_eq!(classic_console_erase(with(&other), 11), bs);
        // One PowerShell (50) starts two windows as `conhost.exe cmd.exe`:
        // each conhost is its cmd's parent. ssh in the first is not in the
        // second.
        let explicit = [
            (50, 1, "powershell.exe"),
            (51, 50, "conhost.exe"),
            (52, 51, "cmd.exe"),
            (53, 52, "ssh.exe"),
            (61, 50, "conhost.exe"),
            (62, 61, "cmd.exe"),
        ];
        assert_eq!(classic_console_erase(explicit, 51), del);
        assert_eq!(classic_console_erase(explicit, 61), bs);
        // Nested: PowerShell 72 runs in conhost 71 (`conhost.exe
        // powershell.exe`) and starts `conhost.exe cmd.exe` (81, 82). ssh run
        // in PowerShell's window is in 71's console, not 81's.
        let nested = [
            (70, 1, "explorer.exe"),
            (71, 70, "conhost.exe"),
            (72, 71, "powershell.exe"),
            (81, 72, "conhost.exe"),
            (82, 81, "cmd.exe"),
            (73, 72, "ssh.exe"),
        ];
        assert_eq!(classic_console_erase(nested, 71), del);
        assert_eq!(classic_console_erase(nested, 81), bs);
        // cmd 90 made its console (91) and started `conhost.exe x` (92):
        // which conhost is cmd's own cannot be told, so ssh changes nothing.
        let two = [(90, 1, "cmd.exe"), (91, 90, "conhost.exe"), (92, 90, "conhost.exe"), (93, 90, "ssh.exe")];
        assert_eq!(classic_console_erase(two, 91), bs);
        // Mixed: PowerShell 101 runs in cmd's console (conhost 11) and
        // starts `conhost.exe cmd.exe` (102, 103). ssh run in PowerShell is
        // in cmd's window, not in the new one.
        let mixed = with(&[(101, 10, "powershell.exe"), (102, 101, "conhost.exe"), (103, 102, "cmd.exe"), (104, 101, "ssh.exe")]);
        assert_eq!(classic_console_erase(mixed.clone(), 11), del);
        assert_eq!(classic_console_erase(mixed.clone(), 102), bs);
        // The program found is the one to watch for ending.
        assert_eq!(classic_console_remote(mixed, 11), Some(104));
        // Git Bash's bash.exe reads the console itself.
        assert_eq!(classic_console_erase(with(&[(20, 10, "bash.exe")]), 11), bs);
        // Parent ids that loop (reused ids) end the walk.
        assert_eq!(classic_console_erase([(40, 41, "ssh.exe"), (41, 40, "x.exe")], 11), bs);
        // Our conhost missing from the list: nothing counts as this console.
        assert_eq!(classic_console_erase([(10, 1, "cmd.exe"), (20, 10, "ssh.exe")], 11), bs);
    }

    #[test]
    fn classic_console_rewrite_uses_backspace() {
        // The classic console's line editors take 0x08 as Backspace; cmd
        // deletes a whole word on 0x7F and PSReadLine prints it as "^?".
        let bs = ConsoleErase::Backspace;
        assert_eq!(console_rewrite("tiê", "tiế", bs), "\u{8}ế");
        assert_eq!(console_rewrite("dd", "đ", bs), "\u{8}\u{8}đ");
        assert!(!console_rewrite("viêt", "việt", bs).contains('\u{7f}'));
    }

    /// Types `keys` into a console the way the text service does: letters
    /// that change the word are rewritten, every other key goes through.
    fn console_type(tail: &mut ConsoleTail, w: &mut Word, keys: &[&str]) {
        for k in keys {
            if *k == "BS" {
                tail.back();
                continue;
            }
            for ch in k.chars() {
                if !ch.is_alphabetic() {
                    tail.push(ch);
                    continue;
                }
                let old = tail.word().to_owned();
                w.sync(&old);
                if w.would_change(ch) {
                    let new = w.type_key(ch, &old).to_owned();
                    tail.replace_word(&new);
                } else {
                    tail.push(ch);
                }
            }
        }
    }

    #[test]
    fn console_tail_follows_words() {
        let (mut tail, mut w) = (ConsoleTail::default(), Word::new());
        console_type(&mut tail, &mut w, &["vieet nguwowif"]);
        assert_eq!(tail.text, "viêt người");
        assert_eq!(tail.word(), "người");
    }

    #[test]
    fn console_tail_keeps_the_word_across_space_and_backspace() {
        let (mut tail, mut w) = (ConsoleTail::default(), Word::new());
        console_type(&mut tail, &mut w, &["vieet ", "BS", "j"]);
        assert_eq!(tail.text, "việt");
    }

    #[test]
    fn console_tail_stays_bounded() {
        let mut tail = ConsoleTail::default();
        for _ in 0..200 {
            tail.push('a');
        }
        assert_eq!(tail.text.chars().count(), ConsoleTail::MAX_CHARS);
        assert_eq!(tail.word(), "");
        tail.reset();
        assert_eq!(tail.word(), "");
    }

    #[test]
    fn suffix_edit_keeps_prefix() {
        assert_eq!(suffix_edit("viêt", "việt"), (2, "ệt"));
        assert_eq!(suffix_edit("vie", "viê"), (1, "ê"));
        assert_eq!(suffix_edit("dd", "đ"), (2, "đ"));
        assert_eq!(suffix_edit("", "a"), (0, "a"));
    }
}
