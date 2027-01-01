//! The text service. Letter keys that only append a letter go to the app
//! untouched; a key that changes the word (a tone or a vowel mark) is eaten
//! and the word is rewritten in place. The document is the source of truth:
//! after every edit the word left of the caret is read back (`OnEndEdit`) and
//! the engine is brought in step with it.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use windows::Win32::Foundation::{HANDLE, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::{VT_I4, VT_UNKNOWN, VariantClear};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetKeyState, GetKeyboardLayout, GetKeyboardState, MAPVK_VK_TO_VSC, MapVirtualKeyW, ToUnicode, ToUnicodeEx,
    VK_BACK, VK_CAPITAL, VK_PACKET,
    VK_CONTROL, VK_ESCAPE, VK_LEFT, VK_LWIN, VK_MENU, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, KillTimer, SetTimer};
use windows::Win32::System::StationsAndDesktops::{GetThreadDesktop, GetUserObjectInformationW, UOI_NAME};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::TextServices::{
    GUID_PROP_INPUTSCOPE, IS_ALPHANUMERIC_PIN, IS_ALPHANUMERIC_PIN_SET, IS_DIGITS, IS_EMAIL_SMTPEMAILADDRESS,
    IS_EMAIL_USERNAME, IS_NUMBER, IS_NUMBER_FULLWIDTH, IS_NUMERIC_PASSWORD, IS_NUMERIC_PIN, IS_PASSWORD, IS_PRIVATE,
    IS_TELEPHONE_FULLTELEPHONENUMBER, IS_URL, ITfInputScope, InputScope,
    GUID_COMPARTMENT_KEYBOARD_DISABLED, GUID_COMPARTMENT_KEYBOARD_OPENCLOSE, IEnumTfDisplayAttributeInfo,
    ITfCompartment, ITfCompartmentEventSink, ITfCompartmentEventSink_Impl, ITfCompartmentMgr, ITfDisplayAttributeInfo,
    ITfLangBarItemButton, ITfLangBarItemMgr,
    ITfDisplayAttributeProvider, ITfDisplayAttributeProvider_Impl,
    ITfComposition, ITfCompositionSink, ITfCompositionSink_Impl, ITfContext,
    ITfContextComposition, ITfDocumentMgr, ITfEditRecord, ITfKeyEventSink, ITfKeyEventSink_Impl,
    ITfKeystrokeMgr, ITfRange, ITfSource, ITfTextEditSink, ITfTextEditSink_Impl, ITfTextInputProcessor,
    ITfTextInputProcessor_Impl, ITfTextInputProcessorEx, ITfTextInputProcessorEx_Impl,
    ITfThreadMgr, ITfThreadMgrEventSink, ITfThreadMgrEventSink_Impl, ITfThreadMgrEx, TF_ANCHOR_END, TF_ANCHOR_START,
    TF_CONTEXT_EDIT_CONTEXT_FLAGS, TF_E_SYNCHRONOUS, TF_ES_ASYNC, TF_ES_READ, TF_ES_READWRITE, TF_ES_SYNC,
    TF_MOD_ALT, TF_MOD_CONTROL, TF_MOD_SHIFT, TF_PRESERVEDKEY, TF_ST_CORRECTION, TF_TMAE_CONSOLE, TF_TMAE_SECUREMODE, TS_SD_READONLY, TS_SS_TRANSITORY,
};
use windows_core::{BOOL, GUID, IUnknown, IUnknownImpl, Interface, Ref, Result, implement};
use wingosen_typing::{CapitalKey, CapitalOptions, Capitalizer, ConvertKey, HeldKey, KeyFrom, KeyGoes, QuickEdit, QuickOptions, QuickPunct, LEAD_CHARS, RunKey, SymbolRun,
    ConsoleErase, ConsoleTail, MAX_WORD_CHARS, CLICKS_UNKNOWN, CaretGate, Clicks, ModifierTap, Overwrite, OverwriteKey, Retoned, SlashRun, Tap, TapKey, Word, console_rewrite, is_word_char, suffix_edit,
    trailing_word,
};

use crate::attr;
use crate::langbar::ModeButton;
use crate::clickwatch;
use crate::config::{self, EditMode, Route, Transitory};
use crate::edit::{self, EditSession};
use crate::guard;
use crate::imm;
use crate::in_place::{How, InPlace, Rewrite};
use crate::repost;
use crate::sta::Sta;
use wingosen_typing::own_mode::{self, TapGoes};

mod retype;
use retype::Rescue;

/// How far back to read for the current word, in UTF-16 units: one more than
/// the longest word so an over-long run of letters can be recognised.
const READ_BACK: usize = MAX_WORD_CHARS + 1;
/// How long Enter waits in a code editor's terminal after the word it ends
/// is rewritten (`Plan::TerminalLine`). Measured on a VM: 13 ms and more
/// always worked, 3 to 11 ms often did not.
const TERMINAL_ENTER_WAIT: std::time::Duration = std::time::Duration::from_millis(50);


/// UTF-16 units read to see the word and its lead whole, each character up
/// to two units.
const LEAD_READ: usize = (READ_BACK + LEAD_CHARS) * 2;
/// UTF-16 units read back to find where a word that may start with `/`
/// begins: enough for a deep path.
const SLASH_READ: usize = 512;

/// What a key does to a `HeldKey`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Held {
    Add(char),
    Back,
    /// Ends it with this character.
    End(char),
    /// Enter ends it and goes on to the app.
    Line,
    /// Another key ends it as shown and goes on to the app.
    Leave,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    /// Let the app handle the key.
    Pass,
    /// Type this letter through the engine.
    Letter(char),
    /// A key of a macro key kept whole in Excel's composition (`HeldKey`).
    Hold(Held),
    /// Backspace inside an open composition.
    Back,
    /// Finish the open composition, then let the app handle the key.
    EndComposition,
    /// Enter in an open composition: finish it with the word as Enter ends
    /// it (a macro expands), then let the app handle the key.
    EndCompositionLine,
    /// Enter in a context that takes in-place edits: rewrite the word as
    /// Enter ends it, then let the app handle the key.
    EndLine,
    /// Add this character to the open composition and finish it, so the key
    /// that ends a word reaches the app with the word.
    CommitWith(char),
    /// Rewrite the word through the app's window (IMM32 apps).
    Imm(char),
    /// A tone key inside a word in a plain Edit control: the word around the
    /// caret takes the tone through the window (the handle).
    WindowRetone(char, usize),
    /// Enter where words end through the app's window (Scintilla, a plain
    /// Edit control): rewrite the word as Enter ends it, then let the app
    /// handle the key.
    ImmLine,
    /// Rewrite the word in a console by sending DEL characters.
    Console(char),
    /// A key in AutoCAD's command box behind a word that got marks before the
    /// box opened: the word's keys come back, then this one (`\n` for Enter).
    Command(char),
    /// Backspace in a console that brings something back (`Word::console_takes_back`): the word a
    /// stray key broke, or the keys of one Space fixed on the command line.
    CommandBack,
    /// The same in a code editor's terminal, which reads keys: see `take_back_in_terminal`.
    TerminalBack,
    /// `sent_keys`: a key the app would type before a rewrite still on its
    /// way. Queued behind it as this character.
    Behind(char),
    /// Enter in a console that brings an English word back: rewritten as
    /// for `Console`, then Enter goes on to the console.
    ConsoleLine,
    /// The first key in the text box a WinForms table opened for a word: the
    /// word is ended there, with this letter.
    Cell(char),
    /// Another first key there, the word already ended: sent to this window
    /// behind it.
    SendAgain(usize),
    /// A key for a game: the letters composed so far and this key go to it as
    /// keys.
    Game,
    /// Enter in a code editor's terminal that brings an English word back:
    /// finish the composition with it, then wait before Enter goes on, so
    /// the terminal reads the whole word before it runs the line.
    TerminalLine,
    /// A key that types text, put behind an edit the app has not taken yet.
    Queue(Queued),
    /// Type this character as it is: the app would take it late.
    Type(char),
    /// Delete the last word of a field that hides its text and send its keys
    /// again with this one, so the word is composed again.
    Recall,
    /// Delete the last word through the app's window and compose it again
    /// from its keys with this letter (Excel's cell editor).
    Retype(char),
    /// The second Space or hyphen of a pair: what the first one typed,
    /// just before the caret, is replaced (". ", an em dash).
    Quick(QuickEdit),
    /// `Quick` in a plain Edit control, through its window (the handle).
    WindowQuick(QuickEdit, usize),
    /// Backspace right after a Space that dropped keys (`dduowjcd` gave
    /// `được `): the keys come back in place.
    TakeBack,
    /// Backspace right after a stray key that broke a word rewritten outside its composition:
    /// the word comes back.
    Mend,
    /// The same through this window and editor document (Notepad++ swaps
    /// documents in one window when its tab changes).
    WindowTakeBack(usize, isize),
    /// The end of a macro key with symbols or digits (`>=`, `h2o`): the key,
    /// just before the caret, is replaced with its text (`Inner::symbol_edit`).
    Symbol,
    /// `Symbol` in a plain Edit control, through its window (the handle).
    WindowSymbol(usize),
    /// `Symbol` in a console: the text is known from the keys alone.
    ConsoleSymbol,
    /// `Symbol` where edits outside a composition are dropped (browsers,
    /// Electron): the key is composed over and its text committed.
    ComposedSymbol,
    /// The end of a macro whose text is pasted (`Inner::paste_edit`): the
    /// key goes behind the text.
    Paste,
}

/// What `Plan::Paste` writes.
struct PasteEdit {
    ctx: usize,
    /// The abbreviation as the field shows it.
    key: String,
    text: String,
    /// What the key does when the text cannot be pasted; None when that would
    /// type line breaks.
    instead: Option<Plan>,
}

/// A focus change this soon after a letter is the app's doing, not the user's.
const MOVED_LETTER_MS: u64 = 200;

/// See `Inner::broken`.
#[derive(Clone)]
struct Broken {
    ctx: usize,
    /// What the stray key left before the caret, and the word it was.
    shown: String,
    word: String,
    /// The click watch as the key was typed: a click since may have moved the caret.
    clicks: (u32, u32),
    /// When keys were sent to write it: the field may show the word unbroken for a moment. None
    /// for a direct edit, which shows at once.
    sent: Option<std::time::Instant>,
}

impl Broken {
    /// The caret, when it is the only one, nothing is selected and it is right behind the word.
    fn caret(&self, ctx: &ITfContext, ec: u32) -> Result<Option<ITfRange>> {
        // Other carets would be lost when this one is put back.
        if edit::selection_count(ctx, ec)? != 1 {
            return Ok(None);
        }
        let Some(sel) = edit::selection(ctx, ec)? else { return Ok(None) };
        if !edit::is_empty(&sel, ec)? {
            return Ok(None);
        }
        let late = self.sent.is_some_and(|t| t.elapsed() < KEYS_SHOWN).then_some(self.word.as_str());
        let text = edit::text_before(&sel, ec, READ_BACK).unwrap_or_default();
        Ok(wingosen_typing::behind_broken_word(&text, &self.shown, late).then_some(sel))
    }
}

/// A tone key planned for the word around the caret, see `Inner::retone_plan`.
struct RetonePlan {
    ctx: usize,
    /// The caret when planned: the word is written only with it there still.
    at: ITfRange,
    before: String,
    after: String,
    new: String,
    caret: usize,
    retoned: Option<Retoned>,
    /// The word, where the page still reports it as `before` and `after`
    /// though keys sent to it have changed it.
    late: Option<String>,
}

/// A word just retoned, see `Inner::retoned`.
struct LastRetone {
    ctx: usize,
    clicks: Clicks,
    word: Retoned,
    left: Left,
}

/// Where a retone left the caret.
enum Left {
    At(ITfRange),
    /// In a plain Edit control: its window and the caret, in UTF-16 units.
    Window(usize, usize),
    /// Written with keys, which the page shows a little later.
    Keys(std::time::Instant),
}

/// How long a page may take to show keys sent to it. Until then it may still
/// report the word as it was.
const KEYS_SHOWN: std::time::Duration = std::time::Duration::from_millis(300);

/// How long WPS may take over a word changed by `mark_queued`: a composition
/// started before then gets ahead of it.
const MARK_SETTLES: std::time::Duration = std::time::Duration::from_millis(300);

/// The click watch's starts and presses, see `Clicks`.
fn clicks_now() -> Clicks {
    if clickwatch::start() { (clickwatch::starts(), clickwatch::client_presses()) } else { CLICKS_UNKNOWN }
}

/// Click-watch starts, and clicks and wheel turns: a click between two starts was not seen.
fn console_clicks() -> (u32, u32) {
    (clickwatch::starts(), clickwatch::count())
}

/// Whether the caret, with nothing selected, is at `at`.
fn caret_is_at(ctx: &ITfContext, ec: u32, at: &ITfRange) -> bool {
    edit::selection(ctx, ec).ok().flatten().is_some_and(|sel| {
        edit::is_empty(&sel, ec).unwrap_or(false) && unsafe { sel.IsEqualStart(ec, at, TF_ANCHOR_START) }.is_ok_and(|b| b.as_bool())
    })
}

/// The word the caret `sel` is inside, the characters of it before the
/// caret and the characters on either side of it; None at either end of a
/// word.
fn read_word_around(sel: &ITfRange, ec: u32) -> Result<Option<(String, usize, Option<char>, Option<char>)>> {
    let read = (MAX_WORD_CHARS + 1) * 2;
    let after_text = edit::text_after(sel, ec, read)?;
    let Some(after) = leading_word(&after_text).filter(|w| !w.is_empty()) else { return Ok(None) };
    let before_text = edit::text_before(sel, ec, read)?;
    let Some(before) = trailing_word(&before_text).filter(|w| !w.is_empty()) else { return Ok(None) };
    // A combining mark next to the word belongs to its letters, which are
    // then not one character each.
    let joins = |c: Option<char>| c.is_some_and(wingosen_typing::joins_word);
    let (prev, next) = (before_text[..before_text.len() - before.len()].chars().next_back(), after_text[after.len()..].chars().next());
    if joins(prev) || joins(next) {
        return Ok(None);
    }
    let word = format!("{before}{after}");
    Ok((word.chars().count() <= MAX_WORD_CHARS).then(|| (word, before.chars().count(), prev, next)))
}

/// The run of letters `text` starts with, None when longer than the engine
/// holds.
fn leading_word(text: &str) -> Option<&str> {
    let end = text.char_indices().find(|&(_, c)| !is_word_char(c)).map_or(text.len(), |(i, _)| i);
    (text[..end].chars().count() <= MAX_WORD_CHARS).then_some(&text[..end])
}

/// A planned replacement of a macro key with symbols or digits: what the keys
/// typed since the word start show, the part of it that is the key, and the
/// key's text.
struct SymbolEdit {
    /// The context it was planned in (0 through a window).
    ctx: usize,
    run: String,
    key: String,
    text: String,
    /// The character that ended the key, typed with the text; None for a key
    /// that goes on to the app behind it: Enter, or one that an editor may
    /// step over its own bracket for.
    end: Option<char>,
    /// The field keeps no text to compose over: the key is erased with
    /// Backspace and the text pasted.
    unseen: bool,
}

impl SymbolEdit {
    fn written(&self) -> String {
        self.text.chars().chain(self.end).collect()
    }
}

/// A word composed where the text cannot be read back (a field that hides
/// it, Excel's cell editor), kept from its keys: a tone added after
/// Backspace rebuilds the word from them.
struct Recall {
    ctx: usize,
    keys: String,
    /// Characters the word shows.
    chars: usize,
    /// Rewritten in a composition after Backspaces sent to the window,
    /// rather than by sending all its keys again.
    retype: bool,
    /// Characters typed after the word and not yet deleted.
    after: usize,
    /// The IMM32 window the word was typed in (0 for a hidden context): WPS
    /// opens a new context in the same window when a word ends.
    hwnd: usize,
    /// Characters the caret was moved left with the Left key and not yet
    /// moved back with Right.
    left: usize,
}

/// Keys typed through queued edit sessions while the app is busy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Queued {
    /// A letter, run through the engine against the word found then.
    Letter(char),
    /// Space, a digit or punctuation.
    Text(char),
    /// Any character typed in English behind Vietnamese keys still queued.
    English(char),
    Back,
    /// A tap of the lock key, kept in order with the letters around it.
    Lock,
}

/// What became of a request for an edit session.
enum Granted {
    /// It ran, or TSF queued it (asynchronous requests).
    Ran,
    /// The app could not grant a synchronous session right now.
    Busy,
    Refused,
}

struct Inner {
    thread_mgr: Option<ITfThreadMgr>,
    tid: u32,
    thread_mgr_cookie: Option<u32>,
    /// Our sink on the compartment the settings window bumps after a change.
    settings_watch: Option<(ITfCompartment, u32)>,
    /// Our sink on the mode ngosen-tray sets in the UniKey style.
    mode_watch: Option<(ITfCompartment, u32)>,
    /// The UniKey style in English: every key goes to the app untouched.
    english: bool,
    edit_sink: Option<(ITfSource, u32)>,
    word: Word,
    /// What Đoán dấu does, from the settings, see `config::guess_options`.
    guess: wingosen_typing::GuessOptions,
    /// See `config::fixes_commands`.
    fixes_commands: bool,
    /// See `config::fix_misspellings`.
    fix_misspellings: bool,
    /// The last key's context guesses, see `set_guess_here`.
    guess_here: bool,
    mode: EditMode,
    /// `mode` was switched to Composition for Chromium or Firefox content
    /// (`compose_in_chromium`), not set by the user.
    chromium_composes: bool,
    /// Whether each browser context was a URL field at its last word start
    /// (`compose_in_chromium`).
    url_fields: HashMap<usize, bool>,
    transitory: Transitory,
    route: Route,
    /// Whether this service last saw logging on: each apartment notes its
    /// own focused field when logging turns on.
    logging: bool,
    ignore_after_caret: bool,
    /// What follows the caret where suggestions are shown as text, see
    /// `config::suggests_after_caret`; None elsewhere.
    after_caret: Option<wingosen_typing::AfterCaret>,
    /// When Firefox last showed a caret with nothing after it; None once a
    /// key, a click or a switch may have moved it. See `unselected_suggestion`.
    firefox_end: Option<std::time::Instant>,
    /// Contexts (by object address) that refused an in-place edit; they use a
    /// composition from then on.
    no_in_place: HashSet<usize>,
    /// A letter just went to the app in this context: whether it has been
    /// seen before the caret since. Cleared by any other key.
    watch_letter: Option<(usize, bool)>,
    /// The context where a watched letter vanished, to be checked again at
    /// the next letter: some editors are empty for a moment between edits.
    vanished: Option<usize>,
    /// Letters of the current word typed in place while watched.
    watch_raw: String,
    /// The context whose watched letter vanished: the next letter still
    /// belongs to the same word.
    vanished_word: Option<usize>,
    /// Contexts that keep their text out of sight, while clicks in this
    /// thread are watched.
    hidden: HashSet<usize>,
    /// Keys of the open composition, while they still spell it.
    comp_keys: Option<String>,
    /// The last word composed in a hidden context.
    recall: Option<Recall>,
    /// Backspaces and keys to send for a `Plan::Recall`.
    replay: Option<(usize, String)>,
    /// When `mark_queued` last changed a word, and how many of its Backspaces
    /// have not come back through here.
    marked: Option<(std::time::Instant, usize)>,
    /// The start of the word left of an open composition, outside it: the
    /// word was there before the composition began. Composing over it
    /// instead makes Zalo and Discord keep the old text next to the new.
    prefix: String,
    /// The word just rewritten before the caret, for the next composition:
    /// the app may not report the rewrite yet.
    seed_next: Option<String>,
    /// The word a stray key broke as it was rewritten outside its composition, for Backspace
    /// right after that key.
    broken: Option<Broken>,
    /// `seed_next` is a word Backspace brought back from a stray key: another one may break it.
    seed_restored: bool,
    /// The last word was committed by a key and no key has moved the caret
    /// since: the word before it is not one to come back to, and the app
    /// may not report the committed key yet (Discord).
    after_commit: bool,
    /// Changed letters go to the window as keys, see `config::listed_as_keys`.
    as_keys: bool,
    /// For `as_keys`: the word before the caret as the keys left it. The app
    /// reports its text late (Discord), so this is trusted over a read that
    /// matches one of `own_seen`, the word's states of the last second.
    own: Option<String>,
    own_seen: std::collections::VecDeque<(String, std::time::Instant)>,
    /// Whether the last read showed `own`, or may just be late (`shows_soon`).
    own_shown: bool,
    /// The word a separator just ended, for a Backspace over that separator.
    own_prev: Option<String>,
    /// For `as_keys`: what is known of the text before the caret, which the engine follows.
    own_line: wingosen_typing::KeptLine,
    own_watch: bool,
    /// Clicks seen when the kept word was last checked.
    own_clicks: u32,
    /// When `as_keys` last sent keys.
    own_sent: Option<std::time::Instant>,
    /// Diagnostic: the word before the caret as the keys should have left it.
    expect: Option<String>,
    /// Every letter is typed by us, see `config::listed_types_all`.
    types_all: bool,
    /// When the open composition started.
    comp_started: Option<std::time::Instant>,
    /// Ctrl or Shift tapped alone, for the lock key. Ctrl+Shift belongs to
    /// Windows, which switches between its keyboards with it.
    tap: ModifierTap,
    overwrite: Overwrite,
    /// The key whose tap alone keeps the word as shown, see
    /// `config::lock_word_key`.
    lock_key: Option<TapKey>,
    /// The conversion hotkey chosen, and the one TSF keeps for this thread.
    convert_key: Option<ConvertKey>,
    convert_preserved: Option<ConvertKey>,
    /// Quick punctuation: which replacements are on, and the last key.
    quick_options: QuickOptions,
    quick: QuickPunct,
    /// Clicks seen at the last key: a click between the keys of a pair
    /// breaks it, the caret may have moved to another such character.
    quick_presses: Option<u32>,
    /// Macro keys with symbols: the keys since a word start, the clicks seen
    /// at the last key, and the replacement planned for this Space.
    symbols: SymbolRun,
    /// See `window_feed`.
    late: wingosen_typing::LateText,
    symbol_presses: Option<u32>,
    /// Cứu chữ, see `retype`.
    rescue: Rescue,
    /// When the last key went to `symbols`.
    symbol_at: u64,
    symbol_edit: Option<SymbolEdit>,
    paste_edit: Option<PasteEdit>,
    /// Auto capitals: which are on, the keys followed, and whether the
    /// letter being planned is typed as a capital.
    capital_options: CapitalOptions,
    capital: Capitalizer,
    capital_presses: Option<u32>,
    cap_now: bool,
    /// A composition was open when the lock key went down: it ends at the
    /// press (a modifier), so its release cannot see the word any more.
    lock_had_comp: bool,
    /// The word being composed started right after a locked word: emptied
    /// with Backspace, the next letter must not compose over that word.
    lock_boundary: bool,
    /// Clicks seen when the tap began: a click while it is held makes it
    /// a Ctrl+click, not a tap.
    tap_clicks: u32,
    /// The focused field turned the keyboard off, see `keyboard_off`.
    keyboard_off: bool,
    /// Whether the context asks not to be learned from, read once per
    /// focus, see `private_field`.
    private: Option<(usize, bool)>,
    /// The field that showed more than the text last committed: read empty,
    /// it was cleared. Chromium's may show that text for a moment.
    shows_text: Option<usize>,
    /// The letter after the caret where the word being composed, or the last one, began. The
    /// outer None: it could not be read.
    letter_after: Option<Option<char>>,
    /// Whether a field is for a password or a PIN, see `password_here`.
    password: Option<(usize, bool)>,
    /// The V button in the taskbar.
    button: Option<windows_core::ComObject<ModeButton>>,
    /// Keys and length of a word whose composition a new context cut short,
    /// and when.
    carry: Option<(String, usize, std::time::Instant)>,
    /// The macro key kept whole in the open composition, and one whose
    /// composition Excel just moved into the editor it opened.
    held: Option<HeldKey>,
    held_carry: Option<(HeldKey, std::time::Instant)>,
    /// The key planned last went into an Excel formula as typed.
    in_formula: bool,
    /// The Excel cell being edited, and the mouse presses seen at its last key.
    cell: wingosen_typing::CellText,
    cell_presses: Option<u32>,
    /// Keys of a word whose composition the next letter takes over.
    adopt: Option<String>,
    /// Keys of a word just deleted, to start the next composition from.
    reseed: Option<String>,
    /// When an inline suggestion was last dropped. One back at once is left
    /// alone rather than dropped in a loop.
    dropped_at: Option<std::time::Instant>,
    /// A key replayed through SendInput, to be eaten when it arrives here.
    swallow: Option<usize>,
    /// The context whose last Space dropped keys, the text it left before the
    /// caret and the caret itself: Backspace brings the keys back only there,
    /// with the caret where the Space left it.
    back_at: Option<(usize, String, ITfRange)>,
    /// In a code editor's terminal, the context whose last Space fixed a word and the word it
    /// left, with `console_clicks` then: the terminal cannot be read, so no caret is kept.
    terminal_back: Option<(usize, String, (u32, u32))>,
    /// The keys `take_back_in_terminal` sent and the user's behind them.
    terminal_keys: wingosen_typing::KeysInOrder,
    /// The context and caret the lock key last left a word at in place: a
    /// further tap swaps that word only with the caret still there.
    lock_at: Option<(usize, ITfRange)>,
    /// Whether a navigation key or a click put the caret where it is since
    /// text was last typed: a tone key inside a word retones it only then.
    caret_gate: CaretGate,
    /// A tone key inside a word, planned: the context, the word before and
    /// after the caret, the word to write, and the caret in it then, in
    /// UTF-16 units. `retoned` is what it leaves for the same key again.
    retone_plan: Option<RetonePlan>,
    /// The word last retoned, for the same key again.
    retoned: Option<LastRetone>,
    /// The caret and what `Plan::WindowRetone` was planned for.
    window_retoning: Option<(usize, wingosen_typing::Around)>,
    /// `plan` claimed this letter for `retone_plan`.
    retone_claimed: bool,
    /// The same for a window-route app: its window, the editor's document
    /// and caret, and the end of the text the Space left before the caret.
    window_back_at: Option<(usize, Option<(isize, isize)>, String)>,
    /// A lock held the word a composition's Space dropped keys from: it
    /// holds it again when Backspace brings them back.
    back_lock: bool,
    /// The start of that word left outside its composition (text that was
    /// in the field before it): it stays outside when the keys come back.
    back_prefix: String,
    /// A Backspace went to a window-route app: what it did is read at the
    /// next key, once the app has handled it.
    window_back: bool,
    /// Contexts where an in-place edit was read back correctly.
    verified: HashSet<usize>,
    /// Contexts whose window reported its text: words there are rewritten
    /// through the window.
    via_window: HashSet<usize>,
    /// Contexts already checked for an IMM32 window that hides its text.
    imm_checked: HashSet<usize>,
    /// Contexts of games: letters are keys there while one is played.
    games: HashSet<usize>,
    /// Where letters were last found to be shortcuts (`config::shortcut_app`):
    /// the mouse presses seen by then and the window with the focus.
    shortcuts_at: Option<(u32, isize)>,
    composition: Option<ITfComposition>,
    /// Set once the first key after a focus change has been logged.
    key_seen: bool,
    /// Whether consoles type directly (`config::console_del`).
    console_del: bool,
    /// `console_clicks` when the console tail was last trusted.
    console_clicks: (u32, u32),
    /// Mouse presses seen when the word's keys were last trusted, see
    /// `check_clicks`.
    word_presses: u32,
    /// The click watch's start count when the word's keys were last trusted.
    word_watch: u32,
    /// The Scintilla document and line the word's keys were typed on.
    word_document: Option<(isize, isize)>,
    /// This process is listed in ConsoleProcs.
    force_console: bool,
    /// This process is listed in SentKeysProcs: a console (`force_console`)
    /// rewritten with queued keys, see `config::listed_sent_keys`.
    sent_keys: bool,
    /// `sent_keys`: the last word written with marks and its keys. The word
    /// itself is forgotten when the focus moves, as it does from AutoCAD's
    /// drawing to its command box behind the first letter.
    sent_word: Option<(String, String)>,
    /// Rewrites queued for the app and not there yet.
    sent: wingosen_typing::SentKeys,
    /// `sent_keys`: the app calls OnTestKeyDown before OnKeyDown.
    asks_first: bool,
    /// How this process's console erases a character.
    console_erase: ConsoleErase,
    /// The focused thread activated TSF for a console (TF_TMAE_CONSOLE).
    console: bool,
    /// What the console typed since its caret last jumped.
    tail: ConsoleTail,
    /// When `tail` last took a key, see `focus_changed`.
    tail_at: u64,
    /// The text from the last word break to the caret, to type a word that
    /// starts with `/` as it is: built from the keys, read from the field
    /// when they no longer tell.
    slash: SlashRun,
    /// Click-watch starts and clicks and wheel turns when `slash` last looked.
    slash_clicks: (u32, u32),
    /// Key last seen by OnTestKeyDown and its plan: OnKeyDown reuses the
    /// plan instead of reading the document a second time.
    tested: Option<(usize, Plan)>,
    /// Context and number of queued edit sessions not yet run. While any is
    /// pending, every text key is queued too, so keys keep their order.
    queued: Option<(usize, u32)>,
    /// In a code editor, whether the focused field may be its integrated
    /// terminal, see `web_terminal_here`.
    terminal: wingosen_typing::TerminalCheck,
}

impl Inner {
    /// The lock boundary, which the word also needs: a word composed right
    /// after a locked one is not an abbreviation on its own.
    fn set_lock_boundary(&mut self, on: bool) {
        self.lock_boundary = on;
        self.word.set_joined(on);
    }
}

#[implement(
    ITfTextInputProcessorEx,
    ITfTextInputProcessor,
    ITfKeyEventSink,
    ITfThreadMgrEventSink,
    ITfTextEditSink,
    ITfCompositionSink,
    ITfDisplayAttributeProvider,
    ITfCompartmentEventSink,
    Agile = false
)]
pub struct TextService {
    inner: Sta<Inner>,
}

impl TextService {
    pub fn new() -> Self {
        TextService {
            inner: Sta::new(Inner {
                thread_mgr: None,
                tid: 0,
                thread_mgr_cookie: None,
                settings_watch: None,
                mode_watch: None,
                english: false,
                edit_sink: None,
                word: Word::new(),
                guess: wingosen_typing::GuessOptions { marks: false, fixing: wingosen_typing::Fixing::Off },
                fixes_commands: false,
                fix_misspellings: false,
                guess_here: false,
                mode: EditMode::Auto,
                chromium_composes: false,
                url_fields: HashMap::new(),
                transitory: Transitory::Off,
                route: Route::Transitory,
                logging: false,
                ignore_after_caret: false,
                after_caret: None,
                firefox_end: None,
                no_in_place: HashSet::new(),
                watch_letter: None,
                vanished: None,
                watch_raw: String::new(),
                vanished_word: None,
                hidden: HashSet::new(),
                comp_keys: None,
                recall: None,
                replay: None,
                marked: None,
                prefix: String::new(),
                seed_next: None,
                broken: None,
                seed_restored: false,
                after_commit: false,
                as_keys: config::listed_as_keys(),
                own: None,
                own_seen: std::collections::VecDeque::new(),
                own_shown: false,
                own_prev: None,
                own_clicks: 0,
                own_line: Default::default(),
                own_watch: false,
                own_sent: None,
                expect: None,
                types_all: config::listed_types_all(),
                comp_started: None,
                tap: ModifierTap::new(),
                overwrite: Overwrite::default(),
                lock_key: Some(TapKey::Ctrl),
                convert_key: None,
                convert_preserved: None,
                quick_options: QuickOptions::default(),
                quick: QuickPunct::default(),
                quick_presses: None,
                symbols: SymbolRun::default(),
                late: Default::default(),
                symbol_presses: None,
                rescue: Rescue::default(),
                symbol_at: 0,
                symbol_edit: None,
                paste_edit: None,
                capital_options: CapitalOptions::default(),
                capital: Capitalizer::default(),
                capital_presses: None,
                cap_now: false,
                lock_had_comp: false,
                lock_boundary: false,
                tap_clicks: 0,
                keyboard_off: false,
                private: None,
                shows_text: None,
                letter_after: None,
                password: None,
                button: None,
                carry: None,
                held: None,
                held_carry: None,
                in_formula: false,
                cell: Default::default(),
                cell_presses: None,
                adopt: None,
                reseed: None,
                dropped_at: None,
                swallow: None,
                back_at: None,
                terminal_back: None,
                terminal_keys: wingosen_typing::KeysInOrder::default(),
                lock_at: None,
                caret_gate: CaretGate::default(),
                retone_plan: None,
                window_retoning: None,
                retoned: None,
                retone_claimed: false,
                window_back_at: None,
                back_lock: false,
                back_prefix: String::new(),
                window_back: false,
                verified: HashSet::new(),
                via_window: HashSet::new(),
                imm_checked: HashSet::new(),
                games: HashSet::new(),
                shortcuts_at: None,
                composition: None,
                key_seen: false,
                console_del: false,
                console_clicks: (0, 0),
                word_presses: 0,
                word_watch: 0,
                word_document: None,
                force_console: false,
                sent_keys: false,
            sent_word: None,
                sent: wingosen_typing::SentKeys::default(),
                asks_first: false,
                console_erase: ConsoleErase::Del,
                console: false,
                tail: ConsoleTail::default(),
                tail_at: 0,
                slash: SlashRun::default(),
                slash_clicks: (0, 0),
                tested: None,
                queued: None,
                terminal: wingosen_typing::TerminalCheck::default(),
            }),
        }
    }
}

fn key_down(vk: u16) -> bool {
    (unsafe { GetKeyState(vk as i32) }) < 0
}

fn letter_for(vk: usize) -> Option<char> {
    if !(0x41..=0x5A).contains(&vk) {
        return None;
    }
    let lower = (b'a' + (vk - 0x41) as u8) as char;
    let caps = unsafe { GetKeyState(VK_CAPITAL.0 as i32) } & 1 != 0;
    let upper = key_down(VK_SHIFT.0) != caps;
    Some(if upper { lower.to_ascii_uppercase() } else { lower })
}

/// Keys that type one character in place: space, digits, punctuation.
fn is_printable(vk: usize) -> bool {
    matches!(vk, 0x20 | 0x30..=0x39 | 0x60..=0x6F | 0xBA..=0xC0 | 0xDB..=0xDF | 0xE2)
}

/// Keys that do not end a word: Shift, Ctrl and Alt alone, Caps Lock.
fn is_toggle_or_shift(vk: usize) -> bool {
    matches!(vk, 0x10..=0x12 | 0x14 | 0xA0..=0xA5)
}

/// The character a key types with the current keyboard state, for keys
/// that type one character.
/// The character a key that ends a word types: Space or punctuation, not a
/// letter or digit (digits may compose, see `composing_key`).
fn word_end_char(vk: usize) -> Option<char> {
    if !is_printable(vk) {
        return None;
    }
    typed_char(vk).filter(|c| wingosen_typing::ends_word(*c))
}

fn typed_char(vk: usize) -> Option<char> {
    // The number row gives digits whichever layout Windows uses, or VNI's
    // tone digits and the ends of words would be lost with its own.
    if let Some(c) = replaced_char(vk) {
        return Some(c);
    }
    let mut state = [0u8; 256];
    unsafe { GetKeyboardState(&mut state) }.ok()?;
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) };
    let mut buf = [0u16; 4];
    // Flag 4: leave the keyboard's dead-key state alone.
    let n = unsafe { ToUnicode(vk as u32, scan, Some(&state), &mut buf, 4) };
    if n != 1 {
        return None;
    }
    char::from_u32(buf[0] as u32).filter(|c| !c.is_control())
}

/// The US character for a key Windows would type with its own Vietnamese
/// layout. That layout stays loaded from when Vietnamese is added until the
/// next sign-in, in place of the US one the profile asks for.
fn replaced_char(vk: usize) -> Option<char> {
    let c = wingosen_typing::us_char(vk, key_down(VK_SHIFT.0))?;
    stock_layout().then_some(c)
}

fn stock_layout() -> bool {
    let layout = unsafe { GetKeyboardLayout(0) };
    let mut buf = [0u16; 4];
    // The `1` key with nothing held. Flag 4 as in `typed_char`.
    let n = unsafe { ToUnicodeEx(0x31, 0x02, &[0; 256], &mut buf, 4, Some(layout)) };
    let one = if n == 1 { char::from_u32(buf[0] as u32) } else { None };
    wingosen_typing::is_stock_vietnamese(layout.0 as usize as u16, one)
}

fn modifier_down() -> bool {
    [VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN].iter().any(|k| key_down(k.0))
}

fn read_only(ctx: &ITfContext) -> bool {
    unsafe { ctx.GetStatus() }.map(|s| s.dwDynamicFlags & TS_SD_READONLY != 0).unwrap_or(true)
}

/// Undocumented compartment on a document manager that Windows builds for an
/// IMM32 app (CUAS); bit 0 set means its context holds no real text. Chromium
/// also marks its contexts transitory but they do hold the text, so the
/// transitory flag alone cannot tell the two apart. Mozc uses the same check.
const GUID_EMULATED_DOCUMENT_MGR: GUID = GUID::from_u128(0xa94c5fd2_c471_4031_9546_709c17300cb9);

fn is_transitory(ctx: &ITfContext) -> bool {
    unsafe { ctx.GetStatus() }.is_ok_and(|s| s.dwStaticFlags & TS_SS_TRANSITORY != 0)
}

/// Whether the window may read letters as keys rather than text.
fn takes_keys() -> bool {
    imm::plays() || (config::shortcut_app() && (config::gimp() || imm::no_caret()))
}

/// The keys of `word`, the one before the caret, when it starts as `sent`
/// says it was written with marks; letters behind that were left as typed.
fn command_keys(sent: &Option<(String, String)>, word: &str) -> Option<String> {
    let (shown, keys) = sent.as_ref()?;
    let rest = word.strip_prefix(shown.as_str()).filter(|r| r.is_ascii())?;
    Some(format!("{keys}{rest}"))
}

/// See `shortcuts_at`; none when clicks cannot be watched.
fn shortcut_place() -> Option<(u32, isize)> {
    if !config::shortcut_app() || !clickwatch::start() {
        return None;
    }
    Some((clickwatch::presses(), imm::focus()?.0 as isize))
}

fn is_imm_emulated(ctx: &ITfContext) -> bool {
    let Ok(doc) = (unsafe { ctx.GetDocumentMgr() }) else { return false };
    let Ok(mgr) = doc.cast::<ITfCompartmentMgr>() else { return false };
    compartment(&mgr, &GUID_EMULATED_DOCUMENT_MGR).is_some_and(|v| v & 1 != 0)
}

static URL_SCOPE: [InputScope; 1] = [IS_URL];

/// UTF-16 units read before the caret for the start of a line.
const LINE_READ: usize = 64;

/// The caret, when nothing is selected and `edit.from` is just before it.
fn quick_at_caret(ctx: &ITfContext, ec: u32, edit: QuickEdit) -> Result<Option<ITfRange>> {
    if edit::selection_count(ctx, ec)? != 1 {
        return Ok(None);
    }
    let Some(sel) = edit::selection(ctx, ec)? else { return Ok(None) };
    if !edit::is_empty(&sel, ec)? {
        return Ok(None);
    }
    let units = edit.from.encode_utf16().count();
    let before = edit::text_before(&sel, ec, units)?;
    // Chromium's contenteditable reports a trailing space as U+00A0.
    let same = before == edit.from || (edit.from == " " && before == "\u{a0}");
    Ok(same.then_some(sel))
}

/// The caret, when the keys of `run` are just before it at a word start, with
/// nothing selected.
fn symbol_at_caret(ctx: &ITfContext, ec: u32, run: &str) -> Result<Option<ITfRange>> {
    if edit::selection_count(ctx, ec)? != 1 {
        return Ok(None);
    }
    let Some(sel) = edit::selection(ctx, ec)? else { return Ok(None) };
    if !edit::is_empty(&sel, ec)? {
        return Ok(None);
    }
    // One more unit shows what comes before the run.
    let before = edit::text_before(&sel, ec, run.encode_utf16().count() + 1)?;
    Ok(wingosen_typing::at_word_start(&before, run).then_some(sel))
}

/// The caret and the text before it, when the caret is still where the Space
/// that dropped keys left it in this context, with nothing selected.
fn take_back_caret(inner: &Inner, ctx: &ITfContext, ec: u32) -> Result<Option<(ITfRange, String)>> {
    let Some((id, left, caret)) = &inner.back_at else { return Ok(None) };
    if *id != ctx_id(ctx) {
        return Ok(None);
    }
    let Some(sel) = edit::selection(ctx, ec)? else { return Ok(None) };
    if !edit::is_empty(&sel, ec)? || !unsafe { sel.IsEqualStart(ec, caret, TF_ANCHOR_START) }.is_ok_and(|b| b.as_bool()) {
        return Ok(None);
    }
    let text = edit::text_before(&sel, ec, LEAD_READ).unwrap_or_default();
    Ok((&text == left).then_some((sel, text)))
}

/// Keeps the word before the caret as shown, if one is being typed; true
/// if one was.
/// The caret of `sel`, collapsed, to compare with a later one.
fn caret_at(ctx: &ITfContext, sel: &ITfRange, ec: u32) -> Option<(usize, ITfRange)> {
    let caret = unsafe { sel.Clone() }.ok()?;
    unsafe { caret.Collapse(ec, TF_ANCHOR_START) }.ok()?;
    Some((ctx_id(ctx), caret))
}

fn lock_shown_word(inner: &mut Inner) -> bool {
    if !inner.word.shown().chars().last().is_some_and(is_word_char) {
        return false;
    }
    inner.word.lock();
    config::detail("lock key: word kept as shown");
    true
}

fn sync_flags(read_write: bool) -> TF_CONTEXT_EDIT_CONTEXT_FLAGS {
    if read_write { TF_ES_SYNC | TF_ES_READWRITE } else { TF_ES_SYNC | TF_ES_READ }
}

fn ctx_id(ctx: &ITfContext) -> usize {
    ctx.as_raw() as usize
}

/// Whether the word being typed ends at the start of `sel`: the selection
/// is empty, or it runs to the end of the text. The second is inline
/// autocomplete (browser address bars, Excel cells): the suggested rest is
/// selected after the letters typed, and the next key replaces it.
fn at_word_end(sel: &ITfRange, ec: u32) -> Result<bool> {
    Ok(edit::is_empty(sel, ec)? || edit::char_after(sel, ec)?.is_none())
}

/// Takes in what other apps learned or forgot, on a thread of its own.
fn reload_learned() {
    wingosen_typing::reload_soon(|r| match r {
        Ok(true) => config::detail("learned: read again"),
        Ok(false) => {}
        Err(e) => config::log(&format!("learned: not read again: {e}")),
    });
}

/// Input scopes that ask not to be learned from.
static PRIVATE_SCOPES: [InputScope; 6] =
    [IS_PRIVATE, IS_PASSWORD, IS_NUMERIC_PASSWORD, IS_NUMERIC_PIN, IS_ALPHANUMERIC_PIN, IS_ALPHANUMERIC_PIN_SET];

/// Those of them for a password or a PIN.
static PASSWORD_SCOPES: [InputScope; 5] =
    [IS_PASSWORD, IS_NUMERIC_PASSWORD, IS_NUMERIC_PIN, IS_ALPHANUMERIC_PIN, IS_ALPHANUMERIC_PIN_SET];

/// Input scopes auto capitals keep out of: passwords and PINs, and numbers,
/// phone numbers and addresses, where a capital is not meant.
static NO_RETYPE_SCOPES: [InputScope; 12] = [
    IS_PASSWORD,
    IS_NUMERIC_PASSWORD,
    IS_NUMERIC_PIN,
    IS_ALPHANUMERIC_PIN,
    IS_ALPHANUMERIC_PIN_SET,
    IS_NUMBER,
    IS_NUMBER_FULLWIDTH,
    IS_DIGITS,
    IS_TELEPHONE_FULLTELEPHONENUMBER,
    IS_URL,
    IS_EMAIL_SMTPEMAILADDRESS,
    IS_EMAIL_USERNAME,
];

/// Fields that hold numbers: they may drop a macro's text once its key is
/// deleted. Email fields take any text and keep symbol macros (`@gm`).
static NUMBER_SCOPES: [InputScope; 5] =
    [IS_NUMBER, IS_NUMBER_FULLWIDTH, IS_DIGITS, IS_TELEPHONE_FULLTELEPHONENUMBER, IS_NUMERIC_PIN];

/// Whether this is the lock screen, the sign-in screen or an administrator prompt. Nothing is
/// started there: no key is seen, changed, learned or logged. The desktop is asked too, as
/// Windows does not document which of these screens set the flag.
fn secure(flags: u32) -> bool {
    flags & TF_TMAE_SECUREMODE != 0 || on_secure_desktop()
}

/// Whether this thread is on Windows' own desktop for those screens.
fn on_secure_desktop() -> bool {
    let mut name = [0u16; 64];
    let mut len = 0;
    let read = unsafe {
        GetThreadDesktop(GetCurrentThreadId()).and_then(|desktop| {
            GetUserObjectInformationW(
                HANDLE(desktop.0),
                UOI_NAME,
                Some(name.as_mut_ptr().cast()),
                std::mem::size_of_val(&name) as u32,
                Some(&mut len),
            )
        })
    };
    let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
    read.is_ok() && String::from_utf16_lossy(&name[..end]).eq_ignore_ascii_case("Winlogon")
}

/// Whether the field set the keyboard-disabled compartment, as browsers do
/// for password fields, or the user turned Vietnamese off in this app.
fn keyboard_disabled(ctx: &ITfContext) -> bool {
    config::app_off()
        || ctx.cast().ok().and_then(|c| compartment(&c, &GUID_COMPARTMENT_KEYBOARD_DISABLED)).is_some_and(|v| v != 0)
}

fn utf16_len_of_last_chars(s: &str, chars: usize) -> usize {
    s.chars().rev().take(chars).map(char::len_utf16).sum()
}

/// Opens the Đoán dấu store when the settings use it, on a thread of its own,
/// once per process, and tells it whether to learn, now or once it opens.
/// With both switches off it is not opened, saving its memory; turned on
/// later, the next settings read opens it. Once open it stays open.
fn preload_store_if_used(options: wingosen_typing::GuessOptions) {
    let (learn, keep_after) = config::learning(options);
    match wingosen_typing::set_learning(learn, keep_after) {
        wingosen_typing::Applied::Same => {}
        applied => config::log(&format!("learning: {applied:?}, keep after {keep_after}")),
    }
    if !options.any() {
        return;
    }
    wingosen_typing::preload_store(crate::table::store_files, |o| match o.result {
        Ok(problem) => config::log(&format!(
            "diacritics store: opened in {:.1} ms, learning {}{}",
            o.ms,
            yes_no(wingosen_typing::learning_on()),
            problem.map(|p| format!(", learned file: {p}")).unwrap_or_default()
        )),
        Err(e) => config::log(&format!("diacritics store: not opened ({:.1} ms): {e}", o.ms)),
    });
}

/// Composition mode for this thread: the word being typed is drawn like the
/// rest of the text, and a click is noticed so the word under it can be
/// picked up.
fn start_composition_mode() {
    attr::set_current(if config::plain_composition() { attr::atom() } else { None });
    clickwatch::start();
}

impl TextService_Impl {
    /// Chromium windows (browsers, Electron, WebView2) report an in-place
    /// edit back only after the page processes it. Keys that arrive closer
    /// than about 20 ms apart then read a stale word, so the tone lands on
    /// the last letter ("laaus" gives "laaá"). A composition keeps the word
    /// itself, so the thread composes in them. Except in a browser's own
    /// fields, which draw any composition underlined, ignoring the plain
    /// display attribute, and read back their edits at once (24/24 words
    /// with overlapping keys, Edge on Windows 11): the address bar, told
    /// from pages in the same window by `url_field` (a page's
    /// `<input type=url>` edits in place too), and bars in popups of their
    /// own such as the find bar. Electron and WebView2 apps, which have
    /// neither, always compose.
    /// Firefox pages compose for the same reason: a letter passed to the page
    /// is not in the text it reports until about 5 to 20 ms later, and an
    /// edit made before that put the word's end inside it (#367). Its address
    /// bar, told by its URL scope alone, edits in place around suggestions.
    /// Checked per key: the focus window may not exist yet when the service
    /// activates, and one browser thread holds both.
    fn compose_in_chromium(&self, ctx: &ITfContext) {
        {
            let inner = self.inner.borrow();
            // Zalo (Electron) cuts a composition mid-word: it keeps its keys path.
            let mode_ours = inner.mode == EditMode::Auto || inner.chromium_composes;
            if !mode_ours || inner.as_keys || inner.types_all || inner.console || inner.composition.is_some() {
                return;
            }
        }
        let Some(focus) = imm::focus() else { return };
        let mozilla = imm::is_mozilla(focus);
        if !mozilla && !imm::is_chromium(focus) {
            return;
        }
        let browser = mozilla || config::browser_process();
        // Firefox's find bar is in the main window, and its popups draw a
        // composition plain.
        let popup = browser && !mozilla && imm::is_owned_popup(focus);
        // Read again at each word's first key: Chromium shares a context
        // between fields of one kind and gives the scope of the focused one.
        let id = ctx_id(ctx);
        let word_start = self.inner.borrow().word.shown().is_empty();
        let known = self.inner.borrow().url_fields.get(&id).copied();
        let url = browser
            && !popup
            && match known {
                Some(url) if !word_start => url,
                _ => {
                    // Unread, the field composes: in place only once a URL
                    // field is confirmed.
                    let url = self.url_field(ctx);
                    self.inner.borrow_mut().url_fields.insert(id, url);
                    url
                }
            };
        let own_field = popup || url;
        let mut inner = self.inner.borrow_mut();
        if !own_field && !inner.chromium_composes {
            inner.mode = EditMode::Composition;
            inner.chromium_composes = true;
            drop(inner);
            start_composition_mode();
            config::log(if mozilla { "firefox page: composition mode" } else { "chromium window: composition mode" });
        } else if own_field && inner.chromium_composes {
            inner.mode = EditMode::Auto;
            inner.chromium_composes = false;
            config::log(if popup { "chromium popup bar: in place" } else { "browser url field: in place" });
        }
    }

    /// With an edit mode set by hand `compose_in_chromium` reads no field: tells an address bar at
    /// each word's start all the same, as a dot joins words there.
    fn read_forced_address(&self, ctx: &ITfContext) {
        let forced = {
            let inner = self.inner.borrow();
            inner.mode != EditMode::Auto && !inner.chromium_composes && inner.composition.is_none() && inner.word.shown().is_empty()
        };
        if forced && config::browser_process() {
            let url = self.url_field(ctx);
            self.inner.borrow_mut().url_fields.insert(ctx_id(ctx), url);
        }
    }

    /// Whether this is a Firefox page, which composes (`compose_in_chromium`).
    fn firefox_composes(&self) -> bool {
        self.inner.borrow().chromium_composes && imm::focus().is_some_and(imm::is_mozilla)
    }

    fn uses_composition(&self, ctx: &ITfContext) -> bool {
        let inner = self.inner.borrow();
        match inner.mode {
            EditMode::Composition => true,
            EditMode::InPlace => false,
            EditMode::Auto => inner.no_in_place.contains(&ctx_id(ctx)),
        }
    }

    /// Đoán dấu where a word end that changes the word can be written over
    /// it and Backspace right after can take the change back: in place, in
    /// compositions and through Scintilla's window. Each route says at its
    /// word ends whether a guess may be written there
    /// (`Word::set_guess_writes`). As keys (Zalo) too, where the word and its
    /// sentence are kept from the keys. Not in a console or in a
    /// composition Backspace cannot take a guess back from (IMM32 apps):
    /// the store also changes the word while it is typed. Decided once per
    /// key: removing the store, even for a moment, ends the sentence it
    /// guesses. Never in a field that turned the keyboard off (browser
    /// password fields): the store would learn what is typed there. Read at
    /// each key, as "show password" can switch it while focused.
    fn set_guess_here(&self, ctx: &ITfContext) {
        let private = self.private_here(ctx);
        self.inner.borrow_mut().word.set_private(private);
        let here = {
            let inner = self.inner.borrow();
            inner.guess.any() && (!inner.as_keys || clickwatch::start()) && !(inner.console_del && inner.console)
        } && !keyboard_disabled(ctx)
            && !private
            && if self.wants_window(ctx) && self.inner.borrow().via_window.contains(&ctx_id(ctx)) {
            // Only Scintilla and multiline Edit controls on messagechars
            // write and take back a guess (`imm_end_safe`): elsewhere words
            // do not end through the window.
            self.inner.borrow().transitory == Transitory::MessageChars
                && imm::focus().is_some_and(|h| imm::is_scintilla(h) || (imm::is_edit_class(h) && imm::edit_takes_back(h)))
        } else {
            !self.uses_composition(ctx) || self.composition_route_gives_back(ctx)
        };
        let console = self.console_on();
        let terminal = console || self.web_terminal_here();
        self.read_forced_address(ctx);
        let mut inner = self.inner.borrow_mut();
        // Apps typed into with keys (Telegram) hold messages, not commands.
        let commands = terminal && inner.fixes_commands && !inner.sent_keys && !private && !keyboard_disabled(ctx);
        // Without the click watch Backspace could not give the keys back in a code editor.
        let commands = commands && (console || clickwatch::start());
        let commands = if commands { wingosen_typing::store() } else { None };
        if commands.is_some() != inner.word.on_command_line() {
            config::detail(if commands.is_some() { "command line: typos fixed" } else { "command line: typos kept" });
        }
        if commands.is_some() && wingosen_typing::save_if_due() {
            config::detail("learned: saving while typing");
        }
        inner.word.set_command_line(commands);
        let digits = console && inner.word.digits_in_words();
        inner.tail.set_digits_in_words(digits);
        let address = inner.url_fields.get(&ctx_id(ctx)) == Some(&true);
        inner.word.set_dot_joins(terminal || address);
        if here != inner.guess_here {
            inner.guess_here = here;
            config::detail(if here { "guessing: on here" } else { "guessing: off here" });
        }
        let store = if here { wingosen_typing::store() } else { None };
        if here && wingosen_typing::save_if_due() {
            config::detail("learned: saving while typing");
        }
        let options = inner.guess;
        inner.word.set_guess(store);
        inner.word.set_guess_options(options);
        let fix = inner.fix_misspellings;
        inner.word.set_fix_misspellings(fix);
        drop(inner);
        // A key typed on the wrong side of a Space moves back only where the
        // text before the word can be rewritten and the move taken back on
        // Backspace: in place, and on a composition route that gives back,
        // which composes over that text (`rewrite_before_caret`). An app's
        // window, a console or keys sent as keys cannot reach before the
        // word. Nor where clicks go unseen: the text there may be another.
        let composing = self.uses_composition(ctx);
        let moves = here
            && !self.wants_window(ctx)
            && (!composing || self.composition_route_gives_back(ctx))
            && {
                let mut inner = self.inner.borrow_mut();
                // A composition still holds its word after a click.
                let watched =
                    if inner.composition.is_some() { check_clicks_composing(&mut inner) } else { check_clicks(&mut inner) };
                !inner.as_keys && !inner.console && watched
            };
        // At once only in place: a key after a Space starts a composition,
        // and a move then would have to end it and rewrite the word before
        // in the same key.
        self.inner.borrow_mut().word.set_moves(moves, !composing);
    }

    /// Whether the field turned the keyboard off, as browsers do for
    /// password fields: keys then reach it as typed, as Microsoft's input
    /// methods leave them, so a password is never changed into Vietnamese
    /// letters. Read at each key: "show password" switches it while the
    /// field keeps the focus.
    fn keyboard_off(&self, ctx: &ITfContext) -> bool {
        let off = keyboard_disabled(ctx);
        let changed = off != std::mem::replace(&mut self.inner.borrow_mut().keyboard_off, off);
        if changed {
            config::log(if off { "keys: the field or the app's rule turned the keyboard off, passed as typed" } else { "keys: the keyboard is on again" });
            self.leave_typed_text();
        }
        off
    }

    /// As at a focus change: the word as shown stays, and nothing typed
    /// before the switch is joined, rewritten or taken back after it.
    /// The composition may belong to a context under this one.
    fn leave_typed_text(&self) {
        self.end_any_composition(None);
        let mut inner = self.inner.borrow_mut();
        inner.firefox_end = None;
        inner.after_commit = false;
        inner.set_lock_boundary(false);
        inner.word.forget_take_back();
        inner.back_at = None;
        inner.window_back_at = None;
        inner.retoned = None;
        inner.retone_plan = None;
        inner.word.reset();
        inner.tail.reset();
        inner.composition = None;
        inner.adopt = None;
        // Keys passed through moved the caret where it cannot be followed.
        inner.recall = None;
        // A letter watched before the switch is not replayed after it.
        inner.watch_letter = None;
        inner.watch_raw.clear();
        inner.symbols.forget();
        inner.vanished = None;
        inner.vanished_word = None;
        inner.seed_next = None;
        own_forget(&mut inner);
    }

    /// Whether an address is typed here: input scope IS_URL. In Incognito and
    /// Guest windows Chromium gives IS_PRIVATE alone for every field; there
    /// the address bar is the one whose caret is outside the page.
    fn url_field(&self, ctx: &ITfContext) -> bool {
        self.field_has_scope(ctx, &URL_SCOPE) == Some(true)
            || (config::browser_process()
                && self.field_has_scope(ctx, &[IS_PRIVATE]) == Some(true)
                && self.caret_outside_page(ctx))
    }

    /// False also when the app does not say where the caret is.
    fn caret_outside_page(&self, ctx: &ITfContext) -> bool {
        let Some(focus) = imm::focus() else { return false };
        let caret = Rc::new(Cell::new(None));
        let out = caret.clone();
        let ctx2 = ctx.clone();
        self.request(ctx, sync_flags(false), move |ec| {
            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
            let (mut at, mut clipped) = (RECT::default(), BOOL::default());
            unsafe { ctx2.GetActiveView()?.GetTextExt(ec, &sel, &mut at, &mut clipped)? };
            out.set(Some(POINT { x: at.left, y: (at.top + at.bottom) / 2 }));
            Ok(())
        });
        let outside = caret.get().is_some_and(|at| imm::outside_web_pages(focus, at));
        config::detail(&format!("private field: caret read {}, outside the page {outside}", caret.get().is_some()));
        outside
    }

    /// `private_field` for `ctx`, kept through a word. Only a change is
    /// logged.
    fn private_here(&self, ctx: &ITfContext) -> bool {
        let id = ctx_id(ctx);
        // Read again at each word's first key: a host may change the scope
        // without a new context.
        let word_start = self.inner.borrow().word.shown().is_empty();
        let known = self.inner.borrow().private.filter(|(seen, _)| *seen == id).map(|(_, private)| private);
        if let Some(private) = known
            && !word_start
        {
            return private;
        }
        // A busy app may not answer at a word's first key: what it said last
        // stands. Never read is taken as private, for this key only.
        let Some(private) = self.private_field(ctx) else { return known.unwrap_or(true) };
        let before = self.inner.borrow_mut().private.replace((id, private));
        if private && before != Some((id, true)) {
            config::log("guessing: off, the field asks not to be learned from");
        }
        private
    }

    /// Whether the field is for a password or a PIN and says so without
    /// turning the keyboard off: no macro expands there. An Incognito field
    /// takes ordinary text and is not one. Read again at each key that may
    /// expand one, as a host may change the scope without a new context.
    /// What was read last stands when it cannot be read; a field never read
    /// is an ordinary one, or macros would stop in an app that fails here.
    fn password_here(&self, ctx: &ITfContext, vk: usize) -> bool {
        let id = ctx_id(ctx);
        let known = self.inner.borrow().password.filter(|(seen, _)| *seen == id).map(|(_, password)| password);
        let expands = vk == VK_RETURN.0 as usize || (is_printable(vk) && letter_for(vk).is_none());
        if known.is_some() && !expands {
            return known == Some(true);
        }
        let Some(password) = self.field_has_scope(ctx, &PASSWORD_SCOPES) else { return known == Some(true) };
        self.inner.borrow_mut().password = Some((id, password));
        password
    }

    /// Whether the field asks not to be learned from: input scope
    /// IS_PRIVATE (Chromium's Incognito and Guest fields), a password or a
    /// PIN. Đoán dấu does not run there, so nothing typed there is learned.
    /// None when the app was busy or a scope it gave could not be read:
    /// asked again at the next key. An app that keeps no scope is not
    /// private.
    fn private_field(&self, ctx: &ITfContext) -> Option<bool> {
        self.field_has_scope(ctx, &PRIVATE_SCOPES)
    }

    /// Whether the field's input scope is one of `scopes`, see `private_field`.
    fn field_has_scope(&self, ctx: &ITfContext, scopes: &'static [InputScope]) -> Option<bool> {
        let private = Rc::new(Cell::new(false));
        let out = private.clone();
        let ctx2 = ctx.clone();
        // A scope given and not read at any place leaves it unknown.
        let failed = Rc::new(Cell::new(false));
        let failed_out = failed.clone();
        let body = move |ec| {
            let Ok(prop) = (unsafe { ctx2.GetAppProperty(&GUID_PROP_INPUTSCOPE) }) else { return Ok(()) };
            // Hosts put the scope on the text at the caret or on the whole
            // document (Chromium's IS_PRIVATE): both are read.
            let ranges = [edit::selection(&ctx2, ec).ok().flatten(), unsafe { ctx2.GetStart(ec) }.ok()];
            let mut found = Vec::new();
            for range in ranges.iter().flatten() {
                // Notepad fails here every time: it keeps no scope.
                let Ok(mut value) = (unsafe { prop.GetValue(ec, range) }) else { continue };
                let unknown = unsafe {
                    let v = &value.Anonymous.Anonymous;
                    if v.vt == VT_UNKNOWN { (*v.Anonymous.punkVal).clone() } else { None }
                };
                unsafe {
                    let _ = VariantClear(&mut value);
                }
                let Some(scope) = unknown.and_then(|u| u.cast::<ITfInputScope>().ok()) else { continue };
                let mut list: *mut InputScope = std::ptr::null_mut();
                let mut count = 0u32;
                if unsafe { scope.GetInputScopes(&mut list, &mut count) }.is_err() {
                    failed_out.set(true);
                    continue;
                }
                if !list.is_null() {
                    found.extend_from_slice(unsafe { std::slice::from_raw_parts(list, count as usize) });
                    unsafe { CoTaskMemFree(Some(list as *const _)) };
                }
            }
            config::detail(&format!("input scopes: {:?}", found.iter().map(|s| s.0).collect::<Vec<_>>()));
            out.set(found.iter().any(|s| scopes.contains(s)));
            Ok(())
        };
        match self.request(ctx, sync_flags(false), body) {
            // A private scope found counts even when another read failed.
            Granted::Ran if private.get() || !failed.get() => Some(private.get()),
            Granted::Ran => {
                config::detail("input scopes: could not be read");
                None
            }
            _ => {
                config::detail("input scopes: not read, the app is busy");
                None
            }
        }
    }

    fn plan(&self, ctx: &ITfContext, vk: usize) -> Plan {
        self.inner.borrow_mut().retone_plan = None;
        if let Some(plan) = self.plan_game(ctx, vk) {
            return plan;
        }
        // Only routes that can take a word end back turn these on (in place,
        // Scintilla, multiline Edit controls, Chromium compositions):
        // elsewhere Space drops no keys
        // and chat abbreviations stay as typed.
        {
            let macros = !imm::writes_abbreviation() && !self.password_here(ctx, vk);
            let word = &mut self.inner.borrow_mut().word;
            word.set_drop_tail(false);
            word.set_gives_back(false);
            word.set_macros_here(macros);
        }
        if vk != VK_BACK.0 as usize {
            let mut inner = self.inner.borrow_mut();
            inner.word.forget_broken();
            if !is_toggle_or_shift(vk) {
                inner.broken = None;
            }
        }
        let in_formula = self.formula_key(ctx, vk);
        self.inner.borrow_mut().in_formula = in_formula;
        if in_formula {
            return Plan::Pass;
        }
        // What the field does with this key is watched from here on, not
        // what it did with the last one.
        self.inner.borrow_mut().terminal.key();
        let cap = self.capital_key(ctx, vk);
        self.inner.borrow_mut().cap_now = cap;
        let plan = self
            .plan_symbol(ctx, vk)
            .or_else(|| self.plan_held(ctx, vk))
            .or_else(|| self.plan_quick(ctx, vk))
            .unwrap_or_else(|| self.plan_key(ctx, vk));
        self.inner.borrow_mut().cap_now = false;
        if cap {
            config::detail(if plan == Plan::Pass { "capital: left to the app" } else { "capital: typed" });
        }
        if !matches!(plan, Plan::TakeBack | Plan::WindowTakeBack(..) | Plan::Back | Plan::CommandBack | Plan::TerminalBack) {
            // Only a Backspace right after the Space takes the keys back:
            // any other key ends it, even one the field then ignores. One in
            // a composition may bring back the word a stray key broke.
            let mut inner = self.inner.borrow_mut();
            inner.word.expire_take_back();
            inner.terminal_back = None;
            inner.back_at = None;
            inner.window_back_at = None;
        }
        plan
    }

    /// Whether the key goes into a formula in an Excel cell, outside its
    /// quoted text: left to Excel, with what was typed before forgotten.
    fn formula_key(&self, ctx: &ITfContext, vk: usize) -> bool {
        if !config::excel() || is_toggle_or_shift(vk) {
            return false;
        }
        let Some(hwnd) = imm::focus().filter(|h| imm::is_excel_cell(*h)) else { return false };
        let presses = clickwatch::start().then(clickwatch::presses);
        let mut inner = self.inner.borrow_mut();
        let clicked = std::mem::replace(&mut inner.cell_presses, presses) != presses || presses.is_none();
        if imm::is_excel_grid(hwnd) {
            inner.cell.opened();
            return false;
        }
        let types = letter_for(vk).is_some() || is_printable(vk) || vk == VK_BACK.0 as usize;
        if clicked {
            inner.cell.clicked();
        }
        use wingosen_typing::CaretMove;
        let moves = !types || modifier_down();
        let composing = inner.composition.is_some();
        drop(inner);
        if !moves && (composing || self.has_queue(ctx)) {
            return false;
        }
        let Some((text, _)) = imm::feed_text(hwnd) else { return false };
        let mut inner = self.inner.borrow_mut();
        if moves {
            let to = match vk {
                _ if modifier_down() || key_down(VK_SHIFT.0) => CaretMove::Unknown,
                0x23 => CaretMove::End,
                0x24 => CaretMove::Home,
                0x25 => CaretMove::Left,
                0x27 => CaretMove::Right,
                _ => CaretMove::Unknown,
            };
            inner.cell.moved(&text, to);
            return false;
        }
        let takes = inner.cell.formula_takes_key(&text);
        if takes {
            config::detail("excel: formula, left as typed");
            inner.word.moved();
            inner.symbols.forget();
            inner.held_carry = None;
            inner.carry = None;
            inner.recall = None;
            inner.back_at = None;
            inner.window_back_at = None;
        }
        takes
    }

    /// A game that leaves the input method on gets no key that is composed, so
    /// W A S D would not move. It looks like an app that draws its own text
    /// until Windows shows the first letter in a box. With the pointer back,
    /// for a chat or a menu, letters are composed again. Photo and video
    /// editors take letters as shortcuts with the pointer shown.
    fn plan_game(&self, ctx: &ITfContext, vk: usize) -> Option<Plan> {
        let (known, composing) = (self.known_game(ctx), self.inner.borrow().composition.is_some());
        if !(known || composing) || self.console_on() || !takes_keys() || !is_imm_emulated(ctx) {
            return None;
        }
        if !composing {
            return Some(Plan::Pass);
        }
        let sendable = self.composed_from_keys() && !modifier_down() && !is_toggle_or_shift(vk) && vk != VK_PACKET.0 as usize;
        (sendable && (known || imm::composition_box_shown())).then_some(Plan::Game)
    }

    /// Whether letters are known to be keys here. In an editor only until a
    /// click or another window: its type tool then takes text in the same
    /// context.
    fn known_game(&self, ctx: &ITfContext) -> bool {
        let inner = self.inner.borrow();
        inner.games.contains(&ctx_id(ctx))
            && (!config::shortcut_app() || (inner.shortcuts_at.is_some() && inner.shortcuts_at == shortcut_place()))
    }

    /// Whether the open composition holds only letters and digits, which can
    /// be sent again as keys.
    fn composed_from_keys(&self) -> bool {
        let inner = self.inner.borrow();
        inner.composition.is_some()
            && inner.comp_keys.as_ref().is_some_and(|k| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric()))
    }

    /// Whether the key let go was a shortcut of a photo or video editor:
    /// there may be no next key to find that out at, as there is in a game.
    /// Let go before the box shows, it is looked at again a moment later.
    fn shortcut_let_go(&self, ctx: &ITfContext, vk: usize) -> bool {
        if letter_for(vk).is_none() || !self.may_be_shortcut(ctx) {
            return false;
        }
        let shown = imm::composition_box_shown();
        if !shown {
            look_again(self.to_object(), ctx);
        }
        shown
    }

    /// Whether the open composition may be shortcuts of an editor, if Windows
    /// shows it in a box of its own.
    fn may_be_shortcut(&self, ctx: &ITfContext) -> bool {
        config::shortcut_app()
            && self.composed_from_keys()
            && !modifier_down()
            && !self.console_on()
            && takes_keys()
            && is_imm_emulated(ctx)
    }

    /// Sends the letters composed so far as keys, then the key pressed now,
    /// if any.
    fn type_in_game(&self, ctx: &ITfContext, last: Option<(WPARAM, LPARAM)>) -> bool {
        let window = imm::focus();
        self.inner.borrow_mut().shortcuts_at = shortcut_place();
        if self.inner.borrow_mut().games.insert(ctx_id(ctx)) {
            config::log("a game: letters go to it as keys");
        }
        let keys = self.inner.borrow().comp_keys.clone().unwrap_or_default();
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let ended = self.edit(ctx, true, move |ec| {
            let comp = this.inner.borrow().composition.clone();
            if let Some(comp) = comp {
                set_composition_text(&ctx2, ec, &comp, "")?;
            }
            this.finish_composition(ec);
            Ok(())
        });
        // Ending the composition may let another window take the focus.
        ended && window.is_some() && imm::focus() == window && imm::send_game_keys(&keys, last, config::shortcut_app())
    }

    /// Follows the key for auto capitals; true when it is a letter to type
    /// as a capital here. Only where the letter goes through a route that
    /// writes it (an open or new composition, an in-place edit): keys sent
    /// as keys, IMM32 windows, consoles and remembered words keep the letter
    /// the app types.
    fn capital_key(&self, ctx: &ITfContext, vk: usize) -> bool {
        let options = self.inner.borrow().capital_options;
        if !options.any() || is_toggle_or_shift(vk) {
            return false;
        }
        let presses = clickwatch::start().then(clickwatch::presses);
        {
            let mut inner = self.inner.borrow_mut();
            if presses.is_none() || inner.capital_presses != presses {
                inner.capital.forget();
            }
            inner.capital_presses = presses;
        }
        let key = if modifier_down() {
            CapitalKey::Other
        } else if vk == VK_RETURN.0 as usize {
            CapitalKey::Enter
        } else if let Some(c) = letter_for(vk).or_else(|| is_printable(vk).then(|| typed_char(vk)).flatten()) {
            if matches!(c, '.' | '!' | '?') && self.inner.borrow_mut().word.takes_into_word(c) {
                CapitalKey::Composing
            } else {
                CapitalKey::Typed(c)
            }
        } else {
            CapitalKey::Other
        };
        let Some(sure) = self.inner.borrow_mut().capital.key(key, options) else { return false };
        {
            let inner = self.inner.borrow();
            if inner.as_keys
                || inner.console
                || inner.slash.raw()
                || inner.carry.is_some()
                || inner.recall.is_some()
                || (!sure && inner.composition.is_some())
            {
                return false;
            }
        }
        // A code editor's terminal runs commands, which are lowercase.
        // Through an app's window only where the letter can be written: a
        // plain Edit control (`plan_imm`), after . ! ? (its start of line is
        // not read).
        if self.console_on()
            || self.web_terminal_here()
            || read_only(ctx)
            || (self.wants_window(ctx) && !(sure && imm_edit_rewrites()))
        {
            return false;
        }
        // Not in addresses, numbers or passwords.
        if self.field_has_scope(ctx, &NO_RETYPE_SCOPES) == Some(true) || self.field_has_scope(ctx, &PRIVATE_SCOPES) == Some(true) {
            return false;
        }
        if sure {
            return true;
        }
        // The start of the text or of a line: only a field that shows its
        // text can tell; an empty read elsewhere means nothing.
        if !self.inner.borrow().verified.contains(&ctx_id(ctx)) || self.has_queue(ctx) || !self.sync_now(ctx) {
            return false;
        }
        let start = Rc::new(Cell::new(false));
        let start2 = start.clone();
        let ctx2 = ctx.clone();
        self.edit(ctx, false, move |ec| {
            if edit::selection_count(&ctx2, ec)? != 1 {
                return Ok(());
            }
            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
            if !edit::is_empty(&sel, ec)? {
                return Ok(());
            }
            // Not a letter typed before a word: it would join it.
            if edit::char_after(&sel, ec)?.is_some_and(|c| !c.is_whitespace()) {
                return Ok(());
            }
            let before = edit::text_before(&sel, ec, LINE_READ)?;
            // Only blanks as far as read: the line may start further back.
            let all_blank = before.trim_matches([' ', '\t']).is_empty();
            let short = before.encode_utf16().count() < LINE_READ;
            start2.set(wingosen_typing::start_of_line(&before) && (short || !all_blank));
            Ok(())
        });
        start.get()
    }

    /// The key as macro keys with symbols or digits see it.
    fn run_key(&self, vk: usize) -> RunKey {
        if modifier_down() {
            return RunKey::Other;
        }
        if vk == VK_RETURN.0 as usize {
            return RunKey::Enter;
        }
        if vk == VK_TAB.0 as usize {
            return RunKey::Break;
        }
        if vk == VK_BACK.0 as usize {
            return RunKey::Back;
        }
        if vk == 0x20 {
            // Shift+Space may be an editor command.
            return if key_down(VK_SHIFT.0) { RunKey::Other } else { RunKey::Space };
        }
        let typed = match letter_for(vk) {
            // A letter auto capitals types as a capital shows as one.
            Some(c) if self.inner.borrow().cap_now => Some(c.to_ascii_uppercase()),
            Some(c) => Some(c),
            None if is_printable(vk) => typed_char(vk),
            None => None,
        };
        typed.map_or(RunKey::Other, RunKey::Typed)
    }

    /// Space or Enter after a macro key with symbols or digits (`>=` for ≥,
    /// `h2o`), or punctuation after one that ends in a letter or digit, typed
    /// from a word start and shown just before the caret: as on Linux, the
    /// key is replaced with its text. Symbols before the key
    /// stay (`(>=` gives `(≥`). Every key goes through here, so the keys are
    /// followed whatever plans them. Only where the field can be read and
    /// written outside a composition: in place, and in plain Edit controls.
    /// While typing English the same for the macros for it, also of letters
    /// alone, which no engine expands then.
    fn plan_symbol(&self, ctx: &ITfContext, vk: usize) -> Option<Plan> {
        if is_toggle_or_shift(vk) {
            return None;
        }
        let english = self.inner.borrow().english;
        let on = if english { wingosen_typing::english_macros_on() } else { wingosen_typing::symbol_keys_on() };
        let mut key = self.run_key(vk);
        // It still ends a key before it (`(h2o)`).
        let mut stepped = None;
        // An editor that paired a bracket or quote steps over its closing
        // one: the key types nothing, and the run must not count it, or Space
        // would delete the editor's character.
        if let RunKey::Typed(c) = key
            && wingosen_typing::may_step_over(c)
            && on
        {
            match self.closer_after_caret(ctx, c) {
                Some(false) => {}
                there => {
                    key = RunKey::Other;
                    stepped = there.map(|_| c);
                }
            }
        }
        let punctuation = match key {
            RunKey::Typed(c) => Some(c),
            _ => stepped,
        };
        let presses = clickwatch::start().then(clickwatch::presses);
        let unknown = {
            let mut inner = self.inner.borrow_mut();
            inner.symbol_edit = None;
            // Clicks cannot be seen: one may have moved the caret into
            // another word at any key.
            if presses.is_none() {
                inner.symbols.forget();
                return None;
            }
            // A click may have moved the caret.
            if std::mem::replace(&mut inner.symbol_presses, presses) != presses {
                inner.symbols.forget();
            }
            matches!(key, RunKey::Typed(_)) && inner.symbols.begins_unknown()
        };
        let composes = !is_imm_emulated(ctx) && self.uses_composition(ctx);
        // Read before the key goes to the field.
        let starts = unknown && on && !english && self.caret_at_word_start(ctx);
        let run = {
            let mut inner = self.inner.borrow_mut();
            let inner = &mut *inner;
            let ended = match punctuation {
                // Not a mark the input method takes into the word (VIQR), nor
                // a bracket it may take there: the word kept can be a key late.
                Some(c) if english || !wingosen_typing::composes_inside_words_only(c) && !inner.word.composes_with(c) => {
                    inner.symbols.ended_by(c)
                }
                _ => None,
            };
            inner.symbols.set_composes(composes);
            let run = inner.symbols.key(key, wingosen_typing::raw_after_slash_on());
            inner.symbol_at = now_ms();
            if unknown {
                inner.symbols.set_starts_word(starts);
            }
            ended.or(run)?
        };
        let end = match key {
            RunKey::Typed(c) => Some(c),
            RunKey::Space => Some(' '),
            _ => None,
        };
        if !on {
            return None;
        }
        // Looked up before the field is read: most words are no macro.
        let found = if english { Some(wingosen_typing::english_macro(&run)?) } else { None };
        if english {
            // As `plan_key` does before a key typed in Vietnamese.
            self.compose_in_chromium(ctx);
        }
        {
            let inner = self.inner.borrow();
            if inner.console && !self.console_on() {
                return None;
            }
        }
        // `plan` read the password scope for this key. Incognito fields
        // take ordinary text: macros expand there as after a word.
        if self.inner.borrow().password == Some((ctx_id(ctx), true)) {
            return None;
        }
        if self.console_on() {
            return self.plan_console_symbol(ctx, key, &run);
        }
        // While typing English they leave Incognito alone, and a field that
        // does not answer.
        let private = english && self.private_field(ctx) != Some(false);
        if read_only(ctx) || private || imm::writes_abbreviation() {
            return None;
        }
        // In English no letter tried the field before: Word is known by name.
        let composed = !is_imm_emulated(ctx) && (self.uses_composition(ctx) || (english && self.symbols_as_in_word(ctx)));
        // In place, a composition is not open; a composition route ends the
        // one holding the run's last letters (`h` of `g.h`). Word may copy
        // while its text is rewritten, and only the composition route keeps
        // the clipboard: not in place, nor with one found too big to keep. A web terminal reads keys, which stay as typed.
        if (!composed && self.inner.borrow().composition.is_some())
            || (composed && self.web_terminal_here())
            || ((config::word_app() || self.symbols_as_in_word(ctx))
                && !(composed && self.symbols_as_in_word(ctx) && crate::convert_key::clipboard_keepable()))
            || config::excel()
        {
            return None;
        }
        // An address stays as typed, as on Linux, and so does a number: the
        // field may drop the text after the key is gone.
        if self.url_field(ctx) || self.field_has_scope(ctx, &NUMBER_SCOPES) == Some(true) {
            return None;
        }
        let next = if let RunKey::Typed(c) = key { Some(c) } else { None };
        let (lead, text, mut forms, goes_on) = match found {
            Some((lead, text)) => {
                let goes_on = next.is_some_and(|c| {
                    wingosen_typing::symbol_candidates(&run).any(|k| wingosen_typing::english_key_starts(&format!("{k}{c}")))
                });
                // English shows the keys as typed.
                (lead, text, vec![run.clone()], goes_on)
            }
            None => {
                let found = wingosen_typing::symbol_match(&run, |k| wingosen_typing::paste_text(k).or_else(|| wingosen_typing::symbol_text(k)))?;
                let goes_on = next.is_some_and(|c| found.may_go_on(c));
                (found.lead, found.text, found.forms, goes_on)
            }
        };
        // A longer key may still be coming (`h2o.vn`). Not with a bracket
        // stepped over, which the run does not take.
        if goes_on {
            return None;
        }
        let as_keys = self.inner.borrow().as_keys && !composed;
        // Enter goes to the app at once there, as after a word.
        if as_keys && end.is_none() && !wingosen_typing::pasted(&text) {
            return None;
        }
        // The field shows the letters as Vietnamese typing made them (`â1`
        // for `aa1`); the symbols before the key stay as typed.
        // Begun inside a word, only the plain keys tell the run from it.
        let starts_word = self.inner.borrow().symbols.starts_word();
        forms.retain(|f| f.starts_with(&run[..lead]) && (starts_word || *f == run));
        if composed || english {
            forms.extend(forms.iter().filter_map(|f| wingosen_typing::with_capital(f)).collect::<Vec<_>>());
        }
        let as_typed = forms.contains(&run);
        let mut unseen = false;
        let (plan, shown) = if is_imm_emulated(ctx) {
            if !self.wants_window(ctx) {
                return None;
            }
            let hwnd = imm::focus()?;
            let feed = self.window_feed(hwnd)?;
            if !self.window_takes_symbol(hwnd, &feed) {
                return None;
            }
            let before = feed.before();
            let shown = forms.into_iter().find(|f| wingosen_typing::at_word_start(&before, f))?;
            (Plan::WindowSymbol(hwnd.0 as usize), shown)
        } else {
            if self.has_queue(ctx) || (!composed && !as_keys && !self.sync_now(ctx)) {
                return None;
            }
            let found = Rc::new(Cell::new(None));
            let found2 = found.clone();
            let ctx2 = ctx.clone();
            self.edit(ctx, false, move |ec| {
                if as_keys {
                    let units = forms.iter().map(|f| f.encode_utf16().count()).max().unwrap_or(0) + 1;
                    if let Some(sel) = edit::selection(&ctx2, ec)?
                        && edit::is_empty(&sel, ec)?
                    {
                        let before = edit::text_before(&sel, ec, units)?;
                        found2.set(wingosen_typing::shown_late(&before, &forms).map(str::to_owned));
                    }
                    return Ok(());
                }
                for form in forms {
                    if symbol_at_caret(&ctx2, ec, &form)?.is_some() {
                        found2.set(Some(form));
                        break;
                    }
                }
                Ok(())
            });
            let shown = found.take().or_else(|| {
                unseen = as_typed && (composed || english) && !self.symbols_as_in_word(ctx) && self.symbol_shown_nowhere(ctx, &run);
                unseen.then(|| run.clone())
            });
            let Some(shown) = shown else {
                config::detail("symbol macro: the key is not before the caret at a word start");
                return None;
            };
            (if composed { Plan::ComposedSymbol } else { Plan::Symbol }, shown)
        };
        let edit = SymbolEdit { ctx: ctx_id(ctx), key: shown[lead..].to_string(), run: shown, text, end, unseen };
        self.inner.borrow_mut().symbol_edit = Some(edit);
        Some(plan)
    }

    /// Excel writes composed text into the cell late, so a macro key with
    /// digits or symbols cannot be deleted there once typed: it is kept whole
    /// in the composition from its first digit or symbol, and its text takes
    /// its place there.
    fn plan_held(&self, ctx: &ITfContext, vk: usize) -> Option<Plan> {
        if !config::excel() || is_toggle_or_shift(vk) {
            return None;
        }
        let key = self.run_key(vk);
        let open = {
            let mut inner = self.inner.borrow_mut();
            if inner.held_carry.is_some() {
                // A click may have picked another cell.
                let clicked = clickwatch::take();
                let fresh = inner.held_carry.as_ref().is_some_and(|(_, at)| at.elapsed().as_millis() <= 1500);
                if clicked || !fresh || inner.composition.is_some() {
                    inner.held_carry = None;
                }
            }
            inner.held.is_some() || inner.held_carry.is_some()
        };
        if open {
            let held = match key {
                RunKey::Typed(c) => {
                    let mut inner = self.inner.borrow_mut();
                    let inner = &mut *inner;
                    let held = inner.held.as_mut().or(inner.held_carry.as_mut().map(|(h, _)| h))?;
                    if held.takes(c) { Held::Add(c) } else { Held::End(c) }
                }
                RunKey::Space => Held::End(' '),
                RunKey::Back => Held::Back,
                RunKey::Enter => Held::Line,
                // The composition ends as it stands, and the key goes on.
                RunKey::Break | RunKey::Other => {
                    let mut inner = self.inner.borrow_mut();
                    inner.held_carry = None;
                    return inner.held.is_some().then_some(Plan::Hold(Held::Leave));
                }
            };
            return Some(Plan::Hold(held));
        }
        let RunKey::Typed(c) = key else { return None };
        if c.is_alphabetic() || !wingosen_typing::symbol_keys_on() {
            return None;
        }
        let begun = self.held_begun()?;
        if !wingosen_typing::symbol_key_starts(&format!("{begun}{c}"))
            || !is_imm_emulated(ctx)
            // A cell not typed in yet is not known to need a composition.
            || !(self.uses_composition(ctx) || self.inner.borrow().mode == EditMode::Auto)
            || read_only(ctx)
            || self.private_here(ctx)
            || imm::writes_abbreviation()
        {
            return None;
        }
        let hwnd = imm::focus().filter(|h| imm::is_excel_cell(*h))?;
        let cell = if imm::is_excel_grid(hwnd) { None } else { imm::feed_text(hwnd) };
        let cell = cell.map_or(String::new(), |(text, _)| text);
        (!wingosen_typing::formula(&cell, c)).then_some(Plan::Hold(Held::Add(c)))
    }

    /// Whether letters in an Excel cell are composed: its feed tells the
    /// caret only while a composition is open, so words cannot be edited
    /// through the window there.
    fn composes_cell(&self, ctx: &ITfContext) -> bool {
        let composes = config::excel()
            && self.inner.borrow().mode != EditMode::InPlace
            && is_imm_emulated(ctx)
            && imm::focus().is_some_and(imm::is_excel_cell);
        if composes && !self.uses_composition(ctx) {
            self.refuse_in_place(ctx);
        }
        composes
    }

    /// The letters typed so far of a word that a digit or symbol may make a
    /// macro key: composed now, or just moved by Excel into its editor, or
    /// none where a word would start.
    fn held_begun(&self) -> Option<String> {
        let mut inner = self.inner.borrow_mut();
        // A click may have picked another cell, or moved the caret.
        if inner.composition.is_none() && inner.carry.is_some() && clickwatch::take() {
            inner.carry = None;
        }
        if inner.composition.is_some() {
            return inner.comp_keys.clone().filter(|k| !k.is_empty() && inner.prefix.is_empty());
        }
        if let Some((keys, _, at)) = &inner.carry {
            return (at.elapsed().as_millis() <= 1500).then(|| keys.clone());
        }
        inner.symbols.only_key_after_symbols().then(String::new)
    }

    /// Writes what the key makes of the text kept in the composition.
    fn hold_key(&self, ctx: &ITfContext, key: Held) -> bool {
        if !self.uses_composition(ctx) {
            self.refuse_in_place(ctx);
        }
        let begun = self.held_begun().unwrap_or_default();
        let (mut held, adopt) = {
            let mut inner = self.inner.borrow_mut();
            let carried = inner.held_carry.take();
            let letters = inner.carry.take();
            match (inner.held.take(), carried) {
                (Some(held), _) => (held, false),
                (None, Some((held, _))) => (held, true),
                (None, None) => (HeldKey::from_keys(&begun), letters.is_some() && inner.composition.is_none()),
            }
        };
        let end = match key {
            Held::End(c) => Some(c),
            _ => None,
        };
        let ends = matches!(key, Held::End(_) | Held::Line | Held::Leave);
        let before = if ends { imm::focus().and_then(imm::feed_text).and_then(|(_, before)| before) } else { None };
        let expanded = (ends && key != Held::Leave)
            .then(|| held.text(end))
            .flatten()
            .filter(|_| before.as_deref().is_some_and(wingosen_typing::key_may_follow));
        let replaced = expanded.is_some();
        let text = match (key, expanded) {
            (_, Some(text)) => text.chars().chain(end).collect(),
            (Held::Add(c), _) => {
                held.push(c);
                held.shown()
            }
            (Held::Back, _) => {
                held.back();
                held.shown()
            }
            (Held::End(_) | Held::Line | Held::Leave, _) => {
                let joined = before.is_none_or(|b| b.chars().next_back().is_some_and(wingosen_typing::joins_word));
                if key == Held::Leave { held.left(joined) } else { held.ended(end, joined) }
            }
        };
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let done = Rc::new(Cell::new(false));
        let done2 = done.clone();
        self.edit(ctx, true, move |ec| {
            let open = this.inner.borrow().composition.clone();
            let comp = match open {
                Some(comp) => comp,
                None => {
                    let cc: ITfContextComposition = ctx2.cast()?;
                    let sink: ITfCompositionSink = this.to_interface();
                    let taken = if adopt { take_over_composition(&cc, ec, &sink) } else { None };
                    let comp = match taken {
                        Some(comp) => comp,
                        None if adopt => return Ok(()),
                        None => {
                            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
                            unsafe { cc.StartComposition(ec, &sel, &sink)? }
                        }
                    };
                    let mut inner = this.inner.borrow_mut();
                    inner.composition = Some(comp.clone());
                    inner.comp_started = (!adopt).then(std::time::Instant::now);
                    comp
                }
            };
            let range = write_composition_text(&ctx2, ec, &comp, &text)?;
            // Written: a caret that fails to move does not undo that.
            done2.set(true);
            let _ = unsafe { range.Collapse(ec, TF_ANCHOR_END) }.and_then(|()| edit::set_caret(&ctx2, ec, &range));
            if text.is_empty() || ends {
                this.finish_composition(ec);
                this.inner.borrow_mut().after_commit = true;
                return Ok(());
            }
            let mut inner = this.inner.borrow_mut();
            let inner = &mut *inner;
            inner.word.reset_word();
            inner.prefix.clear();
            inner.comp_keys = None;
            match held.letters().map(str::to_owned) {
                // Backspace left a word like any other.
                Some(keys) => {
                    type_keys(inner, &keys);
                    inner.comp_keys = Some(keys);
                }
                None => inner.held = Some(held),
            }
            Ok(())
        });
        let done = done.get();
        if !done {
            // Refused, the text shown stays: a word begun later must not be
            // written over it.
            self.end_any_composition(Some(ctx));
        }
        config::detail(&format!("symbol macro: kept in the composition, {}", if replaced { "replaced" } else { "as typed" }));
        {
            let mut inner = self.inner.borrow_mut();
            inner.recall = None;
            inner.seed_next = None;
            if end.is_some() {
                inner.quick.forget();
                inner.set_lock_boundary(false);
            }
        }
        if done && replaced {
            self.symbol_written(end);
        }
        done
    }

    /// A key ended in a console. Its text cannot be read, so only a run typed
    /// whole behind a Space or Enter counts, as the keys tell it, and only
    /// Space ends it: Enter runs the line as typed. Not where keys are sent
    /// (AutoCAD): Space runs a command there.
    fn plan_console_symbol(&self, ctx: &ITfContext, key: RunKey, run: &str) -> Option<Plan> {
        if key != RunKey::Space || self.private_here(ctx) || self.inner.borrow().sent_keys {
            return None;
        }
        let wingosen_typing::SymbolMatch { lead, text, mut forms, .. } =
            wingosen_typing::symbol_match(run, wingosen_typing::symbol_text)?;
        forms.retain(|f| f.starts_with(&run[..lead]));
        let mut inner = self.inner.borrow_mut();
        // A click or the wheel may have moved the caret since.
        if inner.console_clicks != console_clicks() {
            return None;
        }
        let shown = forms.into_iter().find(|f| inner.tail.ends_with_word(f))?;
        let edit = SymbolEdit { ctx: ctx_id(ctx), key: shown[lead..].to_string(), run: shown, text, end: Some(' '), unseen: false };
        inner.symbol_edit = Some(edit);
        Some(Plan::ConsoleSymbol)
    }

    fn symbol_console(&self, ctx: &ITfContext) -> bool {
        let edit = self.inner.borrow_mut().symbol_edit.take().filter(|e| e.ctx == ctx_id(ctx));
        let Some(edit) = edit else { return false };
        let to = edit.written();
        // A click since the key was claimed may have moved the caret.
        if self.inner.borrow().console_clicks != console_clicks() {
            return false;
        }
        let text = console_rewrite(&edit.key, &to, self.console_erase_for(&edit.key, &to));
        let done = self.commit_text(ctx, &text);
        if done {
            let mut inner = self.inner.borrow_mut();
            inner.tail_at = now_ms();
            inner.tail.replace_end(&edit.key, &to);
            drop(inner);
            self.symbol_written(edit.end);
        }
        done
    }

    /// Whether the field keeps no text (`keeps_no_text`) and got `run` just as
    /// typed. Any doubt leaves the key there: erasing one character too many
    /// would take the user's text.
    fn symbol_shown_nowhere(&self, ctx: &ITfContext, run: &str) -> bool {
        let (composition, as_typed) = {
            let inner = self.inner.borrow();
            let composed = inner.composition.is_some().then(|| inner.word.shown());
            (inner.composition.clone(), inner.symbols.as_typed(run, composed))
        };
        let before = Rc::new(RefCell::new(None));
        let out = before.clone();
        let ctx2 = ctx.clone();
        self.edit(ctx, false, move |ec| {
            // The first Backspace would take a selection, the others text before it.
            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
            if edit::selection_count(&ctx2, ec)? != 1 || !edit::is_empty(&sel, ec)? {
                return Ok(());
            }
            let at = match &composition {
                Some(comp) => {
                    let range = unsafe { comp.GetRange()? };
                    if !unsafe { sel.IsEqualStart(ec, &range, TF_ANCHOR_END)? }.as_bool() {
                        return Ok(());
                    }
                    range
                }
                None => sel,
            };
            *out.borrow_mut() = Some(edit::text_before(&at, ec, 2)?);
            Ok(())
        });
        let keeps_none = before.take().is_some_and(|before| wingosen_typing::keeps_no_text(&before));
        config::detail(&format!("symbol macro: field keeps no text {keeps_none}, got the key as typed {as_typed}"));
        keeps_none && as_typed
    }

    /// Whether nothing or a space is just before the caret, or before the
    /// selection that the key replaces; false where the field cannot be read now.
    fn caret_at_word_start(&self, ctx: &ITfContext) -> bool {
        {
            let inner = self.inner.borrow();
            if inner.as_keys || inner.console || inner.composition.is_some() {
                return false;
            }
        }
        if is_imm_emulated(ctx) {
            return self.wants_window(ctx)
                && imm::focus().and_then(|hwnd| Some((hwnd, self.window_feed(hwnd)?))).is_some_and(|(hwnd, feed)| {
                    (feed.is_edit_control() || self.window_takes_symbol(hwnd, &feed))
                        && feed.before().chars().next_back().is_none_or(wingosen_typing::breaks_word)
                });
        }
        let start = Rc::new(Cell::new(false));
        let start2 = start.clone();
        let ctx2 = ctx.clone();
        self.edit(ctx, false, move |ec| {
            if edit::selection_count(&ctx2, ec)? == 1
                && let Some(sel) = edit::selection(&ctx2, ec)?
            {
                start2.set(edit::text_before(&sel, ec, 1)?.chars().next_back().is_none_or(wingosen_typing::breaks_word));
            }
            Ok(())
        });
        start.get()
    }

    /// Whether `c` is just after the caret, which an editor may step over;
    /// false over a selection, which the key replaces; None when the field
    /// cannot be read now.
    fn closer_after_caret(&self, ctx: &ITfContext, c: char) -> Option<bool> {
        // Plain Edit controls pair nothing and Scintilla gets the key as
        // typed (`window_symbol`), to step over or not.
        if is_imm_emulated(ctx) {
            return Some(false);
        }
        if self.has_queue(ctx) {
            return None;
        }
        let after = Rc::new(Cell::new(None));
        let after2 = after.clone();
        let ctx2 = ctx.clone();
        self.edit(ctx, false, move |ec| {
            if let Some(sel) = edit::selection(&ctx2, ec)? {
                after2.set(Some(edit::is_empty(&sel, ec)? && edit::char_after(&sel, ec)? == Some(c)));
            }
            Ok(())
        });
        after.get()
    }

    /// Writes a planned symbol macro; false leaves the Space to the app.
    fn symbol_write(&self, ctx: &ITfContext) -> bool {
        let Some(edit) = self.inner.borrow_mut().symbol_edit.take() else { return false };
        // Planned for another field, before a focus change.
        if edit.ctx != ctx_id(ctx) {
            return false;
        }
        if self.inner.borrow().as_keys {
            return self.symbol_as_keys(&edit);
        }
        let done = Rc::new(Cell::new(false));
        let done2 = done.clone();
        let refused = Rc::new(Cell::new(false));
        let refused2 = refused.clone();
        let ctx2 = ctx.clone();
        let units = edit.key.encode_utf16().count();
        let to = edit.written();
        let run = edit.run.clone();
        let end = edit.end;
        self.edit(ctx, true, move |ec| {
            let Some(sel) = symbol_at_caret(&ctx2, ec, &run)? else { return Ok(()) };
            let r = edit::write_before(ec, &sel, units, &to, 0)?;
            // Written: the Space is in the text, and the key must not reach
            // the app as well, unless the app left the text as it was.
            if let Some(r) = r {
                let _ = edit::set_caret(&ctx2, ec, &r);
            }
            let read = to.encode_utf16().count().max(run.encode_utf16().count());
            let back = edit::selection(&ctx2, ec).ok().flatten().and_then(|sel| edit::text_before(&sel, ec, read).ok());
            if back.as_ref().is_some_and(|b| !b.ends_with(to.as_str()) && b.ends_with(run.as_str())) {
                config::log("symbol macro: edit left the text as it was");
                refused2.set(true);
                return Ok(());
            }
            done2.set(true);
            Ok(())
        });
        if done.get() {
            self.symbol_written(end);
        } else if refused.get() && self.inner.borrow().english {
            // Vietnamese letters would have told before (`type_in_place`):
            // composed over instead.
            self.refuse_in_place(ctx);
            if self.uses_composition(ctx) {
                self.inner.borrow_mut().symbol_edit = Some(edit);
            }
        }
        done.get()
    }

    /// `symbol_write` for `as_keys`: sent straight to the window, as
    /// `type_as_keys` does.
    fn symbol_as_keys(&self, edit: &SymbolEdit) -> bool {
        let (Some(hwnd), Some(_)) = (imm::focus(), edit.end) else { return false };
        let to = edit.written();
        imm::send_backspaces(hwnd, edit.key.encode_utf16().count());
        imm::send_chars(hwnd, &to);
        config::detail("as keys: symbol macro sent");
        self.symbol_written(edit.end);
        self.inner.borrow_mut().own_line.reset();
        // The app may report the text between those keys too.
        let mut inner = self.inner.borrow_mut();
        let word = |shown: &str| trailing_word(shown).unwrap_or("").to_owned();
        let ends = |s: &str| s.char_indices().map(|(i, c)| i + c.len_utf8()).collect::<Vec<_>>();
        for i in ends(&edit.key).into_iter().rev() {
            own_set(&mut inner, word(&edit.key[..i]));
        }
        for i in ends(&to) {
            own_set(&mut inner, word(&to[..i]));
        }
        inner.own_sent = Some(std::time::Instant::now());
        true
    }

    /// Pastes the macro a key ends, or readies what writing it needs: the
    /// plan left to carry out, or whether the key is eaten already.
    fn settle_symbol(
        &self,
        ctx: &ITfContext,
        plan: Plan,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> std::result::Result<(Plan, Option<crate::convert_key::Kept>), bool> {
        let plan = if plan == Plan::Paste {
            match self.paste_macro(ctx, wparam.0, lparam) {
                None => return Err(true),
                // Claimed and handed back, an IMM32 app drops the key.
                Some(Plan::Pass) if is_imm_emulated(ctx) => {
                    return Err(imm::focus().is_some_and(|h| repost::key(h, wparam, lparam)));
                }
                Some(instead) => instead,
            }
        } else {
            plan
        };
        if plan != Plan::ComposedSymbol || !self.symbols_as_in_word(ctx) {
            return Ok((plan, None));
        }
        crate::convert_key::settle_kept();
        match (!crate::convert_key::running()).then(crate::convert_key::keep_clipboard_typing) {
            Some(Ok(kept)) => Ok((plan, Some(kept))),
            // The key then ends the word as it would with no macro.
            _ => {
                config::log("symbol macro: clipboard cannot be kept, key as usual");
                self.inner.borrow_mut().symbol_edit = None;
                Ok((self.plan_without_symbol(ctx, wparam.0), None))
            }
        }
    }

    /// Writes the planned text of a macro key; false leaves the key to the app.
    fn write_symbol(
        &self,
        ctx: &ITfContext,
        plan: Plan,
        kept: Option<crate::convert_key::Kept>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> bool {
        match plan {
            Plan::Symbol | Plan::ComposedSymbol => {
                // The window the key was typed in: the edit may move focus.
                let target = imm::focus();
                let goes_on = self.symbol_key_goes_on();
                let done = if plan == Plan::Symbol { self.symbol_write(ctx) } else { self.symbol_compose(ctx, kept) };
                // The field showed only now that it takes no edit in place.
                let done = done || (plan == Plan::Symbol && self.inner.borrow().symbol_edit.is_some() && self.symbol_compose(ctx, None));
                if goes_on {
                    is_imm_emulated(ctx)
                        && self.replaced_key(ctx, wparam.0).is_none()
                        && target.is_some_and(|h| repost::key(h, wparam, lparam))
                } else {
                    done
                }
            }
            Plan::WindowSymbol(hwnd) => {
                // Not written: the key goes on, sent again, as an IMM32
                // app drops a key claimed and handed back, unless it is
                // one typed in its place below. Enter goes on either way.
                // Only to the window that claimed it, taken before the
                // edit, which may move focus.
                let target = imm::focus().filter(|h| h.0 as usize == hwnd);
                let goes_on = self.symbol_key_goes_on();
                let done = self.window_symbol(hwnd);
                (done && !goes_on)
                    || (is_imm_emulated(ctx) && self.replaced_key(ctx, wparam.0).is_none() && target.is_some_and(|h| repost::key(h, wparam, lparam)))
            }
            _ => false,
        }
    }

    /// `symbol_write` on a composition route: the open composition ends as
    /// shown, then the key is composed over and its text committed. False
    /// leaves the Space to the app.
    ///
    /// `kept` is the clipboard kept around it where `rewrites_committed`.
    fn symbol_compose(&self, ctx: &ITfContext, kept: Option<crate::convert_key::Kept>) -> bool {
        let edit = self.inner.borrow_mut().symbol_edit.take().filter(|e| e.ctx == ctx_id(ctx));
        let Some(edit) = edit else {
            if kept.is_some() {
                crate::convert_key::drop_kept();
            }
            return false;
        };
        let this = self.to_object();
        let done = Rc::new(Cell::new(false));
        let done2 = done.clone();
        // The app may have copied even for an edit it refused.
        let tried = Rc::new(Cell::new(false));
        let tried2 = tried.clone();
        let ctx2 = ctx.clone();
        let to = edit.written();
        let end = edit.end;
        // Word keeps the style of the letters only in an edit of the text
        // itself, the clipboard kept around it (as in `take_back_in_composition`).
        let styled = kept.is_some();
        // The composition ends in an edit of its own: VS Code composes over the
        // text it had before one that ends in the same edit. Word refuses a
        // second edit for one key.
        if !styled && self.inner.borrow().composition.is_some() {
            let this = this.clone();
            self.edit(ctx, true, move |ec| {
                this.finish_composition(ec);
                Ok(())
            });
        }
        self.edit(ctx, true, move |ec| {
            if styled {
                this.finish_composition(ec);
            } else if this.inner.borrow().composition.is_some() {
                config::log("symbol macro: the composition did not end, left to the app");
                return Ok(());
            }
            if symbol_at_caret(&ctx2, ec, &edit.run)?.is_none() {
                config::detail("symbol macro: the key is not before the caret at a word start");
                return Ok(());
            }
            let sink: ITfCompositionSink = this.to_interface();
            let written = if styled {
                tried2.set(true);
                crate::in_place::rewrite_before(&ctx2, ec, &edit.key, &to)
            } else {
                rewrite_before_caret(&ctx2, ec, &sink, &edit.key, &to)
            };
            match written {
                Ok(Some(true)) => done2.set(true),
                Ok(Some(false)) => {
                    // The key still there: the app took nothing, and the
                    // Space goes on to it. Unread, it is taken as written.
                    let kept = symbol_at_caret(&ctx2, ec, &edit.run).ok().flatten().is_some();
                    if kept {
                        config::log("symbol macro: composition left the text as it was");
                    } else {
                        config::log("symbol macro: composed, not read back");
                        done2.set(true);
                    }
                }
                written => config::log(&format!("symbol macro: not composed: {written:?}")),
            }
            Ok(())
        });
        if let Some(kept) = kept {
            if tried.get() { crate::convert_key::after_typing_edit(kept) } else { crate::convert_key::drop_kept() }
        }
        if done.get() {
            self.symbol_written(end);
        }
        done.get()
    }

    /// Whether a macro key can be replaced through the window. An Edit control
    /// must be Unicode and scroll: a code page may not hold the text, and one
    /// that cannot grow may refuse it. Scintilla (Notepad++) takes them where
    /// whole words are written.
    fn window_takes_symbol(&self, hwnd: HWND, feed: &imm::Feed) -> bool {
        if feed.is_edit_control() {
            return !feed.has_selection() && imm::edit_takes_back(hwnd);
        }
        let inner = self.inner.borrow();
        imm_end_safe(&inner, feed, hwnd) || drawn_macro_safe(&inner, feed, hwnd)
    }

    /// `symbol_write` through the app's window: false leaves the key to it.
    fn window_symbol(&self, planned: usize) -> bool {
        let Some(edit) = self.inner.borrow_mut().symbol_edit.take() else { return false };
        // Checked again: the focus may have moved since the plan.
        let Some(hwnd) = imm::focus().filter(|h| h.0 as usize == planned) else { return false };
        let Some(feed) = self.window_feed(hwnd) else { return false };
        if !self.window_takes_symbol(hwnd, &feed) || !wingosen_typing::at_word_start(&feed.before(), &edit.run) {
            return false;
        }
        if draws_own_field(&feed, hwnd) {
            self.write_drawn(hwnd, &edit.key, edit.key.chars().count(), &edit.written());
            if edit.end.is_none() {
                self.inner.borrow_mut().late.forget();
            }
            self.symbol_written(edit.end);
            return true;
        }
        if !feed.is_edit_control() {
            let chars = edit.key.chars().count();
            if !imm::scintilla_changeable(hwnd, chars) {
                return false;
            }
            imm::scintilla_undo_group(hwnd, true);
            imm::scintilla_replace_before(hwnd, chars, &edit.text);
            // The key that ended it as typed: it may close a bracket or
            // complete. Enter goes to the app behind this.
            if let Some(end) = edit.end {
                imm::send_chars(hwnd, end.encode_utf8(&mut [0; 4]));
            }
            imm::scintilla_undo_group(hwnd, false);
            self.symbol_written(edit.end);
            return true;
        }
        let units = edit.key.encode_utf16().count();
        let to = edit.written();
        // Room for the line break too: Enter must still type it.
        if edit.end.is_none() && !imm::edit_fits(hwnd, &feed, units, &format!("{to}\r\n")) {
            return false;
        }
        let done = imm::replace_in_edit(hwnd, &feed, units, &to);
        if done {
            self.symbol_written(edit.end);
        }
        done
    }

    /// Whether the key that ended the planned macro key goes on to the app.
    fn symbol_key_goes_on(&self) -> bool {
        self.inner.borrow().symbol_edit.as_ref().is_some_and(|e| e.end.is_none())
    }

    fn symbol_written(&self, end: Option<char>) {
        let mut inner = self.inner.borrow_mut();
        // The engine's word (the `h` of `g.h`) is gone, and a Backspace must
        // not bring keys back over the new text.
        inner.word.forget_take_back();
        inner.word.moved();
        inner.recall = None;
        // The text ends with this key: a second one is the pair's second.
        let options = inner.quick_options;
        inner.quick.forget();
        let _ = inner.quick.key(end, options, false);
        // Punctuation in the key (`x!`) is gone from the field: it does not
        // start a sentence. A `.` or Enter that ended the key does, also one
        // that would have changed the word (`capital_key`).
        if let Some(c) = end {
            let options = inner.capital_options;
            inner.capital.forget();
            if c != ' ' {
                let _ = inner.capital.key(CapitalKey::Typed(c), options);
            }
        }
        if end != Some(' ') {
            // The keys followed so far are not what the field shows now, and
            // no Space parts them from the next ones.
            inner.symbols.forget();
            inner.slash.moved();
        }
        drop(inner);
        config::detail("symbol macro: replaced");
    }

    /// Quick punctuation, when the key is the second of a pair and the
    /// first one's character is just before the caret, readable here.
    /// Elsewhere (IMM32 apps, consoles, an open composition, keys sent as
    /// keys) the key goes its usual way.
    fn plan_quick(&self, ctx: &ITfContext, vk: usize) -> Option<Plan> {
        let options = self.inner.borrow().quick_options;
        if !options.any() || is_toggle_or_shift(vk) {
            return None;
        }
        // Shift+Space may be an editor command, as at a word end.
        let shifted_space = vk == 0x20 && key_down(VK_SHIFT.0);
        let typed = if modifier_down() || shifted_space || !is_printable(vk) { None } else { typed_char(vk) };
        let presses = clickwatch::start().then(clickwatch::presses);
        {
            let mut inner = self.inner.borrow_mut();
            if presses.is_none() || inner.quick_presses != presses {
                inner.quick.forget();
            }
            inner.quick_presses = presses;
        }
        // A word typed as it is (a path after `/`) keeps its hyphens, as on
        // Linux.
        let literal = typed == Some('-')
            && (self.inner.borrow().console
                || self.inner.borrow().slash.raw()
                || self.web_terminal_here()
                || self.url_field(ctx));
        let edit = self.inner.borrow_mut().quick.key(typed, options, literal)?;
        {
            let inner = self.inner.borrow();
            if inner.composition.is_some() || inner.as_keys || inner.console {
                return None;
            }
        }
        if read_only(ctx) {
            return None;
        }
        if is_imm_emulated(ctx) {
            // A plain Edit control takes the edit through its window; other
            // windows reached this way cannot be read back safely.
            if !self.wants_window(ctx) {
                return None;
            }
            let hwnd = imm::focus()?;
            let feed = self.window_feed(hwnd)?;
            if !feed.is_edit_control() || feed.has_selection() || !imm::edit_takes_rewrites(hwnd) || !feed.before().ends_with(edit.from) {
                return None;
            }
            return Some(Plan::WindowQuick(edit, hwnd.0 as usize));
        }
        // Edits still queued would land after this one, before the text it
        // replaces.
        if self.has_queue(ctx) || !self.sync_now(ctx) {
            return None;
        }
        let ready = Rc::new(Cell::new(false));
        let ready2 = ready.clone();
        let ctx2 = ctx.clone();
        self.edit(ctx, false, move |ec| {
            ready2.set(quick_at_caret(&ctx2, ec, edit)?.is_some());
            Ok(())
        });
        if !ready.get() {
            config::detail("quick: the first key's character is not before the caret");
            return None;
        }
        Some(Plan::Quick(edit))
    }

    /// Writes a planned quick edit; false leaves the key to the app.
    fn quick_write(&self, ctx: &ITfContext, edit: QuickEdit) -> bool {
        self.inner.borrow_mut().symbols.changed();
        let done = Rc::new(Cell::new(false));
        let done2 = done.clone();
        let ctx2 = ctx.clone();
        self.edit(ctx, true, move |ec| {
            let Some(sel) = quick_at_caret(&ctx2, ec, edit)? else { return Ok(()) };
            let units = edit.from.encode_utf16().count();
            let r = edit::write_before(ec, &sel, units, edit.to, 0)?;
            // Written: the key must not reach the app as well.
            done2.set(true);
            if let Some(r) = r {
                edit::set_caret(&ctx2, ec, &r)?;
            }
            Ok(())
        });
        if done.get() {
            self.quick_written(edit);
        }
        done.get()
    }

    /// `quick_write` for a plain Edit control: false leaves the key to it.
    fn window_quick(&self, edit: QuickEdit, planned: usize) -> bool {
        // Checked again: the focus may have moved since the plan.
        let Some(hwnd) = imm::focus().filter(|h| h.0 as usize == planned) else { return false };
        let Some(feed) = self.window_feed(hwnd) else { return false };
        if !feed.is_edit_control() || feed.has_selection() || !imm::edit_takes_rewrites(hwnd) || !feed.before().ends_with(edit.from) {
            return false;
        }
        let done = imm::replace_in_edit(hwnd, &feed, edit.from.encode_utf16().count(), edit.to);
        if done {
            self.quick_written(edit);
        }
        done
    }

    fn quick_written(&self, edit: QuickEdit) {
        {
            // What the engine knew of the word before the caret is gone, and
            // a Backspace must not bring keys back over the new text.
            let mut inner = self.inner.borrow_mut();
            inner.word.forget_take_back();
            inner.word.moved();
            // Nor may a hidden field's word come back over it.
            inner.recall = None;
            let options = inner.capital_options;
            if edit.to == ". " {
                inner.capital.sentence_ended(options);
            }
        }
        config::detail("quick: replaced");
    }

    fn plan_key(&self, ctx: &ITfContext, vk: usize) -> Plan {
        self.compose_in_chromium(ctx);
        self.set_guess_here(ctx);
        let composing = self.inner.borrow().composition.is_some();
        if modifier_down() {
            // A shortcut (Ctrl+Z, Ctrl+V) may change the text out of sight,
            // and Ctrl+C or Ctrl+D may end the console's program.
            self.inner.borrow_mut().recall = None;
            config::console_may_change();
            return if composing { Plan::EndComposition } else { Plan::Pass };
        }
        if wingosen_typing::raw_after_slash_on() && (letter_for(vk).is_some() || is_printable(vk)) {
            self.follow_slash(ctx);
        }
        let raw = self.inner.borrow().slash.raw();
        if !composing && !self.has_queue(ctx) {
            // A composition keeps the kind of word it started as, and keys
            // still queued are typed as the kind they were planned as.
            self.inner.borrow_mut().word.set_raw(raw);
        }
        self.find_old_word(vk);
        // Replaying a remembered word (carry, recall) sends letter keys
        // only, so those paths see a composing digit as punctuation.
        let cap = self.inner.borrow().cap_now;
        let plain_letter = letter_for(vk).map(|c| if cap { c.to_ascii_uppercase() } else { c });
        let letter = plain_letter.or_else(|| {
            if !composing && is_printable(vk) && typed_char(vk).is_some_and(wingosen_typing::composes_inside_words_only) {
                self.refresh_late_word(ctx);
            }
            self.composing_key(vk)
        });
        if std::mem::take(&mut self.inner.borrow_mut().window_back) {
            self.follow_window_backspace();
        }
        if !composing && letter.is_none() && !is_toggle_or_shift(vk) {
            let unread = self.inner.borrow().word.erase_unread() && self.uses_composition(ctx);
            let mut inner = self.inner.borrow_mut();
            if unread {
                // The field showed nothing of what the last Backspace left. A
                // letter reads it once more first (`type_in_composition`).
                inner.word.moved();
            }
            if vk == VK_BACK.0 as usize {
                inner.word.backspace();
            }
        }
        if vk == 0x08 && !composing && self.wants_window(ctx) {
            self.inner.borrow_mut().window_back = true;
        }
        if self.console_on() {
            if vk == VK_RETURN.0 as usize {
                // The line may start or end a program.
                config::console_may_change();
            }
            // Only keys that consult the engine sync it: syncing on Backspace
            // after a Space would drop the keys of the word it brings back.
            // Enter ends the word too, with no macro: the console runs the
            // line as typed, but an English word comes back (`less`).
            let enter = vk == VK_RETURN.0 as usize && !modifier_down();
            if vk == VK_BACK.0 as usize {
                return if self.plan_command_back() { Plan::CommandBack } else { Plan::Pass };
            }
            let Some(ch) = letter.or_else(|| word_end_char(vk)).or(enter.then_some('\n')) else { return Plan::Pass };
            // A click can paste (right click) or move the caret: the tail
            // kept from the keys no longer ends the line. Without the click
            // watch word ends are left alone.
            let watched = clickwatch::start();
            // Wheel turns too: a terminal app (Vim) may move its cursor on them.
            let clicks = console_clicks();
            let mut inner = self.inner.borrow_mut();
            let inner = &mut *inner;
            if !watched && letter.is_none() {
                return Plan::Pass;
            }
            if clicks != inner.console_clicks {
                inner.console_clicks = clicks;
                inner.tail.reset();
                inner.word.moved();
                // A right-click paste may run a line.
                config::console_may_change();
            }
            if letter.is_none() && inner.tail.word().is_empty() {
                return Plan::Pass;
            }
            if inner.sent_keys && imm::in_command_box() {
                // Commands and their aliases are typed as they are: `ar` and
                // `os` are Vietnamese words too, so no word end would bring
                // them back. The first letter goes to the drawing, which only
                // then opens the box: `w` may show as `ư` by now.
                let marked = command_keys(&inner.sent_word, inner.tail.word()).is_some();
                return if marked { Plan::Command(ch) } else { Plan::Pass };
            }
            if inner.word.on_command_line() {
                inner.word.sync_text(inner.tail.text());
            } else {
                inner.word.sync(inner.tail.word());
            }
            if enter {
                inner.word.set_line_macros(false);
                let restores = inner.word.line_end_restores();
                inner.word.set_line_macros(true);
                return if restores { Plan::ConsoleLine } else { Plan::Pass };
            }
            let changes = if letter.is_some() { inner.word.would_change(ch) } else { inner.word.end_changes(ch) };
            return if changes { Plan::Console(ch) } else { Plan::Pass };
        }
        if raw
            && let Some(ch) = letter
            && !composing
            && !self.inner.borrow().as_keys
            && !self.has_queue(ctx)
        {
            // A word that starts with `/` goes to the app as typed. Not in a
            // composition: Discord's command list does not see one. Behind
            // queued keys it joins the queue, so that it lands after them.
            return if self.types_all_here(ctx) && !modifier_down() { Plan::Type(ch) } else { Plan::Pass };
        }
        if letter.is_some() && self.inner.borrow().composition.is_none() {
            // A click before this letter: the word typed from here is new.
            check_clicks(&mut self.inner.borrow_mut());
        }
        if letter.is_some() {
            self.check_hidden_text(ctx);
        }
        if imm::focus().is_some_and(imm::is_edit_class)
            && self.wants_window(ctx)
            && let Some(plan) = self.carry_plan(ctx, vk, letter)
        {
            return plan;
        }
        if let Some(ch) = letter
            && !composing
            && let Some(plan) = self.plan_window_retone(ctx, ch)
        {
            return plan;
        }
        if let Some(ch) = letter
            && self.wants_window(ctx)
            && !self.composes_cell(ctx)
            && let Some(plan) = self.plan_imm(ctx, ch)
        {
            return plan;
        }
        // A carry or recall left by a composition handles separators itself.
        let pending = {
            let inner = self.inner.borrow();
            inner.carry.is_some() || inner.recall.is_some()
        };
        if letter.is_none()
            && !composing
            && !pending
            // Queued letters go first: the separator joins the queue.
            && !self.has_queue(ctx)
            && let Some(c) = word_end_char(vk)
            // Shift+Space may be an editor command, which WM_CHAR would skip.
            && !(c == ' ' && key_down(VK_SHIFT.0))
            // Only Scintilla on messagechars and plain Edit controls restore
            // here: other windows end words as before, without a read of
            // their whole text.
            && self.inner.borrow().transitory == Transitory::MessageChars
            && imm::focus().is_some_and(|hwnd| imm::is_scintilla(hwnd) || imm::is_edit_class(hwnd))
            && self.wants_window(ctx)
            && let Some(plan) = self.plan_imm_end(ctx, c)
        {
            return plan;
        }
        // A window that draws its own fields: only a macro is written there,
        // as letters are. Its text is not read for it when there is none.
        if !composing
            && !pending
            && !self.has_queue(ctx)
            && !modifier_down()
            && wingosen_typing::word_macros_on()
            && !self.uses_composition(ctx)
            && self.wants_window(ctx)
            && let Some(plan) = self.plan_drawn_macro(vk)
        {
            return plan;
        }
        if vk == VK_RETURN.0 as usize
            && !composing
            && !pending
            && !self.has_queue(ctx)
            && !modifier_down()
            && self.inner.borrow().transitory == Transitory::MessageChars
            && imm::focus().is_some_and(|hwnd| imm::is_scintilla(hwnd) || imm::is_edit_class(hwnd))
            && self.wants_window(ctx)
            && let Some(plan) = self.plan_imm_line(ctx)
        {
            return plan;
        }
        if vk == VK_BACK.0 as usize
            && !composing
            && self.inner.borrow().window_back_at.is_some()
            && let Some(plan) = self.plan_window_take_back(ctx)
        {
            return plan;
        }
        if let Some(plan) = self.carry_plan(ctx, vk, plain_letter) {
            return plan;
        }
        if !composing && let Some(plan) = self.recall_plan(ctx, vk, plain_letter) {
            return plan;
        }
        if self.uses_composition(ctx) {
            return match letter {
                Some(ch) if !read_only(ctx) => {
                    if !composing && self.retones_composed(ctx) && self.plan_retone(ctx, ch) {
                        config::detail("letter: tone key inside a word, composition route");
                        self.inner.borrow_mut().retone_claimed = true;
                    }
                    Plan::Letter(ch)
                }
                _ if composing && vk == VK_BACK.0 as usize => Plan::Back,
                // Shift for a capital letter keeps the word going.
                _ if is_toggle_or_shift(vk) => Plan::Pass,
                // An IMM32 app drops a key we claim and then hand back (Java
                // lost every space after a word), so a key that types one
                // character goes into the composition instead.
                _ if composing && is_printable(vk) => match typed_char(vk) {
                    Some(c) => {
                        // Here Backspace can take dropped keys back (`take_back_in_composition`).
                        // Not at Shift+Space, which may be an editor command.
                        let shifted_space = c == ' ' && key_down(VK_SHIFT.0);
                        // Word's take-back keeps the clipboard around its edit:
                        // none where it was found too big to keep. Nothing is
                        // read here, on every word end.
                        let gives_back = !shifted_space
                            && self.composition_gives_back(ctx)
                            && (!self.rewrites_committed(ctx) || crate::convert_key::clipboard_keepable());
                        if c == ' ' && gives_back {
                            self.inner.borrow_mut().word.set_drop_tail(true);
                        }
                        self.inner.borrow_mut().word.set_gives_back(gives_back);
                        // A guess only where Backspace can take it back, and what a
                        // command line fixes, which a terminal takes back in its own way.
                        let fixes = c == ' ' && self.fixes_in_terminal();
                        self.inner.borrow_mut().word.set_guess_writes(gives_back || fixes);
                        Plan::CommitWith(c)
                    }
                    None => Plan::EndComposition,
                },
                // A terminal runs the line as typed: Enter only brings an
                // English word back there.
                _ if composing && vk == VK_RETURN.0 as usize && self.web_terminal_here() => {
                    if !modifier_down() && self.terminal_line_changes() { Plan::TerminalLine } else { Plan::EndComposition }
                }
                _ if composing && vk == VK_RETURN.0 as usize => Plan::EndCompositionLine,
                _ if composing => Plan::EndComposition,
                _ => {
                    // A word end the app types between compositions. Enter
                    // and other keys that type no text end the sentence in
                    // `note_caret_key`.
                    if !composing
                        && is_printable(vk)
                        && let Some(c) = typed_char(vk)
                    {
                        let mut inner = self.inner.borrow_mut();
                        inner.word.app_typed_end(c);
                        inner.terminal.typed(c);
                    }
                    let back = vk == VK_BACK.0 as usize;
                    if back && self.plan_mend(ctx) {
                        return Plan::Mend;
                    }
                    let plan = if back && self.plan_terminal_back(ctx) {
                        Plan::TerminalBack
                    } else if back && self.inner.borrow().back_at.is_some() {
                        self.plan_take_back(ctx)
                    } else {
                        Plan::Pass
                    };
                    if back && plan == Plan::Pass {
                        self.inner.borrow_mut().terminal.back();
                    }
                    // One that shows its text is read once the character is gone.
                    let read = self.inner.borrow().shows_text == Some(ctx_id(ctx));
                    if back && plan == Plan::Pass && !read && self.inner.borrow().word.follows_sentence() {
                        // Deletes text the field may not show: the sentence
                        // Đoán dấu guesses no longer ends there. Over the end of
                        // the last word, the field may show that word next.
                        let mut inner = self.inner.borrow_mut();
                        if !inner.word.erase_unread() {
                            inner.word.moved();
                        }
                    }
                    plan
                }
            };
        }
        if composing {
            return Plan::EndComposition;
        }
        if letter.is_none() && self.has_queue(ctx) {
            if vk == VK_BACK.0 as usize {
                return Plan::Queue(Queued::Back);
            }
            if is_printable(vk)
                && let Some(c) = typed_char(vk)
            {
                return Plan::Queue(Queued::Text(c));
            }
        }
        match letter {
            Some(_) if read_only(ctx) => {
                config::log("letter passed: context is read-only or has no status");
                Plan::Pass
            }
            Some(ch) if self.inner.borrow().as_keys => self.plan_as_keys(ctx, ch),
            None if self.inner.borrow().as_keys => self.plan_as_keys_end(ctx, vk),
            // The first letter in a new context is typed by us as a probe:
            // its read-back shows whether the app exposes its text at all.
            Some(ch) if !self.inner.borrow().verified.contains(&ctx_id(ctx)) => {
                // A retone read back shows the field takes in-place edits,
                // as the probe does.
                if self.plan_retone(ctx, ch) {
                    config::detail("letter: tone key inside a word, in a new context");
                    self.inner.borrow_mut().retone_claimed = true;
                } else {
                    config::detail("letter: probe in a new context");
                }
                Plan::Letter(ch)
            }
            Some(ch) => {
                if self.has_queue(ctx) {
                    config::detail("letter: behind a queued edit");
                    return Plan::Letter(ch);
                }
                if self.plan_retone(ctx, ch) {
                    config::detail("letter: tone key inside a word");
                    self.inner.borrow_mut().retone_claimed = true;
                    return Plan::Letter(ch);
                }
                if !self.sync_now(ctx) {
                    // The app is busy (Notepad while it catches up with fast
                    // typing): type the letter ourselves once it can take it.
                    config::detail("letter: app busy, typed by us");
                    return Plan::Letter(ch);
                }
                {
                    // Diagnostic: the word the keys should have left against
                    // the one read. Counts only.
                    let inner = self.inner.borrow();
                    if let Some(e) = &inner.expect
                        && e != inner.word.shown()
                    {
                        config::detail(&format!(
                            "in-place: read {} chars, keys left {}",
                            inner.word.shown().chars().count(),
                            e.chars().count()
                        ));
                    }
                }
                if self.inner.borrow_mut().word.would_change(ch) {
                    config::detail("letter: changes the word");
                    Plan::Letter(ch)
                } else if self.inner.borrow().types_all || cap {
                    config::detail("letter: appends, typed by us");
                    Plan::Letter(ch)
                } else {
                    config::detail("letter: appends, passed to the app");
                    let mut inner = self.inner.borrow_mut();
                    inner.expect = Some(format!("{}{ch}", inner.word.shown()));
                    Plan::Pass
                }
            }
            None if vk == VK_BACK.0 as usize => self.plan_take_back(ctx),
            None => match self.plan_word_end(ctx, vk) {
                // Passed, a Space or a digit would land after the next
                // letter, which is typed by us ("máytinh s").
                Plan::Pass if self.types_all_here(ctx) && !modifier_down() && is_printable(vk) => match typed_char(vk) {
                    Some(c) if !(c == ' ' && key_down(VK_SHIFT.0)) => {
                        config::detail("word end: typed by us");
                        Plan::Type(c)
                    }
                    _ => Plan::Pass,
                },
                plan => plan,
            },
        }
    }

    /// The character to type in place of a key left to the app, which would
    /// type it with Windows' own Vietnamese layout. Only where text goes:
    /// a game or a page that turned the keyboard off reads the key itself,
    /// unlike a password field, which turns it off too.
    fn replaced_key(&self, ctx: &ITfContext, vk: usize) -> Option<char> {
        if modifier_down() || (self.known_game(ctx) && takes_keys()) {
            return None;
        }
        let c = replaced_char(vk)?;
        if read_only(ctx) || (self.inner.borrow().keyboard_off && self.field_has_scope(ctx, &PRIVATE_SCOPES) != Some(true)) {
            return None;
        }
        Some(c)
    }

    /// Types `replaced_key`; false leaves the key to the app.
    fn type_replaced(&self, ctx: &ITfContext, vk: usize) -> bool {
        let Some(c) = self.replaced_key(ctx, vk) else { return false };
        // Nothing about a password's keys, not even that one is a digit.
        if !self.inner.borrow().keyboard_off {
            config::detail("key: typed by us, Windows still uses its own Vietnamese layout");
        }
        // By the route letters take there where it writes at once: a queued
        // character arrives behind a key typed right after this one.
        if self.inner.borrow().sent_keys {
            return self.queue_keys(0, &c.to_string());
        }
        if self.console_on() {
            return self.commit_text(ctx, &c.to_string());
        }
        let (as_keys, off, verified) = {
            let inner = self.inner.borrow();
            (inner.as_keys, inner.keyboard_off, inner.verified.contains(&ctx_id(ctx)))
        };
        if (as_keys || self.wants_window(ctx))
            && let Some(hwnd) = imm::focus()
        {
            imm::send_chars(hwnd, &c.to_string());
            return true;
        }
        (!off && verified && !self.uses_composition(ctx) && self.type_plain(ctx, c)) || imm::send_typed(c)
    }

    /// Backspace in a context that takes in-place edits, right after a Space
    /// that dropped keys: claimed to bring them back.
    fn plan_take_back(&self, ctx: &ITfContext) -> Plan {
        {
            let mut inner = self.inner.borrow_mut();
            // Only routes that can bring the keys back set `back_at`.
            let here = inner.back_at.as_ref().is_some_and(|(id, ..)| *id == ctx_id(ctx));
            if !here || !check_clicks(&mut inner) || !inner.word.can_take_back() {
                return Plan::Pass;
            }
        }
        if read_only(ctx) || self.has_queue(ctx) {
            return Plan::Pass;
        }
        // Checked before the key is claimed: an IMM32 app may drop a key
        // claimed and then handed back.
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let here = Rc::new(Cell::new(false));
        let here2 = here.clone();
        self.edit(ctx, false, move |ec| {
            here2.set(take_back_caret(&this.inner.borrow(), &ctx2, ec)?.is_some());
            Ok(())
        });
        if !here.get() {
            config::detail("take back: caret not where the Space left it");
            let mut inner = self.inner.borrow_mut();
            inner.word.forget_take_back();
            inner.back_at = None;
            return Plan::Pass;
        }
        Plan::TakeBack
    }

    /// Brings back the keys the last Space dropped, if the field still ends
    /// with what it left. False leaves the Backspace to the app.
    fn take_back_in_place(&self, ctx: &ITfContext) -> bool {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let eaten = Rc::new(Cell::new(false));
        let eaten2 = eaten.clone();
        let granted = self.request(ctx, sync_flags(true), move |ec| {
            let found = take_back_caret(&this.inner.borrow(), &ctx2, ec)?;
            let Some((sel, text)) = found else {
                config::detail("take back: caret not where the Space left it");
                return Ok(());
            };
            let Some((del_chars, insert)) = this.inner.borrow_mut().word.take_back(&text) else {
                config::detail("take back: field changed, left to the app");
                return Ok(());
            };
            let delete = utf16_len_of_last_chars(&text, del_chars);
            let end = match edit::write_before(ec, &sel, delete, &insert, TF_ST_CORRECTION) {
                Ok(end) => end,
                Err(e) => {
                    config::log(&format!("take back failed: {e:?}"));
                    this.inner.borrow_mut().word.take_back_failed();
                    return Ok(());
                }
            };
            // The keys are back: the Backspace is spent even if the caret
            // stays put, or it would delete what came back.
            let caret = match end {
                Some(end) => edit::set_caret(&ctx2, ec, &end),
                None => Err(windows::Win32::Foundation::E_FAIL.into()),
            };
            if let Err(e) = caret {
                config::log(&format!("take back: caret not moved: {e:?}"));
                this.inner.borrow_mut().word.moved();
            }
            config::detail("take back: keys brought back");
            eaten2.set(true);
            Ok(())
        });
        // One Backspace only, taken back or not: a later one deletes.
        let mut inner = self.inner.borrow_mut();
        inner.word.forget_take_back();
        inner.back_at = None;
        matches!(granted, Granted::Ran) && eaten.get()
    }

    /// Whether every character is typed by us in this context, the first
    /// one included: `type_plain` hands back a key the field did not take.
    fn types_all_here(&self, ctx: &ITfContext) -> bool {
        let inner = self.inner.borrow();
        inner.types_all && !inner.as_keys && !inner.no_in_place.contains(&ctx_id(ctx)) && !read_only(ctx)
    }

    /// Space, punctuation or Enter in a context that takes in-place edits:
    /// rewritten when ending the word changes it (an English word comes
    /// back, a macro expands), otherwise left to the app as before.
    fn plan_word_end(&self, ctx: &ITfContext, vk: usize) -> Plan {
        let end = word_end_char(vk);
        if end.is_none() && vk != VK_RETURN.0 as usize {
            return Plan::Pass;
        }
        {
            let inner = self.inner.borrow();
            if inner.as_keys || !matches!(inner.mode, EditMode::Auto | EditMode::InPlace) {
                return Plan::Pass;
            }
            if !inner.verified.contains(&ctx_id(ctx)) || self.has_queue(ctx) {
                return Plan::Pass;
            }
        }
        if read_only(ctx) || !check_clicks(&mut self.inner.borrow_mut()) {
            return Plan::Pass;
        }
        if !self.sync_now(ctx) {
            // A queued key could land after a caret move: left to the app.
            return Plan::Pass;
        }
        let Some(c) = end else {
            // Enter drops no keys. Chat abbreviations expand as at Space
            // here, as on Linux, though Enter cannot be taken back; so does
            // a guess.
            self.inner.borrow_mut().word.set_gives_back(true);
            self.inner.borrow_mut().word.set_guess_writes(true);
            if self.inner.borrow_mut().word.line_end_changes() && self.caret_ends_word(ctx) {
                config::detail("line end: changes the word");
                return Plan::EndLine;
            }
            return Plan::Pass;
        };
        // Here Backspace can take dropped keys back (`plan_take_back`). Not
        // at Shift+Space, which may be an editor command.
        let shifted = key_down(VK_SHIFT.0);
        self.inner.borrow_mut().word.set_drop_tail(!shifted);
        self.inner.borrow_mut().word.set_gives_back(!(shifted && c == ' '));
        self.inner.borrow_mut().word.set_guess_writes(!(shifted && c == ' '));
        // Claimed, the key must be written: IMM32 hosts may drop a key given
        // back. So the caret is checked here too, not only at the edit.
        let changes = self.inner.borrow_mut().word.end_changes(c);
        let note = self.inner.borrow_mut().word.end_note();
        if !note.is_empty() {
            config::detail(note);
        }
        if changes && self.caret_ends_word(ctx) {
            config::detail("word end: changes the word");
            Plan::Letter(c)
        } else {
            Plan::Pass
        }
    }

    /// A key in a hidden context with no composition open. Spaces and
    /// punctuation after the last word, and Backspaces over them, are
    /// counted; a letter right after the word sends the word's keys again
    /// with it. Any other key, or a click, forgets the word.
    fn recall_plan(&self, ctx: &ITfContext, vk: usize, letter: Option<char>) -> Option<Plan> {
        let id = ctx_id(ctx);
        let mut inner = self.inner.borrow_mut();
        if clickwatch::take() {
            // The caret may be on another word: a lock or a word just
            // committed no longer applies there (as in `type_in_composition`,
            // which no longer sees this click).
            inner.after_commit = false;
            inner.set_lock_boundary(false);
            inner.seed_next = None;
            if inner.recall.take().is_some() {
                config::detail("recall: word forgotten after a click");
            }
        }
        if let Some((at, left)) = inner.marked.as_mut()
            && at.elapsed() < MARK_SETTLES
        {
            // Ours, not the user's: the word is still there. WPS hands the
            // text back without the mark `is_ours` looks for.
            let ours = match vk {
                0x08 if *left > 0 => {
                    *left -= 1;
                    true
                }
                0xE7 => true,
                _ => false,
            };
            if ours {
                return Some(Plan::Pass);
            }
        }
        let r = inner.recall.as_mut()?;
        if r.ctx != id {
            let same_window = r.hwnd != 0 && imm::focus().is_some_and(|h| h.0 as usize == r.hwnd);
            if !same_window {
                inner.recall = None;
                return None;
            }
            config::detail("recall: word kept in a new context of its window");
            r.ctx = id;
        }
        if is_toggle_or_shift(vk) {
            return None;
        }
        // The caret is followed only over characters known to be there: Left
        // over the word and what was typed after it, Right only back over
        // those. Right past them may or may not move, if the line ends there.
        // With Shift the arrows select, and a later arrow collapses the
        // selection instead of moving.
        let arrow = vk == VK_LEFT.0 as usize || vk == VK_RIGHT.0 as usize;
        if arrow && key_down(VK_SHIFT.0) {
            inner.recall = None;
            return None;
        }
        if vk == VK_LEFT.0 as usize && r.left < r.chars + r.after {
            r.left += 1;
            config::detail(&format!("recall: caret {} left of the word's place", r.left));
            return Some(Plan::Pass);
        }
        if vk == VK_RIGHT.0 as usize && r.left > 0 {
            r.left -= 1;
            config::detail(&format!("recall: caret {} left of the word's place", r.left));
            return Some(Plan::Pass);
        }
        if r.left > 0 {
            inner.recall = None;
            return None;
        }
        if vk == VK_BACK.0 as usize && r.after > 0 {
            r.after -= 1;
            // The engine's sentence holds a separator the text no longer does.
            inner.word.moved();
            return Some(Plan::Pass);
        }
        if let Some(ch) = letter
            && r.after == 0
            && r.retype
        {
            let replay = (r.chars, r.keys.clone());
            inner.recall = None;
            inner.replay = Some(replay);
            return Some(Plan::Retype(ch));
        }
        if let Some(ch) = letter
            && r.after == 0
        {
            let replay = (r.chars, format!("{}{ch}", r.keys));
            inner.recall = None;
            inner.replay = Some(replay);
            return Some(Plan::Recall);
        }
        if letter.is_none()
            && is_printable(vk)
            && let Some(c) = typed_char(vk)
        {
            r.after += 1;
            // A period here ends the sentence too.
            inner.word.app_typed_end(c);
            return Some(Plan::Pass);
        }
        inner.recall = None;
        None
    }

    /// The first key after a composition was cut short by a new context.
    fn carry_plan(&self, ctx: &ITfContext, vk: usize, letter: Option<char>) -> Option<Plan> {
        if is_toggle_or_shift(vk) || self.inner.borrow().carry.is_none() {
            return None;
        }
        let (keys, chars, at) = self.inner.borrow_mut().carry.take()?;
        // A click may have picked another cell: a Backspace there would
        // clear it.
        let clicked = clickwatch::take();
        let composing = self.inner.borrow().composition.is_some();
        if clicked || composing || at.elapsed().as_millis() > 1500 || !is_imm_emulated(ctx) {
            return None;
        }
        let comps =
            ctx.cast::<ITfContextComposition>().ok().and_then(|cc| unsafe { cc.EnumCompositions() }.ok()).map(|e| {
                let mut n = 0;
                loop {
                    let mut v = [None];
                    let mut got = 0;
                    if unsafe { e.Next(&mut v, &mut got) }.is_err() || got == 0 {
                        break n;
                    }
                    n += 1;
                }
            });
        if imm::focus().is_some_and(imm::is_edit_class) && self.wants_window(ctx) {
            // Already ended, the word is read from the box.
            if comps != Some(1) {
                return None;
            }
            if let Some(ch) = letter {
                // Kept for the key itself: this is a test, and may come twice.
                self.inner.borrow_mut().carry = Some((keys, chars, at));
                return Some(Plan::Cell(ch));
            }
            // Ended now: at the key itself is too late, Enter closes the box
            // before the word comes. The commit may move the focus.
            let target = imm::focus()?;
            let done = self.finish_carried(ctx, keys);
            self.inner.borrow_mut().recall = None;
            config::detail(&format!("carry: {chars} chars ended before the key: {}", yes_no(done)));
            return done.then_some(Plan::SendAgain(target.0 as usize));
        }
        let Some(ch) = letter else {
            // A space or punctuation after a one-letter word: the composition
            // Excel moved ends as that word, before the key.
            if comps == Some(1) && is_printable(vk) && typed_char(vk).is_some() {
                config::detail(&format!("carry: composition of {chars} chars finished in the new context"));
                self.finish_carried(ctx, keys);
            }
            return None;
        };
        if comps == Some(1) {
            // Excel moved the composition into the editor: carry on in it.
            config::detail(&format!("carry: composition of {chars} chars taken over in the new context"));
            self.inner.borrow_mut().adopt = Some(keys);
            return None;
        }
        config::detail(&format!("carry: word of {chars} chars typed again in the new context"));
        self.inner.borrow_mut().replay = Some((chars, format!("{keys}{ch}")));
        Some(Plan::Recall)
    }

    /// Deletes the remembered word with Backspaces the window handles at once
    /// (it redraws once, where queued keys redraw after each) and composes it
    /// again from its keys with `ch`.
    fn retype_word(&self, ctx: &ITfContext, ch: char) -> bool {
        let Some((chars, keys)) = self.inner.borrow_mut().replay.take() else { return false };
        let Some(hwnd) = imm::focus() else { return false };
        if !imm::answers_feed(hwnd) {
            if self.mark_queued(ctx, hwnd, &keys, ch) {
                return true;
            }
            // WPS drops Backspaces sent while it handles a key. Post them
            // instead and queue the letter behind them: it comes back as a
            // key and starts the composition from the word's keys.
            imm::post_backspaces(hwnd, chars);
            self.inner.borrow_mut().reseed = Some(keys);
            let sent = imm::send_keys(0, &ch.to_string());
            if !sent {
                self.inner.borrow_mut().reseed = None;
            }
            config::detail(&format!("recall: word of {chars} chars queued again: {}", yes_no(sent)));
            return sent;
        }
        imm::send_backspaces(hwnd, chars);
        self.inner.borrow_mut().reseed = Some(keys);
        let eaten = self.type_in_composition(ctx, ch);
        config::detail(&format!("recall: word of {chars} chars composed again: {}", yes_no(eaten)));
        eaten
    }

    /// `retype_word` for a key that only marks the word, in WPS: the letters
    /// it changes are queued behind the Backspaces, with no composition. WPS
    /// puts Backspaces off that closely follow the user's own, and drops
    /// them when a composition starts: `toan` became `toantoán`.
    fn mark_queued(&self, ctx: &ITfContext, hwnd: HWND, keys: &str, ch: char) -> bool {
        let mut inner = self.inner.borrow_mut();
        type_keys(&mut inner, keys);
        let old = inner.word.shown().to_owned();
        let keys = format!("{keys}{ch}");
        type_keys(&mut inner, &keys);
        let new = inner.word.shown().to_owned();
        let chars = new.chars().count();
        let settling = inner.marked.is_some_and(|(at, _)| at.elapsed() < MARK_SETTLES);
        if old == new || (old.chars().count() != chars && !settling) {
            // Typed again in a composition: the word may still grow.
            inner.word.reset();
            return false;
        }
        let (delete, insert) = suffix_edit(&old, &new);
        inner.recall = Some(Recall { ctx: ctx_id(ctx), keys, chars, after: 0, retype: true, hwnd: hwnd.0 as usize, left: 0 });
        inner.marked = Some((std::time::Instant::now(), delete));
        drop(inner);
        imm::post_backspaces(hwnd, delete);
        for c in insert.chars() {
            imm::send_typed(c);
        }
        config::detail(&format!("recall: word of {chars} chars marked with {delete} queued Backspaces"));
        true
    }

    /// Ends a carried word, with one more letter, in the text box a table
    /// opened for it, where one still composed when Enter closes the box is
    /// lost.
    fn end_in_cell(&self, ctx: &ITfContext, letter: char, wparam: WPARAM, lparam: LPARAM) -> bool {
        // The window the key was typed in: the edit may move focus.
        let target = imm::focus();
        let Some((mut keys, chars, _)) = self.inner.borrow_mut().carry.take() else { return false };
        // The letter goes in with the word: a key sent again does not come
        // back through the input method.
        keys.push(letter);
        let done = self.finish_carried(ctx, keys.clone());
        config::detail(&format!("carry: {chars} chars ended in the cell's text box: {}", yes_no(done)));
        let mut inner = self.inner.borrow_mut();
        inner.recall = None;
        if done {
            // The word goes on by its keys: `aaa` is not `â` and an `a`.
            type_keys(&mut inner, &keys);
            return true;
        }
        drop(inner);
        target.is_some_and(|h| repost::key(h, wparam, lparam))
    }

    /// Takes over the composition another context left here and ends it as
    /// the word `keys` spell.
    fn finish_carried(&self, ctx: &ITfContext, keys: String) -> bool {
        let done = Rc::new(Cell::new(false));
        let done2 = done.clone();
        let this = self.to_object();
        let ctx2 = ctx.clone();
        self.edit(ctx, true, move |ec| {
            let cc: ITfContextComposition = ctx2.cast()?;
            let sink: ITfCompositionSink = this.to_interface();
            let Some(c) = take_over_composition(&cc, ec, &sink) else { return Ok(()) };
            let text = {
                let mut inner = this.inner.borrow_mut();
                type_keys(&mut inner, &keys);
                inner.composition = Some(c.clone());
                inner.word.shown().to_owned()
            };
            let range = write_composition_text(&ctx2, ec, &c, &text)?;
            // Written: a caret that fails to move does not undo that.
            done2.set(true);
            let _ = unsafe { range.Collapse(ec, TF_ANCHOR_END) }.and_then(|()| edit::set_caret(&ctx2, ec, &range));
            this.finish_composition(ec);
            // The key that ends the word is counted when it goes through.
            let recall = remembered(&ctx2, &this.inner.borrow(), keys.clone(), text.chars().count(), 0);
            this.inner.borrow_mut().recall = recall;
            Ok(())
        });
        done.get()
    }

    /// A key that is not a letter but builds words in the chosen input method,
    /// as digits do in VNI: it is handled like a letter.
    fn composing_key(&self, vk: usize) -> Option<char> {
        if !is_printable(vk) {
            return None;
        }
        let c = typed_char(vk)?;
        self.inner.borrow_mut().word.composes_with(c).then_some(c)
    }

    /// Consoles hand finished text to the shell and drop it from the context,
    /// so the word cannot be read back: it is tracked from the keys alone.
    fn console_on(&self) -> bool {
        let inner = self.inner.borrow();
        // A text box in a dialog of a listed terminal, such as PuTTY's
        // settings, is no console. `sent_keys` apps edit text in such boxes.
        inner.console_del
            && inner.console
            && !(inner.force_console && !inner.sent_keys && imm::focus().is_some_and(imm::is_edit_class))
    }

    /// Reads the word the caret was put behind in Telegram, so that a tone or
    /// mark typed there goes on it.
    fn find_old_word(&self, vk: usize) {
        let marks = || {
            letter_for(vk).is_some()
                || typed_char(vk).is_some_and(|c| {
                    wingosen_typing::composes_inside_words_only(c) || self.inner.borrow_mut().word.composes_with(c)
                })
        };
        if !crate::old_word::settled() || !marks() || crate::convert_key::paste::holding() || !self.console_on() {
            return;
        }
        let clicks = console_clicks();
        {
            let inner = self.inner.borrow();
            if (clicks == inner.console_clicks && !inner.tail.unknown()) || inner.sent.on_the_way(now_ms()) {
                return;
            }
        }
        // Asks the app's window: nothing may be borrowed.
        let Some(word) = imm::focus().and_then(crate::old_word::read) else { return };
        let mut inner = self.inner.borrow_mut();
        let inner = &mut *inner;
        inner.console_clicks = clicks;
        inner.word.moved();
        inner.tail.found(&word);
        inner.word.sync(inner.tail.word());
    }

    /// Updates the console tail for a key the console handles itself.
    fn console_pass(&self, vk: usize) {
        if modifier_down() || (letter_for(vk).is_none() && !is_toggle_or_shift(vk)) {
            crate::old_word::moved();
        }
        let mut inner = self.inner.borrow_mut();
        inner.tail_at = now_ms();
        if modifier_down() {
            if vk == 0x20 { inner.tail.complete() } else { inner.tail.reset() }
        } else if let Some(ch) = letter_for(vk) {
            inner.tail.push(ch);
        } else if vk == VK_BACK.0 as usize {
            inner.tail.back();
        } else if is_printable(vk) {
            // Space, digits, punctuation: never a letter for the word (an old
            // Windows layout has some on the digit keys). A dead key types
            // nothing known.
            match typed_char(vk) {
                Some(c) if !is_word_char(c) => {
                    if c == ' ' && inner.word.on_command_line() {
                        let inner = &mut *inner;
                        inner.word.command_word_ended(inner.tail.word());
                    }
                    inner.tail.push(c);
                }
                Some(_) => inner.tail.push(' '),
                None => inner.tail.reset(),
            }
        } else if vk == VK_RETURN.0 as usize {
            inner.tail.new_line();
        } else if vk == VK_TAB.0 as usize {
            inner.tail.complete();
        } else if vk == VK_ESCAPE.0 as usize {
            // Closes a list.
            inner.tail.reset();
        } else if !is_toggle_or_shift(vk) {
            // Arrows, Home: the caret may be anywhere now.
            inner.tail.moved();
        }
    }

    /// `sent_keys`: queues Backspaces and text for the app.
    fn queue_keys(&self, backspaces: usize, text: &str) -> bool {
        let sent = imm::send_in_order(backspaces, text);
        self.inner.borrow_mut().sent.sent(sent.unwrap_or(0), now_ms());
        sent.is_some()
    }

    /// `sent_keys`: a key left to the app that would overtake a rewrite on
    /// its way is queued behind it instead.
    fn keep_behind(&self, vk: usize, plan: Plan) -> Plan {
        {
            let inner = self.inner.borrow();
            if plan != Plan::Pass || !inner.sent_keys || !inner.sent.on_the_way(now_ms()) {
                return plan;
            }
        }
        if modifier_down() {
            return plan;
        }
        let c = match vk {
            0x08 => Some('\u{8}'),
            0x0D => Some('\n'),
            _ => letter_for(vk).or_else(|| is_printable(vk).then(|| typed_char(vk)).flatten()),
        };
        c.map_or(plan, Plan::Behind)
    }

    /// `sent_keys`: a queued key coming back is the app's. Counted once,
    /// also in an app that asks about a key before it hands it over.
    /// Not one of the user's that waited for a paste and was sent on.
    fn sent_key_back(&self, vk: usize, lparam: LPARAM, asks: bool) -> bool {
        let mut inner = self.inner.borrow_mut();
        if !inner.sent_keys || !imm::no_scan_code(lparam) {
            return false;
        }
        if crate::convert_key::paste::sent_on(vk, inner.sent.on_the_way(now_ms())) {
            return false;
        }
        inner.asks_first |= asks;
        if asks || !inner.asks_first {
            inner.sent.arrived();
        }
        true
    }

    /// Whether this Backspace is right after the key it takes back, see `Plan::CommandBack`.
    fn plan_command_back(&self) -> bool {
        let inner = self.inner.borrow();
        inner.word.console_takes_back()
            && !(inner.sent_keys && imm::in_command_box())
            && !modifier_down()
            && clickwatch::start()
            && console_clicks() == inner.console_clicks
    }

    /// See `Plan::CommandBack`. False wrote nothing: the Backspace is still the console's to get.
    fn take_back_command(&self, ctx: &ITfContext) -> bool {
        let old = self.inner.borrow().tail.text().to_owned();
        let Some((del_chars, insert)) = self.inner.borrow_mut().word.take_back(&old) else {
            return false;
        };
        let keep = old.char_indices().rev().take(del_chars).last().map_or(old.len(), |(i, _)| i);
        let new = format!("{}{insert}", &old[..keep]);
        let sent_keys = self.inner.borrow().sent_keys;
        let done = if sent_keys {
            self.queue_keys(del_chars, &insert)
        } else {
            self.commit_text(ctx, &console_rewrite(&old, &new, self.console_erase_for(&old, &new)))
        };
        if done {
            let mut inner = self.inner.borrow_mut();
            inner.tail.replace_end(&old, &new);
            inner.tail_at = now_ms();
            inner.sent_word = None;
            if sent_keys {
                let word = inner.tail.word().to_owned();
                inner.sent_word = inner.word.keys_behind(&word).map(|keys| (word, keys));
            }
        } else {
            self.inner.borrow_mut().word.take_back_failed();
        }
        config::detail(&format!("console: brought back: {}", yes_no(done)));
        done
    }

    /// Rewrites the word Enter ends in a console; Enter itself goes on.
    fn end_console_line(&self, ctx: &ITfContext) {
        let old = self.inner.borrow().tail.word().to_owned();
        let new = {
            let mut inner = self.inner.borrow_mut();
            inner.word.set_line_macros(false);
            let new = inner.word.type_line_end(&old).to_owned();
            inner.word.set_line_macros(true);
            new
        };
        if self.inner.borrow().sent_keys {
            let (backspaces, tail) = suffix_edit(&old, &new);
            let done = self.queue_keys(backspaces, &format!("{tail}\n"));
            self.inner.borrow_mut().tail.new_line();
            config::detail(&format!("sent keys: line end, delete {backspaces}, {}", yes_no(done)));
            return;
        }
        let text = console_rewrite(&old, &new, self.console_erase_for(&old, &new));
        let done = self.commit_text(ctx, &text);
        // A new line starts, rewritten or not, and may start a program.
        self.inner.borrow_mut().tail.new_line();
        config::console_may_change();
        // Counts only: never the text.
        config::detail(&format!("console: line end, send {} units, {}", text.encode_utf16().count(), yes_no(done)));
    }

    /// The erase character for turning `old` into `new` in this console:
    /// the classic console's depends on what runs in it, looked up only when
    /// something is erased.
    fn console_erase_for(&self, old: &str, new: &str) -> ConsoleErase {
        match self.inner.borrow().console_erase {
            ConsoleErase::Backspace if suffix_edit(old, new).0 > 0 => config::classic_console_erase_now(),
            erase => erase,
        }
    }

    /// See `Plan::Command`. False leaves the key to the app.
    fn type_command(&self, ch: char) -> bool {
        let (old, keys) = {
            let mut inner = self.inner.borrow_mut();
            let old = inner.tail.word().to_owned();
            let Some(keys) = command_keys(&inner.sent_word, &old) else { return false };
            inner.sent_word = None;
            (old, keys)
        };
        let (backspaces, text) = suffix_edit(&old, &keys);
        let done = self.queue_keys(backspaces, &format!("{text}{ch}"));
        let mut inner = self.inner.borrow_mut();
        inner.tail_at = now_ms();
        if done {
            inner.tail.replace_word(&keys);
        }
        if ch == '\n' { inner.tail.new_line() } else { inner.tail.push(ch) }
        config::detail(&format!("command: keys back, delete {backspaces}, {}", yes_no(done)));
        done
    }

    fn type_console(&self, ctx: &ITfContext, ch: char) -> bool {
        let start = std::time::Instant::now();
        let old = self.inner.borrow().tail.word().to_owned();
        let new = self.inner.borrow_mut().word.type_key(ch, &old).to_owned();
        let (units, done) = if self.inner.borrow().sent_keys {
            let (backspaces, tail) = suffix_edit(&old, &new);
            (backspaces + tail.encode_utf16().count(), self.queue_keys(backspaces, tail))
        } else {
            let text = console_rewrite(&old, &new, self.console_erase_for(&old, &new));
            (text.encode_utf16().count(), self.commit_text(ctx, &text))
        };
        {
            let mut inner = self.inner.borrow_mut();
            inner.tail_at = now_ms();
            inner.sent_word = None;
            if done && inner.sent_keys {
                inner.sent_word = inner.word.keys_behind(&new).map(|keys| (new.clone(), keys));
            }
            if done {
                inner.tail.replace_word(&new);
            } else {
                // The key goes to the console as a plain letter.
                inner.tail.push(ch);
            }
        }
        // Counts and times only: never the text.
        config::detail(&format!(
            "console: send {units} units, {}, {} us",
            if done { "done" } else { "FAILED" },
            start.elapsed().as_micros()
        ));
        done
    }

    /// Brings `slash` up to date before a key that types text. A click or a
    /// wheel turn (Ctrl+wheel switches tabs in Notepad++) may have moved the
    /// caret. A run the keys no longer tell is read from the field, and so
    /// is one that would leave the key as typed: the app may have moved the
    /// caret or kept its text on Enter, and a word left without tones is the
    /// worse mistake. A console cannot be read, and a read while keys are
    /// queued would run ahead of them: the keys' run is kept there.
    fn follow_slash(&self, ctx: &ITfContext) {
        let watched = clickwatch::start();
        {
            let mut inner = self.inner.borrow_mut();
            let seen = (clickwatch::starts(), clickwatch::count());
            if !watched || seen != inner.slash_clicks {
                inner.slash_clicks = seen;
                inner.slash.moved();
            }
            if !inner.slash.unknown() && !inner.slash.raw() {
                return;
            }
        }
        if self.console_on() || self.has_queue(ctx) {
            return;
        }
        if self.wants_window(ctx)
            && let Some(feed) = imm::focus().and_then(imm::document_feed)
        {
            self.inner.borrow_mut().slash.read(&feed.before(), true);
            return;
        }
        let this = self.to_object();
        let ctx2 = ctx.clone();
        self.edit(ctx, false, move |ec| {
            if let Some(sel) = edit::selection(&ctx2, ec)? {
                let text = edit::text_before(&sel, ec, SLASH_READ)?;
                // A shorter read reached the start of the field.
                let whole = text.encode_utf16().count() < SLASH_READ;
                this.inner.borrow_mut().slash.read(&text, whole);
            }
            Ok(())
        });
    }

    /// Follows `slash` with a key the field gets. Keys that leave the text
    /// before the caret alone (Escape, Delete, lock and media keys) keep it;
    /// any other key that types nothing may move the caret.
    fn note_slash_key(&self, vk: usize) {
        if is_toggle_or_shift(vk) || matches!(vk, 0x1B | 0x2E | 0x90 | 0x91 | 0xAD..=0xB3) {
            return;
        }
        let shortcut = modifier_down();
        let typed = match vk {
            _ if shortcut => None,
            // A single-line field may keep its text on Enter: where the field
            // can be read, the next key reads it. A console starts a line.
            0x0D if self.console_on() => Some('\n'),
            0x0D => None,
            _ => letter_for(vk).or_else(|| is_printable(vk).then(|| typed_char(vk)).flatten()),
        };
        let mut inner = self.inner.borrow_mut();
        match typed {
            _ if vk == 0x08 && !shortcut => inner.slash.back(),
            Some(c) => inner.slash.key(c),
            None => inner.slash.moved(),
        }
    }

    /// Brings the word in step with the text before the caret right now.
    /// The word kept from `OnEndEdit` can be stale: MarkText re-renders the
    /// paragraph after Backspace and reports an empty line in between.
    /// Returns false when the app does not grant the read.
    fn sync_now(&self, ctx: &ITfContext) -> bool {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        self.edit(ctx, false, move |ec| {
            let before = match edit::selection(&ctx2, ec)? {
                Some(sel) if at_word_end(&sel, ec)? => edit::text_before(&sel, ec, LEAD_READ)?,
                _ => return Ok(()),
            };
            sync_word(&mut this.inner.borrow_mut(), &before);
            Ok(())
        })
    }

    /// A letter typed with the caret inside a word, after a move put it
    /// there: plans `retone_plan` when the key changes only the word's tone
    /// mark, or takes back the tone the same key just gave. Fields that
    /// report stale text after the caret, hide their text, ask not to be
    /// learned from, or run code or a terminal keep the letter as typed.
    fn plan_retone(&self, ctx: &ITfContext, ch: char) -> bool {
        let id = ctx_id(ctx);
        {
            let inner = self.inner.borrow();
            if !inner.caret_gate.placed(clicks_now()) || inner.ignore_after_caret || inner.slash.raw() || inner.hidden.contains(&id) {
                return false;
            }
        }
        if is_imm_emulated(ctx) || config::code_editor() || self.web_terminal_here() || self.private_here(ctx) {
            return false;
        }
        // Addresses, numbers and passwords hold no words to retone
        // (Chromium's address bar edits in place).
        if self.field_has_scope(ctx, &NO_RETYPE_SCOPES) != Some(false) {
            return false;
        }
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let granted = self.edit(ctx, false, move |ec| {
            // Other selections would be lost to the caret put back.
            if edit::selection_count(&ctx2, ec)? != 1 {
                return Ok(());
            }
            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
            if !edit::is_empty(&sel, ec)? {
                return Ok(());
            }
            let Some((read, caret, prev, next)) = read_word_around(&sel, ec)? else { return Ok(()) };
            if wingosen_typing::digit_beside_digits(ch, prev, next) {
                return Ok(());
            }
            let mut word = read.clone();
            {
                let inner = this.inner.borrow();
                let sent = inner
                    .retoned
                    .as_ref()
                    .filter(|l| l.ctx == id && l.clicks != CLICKS_UNKNOWN && l.clicks == clicks_now())
                    .filter(|l| matches!(l.left, Left::Keys(sent) if sent.elapsed() < KEYS_SHOWN));
                if let Some(l) = sent {
                    if !l.word.shown_as(&word, caret) {
                        config::detail("retone: the page shows another word or caret, letter typed");
                        return Ok(());
                    }
                    word.clone_from(&l.word.new);
                }
            }
            let late = (word != read).then(|| word.clone());
            let units = |w: &str, chars: usize| w.chars().take(chars).map(char::len_utf16).sum::<usize>();
            let again = {
                let inner = this.inner.borrow();
                inner
                    .retoned
                    .as_ref()
                    .filter(|l| {
                        l.ctx == id
                            && l.clicks != CLICKS_UNKNOWN
                            && l.clicks == clicks_now()
                            && match &l.left {
                                Left::At(at) => unsafe { sel.IsEqualStart(ec, at, TF_ANCHOR_START) }.is_ok_and(|b| b.as_bool()),
                                Left::Window(..) => false,
                                Left::Keys(_) => true,
                            }
                    })
                    .and_then(|l| l.word.again(ch, &word, caret))
            };
            let at = unsafe { sel.Clone()? };
            unsafe { at.Collapse(ec, TF_ANCHOR_START)? };
            let (before, after) = (read.chars().take(caret).collect(), read.chars().skip(caret).collect());
            let (new, caret, retoned) = match again {
                Some(old) => {
                    let caret = units(&old, caret + 1);
                    (old, caret, None)
                }
                None => {
                    let Some(new) = wingosen_typing::retone_in_word(&word, ch) else { return Ok(()) };
                    let retoned = Retoned { key: ch, old: word, new: new.clone(), caret };
                    let caret = units(&new, caret);
                    (new, caret, Some(retoned))
                }
            };
            let plan = RetonePlan { ctx: id, at, before, after, new, caret, retoned, late };
            // Counts only, never the text.
            config::detail(&format!(
                "retone: planned, {} chars before the caret, {} after, {}",
                plan.before.chars().count(),
                plan.after.chars().count(),
                if plan.retoned.is_some() { "tone" } else { "taken back" }
            ));
            this.inner.borrow_mut().retone_plan = Some(plan);
            Ok(())
        });
        granted && self.inner.borrow().retone_plan.is_some()
    }

    /// `plan_retone` in a plain multiline Edit control (Notepad before
    /// Windows 11), read and written through its window.
    fn plan_window_retone(&self, ctx: &ITfContext, ch: char) -> Option<Plan> {
        let hwnd = imm::focus().filter(|h| imm::is_plain_edit(*h))?;
        {
            let inner = self.inner.borrow();
            if !inner.caret_gate.placed(clicks_now()) || inner.ignore_after_caret || inner.slash.raw() || inner.cap_now {
                return None;
            }
        }
        if !self.wants_window(ctx) || self.has_queue(ctx) || self.private_here(ctx) {
            return None;
        }
        let (feed, around) = self.window_retone(ctx, hwnd, ch)?;
        let mut inner = self.inner.borrow_mut();
        inner.retone_claimed = true;
        inner.window_retoning = Some((feed.caret(), around));
        Some(Plan::WindowRetone(ch, hwnd.0 as usize))
    }

    /// What a tone key does to the word around an Edit control's caret, with
    /// the text it was read from.
    fn window_retone(&self, ctx: &ITfContext, hwnd: HWND, ch: char) -> Option<(imm::Feed, wingosen_typing::Around)> {
        // Asked at the write too: the app may have made it read-only since.
        if !imm::edit_takes_back(hwnd) {
            return None;
        }
        let feed = self.window_feed(hwnd).filter(|f| f.is_edit_control() && !f.has_selection())?;
        let inner = self.inner.borrow();
        let last = inner.retoned.as_ref().filter(|l| {
            l.ctx == ctx_id(ctx)
                && l.clicks != CLICKS_UNKNOWN
                && l.clicks == clicks_now()
                && matches!(l.left, Left::Window(h, caret) if h == hwnd.0 as usize && caret == feed.caret())
        });
        let around = wingosen_typing::retone_around(&feed.before(), &feed.after(), ch, last.map(|l| &l.word))?;
        Some((feed, around))
    }

    /// Writes what `plan_window_retone` planned, read again: the text may have
    /// changed or the caret moved since. False leaves the letter to the app.
    fn retone_in_window(&self, ctx: &ITfContext, hwnd: HWND, ch: char) -> bool {
        let units = |s: &str| s.encode_utf16().count();
        let planned = self.inner.borrow_mut().window_retoning.take();
        let same = |(feed, around): &(imm::Feed, _)| planned.as_ref().is_some_and(|(caret, a)| *caret == feed.caret() && a == around);
        let written = self.window_retone(ctx, hwnd, ch).filter(same).and_then(|(feed, around)| {
            let start = feed.caret() - units(&around.before);
            let old = format!("{}{}", around.before, around.after);
            let caret = around.new.chars().take(around.caret).map(char::len_utf16).sum::<usize>();
            imm::replace_around_in_edit(hwnd, &feed, start, &old, &around.new, caret).then_some((around.retoned, start + caret))
        });
        let mut inner = self.inner.borrow_mut();
        inner.retoned = None;
        let Some((retoned, caret)) = written else {
            config::detail("retone: the word changed or the window is full, letter left to the app");
            inner.caret_gate.typed(clicks_now());
            return false;
        };
        config::detail("retone: written through the window");
        // The word before the caret is no longer the one the keys typed.
        inner.word.moved();
        inner.expect = None;
        inner.window_back_at = None;
        match retoned {
            Some(word) => {
                let left = Left::Window(hwnd.0 as usize, caret);
                inner.retoned = Some(LastRetone { ctx: ctx_id(ctx), clicks: clicks_now(), word, left });
            }
            // The letter is typed: the next one is typed on.
            None => inner.caret_gate.typed(clicks_now()),
        }
        true
    }

    /// Whether a word around the caret can be rewritten on the composition
    /// route: in Word through TSF, in a browser's pages with keys. Not while
    /// Shift is held there, which would make the keys sent select and cut.
    fn retones_composed(&self, ctx: &ITfContext) -> bool {
        self.rewrites_committed(ctx)
            || (((config::browser_process() && self.inner.borrow().chromium_composes) || self.firefox_composes())
                && !is_imm_emulated(ctx)
                && !key_down(VK_SHIFT.0))
    }

    /// Writes a planned retone on a composition route, with no composition
    /// open; false leaves the letter to a composition of its own.
    fn retone_composed(&self, ctx: &ITfContext) -> bool {
        let Some(plan) = self.inner.borrow_mut().retone_plan.take() else { return false };
        let done = if plan.ctx != ctx_id(ctx) || self.inner.borrow().composition.is_some() {
            false
        } else if self.rewrites_committed(ctx) {
            self.retone_styled(ctx, plan)
        } else {
            self.retone_with_keys(ctx, plan)
        };
        if !done {
            self.inner.borrow_mut().caret_gate.typed(clicks_now());
        }
        done
    }

    /// `retone_composed` in Word, the clipboard kept around the edit: Word
    /// copies text an input method edits.
    fn retone_styled(&self, ctx: &ITfContext, plan: RetonePlan) -> bool {
        crate::convert_key::settle_kept();
        // A conversion running would take Word's copy for the user's.
        let kept = match (!crate::convert_key::running()).then(crate::convert_key::keep_clipboard_typing) {
            Some(Ok(kept)) => kept,
            _ => {
                config::log("retone: clipboard cannot be kept, letter typed");
                return false;
            }
        };
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let did = Rc::new(Cell::new(Rewrite::NotWritten));
        let did2 = did.clone();
        self.edit(ctx, true, move |ec| {
            if caret_is_at(&ctx2, ec, &plan.at) {
                did2.set(this.write_retone(&ctx2, ec, How::Styled, plan));
            }
            Ok(())
        });
        // Word may copy text it then refuses to edit.
        if did.get() == Rewrite::NotWritten {
            crate::convert_key::drop_kept();
        } else {
            crate::convert_key::after_typing_edit(kept);
        }
        did.get().written()
    }

    /// `retone_composed` in a browser's page, which takes no edit after the
    /// caret: the letters from the caret to the one that changes are written
    /// again with keys sent to the window, as `type_in_composition` rewrites
    /// text before a composition.
    fn retone_with_keys(&self, ctx: &ITfContext, plan: RetonePlan) -> bool {
        let late = plan.late.is_some();
        let old = plan.late.unwrap_or_else(|| format!("{}{}", plan.before, plan.after));
        let from = plan.before.chars().count();
        // A tone taken back types its key after the word is as it was: a
        // field that is full refuses only that letter.
        let (new, typed) = match &plan.retoned {
            Some(_) => (plan.new, None),
            None => {
                let typed = plan.new.chars().nth(from);
                (plan.new.chars().take(from).chain(plan.new.chars().skip(from + 1)).collect(), typed)
            }
        };
        let Some(keys) = wingosen_typing::key_edit(&old, &new, from) else { return false };
        let Some(hwnd) = imm::focus() else { return false };
        let ctx2 = ctx.clone();
        let same = Rc::new(Cell::new(false));
        let same2 = same.clone();
        let (at, before, after) = (plan.at, plan.before, plan.after);
        // A late page may have caught up since the plan.
        let caught_up = late.then(|| (old.chars().take(from).collect::<String>(), old.chars().skip(from).collect::<String>()));
        self.edit(ctx, false, move |ec| {
            let shows = |before: &str, after: &str| crate::in_place::word_around(&ctx2, ec, before, after).map(|w| w.is_some());
            let shown = shows(&before, &after)?
                || match &caught_up {
                    Some((before, after)) => shows(before, after)?,
                    None => false,
                };
            same2.set(shown && caret_is_at(&ctx2, ec, &at));
            Ok(())
        });
        if !same.get() {
            config::detail("retone: the word or caret changed, letter typed");
            return false;
        }
        imm::send_backspaces(hwnd, keys.backspaces);
        imm::send_deletes(hwnd, keys.deletes);
        imm::send_chars(hwnd, &keys.insert);
        imm::send_arrows(hwnd, false, keys.left);
        if let Some(c) = typed {
            imm::send_chars(hwnd, c.encode_utf8(&mut [0; 4]));
        }
        config::detail(&format!(
            "retone: keys sent, {} before and {} after the caret",
            keys.backspaces, keys.deletes
        ));
        let mut inner = self.inner.borrow_mut();
        inner.word.moved();
        inner.recall = None;
        let left = Left::Keys(std::time::Instant::now());
        inner.retoned = plan.retoned.map(|word| LastRetone { ctx: plan.ctx, clicks: clicks_now(), word, left });
        if inner.retoned.is_none() {
            inner.caret_gate.typed(clicks_now());
        }
        true
    }

    /// Writes a planned retone inside the edit session `ec`. When the word
    /// around the caret was left as it was, the letter goes to the app.
    fn write_retone(&self, ctx: &ITfContext, ec: u32, how: How, plan: RetonePlan) -> Rewrite {
        let written = crate::in_place::rewrite_word(ctx, ec, how, &plan.before, &plan.after, &plan.new, plan.caret);
        let mut inner = self.inner.borrow_mut();
        inner.retoned = None;
        let written = match written {
            Ok(w) => w,
            Err(e) => {
                config::log(&format!("retone: not written: {e:?}"));
                Rewrite::NotWritten
            }
        };
        if !written.written() {
            config::detail(if written == Rewrite::Unchanged {
                "retone: the field kept the word, letter left to the app"
            } else {
                "retone: the word changed, letter left to the app"
            });
            inner.caret_gate.typed(clicks_now());
            return written;
        }
        // The word before the caret is no longer the one the keys typed.
        inner.word.moved();
        inner.expect = None;
        inner.back_at = None;
        inner.seed_next = None;
        if written == Rewrite::Done {
            config::detail("retone: written");
            // The field shows what it was given: it takes in-place edits.
            if how == How::InPlace {
                inner.verified.insert(plan.ctx);
            }
            let caret = edit::selection(ctx, ec).ok().flatten().and_then(|sel| {
                let c = unsafe { sel.Clone() }.ok()?;
                unsafe { c.Collapse(ec, TF_ANCHOR_START) }.ok()?;
                Some(c)
            });
            match (plan.retoned, caret) {
                (Some(word), Some(caret)) => {
                    inner.retoned = Some(LastRetone { ctx: plan.ctx, clicks: clicks_now(), word, left: Left::At(caret) });
                }
                (Some(_), None) => {}
                // The letter is typed: the next one is typed on.
                (None, _) => inner.caret_gate.typed(clicks_now()),
            }
        } else {
            config::log("retone: written, the word or caret reads back otherwise");
            inner.caret_gate.typed(clicks_now());
        }
        written
    }

    /// IMM32 apps that do not report their text (Java: Swing, IntelliJ) keep
    /// a typed letter in the stand-in context only until they take it, so
    /// the in-place probe reads it back and later letters find no word. They
    /// get a composition from the first letter, as Microsoft's Telex uses.
    fn check_hidden_text(&self, ctx: &ITfContext) {
        let id = ctx_id(ctx);
        {
            let mut inner = self.inner.borrow_mut();
            if inner.mode != EditMode::Auto || !inner.imm_checked.insert(id) {
                return;
            }
        }
        if is_imm_emulated(ctx) && imm::focus().and_then(imm::document_feed).is_none() {
            config::log("imm: window hides its text");
            self.refuse_in_place(ctx);
        }
    }

    /// Whether to try rewriting words through the app's window. Transitory
    /// contexts come from IMM32 apps (Notepad++) and from Chromium (Edge, VS
    /// Code); the window path is used where the window answers, see `plan_imm`.
    /// Follows a Backspace the app takes on the window route, where the word
    /// is otherwise read only at letters and word ends: the word left after
    /// it, emptied or another word reached, is seen as such.
    /// Brings the word in step with what the last Backspace left, read after
    /// the app handled it: a Backspace bound to something else (scrolling)
    /// leaves the text, and its keys, as they were. One Backspace at a time
    /// keeps the keys of the letters left.
    fn follow_window_backspace(&self) {
        let Some(hwnd) = imm::focus() else { return };
        let Some(feed) = self.window_feed(hwnd) else { return };
        // A SendInput rewrite's Backspaces come back as keys, and nothing
        // tells them from the user's (another key may arrive first). Edit
        // controls rewrite without keys, so theirs are the user's.
        if self.inner.borrow().transitory == Transitory::SendInput && !feed.is_edit_control() {
            return;
        }
        // Across a line start the line changes, which `check_document` sees.
        let before = feed.before();
        let mut inner = self.inner.borrow_mut();
        check_document(&mut inner, hwnd);
        sync_word(&mut inner, &before);
    }

    /// The window's document feed, brought up to the last key where the window
    /// draws its own field and may answer with what an earlier frame showed.
    /// Waiting for it does not help: Opencode's text follows once it is done
    /// with the key in hand.
    fn window_feed(&self, hwnd: HWND) -> Option<imm::Feed> {
        let feed = imm::document_feed(hwnd)?;
        // Another way of writing gives the app its own answer back.
        if !draws_own_field(&feed, hwnd) || self.inner.borrow().transitory != Transitory::MessageChars {
            return Some(feed);
        }
        let seen = feed.before();
        let place = clickwatch::start().then(|| (hwnd.0 as usize, clickwatch::presses()));
        let text = self.inner.borrow_mut().late.read(place, now_ms(), seen.clone());
        if text == seen {
            return Some(feed);
        }
        config::detail("feed: a frame late, text taken from the keys");
        Some(feed.with_before(&text))
    }

    /// Learns from the first edits whether the window's answers are late.
    fn ask_if_late(&self, hwnd: HWND, feed: &imm::Feed) {
        if draws_own_field(feed, hwnd) && self.inner.borrow().late.asks() && self.window_feed(hwnd).is_some() {
            self.inner.borrow_mut().late.asked();
        }
    }

    /// Tells `window_feed` what a key does to the text: `passed` to the app,
    /// or written by us, which the writer tells.
    fn note_late(&self, vk: usize, passed: bool) {
        if is_toggle_or_shift(vk) {
            return;
        }
        let typed = letter_for(vk).or_else(|| is_printable(vk).then(|| typed_char(vk)).flatten()).filter(|_| !modifier_down());
        // Shift+Space may be an editor command.
        let typed = typed.filter(|c| *c != ' ' || !key_down(VK_SHIFT.0));
        let mut inner = self.inner.borrow_mut();
        match typed {
            Some(c) if passed => inner.late.wrote(now_ms(), 0, c.encode_utf8(&mut [0; 4])),
            Some(_) => {}
            // Enter with a word to write first: forgotten once it is written.
            None if !passed && vk == VK_RETURN.0 as usize => {}
            None if passed && vk == VK_BACK.0 as usize && !modifier_down() => inner.late.wrote(now_ms(), 1, ""),
            None => inner.late.forget(),
        }
    }

    fn wants_window(&self, ctx: &ITfContext) -> bool {
        let inner = self.inner.borrow();
        inner.transitory != Transitory::Off
            && match inner.route {
                Route::Transitory => is_transitory(ctx),
                Route::Emulated => is_imm_emulated(ctx),
            }
    }

    /// Plans a letter through the app's window. None when the window does
    /// not report its text (Edge): the context then takes the TSF path.
    fn plan_imm(&self, ctx: &ITfContext, ch: char) -> Option<Plan> {
        let hwnd = imm::focus()?;
        let Some(feed) = self.window_feed(hwnd) else {
            config::detail("imm: no document feed, TSF path");
            return None;
        };
        // Only the text before the caret is used: VS Code's feed keeps stale
        // text after the caret (measured 2026-12-04, VS Code 1.149).
        let before = feed.before();
        let mut inner = self.inner.borrow_mut();
        inner.via_window.insert(ctx_id(ctx));
        check_document(&mut inner, hwnd);
        if trailing_word(&before).is_none() {
            return Some(Plan::Pass);
        }
        sync_word(&mut inner, &before);
        // An auto capital: passed on, the key would type its lowercase letter.
        let capital = inner.cap_now && feed.is_edit_control();
        Some(if capital || inner.word.would_change(ch) { Plan::Imm(ch) } else { Plan::Pass })
    }

    /// Plans Space or punctuation through the app's window: sent with the
    /// word when ending it changes it. None as in `plan_imm`.
    fn plan_imm_end(&self, ctx: &ITfContext, c: char) -> Option<Plan> {
        let hwnd = imm::focus()?;
        let feed = self.window_feed(hwnd)?;
        let before = feed.before();
        let mut inner = self.inner.borrow_mut();
        inner.via_window.insert(ctx_id(ctx));
        check_document(&mut inner, hwnd);
        if trailing_word(&before).is_none() || !check_clicks(&mut inner) || !imm_end_safe(&inner, &feed, hwnd) {
            return Some(Plan::Pass);
        }
        sync_word(&mut inner, &before);
        // Backspace right after can take back dropped keys, an abbreviation
        // or a guess (`plan_window_take_back`) in Scintilla and in most
        // multiline Edit controls; the others get only the rewrites that
        // need no take-back (English words, macros).
        let takes_back = !feed.is_edit_control() || imm::edit_takes_back(hwnd);
        inner.word.set_drop_tail(takes_back);
        inner.word.set_gives_back(takes_back);
        inner.word.set_guess_writes(takes_back);
        Some(if inner.word.end_changes(c) { Plan::Imm(c) } else { Plan::Pass })
    }

    /// Plans a word end, or Enter, that expands a macro in a window that
    /// draws its own fields. None leaves the key to the other routes.
    fn plan_drawn_macro(&self, vk: usize) -> Option<Plan> {
        let end = match vk {
            _ if vk == VK_RETURN.0 as usize => None,
            // Shift+Space may be an editor command.
            0x20 if key_down(VK_SHIFT.0) => return None,
            _ => Some(word_end_char(vk)?),
        };
        let hwnd = imm::focus().filter(|h| !imm::is_scintilla(*h) && !imm::is_edit_class(*h))?;
        let feed = self.window_feed(hwnd)?;
        let before = feed.before();
        let mut inner = self.inner.borrow_mut();
        if trailing_word(&before).is_none_or(str::is_empty) || !check_clicks(&mut inner) || !drawn_macro_safe(&inner, &feed, hwnd) {
            return None;
        }
        sync_word(&mut inner, &before);
        inner.word.set_guess_writes(false);
        inner.word.end_expands(end).then_some(end.map_or(Plan::ImmLine, Plan::Imm))
    }

    /// Plans Enter through the app's window: the word is rewritten first
    /// when Enter changes it. None as in `plan_imm`.
    fn plan_imm_line(&self, ctx: &ITfContext) -> Option<Plan> {
        let hwnd = imm::focus()?;
        let feed = self.window_feed(hwnd)?;
        let before = feed.before();
        let mut inner = self.inner.borrow_mut();
        inner.via_window.insert(ctx_id(ctx));
        check_document(&mut inner, hwnd);
        if trailing_word(&before).is_none() || !check_clicks(&mut inner) || !imm_end_safe(&inner, &feed, hwnd) {
            return Some(Plan::Pass);
        }
        sync_word(&mut inner, &before);
        Self::set_line_end_flags(&mut inner, &feed, hwnd);
        Some(if inner.word.line_end_changes() { Plan::ImmLine } else { Plan::Pass })
    }

    /// What Enter may write through the window: chat abbreviations and
    /// guesses where Space writes them. Enter drops no keys and cannot be
    /// taken back.
    fn set_line_end_flags(inner: &mut Inner, feed: &imm::Feed, hwnd: HWND) {
        let writes = !feed.is_edit_control() || imm::edit_takes_back(hwnd);
        inner.word.set_drop_tail(false);
        inner.word.set_gives_back(writes);
        inner.word.set_guess_writes(writes);
    }

    /// Puts `insert` in place of the last `del_chars` characters of `word` in
    /// a window that draws its own field, as keys the window handles before
    /// this returns.
    fn write_drawn(&self, hwnd: HWND, word: &str, del_chars: usize, insert: &str) {
        imm::send_backspaces(hwnd, utf16_len_of_last_chars(word, del_chars));
        imm::send_chars(hwnd, insert);
        self.inner.borrow_mut().late.wrote(now_ms(), del_chars, insert);
    }

    /// Enter through the app's window: the word is rewritten as Enter ends
    /// it, if it still is one that changes. The key itself is left to the
    /// app either way.
    fn end_line_in_window(&self) {
        let done = (|| {
            let hwnd = imm::focus()?;
            let feed = self.window_feed(hwnd)?;
            let text = feed.before();
            let before = trailing_word(&text)?;
            let new = {
                // Planned on an earlier feed: the word here must still be one
                // Enter changes.
                let mut inner = self.inner.borrow_mut();
                check_document(&mut inner, hwnd);
                let drawn = draws_own_field(&feed, hwnd);
                let safe = check_clicks(&mut inner) && if drawn { drawn_macro_safe(&inner, &feed, hwnd) } else { imm_end_safe(&inner, &feed, hwnd) };
                sync_word(&mut inner, &text);
                if !drawn {
                    Self::set_line_end_flags(&mut inner, &feed, hwnd);
                }
                if !safe || !(if drawn { inner.word.end_expands(None) } else { inner.word.line_end_changes() }) {
                    return None;
                }
                // Previewed: typed into the engine only once the edit is
                // made, or a skipped edit would count an abbreviation as used.
                inner.word.end_line()
            };
            let (del_chars, insert) = suffix_edit(before, &new);
            let delete = utf16_len_of_last_chars(before, del_chars);
            let written = if feed.is_edit_control() {
                // Room for the line break too: Enter must still type it.
                imm::edit_fits(hwnd, &feed, delete, &format!("{insert}\r\n"))
                    && imm::replace_in_edit(hwnd, &feed, delete, insert)
            } else if draws_own_field(&feed, hwnd) {
                self.write_drawn(hwnd, before, del_chars, insert);
                true
            } else if imm::scintilla_changeable(hwnd, del_chars) {
                imm::scintilla_undo_group(hwnd, true);
                imm::scintilla_replace_before(hwnd, del_chars, insert);
                imm::scintilla_undo_group(hwnd, false);
                true
            } else {
                false
            };
            if written {
                self.inner.borrow_mut().word.type_line_end(before);
            }
            Some(written)
        })();
        config::detail(match done {
            Some(true) => "line end: word rewritten through the window",
            Some(false) => "line end: rewrite does not fit, left to the app",
            None => "line end: no change here, left to the app",
        });
        // The line break moves the caret to a new line.
        let mut inner = self.inner.borrow_mut();
        inner.word.moved();
        inner.set_lock_boundary(false);
        inner.window_back_at = None;
        inner.expect = None;
    }

    /// Backspace in Scintilla or a multiline Edit control right after a
    /// Space that dropped keys, with the text before the caret still as that
    /// Space left it. None leaves the key to the other routes.
    fn plan_window_take_back(&self, ctx: &ITfContext) -> Option<Plan> {
        let hwnd = imm::focus()?;
        let routed = self.wants_window(ctx)
            && self.inner.borrow().transitory == Transitory::MessageChars
            && (imm::is_scintilla(hwnd) || (imm::is_edit_class(hwnd) && imm::edit_takes_back(hwnd)));
        let feed = if routed { self.window_feed(hwnd) } else { None };
        let mut inner = self.inner.borrow_mut();
        let here = feed.as_ref().is_some_and(|feed| {
            window_back_here(&inner, hwnd, feed) && imm_end_safe(&inner, feed, hwnd)
        });
        if !here || !check_clicks(&mut inner) || !inner.word.can_take_back() {
            config::detail("take back: window text not as the Space left it");
            return None;
        }
        let (document, _) = imm::window_caret(hwnd)?;
        Some(Plan::WindowTakeBack(hwnd.0 as usize, document))
    }

    /// Brings back the keys the last Space dropped, through the window.
    /// False leaves the Backspace to the app.
    fn take_back_in_window(&self, hwnd: HWND) -> bool {
        let edit = Some(hwnd).and_then(|hwnd| {
            let feed = self.window_feed(hwnd)?;
            // Checked again: a plugin may have moved the caret, or added a
            // selection or another caret, since the plan.
            {
                let inner = self.inner.borrow();
                if !window_back_here(&inner, hwnd, &feed) || !imm_end_safe(&inner, &feed, hwnd) {
                    return None;
                }
            }
            let before = feed.before();
            let (del_chars, insert) = self.inner.borrow_mut().word.take_back(&before)?;
            // A protected character would stop the deletion part way, and the
            // keys would land after what is left; an Edit control at its
            // length limit would insert only part.
            let units = utf16_len_of_last_chars(&before, del_chars);
            let fits = if feed.is_edit_control() {
                imm::edit_fits(hwnd, &feed, units, &insert)
            } else {
                imm::scintilla_changeable(hwnd, del_chars)
            };
            if !fits {
                // The word was reopened for an edit that is not made.
                self.inner.borrow_mut().word.take_back_failed();
                return None;
            }
            Some((hwnd, feed, del_chars, units, insert))
        });
        let mut inner = self.inner.borrow_mut();
        // One Backspace only, taken back or not: a later one deletes.
        inner.word.forget_take_back();
        inner.window_back_at = None;
        let Some((hwnd, feed, del_chars, units, insert)) = edit else {
            config::detail("take back: field changed, left to the app");
            return false;
        };
        // The word comes back as typed, so the Backspace is not the app's:
        // nothing to follow at the next key.
        inner.window_back = false;
        drop(inner);
        if feed.is_edit_control() {
            // One undo step, the Edit control's only one: Ctrl+Z right after
            // undoes the take-back.
            imm::replace_in_edit(hwnd, &feed, units, &insert);
        } else {
            imm::scintilla_undo_group(hwnd, true);
            imm::scintilla_replace_before(hwnd, del_chars, &insert);
            imm::scintilla_undo_group(hwnd, false);
        }
        config::detail("take back: keys brought back through the window");
        true
    }

    /// Sends one character the way `type_imm` sends text, where that needs
    /// no document feed.
    fn send_plain_imm(&self, ctx: &ITfContext, hwnd: HWND, ch: char) -> bool {
        let text = ch.to_string();
        let variant = self.inner.borrow().transitory;
        config::detail(&format!("imm {variant:?}: word unreadable, separator sent as it is"));
        match variant {
            Transitory::Message | Transitory::Reconvert => self.commit_text(ctx, &text),
            Transitory::MessageChars => {
                imm::send_chars(hwnd, &text);
                true
            }
            Transitory::SendInput => imm::send_input(0, &text),
            _ => false,
        }
    }

    fn type_imm(&self, ctx: &ITfContext, ch: char) -> bool {
        let start = std::time::Instant::now();
        let Some(hwnd) = imm::focus() else { return false };
        let separator = self.inner.borrow_mut().word.is_word_end(ch);
        let feed = self.window_feed(hwnd);
        let before = feed.as_ref().map(|f| f.before()).unwrap_or_default();
        let (Some(feed), Some(word)) = (feed.as_ref(), trailing_word(&before)) else {
            // Claimed, a separator must still arrive: IMM32 apps may not
            // get the key back. Sent as it is, without the word.
            return separator && self.send_plain_imm(ctx, hwnd, ch);
        };
        // Set when a word end rewrites the word, not just types the separator.
        let mut rewrite = false;
        let new = {
            let mut inner = self.inner.borrow_mut();
            if inner.word.is_word_end(ch) {
                // Planned on an earlier feed: the word here must still be one
                // ending changes. Else the key is sent as it is: once claimed,
                // IMM32 apps may not get it back.
                check_document(&mut inner, hwnd);
                let drawn = draws_own_field(feed, hwnd);
                let safe = check_clicks(&mut inner) && if drawn { drawn_macro_safe(&inner, feed, hwnd) } else { imm_end_safe(&inner, feed, hwnd) };
                sync_word(&mut inner, &before);
                // Text styled as protected refuses deletion: previewed first,
                // so a word left alone keeps its keys.
                // An Edit control at its length limit refuses the edit: the
                // engine must not count a fix or guess nobody saw.
                let fits = |new: &str| {
                    let (del_chars, insert) = suffix_edit(word, new);
                    if feed.is_edit_control() {
                        imm::edit_fits(hwnd, feed, utf16_len_of_last_chars(word, del_chars), insert)
                    } else if drawn {
                        true
                    } else {
                        imm::scintilla_changeable(hwnd, del_chars)
                    }
                };
                let changes = if drawn { inner.word.end_expands(Some(ch)) } else { inner.word.end_changes(ch) };
                if safe && changes && fits(&inner.word.end_word(ch)) {
                    rewrite = true;
                    inner.word.type_key(ch, word).to_owned()
                } else {
                    format!("{word}{ch}")
                }
            } else {
                inner.word.type_key(ch, word).to_owned()
            }
        };
        let (del_chars, insert) = suffix_edit(word, &new);
        let delete = utf16_len_of_last_chars(word, del_chars);
        // Where the caret must be once the edit is made (Scintilla counts
        // UTF-8 bytes, an Edit control UTF-16 units), so a caret moved
        // during it does not arm a take-back.
        let caret_after = if feed.is_edit_control() {
            Some((0, (feed.caret() - delete + insert.encode_utf16().count()) as isize))
        } else {
            let deleted_bytes: usize = word.chars().rev().take(del_chars).map(char::len_utf8).sum();
            imm::scintilla_caret(hwnd).map(|(doc, pos)| (doc, pos - deleted_bytes as isize + insert.len() as isize))
        };
        let read_us = start.elapsed().as_micros();
        let variant = self.inner.borrow().transitory;
        let done = match variant {
            Transitory::Off => false,
            // A read-only control would ignore the key; EM_REPLACESEL would not.
            _ if feed.is_edit_control() && imm::edit_read_only(hwnd) => true,
            // The word by EM_REPLACESEL, a separator as typed: a field that
            // filters what is typed (file names refuse `/`) still sees it.
            _ if feed.is_edit_control() && separator => {
                let body = insert.strip_suffix(ch).unwrap_or(insert);
                // Claimed, the separator must still arrive: a rewrite that
                // would not fit with it is skipped and the key typed.
                let rewritten = (delete > 0 || !body.is_empty())
                    && imm::edit_fits(hwnd, feed, delete, insert)
                    && imm::replace_in_edit(hwnd, feed, delete, body);
                if rewritten {
                    imm::send_chars(hwnd, &insert[body.len()..]);
                } else {
                    imm::send_chars(hwnd, ch.encode_utf8(&mut [0; 4]));
                }
                true
            }
            _ if feed.is_edit_control() => imm::replace_in_edit(hwnd, feed, delete, insert),
            Transitory::Reconvert => {
                imm::select_before(hwnd, &feed, delete) && self.commit_text(ctx, insert)
            }
            Transitory::Message => {
                imm::send_backspaces(hwnd, delete);
                self.commit_text(ctx, insert)
            }
            Transitory::MessageChars if rewrite && imm::is_scintilla(hwnd) => {
                // The word by editor commands, the separator as typed (it
                // may trigger auto-close or completion), in one undo step.
                let body = insert.strip_suffix(ch).unwrap_or(insert);
                imm::scintilla_undo_group(hwnd, true);
                imm::scintilla_replace_before(hwnd, del_chars, body);
                imm::send_chars(hwnd, &insert[body.len()..]);
                imm::scintilla_undo_group(hwnd, false);
                true
            }
            Transitory::MessageChars => {
                imm::send_backspaces(hwnd, delete);
                imm::send_chars(hwnd, insert);
                true
            }
            Transitory::SendInput => imm::send_input(delete, insert),
        };
        {
            let mut inner = self.inner.borrow_mut();
            if done { inner.late.wrote(now_ms(), del_chars, insert) } else { inner.late.forget() }
        }
        self.ask_if_late(hwnd, feed);
        // Where the Space dropped keys or a letter broke a short word, the
        // Backspace right after brings them back if the text before the caret
        // still ends the same.
        let tail = (done
            && (rewrite || !separator)
            && self.inner.borrow().word.can_take_back()
            && caret_after.is_some()
            && imm::window_caret(hwnd) == caret_after)
            .then(|| self.window_feed(hwnd))
            .flatten()
            .map(|feed| {
                let before = feed.before();
                let start = before.char_indices().rev().nth(LEAD_READ - 1).map_or(0, |(i, _)| i);
                before[start..].to_owned()
            });
        self.inner.borrow_mut().window_back_at = tail.map(|t| (hwnd.0 as usize, caret_after, t));
        // A word end nothing can take back is final, as when a composition
        // ends: the engine learns now that an abbreviation was used, not at
        // a next key that may come after a focus change.
        if done && rewrite {
            let mut inner = self.inner.borrow_mut();
            if !inner.word.can_take_back() && inner.word.is_word_end(ch) {
                // While guessing the sentence goes on; the next key accepts
                // an abbreviation, as a focus change does.
                inner.word.reset_word();
            }
        }
        // Counts and times only: never the text.
        config::detail(&format!(
            "imm {variant:?}: delete {delete}, insert {} units, {}, read {read_us} us, total {} us",
            insert.encode_utf16().count(),
            if done { "done" } else { "FAILED" },
            start.elapsed().as_micros()
        ));
        done
    }

    /// Inserts `text` at the caret of a transitory context: Windows hands it
    /// to the app as the input method's result string.
    fn commit_text(&self, ctx: &ITfContext, text: &str) -> bool {
        if text.is_empty() {
            return true;
        }
        let ctx2 = ctx.clone();
        let text = text.to_owned();
        let done = Rc::new(Cell::new(false));
        let done2 = done.clone();
        let ran = self.edit(ctx, true, move |ec| {
            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
            let after = edit::write_before(ec, &sel, 0, &text, TF_ST_CORRECTION)?;
            // Written: a caret that fails to move does not undo that.
            done2.set(true);
            if let Some(after) = after {
                let _ = edit::set_caret(&ctx2, ec, &after);
            }
            Ok(())
        });
        ran && done.get()
    }

    /// The conversion key's first try, in the apps listed for it: the
    /// selection converted where it stands, through TSF. The user's
    /// clipboard is kept around the edit: Word writes the edited text to it.
    fn convert_in_place(&self, ctx: &ITfContext) -> InPlace {
        if !config::convert_in_place() || is_transitory(ctx) || is_imm_emulated(ctx) || read_only(ctx) {
            return InPlace::Clipboard;
        }
        // The clipboard route then says it is already running.
        if crate::convert_key::running() {
            return InPlace::Clipboard;
        }
        // A conversion just before: its clipboard back first, or Word's copy
        // from it would be kept as the user's.
        crate::convert_key::settle_kept();
        let kept = match crate::convert_key::keep_clipboard() {
            Ok(kept) => kept,
            Err(miss) => return InPlace::Miss(miss),
        };
        let settings = config::convert_settings();
        let ctx2 = ctx.clone();
        let out = Rc::new(RefCell::new(InPlace::Clipboard));
        let out2 = out.clone();
        let ran = self.edit(ctx, true, move |ec| {
            *out2.borrow_mut() = crate::in_place::convert(&ctx2, ec, &settings)?;
            Ok(())
        });
        let out = if ran { out.replace(InPlace::Clipboard) } else { InPlace::Clipboard };
        // Unless the clipboard route comes next, which writes to it itself:
        // also after a miss, as an edit may have been tried.
        if !matches!(out, InPlace::Clipboard) {
            crate::convert_key::after_edit(kept);
        } else {
            crate::convert_key::drop_kept();
        }
        out
    }

    /// Runs `body` in a synchronous edit session, read/write or read-only.
    /// Returns false when the app does not grant one.
    fn edit(&self, ctx: &ITfContext, flags_rw: bool, body: impl FnOnce(u32) -> Result<()> + 'static) -> bool {
        matches!(self.request(ctx, sync_flags(flags_rw), body), Granted::Ran)
    }

    fn request(
        &self,
        ctx: &ITfContext,
        flags: TF_CONTEXT_EDIT_CONTEXT_FLAGS,
        body: impl FnOnce(u32) -> Result<()> + 'static,
    ) -> Granted {
        let tid = self.inner.borrow().tid;
        match unsafe { ctx.RequestEditSession(tid, &EditSession::new(body), flags) } {
            Ok(hr) if hr == TF_E_SYNCHRONOUS => {
                config::detail(&format!("edit session refused: app busy, clipboard {}", crate::convert_key::clip_state()));
                Granted::Busy
            }
            Ok(hr) if hr.is_ok() => Granted::Ran,
            Ok(hr) => {
                config::log(&format!("edit session refused: {hr:?}"));
                Granted::Refused
            }
            Err(e) => {
                config::log(&format!("RequestEditSession failed: {e:?}"));
                Granted::Refused
            }
        }
    }

    /// In English every key is left to the app, but for one that would overtake Vietnamese ones the
    /// app has yet to take.
    fn english_plan(&self, ctx: Option<&ITfContext>, vk: usize) -> Plan {
        // Shift+Space may be an editor command, as at a word end.
        if vk == 0x20 && key_down(VK_SHIFT.0) {
            return Plan::Pass;
        }
        let behind = self.keep_behind(vk, Plan::Pass);
        if behind != Plan::Pass || modifier_down() || !ctx.is_some_and(|ctx| self.has_queue(ctx)) {
            return behind;
        }
        if vk == VK_BACK.0 as usize {
            return Plan::Queue(Queued::Back);
        }
        typed_char(vk).map_or(Plan::Pass, |c| Plan::Queue(Queued::English(c)))
    }

    /// `english_plan`, but for a key that ends a macro for typing English.
    fn plan_english_all(&self, ctx: Option<&ITfContext>, vk: usize) -> Plan {
        self.inner.borrow_mut().paste_edit = None;
        if let Some(ctx) = ctx {
            if !self.english_macros_here(ctx) {
                self.inner.borrow_mut().symbols.forget();
            } else {
                // Letters are followed from a text read before them.
                if letter_for(vk).is_some()
                    && self.inner.borrow().late.is_empty()
                    && is_imm_emulated(ctx)
                    && self.wants_window(ctx)
                    && let Some(hwnd) = imm::focus().filter(|h| !imm::is_scintilla(*h) && !imm::is_edit_class(*h))
                {
                    let _ = self.window_feed(hwnd);
                }
                if let Some(plan) = self.plan_symbol(ctx, vk) {
                    return if self.plan_paste(ctx, vk, plan) { Plan::Paste } else { plan };
                }
            }
        }
        self.english_plan(ctx, vk)
    }

    /// Whether macros may expand here while typing English. As on Linux not
    /// where commands or code are typed, nor in an app where Vietnamese is
    /// always off; nor in a field that turned the keyboard off, as browsers
    /// do for passwords. `plan_symbol` asks about the other private fields.
    fn english_macros_here(&self, ctx: &ITfContext) -> bool {
        if !wingosen_typing::english_macros_on() || config::code_editor() || config::excel() {
            return false;
        }
        {
            let inner = self.inner.borrow();
            if inner.console || inner.sent_keys {
                return false;
            }
        }
        !self.keyboard_off(ctx) && !self.known_game(ctx) && !imm::writes_abbreviation()
    }

    fn has_queue(&self, ctx: &ITfContext) -> bool {
        self.inner.borrow().queued.is_some_and(|(id, n)| id == ctx_id(ctx) && n > 0)
    }

    /// Types a key through an asynchronous edit session, which TSF runs once
    /// the app can take it, in the order requested. Used when the app refuses
    /// a synchronous session: passing the key on instead would type it raw.
    /// Enter, Tab and arrows are not queued and can overtake queued keys.
    fn queue_key(&self, ctx: &ITfContext, key: Queued) -> bool {
        let id = ctx_id(ctx);
        {
            let mut inner = self.inner.borrow_mut();
            let n = match inner.queued {
                Some((qid, n)) if qid == id => n,
                _ => 0,
            };
            if n == 0 {
                config::detail("edit queued: app busy");
            }
            inner.queued = Some((id, n + 1));
        }
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let body = move |ec| {
            this.dequeued(id);
            this.run_queued(&ctx2, ec, key)
        };
        match self.request(ctx, TF_ES_ASYNC | TF_ES_READWRITE, body) {
            Granted::Ran => true,
            _ => {
                self.dequeued(id);
                false
            }
        }
    }

    fn dequeued(&self, id: usize) {
        let mut inner = self.inner.borrow_mut();
        inner.queued = match inner.queued {
            Some((qid, n)) if qid == id && n > 1 => Some((qid, n - 1)),
            Some((qid, _)) if qid == id => None,
            other => other,
        };
    }

    fn run_queued(&self, ctx: &ITfContext, ec: u32, key: Queued) -> Result<()> {
        let Some(sel) = edit::selection(ctx, ec)? else {
            config::log("queued key dropped: no selection");
            return Ok(());
        };
        if matches!(key, Queued::Lock) && keyboard_disabled(ctx) {
            // A tap the field turned the keyboard off before: nothing to lock.
            return Ok(());
        }
        if matches!(key, Queued::Lock) {
            // A tap the app kept waiting is a plain lock: it never swaps the
            // word. A swap must stay in order with every key around it, and
            // keys the app gets (Esc, shortcuts) are not queued.
            self.inner.borrow_mut().word.forget_lock();
            if edit::is_empty(&sel, ec)?
                && let Ok(text) = edit::text_before(&sel, ec, LEAD_READ)
            {
                let composed = self.uses_composition(ctx);
                let mut inner = self.inner.borrow_mut();
                sync_word(&mut inner, &text);
                if lock_shown_word(&mut inner) && composed {
                    inner.after_commit = true;
                    inner.set_lock_boundary(true);
                }
            }
            return Ok(());
        }
        let empty = edit::is_empty(&sel, ec)?;
        if !empty {
            edit::clear(&sel, ec)?;
        }
        let off = keyboard_disabled(ctx);
        let (delete, insert) = match key {
            Queued::English(c) => (0, c.to_string()),
            // The field turned the keyboard off before the app let this key
            // in: it goes in as typed, rewriting nothing.
            Queued::Text(c) | Queued::Letter(c) if off => (0, c.to_string()),
            Queued::Back if empty => {
                self.inner.borrow_mut().word.backspace();
                let before = edit::text_before(&sel, ec, 2)?;
                (before.chars().last().map_or(0, char::len_utf16), String::new())
            }
            Queued::Back | Queued::Lock => (0, String::new()),
            Queued::Text(c) => match self.queued_word_end(ctx, ec, &sel, empty, c)? {
                Some(edit) => edit,
                None => (0, c.to_string()),
            },
            Queued::Letter(ch) if self.inner.borrow_mut().word.is_word_end(ch) => match self.queued_word_end(ctx, ec, &sel, empty, ch)? {
                Some(edit) => edit,
                None => (0, ch.to_string()),
            },
            Queued::Letter(ch) => {
                let mid_word = self.inside_word(&sel, ec, is_word_char)?;
                let text = if empty && !mid_word { edit::text_before(&sel, ec, LEAD_READ)? } else { String::new() };
                match trailing_word(&text) {
                    Some(before) => {
                        sync_word(&mut self.inner.borrow_mut(), &text);
                        let new = self.inner.borrow_mut().word.type_key(ch, before).to_owned();
                        let reach = self.inner.borrow_mut().word.take_reach();
                        match reached(&text, before, reach) {
                            Some(replaced) => {
                                let (del_chars, insert) = suffix_edit(replaced, &new);
                                (utf16_len_of_last_chars(replaced, del_chars), insert.to_owned())
                            }
                            None => {
                                self.inner.borrow_mut().word.field_edit_failed();
                                (0, ch.to_string())
                            }
                        }
                    }
                    None => (0, ch.to_string()),
                }
            }
        };
        // Counts only: never the text.
        config::detail(&format!(
            "queued key ran: delete {delete}, insert {} units",
            insert.encode_utf16().count()
        ));
        edit::replace_before(ctx, ec, &sel, delete, &insert, TF_ST_CORRECTION)
    }

    /// A queued Space or punctuation, run once the edits before it landed:
    /// the delete and insert that end the word when that changes it.
    fn queued_word_end(&self, ctx: &ITfContext, ec: u32, sel: &ITfRange, empty: bool, c: char) -> Result<Option<(usize, String)>> {
        {
            let inner = self.inner.borrow();
            if !empty
                || inner.as_keys
                || !matches!(inner.mode, EditMode::Auto | EditMode::InPlace)
                || !inner.verified.contains(&ctx_id(ctx))
            {
                return Ok(None);
            }
        }
        // Mid-word, as for a letter: the text after the caret goes on.
        if self.inside_word(sel, ec, is_word_char).unwrap_or(true) {
            // Mid-word, or the caret cannot be shown to end the word.
            return Ok(None);
        }
        let Ok(text) = edit::text_before(sel, ec, LEAD_READ) else { return Ok(None) };
        let Some(before) = trailing_word(&text) else { return Ok(None) };
        let mut inner = self.inner.borrow_mut();
        let watched = check_clicks(&mut inner);
        sync_word(&mut inner, &text);
        // A queued Backspace deletes one character: a guess written here
        // could not be taken back.
        inner.word.set_guess_writes(false);
        if !watched || !inner.word.end_changes(c) {
            return Ok(None);
        }
        let new = inner.word.type_key(c, before).to_owned();
        let (del_chars, insert) = suffix_edit(before, &new);
        config::detail("queued word end: changes the word");
        Ok(Some((utf16_len_of_last_chars(before, del_chars), insert.to_owned())))
    }

    /// Types a character that ends or follows a word as it is, at once
    /// where the app allows it: Enter can overtake a queued key.
    fn type_plain(&self, ctx: &ITfContext, c: char) -> bool {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let eaten = Rc::new(Cell::new(false));
        let eaten2 = eaten.clone();
        let granted = self.request(ctx, sync_flags(true), move |ec| {
            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
            if !edit::is_empty(&sel, ec)? {
                // It replaces a selection: the app's job.
                return Ok(());
            }
            // Settles what follows the caret before this character brings up
            // a suggestion.
            let _ = this.inside_word(&sel, ec, is_word_char);
            let before = edit::text_before(&sel, ec, LEAD_READ)?;
            edit::replace_before(&ctx2, ec, &sel, 0, c.encode_utf8(&mut [0; 4]), TF_ST_CORRECTION)?;
            // As in `type_in_place`, an edit may say it worked and change
            // nothing: the app then types the key. A full read may look the
            // same after it.
            let full = before.encode_utf16().count() >= LEAD_READ;
            let back = edit::selection(&ctx2, ec).ok().flatten().and_then(|sel| edit::text_before(&sel, ec, LEAD_READ).ok());
            let unchanged = !full && back.is_some_and(|b| b == before);
            if unchanged {
                config::log("typed by us: edit left the text as it was");
            }
            eaten2.set(!unchanged);
            Ok(())
        });
        match granted {
            Granted::Ran => eaten.get(),
            Granted::Busy => self.queue_key(ctx, Queued::Text(c)),
            Granted::Refused => false,
        }
    }

    fn type_in_place(&self, ctx: &ITfContext, ch: char) -> bool {
        if self.has_queue(ctx) {
            if self.inner.borrow_mut().retone_plan.take().is_some() {
                // Typed as a letter behind the queue.
                self.inner.borrow_mut().caret_gate.typed(clicks_now());
            }
            return self.queue_key(ctx, Queued::Letter(ch));
        }
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let eaten = Rc::new(Cell::new(false));
        let eaten2 = eaten.clone();
        let dropped = Rc::new(Cell::new(false));
        let dropped2 = dropped.clone();
        let firefox = imm::focus().is_some_and(imm::is_mozilla);
        let firefox_bar = firefox && self.field_has_scope(ctx, &URL_SCOPE) == Some(true);
        let granted = self.request(ctx, sync_flags(true), move |ec| {
            let Some(mut sel) = edit::selection(&ctx2, ec)? else {
                config::log("in-place: no selection");
                this.refuse_in_place(&ctx2);
                return Ok(());
            };
            let retone = this.inner.borrow_mut().retone_plan.take();
            if let Some(plan) = retone.filter(|p| p.ctx == ctx_id(&ctx2)) {
                if caret_is_at(&ctx2, ec, &plan.at) {
                    eaten2.set(this.write_retone(&ctx2, ec, How::InPlace, plan).written());
                } else {
                    config::detail("retone: the caret moved since planned, letter left to the app");
                    this.inner.borrow_mut().caret_gate.typed(clicks_now());
                }
                return Ok(());
            }
            if !edit::is_empty(&sel, ec)? && this.inner.borrow_mut().word.is_word_end(ch) {
                // Space or punctuation replaces a selection: the app's job.
                return Ok(());
            }
            // A selection running to the end of the text is an inline
            // suggestion (address bars). Firefox fills it in again as soon as
            // it is deleted, so there it goes in the same edit as the letter.
            let mut suggestion = firefox && !edit::is_empty(&sel, ec)? && edit::char_after(&sel, ec)?.is_none();
            if firefox_bar && this.unselected_suggestion(&sel, ec)? {
                config::detail("in-place: suggestion not selected yet");
                sel = edit::to_end(&sel, ec)?;
                suggestion = true;
            }
            if !edit::is_empty(&sel, ec)? && !suggestion {
                // Elsewhere it is dropped in an edit of its own and the
                // letter typed in a second one: Chromium applies both in one
                // edit with a range one short and leaves the suggestion's
                // last character behind.
                let recent = this.inner.borrow().dropped_at.is_some_and(|t| t.elapsed().as_millis() < 300);
                if edit::char_after(&sel, ec)?.is_none() && !recent {
                    edit::clear(&sel, ec)?;
                    dropped2.set(true);
                } else {
                    config::log("in-place: selection not empty");
                }
                return Ok(());
            }
            if this.inside_word(&sel, ec, is_word_char)? {
                // Mid-word: leave the letter to the app.
                config::detail("in-place: letter after the caret, left to the app");
                return Ok(());
            }
            let text = match edit::text_before(&sel, ec, LEAD_READ) {
                Ok(t) => t,
                Err(e) => {
                    config::log(&format!("in-place: cannot read text: {e:?}"));
                    this.refuse_in_place(&ctx2);
                    return Ok(());
                }
            };
            let before = match trailing_word(&text) {
                Some(w) => w,
                // Starts a word: typed by us too where the app takes passed
                // letters late, see `types_all`.
                None if this.inner.borrow().types_all => "",
                // Or where it moves a key back across the Space before it:
                // the word before is rewritten with it.
                None if {
                    let mut inner = this.inner.borrow_mut();
                    let watched = check_clicks(&mut inner);
                    sync_word(&mut inner, &text);
                    watched && inner.word.moves_back(ch)
                } => "",
                None => {
                    config::detail("in-place: no word before the caret");
                    return Ok(());
                }
            };

            if this.inner.borrow_mut().word.is_word_end(ch) {
                // Planned on an earlier read: the word here must still be
                // one ending changes, else the key goes to the app.
                let mut inner = this.inner.borrow_mut();
                let watched = check_clicks(&mut inner);
                sync_word(&mut inner, &text);
                let shifted = key_down(VK_SHIFT.0);
                inner.word.set_drop_tail(!shifted);
                inner.word.set_gives_back(!(shifted && ch == ' '));
                if !watched || !inner.word.end_changes(ch) {
                    config::detail("word end: no change here, left to the app");
                    return Ok(());
                }
            } else {
                // The word must know the text before it, or the next read
                // takes this letter for one that was there.
                sync_word(&mut this.inner.borrow_mut(), &text);
            }
            let new = this.inner.borrow_mut().word.type_key(ch, before).to_owned();
            this.inner.borrow_mut().back_at = None;
            let reach = this.inner.borrow_mut().word.take_reach();
            let Some(replaced) = reached(&text, before, reach) else {
                config::log("in-place: a move reaches past the text read");
                this.inner.borrow_mut().word.field_edit_failed();
                return Ok(());
            };
            if reach > 0 {
                config::detail(&format!("in-place: key moved back across a Space, {reach} chars before the word"));
            }
            let (del_chars, insert) = suffix_edit(replaced, &new);
            let delete = utf16_len_of_last_chars(replaced, del_chars);
            let written = if suggestion {
                config::detail("in-place: suggestion replaced with the word");
                edit::replace_with_selection(&ctx2, ec, &sel, delete, insert, TF_ST_CORRECTION)
            } else {
                edit::replace_before(&ctx2, ec, &sel, delete, insert, TF_ST_CORRECTION)
            };
            if let Err(e) = written {
                config::log(&format!("in-place edit failed: {e:?}"));
                this.inner.borrow_mut().word.field_edit_failed();
                this.refuse_in_place(&ctx2);
                return Ok(());
            }
            // Read back: an app that ignores the edit or hides its text gets
            // a composition from the next key on. A split word can be longer
            // than a word read before it.
            let read = READ_BACK.max(new.encode_utf16().count());
            let back = match edit::selection(&ctx2, ec)? {
                Some(sel) => edit::text_before(&sel, ec, read).map_err(|_| ()),
                None => Err(()),
            };
            if back.as_ref().is_ok_and(|b| !b.ends_with(&new) && text.ends_with(b.as_str())) {
                // The edit said it worked but changed nothing: as a failed
                // edit, the app types the key, and a move is taken back.
                config::log("in-place: edit left the text as it was");
                this.inner.borrow_mut().word.field_edit_failed();
                this.refuse_in_place(&ctx2);
                return Ok(());
            }
            eaten2.set(true);
            let back = back.unwrap_or_default();
            if back.ends_with(&new) {
                config::detail("in-place: written and read back");
                let can_take_back = this.inner.borrow().word.can_take_back();
                if can_take_back
                    && let Some(sel) = edit::selection(&ctx2, ec)?
                    && let Ok(left) = edit::text_before(&sel, ec, LEAD_READ)
                    && let Ok(caret) = unsafe { sel.Clone() }
                    && unsafe { caret.Collapse(ec, TF_ANCHOR_START) }.is_ok()
                {
                    this.inner.borrow_mut().back_at = Some((ctx_id(&ctx2), left, caret));
                }
                this.inner.borrow_mut().expect = Some(new.clone());
                this.inner.borrow_mut().verified.insert(ctx_id(&ctx2));
            } else {
                config::log(&format!(
                    "read-back mismatch: wrote {} chars, found {}",
                    new.chars().count(),
                    back.chars().count()
                ));
                this.refuse_in_place(&ctx2);
            }
            Ok(())
        });
        if dropped.get() {
            self.inner.borrow_mut().dropped_at = Some(std::time::Instant::now());
            config::detail("in-place: suggestion dropped in its own edit");
            return self.type_in_place(ctx, ch);
        }
        if self.inner.borrow_mut().retone_plan.take().is_some() {
            // Not written: the letter is typed some other way.
            self.inner.borrow_mut().caret_gate.typed(clicks_now());
        }
        match granted {
            Granted::Ran => eaten.get(),
            // Queued, a separator could land after a caret move.
            Granted::Busy if self.inner.borrow_mut().word.is_word_end(ch) => false,
            Granted::Busy => self.queue_key(ctx, Queued::Letter(ch)),
            Granted::Refused => false,
        }
    }

    /// Whether what follows the caret `sel` in Firefox's address bar is a
    /// suggestion it has shown but not selected yet: text that came after a
    /// caret at the end moments ago, with no key or click moving the caret
    /// since. Anything else after the caret is the user's.
    fn unselected_suggestion(&self, sel: &ITfRange, ec: u32) -> Result<bool> {
        if !edit::is_empty(sel, ec)? {
            return Ok(false);
        }
        let follows = edit::char_after(sel, ec)?.is_some();
        let clicks = clicks_now();
        let mut inner = self.inner.borrow_mut();
        // Without the watch a click may have moved the caret unseen.
        if clicks == CLICKS_UNKNOWN || inner.caret_gate.placed(clicks) {
            inner.firefox_end = None;
        }
        Ok(follows && inner.firefox_end.is_some_and(|t| t.elapsed().as_millis() < 1000))
    }

    /// Enter in a context that takes in-place edits: the word is rewritten as
    /// Enter ends it, if it still is one that changes. The key itself is
    /// left to the app either way, so nothing here can lose it.
    fn end_line_in_place(&self, ctx: &ITfContext) {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let granted = self.request(ctx, sync_flags(true), move |ec| {
            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
            if !edit::is_empty(&sel, ec)? || this.inside_word(&sel, ec, is_word_char)? {
                return Ok(());
            }
            let Ok(text) = edit::text_before(&sel, ec, LEAD_READ) else { return Ok(()) };
            let Some(before) = trailing_word(&text) else { return Ok(()) };
            let new = {
                // Planned on an earlier read: the word here must still be one
                // Enter changes.
                let mut inner = this.inner.borrow_mut();
                let watched = check_clicks(&mut inner);
                sync_word(&mut inner, &text);
                inner.word.set_drop_tail(false);
                inner.word.set_gives_back(true);
                if !watched || !inner.word.line_end_changes() {
                    config::detail("line end: no change here, left to the app");
                    return Ok(());
                }
                // Previewed: typed into the engine only once the field shows
                // it, or a rejected edit would count an abbreviation as used.
                inner.word.end_line()
            };
            let (del_chars, insert) = suffix_edit(before, &new);
            let delete = utf16_len_of_last_chars(before, del_chars);
            if let Err(e) = edit::replace_before(&ctx2, ec, &sel, delete, insert, TF_ST_CORRECTION) {
                config::log(&format!("line end: edit failed: {e:?}"));
                return Ok(());
            }
            // Read back, as in place: an app may take the edit and ignore it.
            let read = READ_BACK.max(new.encode_utf16().count());
            let back = match edit::selection(&ctx2, ec)? {
                Some(sel) => edit::text_before(&sel, ec, read).unwrap_or_default(),
                None => String::new(),
            };
            if back.ends_with(&new) {
                this.inner.borrow_mut().word.type_line_end(before);
                config::detail("line end: word rewritten");
            } else {
                config::detail("line end: rewrite not read back");
            }
            Ok(())
        });
        if !matches!(granted, Granted::Ran) {
            config::detail("line end: no edit session, left to the app");
        }
        // The line break moves the caret to a new line.
        let mut inner = self.inner.borrow_mut();
        inner.word.moved();
        inner.set_lock_boundary(false);
        inner.back_at = None;
        inner.expect = None;
    }

    /// Starts watching a letter typed in place, so that `OnEndEdit` can see
    /// it vanish: Univer moves each letter out of its hidden editor at once.
    fn watch_letter(&self, ctx: &ITfContext, vk: usize, plan: Plan) {
        let mut inner = self.inner.borrow_mut();
        let id = ctx_id(ctx);
        let in_place = matches!(plan, Plan::Pass | Plan::Letter(_)) && letter_for(vk).is_some();
        // A browser empties its own address bar on a new tab or a tab switch,
        // and one context serves every tab: taken for a field that hides its
        // text, the bar would underline each word until the browser restarts.
        // In Auto mode only the browser's own fields get here; pages compose.
        let browser_field = config::browser_process() && imm::focus().is_some_and(imm::is_chromium);
        let watched = in_place && !inner.in_formula && !browser_field && inner.mode == EditMode::Auto && !inner.no_in_place.contains(&id);
        let same_word = matches!(inner.watch_letter, Some((w, _)) if w == id) || inner.vanished_word == Some(id);
        if !watched {
            inner.watch_raw.clear();
        } else if let Some(ch) = letter_for(vk) {
            if !same_word {
                inner.watch_raw.clear();
            }
            inner.watch_raw.push(ch);
        }
        inner.vanished_word = None;
        inner.watch_letter = watched.then_some((id, false));
    }

    /// A context whose letter vanished, and whose field is still empty at the
    /// next letter, keeps its text elsewhere: it gets a composition. The
    /// word's letters the app already took are deleted there and typed
    /// again, with this key, so the whole word is composed. Returns whether
    /// this key was replayed and must be eaten.
    fn confirm_vanished(&self, ctx: &ITfContext, vk: usize) -> bool {
        let id = ctx_id(ctx);
        if self.inner.borrow_mut().vanished.take() != Some(id) {
            return false;
        }
        let Some(ch) = letter_for(vk) else { return false };
        let ctx2 = ctx.clone();
        let empty = Rc::new(Cell::new(false));
        let empty2 = empty.clone();
        let ran = self.edit(ctx, false, move |ec| {
            if let Some(sel) = edit::selection(&ctx2, ec)?
                && edit::is_empty(&sel, ec)?
            {
                empty2.set(edit::text_before(&sel, ec, 1)?.is_empty() && edit::char_after(&sel, ec)?.is_none());
            }
            Ok(())
        });
        if !(ran && empty.get()) {
            return false;
        }
        // Clicks are watched so that a word kept from the keys is forgotten
        // when the caret may have moved; without the watch none is kept.
        let watched = clickwatch::start();
        let raw = {
            let mut inner = self.inner.borrow_mut();
            inner.no_in_place.insert(id);
            if watched {
                inner.hidden.insert(id);
            }
            std::mem::take(&mut inner.watch_raw)
        };
        config::log("field took the letter away: context switched to composition");
        if raw.is_empty() {
            return false;
        }
        let replay = format!("{raw}{ch}");
        let sent = imm::send_keys(raw.chars().count(), &replay);
        config::detail(&format!("replayed {} letters: {}", replay.chars().count(), yes_no(sent)));
        sent
    }

    /// A key left to the app (Backspace, arrows, Home/End) may move the
    /// caret back onto a word.
    fn note_caret_key(&self, vk: usize, plan: Plan) {
        self.note_late(vk, plan == Plan::Pass);
        self.note_slash_key(vk);
        // VK_PROCESSKEY and VK_PACKET carry text, ours included (SendInput).
        let types_text = is_printable(vk) || letter_for(vk).is_some() || matches!(vk, 0x08 | 0xE5 | 0xE7);
        // Num Lock, Scroll Lock, volume and media keys leave the caret alone.
        let still = matches!(vk, 0x90 | 0x91 | 0xAD..=0xB3);
        {
            let mut inner = self.inner.borrow_mut();
            // A click is seen at the next key, Ctrl and Shift included: a
            // tap of the lock key counts it as handled.
            // Delete and Ctrl+V may put a letter after the caret as well.
            let edits = wingosen_typing::shortcut_edits(vk, key_down(VK_CONTROL.0), key_down(VK_SHIFT.0));
            if wingosen_typing::moves_caret(vk) || edits || inner.caret_gate.placed(clicks_now()) {
                inner.firefox_end = None;
                if let Some(after) = &mut inner.after_caret {
                    after.moved();
                }
            }
            // A key claimed for a retone: `write_retone` notes what it typed.
            if !std::mem::take(&mut inner.retone_claimed) && !still && !is_toggle_or_shift(vk) {
                inner.retoned = None;
                if wingosen_typing::moves_caret(vk) {
                    inner.caret_gate.moved();
                } else if (types_text && !modifier_down())
                    || wingosen_typing::shortcut_edits(vk, key_down(VK_CONTROL.0), key_down(VK_SHIFT.0))
                {
                    inner.caret_gate.typed(clicks_now());
                }
            }
        }
        // Enter that ends the word first needs it, and its lock boundary, as
        // they are: `OnKeyDown` forgets them once the word is written.
        if matches!(plan, Plan::EndLine | Plan::EndCompositionLine | Plan::ConsoleLine | Plan::Command('\n') | Plan::TerminalLine | Plan::ImmLine) {
            return;
        }
        if !types_text && !still && !is_toggle_or_shift(vk) {
            // A key that may move the caret ends a lock's hold on the next
            // composition, the composition it ends too.
            self.inner.borrow_mut().set_lock_boundary(false);
        }
        if !types_text && !still && !is_toggle_or_shift(vk) && self.inner.borrow().composition.is_none() {
            // Keys that type no text (arrows, Home, Tab, Enter, F3 to find
            // next) may move the caret or select: the word it lands on was
            // not typed with the keys kept so far. A composition's word is
            // kept for recall first (`remember_for_left`).
            self.inner.borrow_mut().word.moved();
        }
        if plan == Plan::Pass && !is_toggle_or_shift(vk) {
            // A Firefox page shows the new line only after a letter typed
            // right behind Enter: that letter must not join the word before.
            let new_line = vk == VK_RETURN.0 as usize && self.firefox_composes();
            let mut inner = self.inner.borrow_mut();
            inner.after_commit = false;
            inner.set_lock_boundary(false);
            inner.seed_next = None;
            if letter_for(vk).is_none() {
                let sep = is_printable(vk) && typed_char(vk).is_some_and(|c| !is_word_char(c)) && !modifier_down();
                inner.expect = sep.then(String::new);
                // An app may show it only after the next letter came (Teams
                // after a paste): that letter must not join the word before.
                inner.after_commit = sep || new_line;
            }
        }
        if plan == Plan::Pass && letter_for(vk).is_none() && self.inner.borrow().as_keys {
            self.own_key(vk);
        } else if modifier_down() && !is_toggle_or_shift(vk) {
            // A shortcut (Ctrl+A, Ctrl+V, Ctrl+Left) may change the field or
            // move the caret unseen. A live composition keeps its word until
            // it is committed.
            let mut inner = self.inner.borrow_mut();
            if inner.composition.is_none() {
                inner.word.moved();
            }
            if inner.as_keys {
                own_forget(&mut inner);
            }
        }
    }

    /// `as_keys`: the key decides from the word wingosen kept, so the word
    /// is checked against the text first.
    fn plan_as_keys(&self, ctx: &ITfContext, ch: char) -> Plan {
        let start = std::time::Instant::now();
        let Some(w) = self.own_word(ctx) else { return Plan::Pass };
        config::detail(&format!("as keys: word read in {} us", start.elapsed().as_micros()));
        let mut inner = self.inner.borrow_mut();
        let inner = &mut *inner;
        inner.own_line.follow(&mut inner.word, &w);
        if inner.word.would_change(ch) {
            config::detail("as keys: letter changes the word");
            Plan::Letter(ch)
        } else {
            own_set(inner, format!("{w}{ch}"));
            inner.own_line.typed(ch);
            Plan::Pass
        }
    }

    /// `as_keys`: Space or punctuation is sent with the word when ending the
    /// word changes it, else left to the app (`own_key` follows it). Backspace
    /// right after a change takes it back.
    fn plan_as_keys_end(&self, ctx: &ITfContext, vk: usize) -> Plan {
        if vk == VK_BACK.0 as usize && !modifier_down() && !read_only(ctx) && self.inner.borrow().word.can_take_back() {
            return if self.shows_own_line(ctx) { Plan::TakeBack } else { Plan::Pass };
        }
        let Some(c) = word_end_char(vk) else { return Plan::Pass };
        if read_only(ctx) {
            return Plan::Pass;
        }
        let Some(w) = self.own_word(ctx) else { return Plan::Pass };
        if w.is_empty() || !self.caret_ends_word(ctx) {
            // A selection (an inline completion) is the app's to replace:
            // keys sent for the word would delete it first. Mid-word, the
            // word goes on after the caret.
            return Plan::Pass;
        }
        let mut inner = self.inner.borrow_mut();
        if !check_clicks(&mut inner) {
            return Plan::Pass;
        }
        let inner = &mut *inner;
        inner.own_line.follow(&mut inner.word, &w);
        // As in `plan_word_end`. A click unseen could leave Backspace to take back another word.
        // Nor where the field turned letters away: the keys sent would erase the text before them.
        let gives_back = inner.own_watch && inner.own_shown && !(c == ' ' && key_down(VK_SHIFT.0));
        inner.word.set_drop_tail(gives_back);
        inner.word.set_gives_back(gives_back);
        inner.word.set_guess_writes(gives_back);
        if inner.word.end_changes(c) {
            config::detail("as keys: word end changes the word");
            Plan::Letter(c)
        } else {
            Plan::Pass
        }
    }

    /// Whether the field shows, right before the caret, what `take_back_as_keys` would erase, with
    /// no click since.
    fn shows_own_line(&self, ctx: &ITfContext) -> bool {
        let clicks = clickwatch::count();
        {
            let mut inner = self.inner.borrow_mut();
            if !inner.own_watch || clickwatch::take() || clicks != inner.own_clicks {
                inner.own_clicks = clicks;
                own_forget(&mut inner);
                return false;
            }
        }
        let text: Rc<RefCell<Option<String>>> = Rc::default();
        let (read, ctx2) = (text.clone(), ctx.clone());
        self.edit(ctx, false, move |ec| {
            if let Some(sel) = edit::selection(&ctx2, ec)?
                && edit::is_empty(&sel, ec)?
            {
                *read.borrow_mut() = Some(edit::text_before(&sel, ec, 2 * READ_BACK)?);
            }
            Ok(())
        });
        let shown = text.borrow_mut().take().is_some_and(|t| self.inner.borrow().own_line.shown_in(&t));
        if !shown {
            config::detail("as keys: the field does not show the word, Backspace left to the app");
        }
        shown
    }

    /// Whether the caret `sel` is inside a word: a letter, by `is_letter`,
    /// follows it. Not read where what follows the caret is stale.
    fn inside_word(&self, sel: &ITfRange, ec: u32, is_letter: fn(char) -> bool) -> Result<bool> {
        if self.inner.borrow().ignore_after_caret {
            return Ok(false);
        }
        let follows = edit::char_after(sel, ec)?.is_some_and(is_letter);
        Ok(match &mut self.inner.borrow_mut().after_caret {
            Some(after) => after.inside_word(follows),
            None => follows,
        })
    }

    /// Whether the context shows a caret with nothing selected and no
    /// letter of the word after it; false when it cannot be read.
    fn caret_ends_word(&self, ctx: &ITfContext) -> bool {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let ends = Rc::new(Cell::new(false));
        let ends2 = ends.clone();
        self.edit(ctx, false, move |ec| {
            if let Some(sel) = edit::selection(&ctx2, ec)? {
                ends2.set(edit::is_empty(&sel, ec)? && !this.inside_word(&sel, ec, is_word_char)?);
            }
            Ok(())
        });
        ends.get()
    }

    /// The word before the caret: the one kept from the keys while the text
    /// shows it or one of its recent states, else the text's. None mid-word
    /// or when the text cannot be read.
    fn own_word(&self, ctx: &ITfContext) -> Option<String> {
        if !self.inner.borrow().own_watch {
            // Without the click watch a click could move the caret unseen.
            let watched = clickwatch::start();
            self.inner.borrow_mut().own_watch = watched;
        }
        // The flag can be taken by another reader (recall); the count cannot.
        let clicks = clickwatch::count();
        if clickwatch::take() || clicks != self.inner.borrow().own_clicks {
            own_forget(&mut self.inner.borrow_mut());
        }
        self.inner.borrow_mut().own_clicks = clicks;
        let ctx2 = ctx.clone();
        let read: Rc<std::cell::RefCell<Option<String>>> = Rc::default();
        let read2 = read.clone();
        self.edit(ctx, false, move |ec| {
            if let Some(sel) = edit::selection(&ctx2, ec)?
                && at_word_end(&sel, ec)?
            {
                let text = edit::text_before(&sel, ec, READ_BACK)?;
                let word = trailing_word(&text).unwrap_or("");
                // A combining mark before the word belongs to a letter before
                // it ("a" and U+0301): the word goes on from there, which this
                // route cannot hold. Its keys go to the app as typed.
                let mark = text[..text.len() - word.len()]
                    .chars()
                    .next_back()
                    .is_some_and(|c| wingosen_typing::joins_word(c) && !is_word_char(c));
                if !mark {
                    *read2.borrow_mut() = Some(word.to_owned());
                }
            }
            Ok(())
        });
        let text = read.borrow_mut().take();
        let mut inner = self.inner.borrow_mut();
        let inner = &mut *inner;
        let fresh = |t: &std::time::Instant| t.elapsed().as_millis() < 1000;
        match (&inner.own, text) {
            (Some(own), Some(text)) if inner.own_watch && (*own == text || inner.own_seen.iter().any(|(w, t)| *w == text && fresh(t))) => {
                let seen = inner.own_seen.iter().map(|(w, t)| (w.as_str(), t.elapsed()));
                inner.own_shown = *own == text || wingosen_typing::shows_soon(seen, &text);
                if *own != text {
                    config::detail("as keys: text not caught up, word kept from the keys");
                }
                Some(own.clone())
            }
            (_, Some(text)) => {
                inner.own_shown = true;
                if inner.own.is_some() {
                    config::detail("as keys: text changed out of sight, word read again");
                }
                own_forget(inner);
                own_set(inner, text.clone());
                Some(text)
            }
            (Some(own), None) if inner.own_sent.is_some_and(|t| t.elapsed().as_millis() < 500) => {
                // The caret may still be inside the word, where the keys
                // just sent stepped over its end.
                inner.own_shown = false;
                config::detail("as keys: text not caught up, word kept from the keys");
                Some(own.clone())
            }
            (_, None) => {
                config::detail("as keys: the word cannot be read at the caret, key left to the app");
                own_forget(inner);
                None
            }
        }
    }

    /// Sends the change a letter makes to the word straight to the window,
    /// handled before the next key: queued keys (SendInput) arrive behind
    /// keys typed meanwhile when the app is slow.
    fn type_as_keys(&self, ch: char) -> bool {
        let Some(before) = self.inner.borrow().own.clone() else { return false };
        let new = self.inner.borrow_mut().word.type_key(ch, &before).to_owned();
        let Some(hwnd) = imm::focus() else { return false };
        // Only the letters that change are retyped: the caret steps over the
        // unchanged end of the word and back. Each deletion and letter is
        // redrawn on its own, so "người" costs one of each, not two.
        let wingosen_typing::KeySteps { skip, delete, insert, seen } = wingosen_typing::key_steps(&before, &new);
        let start = std::time::Instant::now();
        imm::send_arrows(hwnd, false, skip);
        imm::send_backspaces(hwnd, delete);
        imm::send_chars(hwnd, &insert);
        imm::send_arrows(hwnd, true, skip);
        config::detail(&format!(
            "as keys: skip {skip}, delete {delete}, insert {} units, sent in {} us",
            insert.encode_utf16().count(),
            start.elapsed().as_micros()
        ));
        // The app may report the text between those keys too, the caret inside the word.
        let mut inner = self.inner.borrow_mut();
        {
            let inner = &mut *inner;
            inner.own_line.wrote(&before, &new);
        }
        for word in seen {
            own_set(&mut inner, word);
        }
        let ends = inner.word.is_word_end(ch);
        if let Some(ended) = new.strip_suffix(ch).filter(|_| ends) {
            // The word ended: as after a separator left to the app.
            // Its last word, when it was split in two.
            let ended = ended.rsplit(' ').next().unwrap_or(ended).to_owned();
            own_set(&mut inner, String::new());
            inner.own_prev = Some(ended).filter(|w| !w.is_empty());
        } else {
            own_set(&mut inner, new);
        }
        inner.own_sent = Some(std::time::Instant::now());
        true
    }

    /// Brings back what the key right before this Backspace changed, sent straight to the window as
    /// in `type_as_keys`. False leaves the Backspace to the app.
    fn take_back_as_keys(&self, ctx: &ITfContext) -> bool {
        // Planned at the key's test: the caret may have moved since.
        if !self.shows_own_line(ctx) {
            return false;
        }
        let Some(hwnd) = imm::focus() else { return false };
        let back = {
            let mut inner = self.inner.borrow_mut();
            let inner = &mut *inner;
            let steps = inner.own_line.words_while_erased();
            inner.own_line.take_back(&mut inner.word).map(|(delete, insert)| (delete, insert, steps))
        };
        let Some((delete, insert, steps)) = back else { return false };
        // Nothing borrowed here: the window may call back while it handles them.
        imm::send_backspaces(hwnd, delete);
        imm::send_chars(hwnd, &insert);
        config::detail(&format!("as keys: brought back, delete {delete}, insert {}", insert.chars().count()));
        // The app may report the text between those keys too.
        let mut inner = self.inner.borrow_mut();
        for word in steps.into_iter().take(delete) {
            own_set(&mut inner, word);
        }
        let word = inner.own_line.word().to_owned();
        let units = word.chars().count();
        for n in units.saturating_sub(insert.chars().count())..=units {
            own_set(&mut inner, word.chars().take(n).collect());
        }
        inner.own_sent = Some(std::time::Instant::now());
        true
    }

    /// A key other than a letter, left to the app.
    fn own_key(&self, vk: usize) {
        if is_toggle_or_shift(vk) {
            return;
        }
        // A composing key (VNI digit, VIQR mark) was planned as a letter,
        // which kept it already.
        if self.composing_key(vk).is_some() {
            return;
        }
        let mut inner = self.inner.borrow_mut();
        let inner = &mut *inner;
        if modifier_down() {
            own_forget(inner);
            return;
        }
        if vk == VK_BACK.0 as usize {
            inner.own_line.back();
            match inner.own.clone() {
                Some(w) if !w.is_empty() => {
                    let mut w = w;
                    w.pop();
                    own_set(inner, w);
                }
                Some(_) => match inner.own_prev.take() {
                    Some(prev) => own_set(inner, prev),
                    None => own_forget(inner),
                },
                None => {}
            }
            return;
        }
        match typed_char(vk) {
            Some(c) if is_printable(vk) && !is_word_char(c) => {
                let prev = inner.own.take();
                inner.own_line.app_ended(&mut inner.word, prev.as_deref(), c);
                own_set(inner, String::new());
                inner.own_prev = prev.filter(|w| !w.is_empty());
            }
            Some(c) if is_printable(vk) => match inner.own.clone() {
                Some(w) => own_set(inner, format!("{w}{c}")),
                None => {}
            },
            _ => own_forget(inner),
        }
    }

    fn refuse_in_place(&self, ctx: &ITfContext) {
        let mut inner = self.inner.borrow_mut();
        if inner.mode == EditMode::Auto {
            inner.no_in_place.insert(ctx_id(ctx));
            config::log("context switched to composition");
        }
    }

    fn type_in_composition(&self, ctx: &ITfContext, ch: char) -> bool {
        if self.retone_composed(ctx) {
            return true;
        }
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let eaten = Rc::new(Cell::new(false));
        let eaten2 = eaten.clone();
        let retype: Rc<std::cell::RefCell<Option<(String, String)>>> = Rc::default();
        let retype2 = retype.clone();
        if clickwatch::take() {
            // A click may have put the caret back on a word.
            let mut inner = self.inner.borrow_mut();
            inner.after_commit = false;
            inner.set_lock_boundary(false);
            inner.seed_next = None;
        }
        if self.inner.borrow().composition.is_none()
            && is_imm_emulated(ctx)
            && let Some(hwnd) = imm::focus()
        {
            imm::clear_edit_selection(hwnd);
        }
        let ran = self.edit(ctx, true, move |ec| {
            let comp = this.inner.borrow().composition.clone();
            let comp = match comp {
                Some(c) => c,
                None => {
                    let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
                    // A word right before the caret is kept as the start of
                    // the word being typed, so a tone added after coming
                    // back to it (Backspace, arrows, Home/End) lands on it.
                    // Only where composition is the chosen mode: contexts
                    // that fell back to it may not report their text.
                    if this.inner.borrow().word.erase_unread() {
                        let text = edit::text_before(&sel, ec, LEAD_READ).unwrap_or_default();
                        let mut inner = this.inner.borrow_mut();
                        if !text.is_empty() {
                            sync_word(&mut inner, &text);
                        }
                        if inner.word.erase_unread() {
                            // The field does not show what the Backspace left.
                            inner.word.moved();
                        }
                    }
                    let letter_after = edit::char_after(&sel, ec).ok().map(|c| c.filter(|c| is_word_char(*c)));
                    let after_commit = std::mem::take(&mut this.inner.borrow_mut().after_commit);
                    let next = this.inner.borrow_mut().seed_next.take();
                    let restored = std::mem::take(&mut this.inner.borrow_mut().seed_restored) && next.is_some();
                    let mode = this.inner.borrow().mode;
                    let read_from_text = next.is_none();
                    let seed = match mode {
                        // Just rewritten by us: the app may not report it yet.
                        EditMode::Composition if next.is_some() => next,
                        EditMode::Composition if !after_commit => match letter_after {
                            Some(after) => word_to_recompose(ec, &sel, after, &this.inner.borrow())?,
                            None => None,
                        },
                        _ => None,
                    };
                    // A word read from the text (not one we just wrote, which
                    // the app may not show yet) can be composed over where the
                    // app drops edits outside the composition. Only when the
                    // key changes it: a rich-text app replaces the range as
                    // plain text, losing formatting inside the word.
                    let mut over = match &seed {
                        // Not when the word is typed again from its keys
                        // (reseed): the text before the caret is another one.
                        Some(w) if read_from_text && config::compose_over_word()
                            && this.inner.borrow().reseed.is_none()
                            && (is_imm_emulated(&ctx2) || is_transitory(&ctx2))
                            && {
                                let mut inner = this.inner.borrow_mut();
                                inner.word.sync(w);
                                inner.word.would_change(ch)
                            } =>
                        {
                            word_range(&sel, ec, w)?
                        }
                        _ => None,
                    };
                    let cc: ITfContextComposition = ctx2.cast()?;
                    let sink: ITfCompositionSink = this.to_interface();
                    let adopt = this.inner.borrow_mut().adopt.take();
                    if let Some(keys) = adopt
                        && let Some(c) = take_over_composition(&cc, ec, &sink)
                    {
                        let mut inner = this.inner.borrow_mut();
                        inner.word.reset();
                        for k in keys.chars() {
                            let shown = inner.word.shown().to_owned();
                            inner.word.type_key(k, &shown);
                        }
                        inner.prefix.clear();
                        inner.comp_keys = Some(keys);
                        inner.composition = Some(c.clone());
                        inner.comp_started = None;
                        c
                    } else {
                        let c = match over.as_ref().map(|r| unsafe { cc.StartComposition(ec, r, &sink) }) {
                            Some(Ok(c)) => c,
                            started => {
                                if started.is_some() {
                                    // Refused over committed text: rewrite the word with keys.
                                    config::detail("composition: refused over the word, started at the caret");
                                    over = None;
                                }
                                unsafe { cc.StartComposition(ec, &sel, &sink)? }
                            }
                        };
                        let mut inner = this.inner.borrow_mut();
                        let reopened = inner.reseed.is_none()
                            && seed.as_deref().is_some_and(|w| inner.word.has_reopened(w));
                        if !reopened {
                            inner.letter_after = letter_after;
                        }
                        if inner.reseed.is_none() && seed.is_none() {
                            // A word typed afresh: the sentence goes on.
                            inner.word.reset_word();
                        } else if !reopened {
                            inner.word.reset();
                        }
                        inner.composition = Some(c.clone());
                        inner.comp_started = Some(std::time::Instant::now());
                        if let Some(keys) = inner.reseed.take() {
                            for k in keys.chars() {
                                let shown = inner.word.shown().to_owned();
                                inner.word.type_key(k, &shown);
                            }
                            inner.prefix.clear();
                            inner.comp_keys = Some(keys);
                        } else {
                            match seed {
                                Some(w) => {
                                    let n = w.chars().count();
                                    config::detail(&format!("composition: word of {n} chars before it"));
                                    inner.word.sync(&w);
                                    if restored {
                                        inner.word.restored();
                                    }
                                    // Composed over, the word is part of the composition.
                                    inner.prefix = if over.is_some() { String::new() } else { w };
                                    // The keys typed do not spell this word.
                                    inner.comp_keys = None;
                                }
                                None => {
                                    inner.prefix.clear();
                                    inner.comp_keys = Some(String::new());
                                }
                            }
                        }
                        c
                    }
                }
            };
            let (shown, new, prefix) = {
                let mut inner = this.inner.borrow_mut();
                let shown = inner.word.shown().to_owned();
                let new = inner.word.type_key(ch, &shown).to_owned();
                if let Some(keys) = inner.comp_keys.as_mut() {
                    keys.push(ch);
                }
                (shown, new, inner.prefix.clone())
            };
            if let Some(rest) = new.strip_prefix(prefix.as_str()) {
                set_composition_text(&ctx2, ec, &comp, rest)?;
            } else {
                // The key changes the part before the composition: end it and
                // rewrite the word with keys sent to the window, which the
                // app keeps where it drops edits to text outside it.
                let typed = shown.strip_prefix(prefix.as_str()).unwrap_or("").to_owned();
                set_composition_text(&ctx2, ec, &comp, &typed)?;
                let broken = this.inner.borrow().word.broken_word().map(str::to_owned);
                let by_keys = is_imm_emulated(&ctx2) || is_transitory(&ctx2);
                this.finish_composition(ec);
                this.inner.borrow_mut().broken = broken.filter(|_| clickwatch::start()).map(|word| Broken {
                    ctx: ctx_id(&ctx2),
                    shown: new.clone(),
                    word,
                    clicks: (clickwatch::starts(), clickwatch::presses()),
                    sent: by_keys.then(std::time::Instant::now),
                });
                if by_keys {
                    *retype2.borrow_mut() = Some((shown, new));
                } else if let Some(sel) = edit::selection(&ctx2, ec)? {
                    // A full text store (Word, PowerPoint) keeps edits outside
                    // a composition: rewrite the word with one.
                    let (del_chars, insert) = suffix_edit(&shown, &new);
                    let delete = utf16_len_of_last_chars(&shown, del_chars);
                    let done = edit::replace_before(&ctx2, ec, &sel, delete, insert, TF_ST_CORRECTION).is_ok();
                    config::detail(&format!("composition: word rewritten in place: {}", yes_no(done)));
                    if done {
                        this.inner.borrow_mut().seed_next = Some(new);
                    }
                }
            }
            eaten2.set(true);
            Ok(())
        });
        if let Some((old, new)) = retype.borrow_mut().take() {
            let (del_chars, insert) = suffix_edit(&old, &new);
            let delete = utf16_len_of_last_chars(&old, del_chars);
            let sent = imm::focus().map(|hwnd| {
                imm::send_backspaces(hwnd, delete);
                imm::send_chars(hwnd, insert);
            });
            config::detail(&format!(
                "composition: word rewritten, delete {delete}, insert {} units: {}",
                insert.encode_utf16().count(),
                yes_no(sent.is_some())
            ));
            if sent.is_some() {
                self.inner.borrow_mut().seed_next = Some(new);
            }
        }
        ran && eaten.get()
    }

    /// Whether this Backspace is right after a stray key that broke a word `type_in_composition`
    /// rewrote, with the caret still behind it.
    fn plan_mend(&self, ctx: &ITfContext) -> bool {
        // One Backspace only: a later one deletes.
        let broken = {
            let mut inner = self.inner.borrow_mut();
            let Some(b) = inner.broken.as_ref() else { return false };
            let here = b.ctx == ctx_id(ctx)
                && !inner.as_keys
                // Gone once another key reached the app.
                && inner.seed_next.as_deref() == Some(b.shown.as_str())
                && clickwatch::start()
                && b.clicks == (clickwatch::starts(), clickwatch::presses());
            if !here {
                inner.broken = None;
                return false;
            }
            b.clone()
        };
        let there = !modifier_down() && !read_only(ctx) && !self.has_queue(ctx) && self.behind_broken(ctx, broken);
        if !there {
            config::detail("mend: caret not behind the broken word");
            self.inner.borrow_mut().broken = None;
        }
        there
    }

    fn behind_broken(&self, ctx: &ITfContext, broken: Broken) -> bool {
        let there = Rc::new(Cell::new(false));
        let (ctx2, there2) = (ctx.clone(), there.clone());
        self.edit(ctx, false, move |ec| {
            there2.set(broken.caret(&ctx2, ec)?.is_some());
            Ok(())
        });
        there.get()
    }

    /// Puts the word back the way the stray key was written. False leaves the Backspace to the app.
    /// The app may have moved the caret since the key was planned, so it is looked up again.
    fn mend(&self, ctx: &ITfContext) -> bool {
        let Some(broken) = self.inner.borrow_mut().broken.take() else { return false };
        let word = broken.word.clone();
        let (del_chars, insert) = suffix_edit(&broken.shown, &word);
        let delete = utf16_len_of_last_chars(&broken.shown, del_chars);
        let insert = insert.to_owned();
        let (done, placed) = if is_imm_emulated(ctx) || is_transitory(ctx) {
            let hwnd = imm::focus().filter(|_| self.behind_broken(ctx, broken));
            if let Some(hwnd) = hwnd {
                imm::send_backspaces(hwnd, delete);
                imm::send_chars(hwnd, &insert);
            }
            (hwnd.is_some(), true)
        } else {
            let done = Rc::new(Cell::new((false, false)));
            let (ctx2, done2) = (ctx.clone(), done.clone());
            self.edit(ctx, true, move |ec| {
                let Some(sel) = broken.caret(&ctx2, ec)? else { return Ok(()) };
                let end = edit::write_before(ec, &sel, delete, &insert, TF_ST_CORRECTION)?;
                // Written: the Backspace is spent even if the caret stays put.
                done2.set((true, end.is_some_and(|end| edit::set_caret(&ctx2, ec, &end).is_ok())));
                Ok(())
            });
            done.get()
        };
        config::detail(&format!("mend: word brought back: {}", yes_no(done)));
        let mut inner = self.inner.borrow_mut();
        inner.after_commit = false;
        inner.seed_restored = done && placed;
        inner.seed_next = (done && placed).then_some(word);
        done
    }

    fn composition_backspace(&self, ctx: &ITfContext) -> bool {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        self.edit(ctx, true, move |ec| {
            let Some(comp) = this.inner.borrow().composition.clone() else { return Ok(()) };
            let shown = this.inner.borrow().word.shown().to_owned();
            let shorter = {
                let mut inner = this.inner.borrow_mut();
                // The keys no longer spell the word.
                inner.comp_keys = None;
                if inner.word.can_take_back() && inner.word.take_back(&shown).is_some() {
                    config::detail("composition: Backspace brought the word back");
                } else {
                    let mut shorter = shown;
                    shorter.pop();
                    inner.word.sync(&shorter);
                }
                inner.word.shown().to_owned()
            };
            let prefix = this.inner.borrow().prefix.clone();
            let typed = shorter.strip_prefix(prefix.as_str()).unwrap_or("").to_owned();
            set_composition_text(&ctx2, ec, &comp, &typed)?;
            if typed.is_empty() {
                this.finish_composition(ec);
                // Back to the locked word: the next letter starts anew.
                let mut inner = this.inner.borrow_mut();
                if inner.lock_boundary {
                    inner.after_commit = true;
                }
            }
            Ok(())
        })
    }

    fn plan_all(&self, ctx: &ITfContext, vk: usize) -> Plan {
        self.inner.borrow_mut().paste_edit = None;
        let plan = self.plan(ctx, vk);
        if self.plan_paste(ctx, vk, plan) { Plan::Paste } else { self.keep_behind(vk, plan) }
    }

    /// Whether this key ends a macro whose text is pasted, with the whole
    /// abbreviation just before the caret. Not in a console, where each line
    /// would run, nor in a cell or an address or number field.
    fn plan_paste(&self, ctx: &ITfContext, vk: usize, plan: Plan) -> bool {
        let symbol = matches!(plan, Plan::Symbol | Plan::ComposedSymbol | Plan::WindowSymbol(_));
        let ends = vk == VK_RETURN.0 as usize || word_end_char(vk).is_some();
        let writes = symbol
            || matches!(
                plan,
                Plan::Pass
                    | Plan::Letter(_)
                    | Plan::EndComposition
                    | Plan::EndCompositionLine
                    | Plan::EndLine
                    | Plan::CommitWith(_)
                    | Plan::Imm(_)
                    | Plan::ImmLine
                    | Plan::Quick(_)
                    | Plan::WindowQuick(..)
            );
        if !ends || !writes || modifier_down() || (!self.inner.borrow().english && self.composing_key(vk).is_some()) {
            return false;
        }
        let found = {
            let inner = self.inner.borrow();
            match &inner.symbol_edit {
                Some(edit) if symbol => {
                    (edit.unseen || wingosen_typing::pasted(&edit.text)).then(|| (edit.key.clone(), edit.text.clone()))
                }
                _ => inner.word.end_pastes().map(|text| (inner.word.shown().to_owned(), text)),
            }
        };
        let Some((key, text)) = found else { return false };
        let kept = self.pastes_over_kept_word();
        // Also with typing in consoles turned off.
        if (!kept && (self.inner.borrow().console || self.inner.borrow().sent_keys))
            || self.web_terminal_here()
            || self.known_game(ctx)
            || config::excel()
            || read_only(ctx)
            || self.has_queue(ctx)
            || self.url_field(ctx)
            || self.field_has_scope(ctx, &NUMBER_SCOPES) == Some(true)
            || !(symbol || self.word_before_caret(ctx, &key))
        {
            return false;
        }
        let instead = (!symbol || !text.contains('\n')).then_some(plan);
        let edit = PasteEdit { ctx: ctx_id(ctx), key, text, instead };
        self.inner.borrow_mut().paste_edit = Some(edit);
        true
    }

    /// `sent_keys`: whether a macro's text may be pasted over the word kept
    /// from the keys. Not where Enter runs a command, as in AutoCAD.
    fn pastes_over_kept_word(&self) -> bool {
        self.inner.borrow().sent_keys && self.console_on() && config::pastes_macros()
    }

    /// Whether the word is whole: no letter before it, and shown where the
    /// field can be read.
    fn word_before_caret(&self, ctx: &ITfContext, word: &str) -> bool {
        let whole = |before: &str, word: &str| {
            before.strip_suffix(word).is_some_and(|rest| !rest.chars().next_back().is_some_and(wingosen_typing::joins_word))
        };
        if self.pastes_over_kept_word() {
            return whole(self.inner.borrow().tail.text(), word);
        }
        let composition = self.inner.borrow().composition.clone();
        if composition.is_none() && is_imm_emulated(ctx) {
            return imm::focus().and_then(imm::document_feed).is_some_and(|feed| !feed.has_selection() && whole(&feed.before(), word));
        }
        if composition.is_none() && self.inner.borrow().as_keys {
            return true;
        }
        let units = word.encode_utf16().count() + 2;
        let prefix = self.inner.borrow().prefix.clone();
        let found = Rc::new(Cell::new(false));
        let found2 = found.clone();
        let ctx2 = ctx.clone();
        let word = word.to_owned();
        self.edit(ctx, false, move |ec| {
            found2.set(match &composition {
                Some(comp) => !composition_joins_letters(ec, comp, &prefix)?,
                None => match edit::selection(&ctx2, ec)? {
                    Some(sel) if edit::is_empty(&sel, ec)? => {
                        whole(&edit::text_before(&sel, ec, units)?, &word)
                    }
                    _ => false,
                },
            });
            Ok(())
        });
        found.get()
    }

    /// What tells that the field shows the text pasted; None where the field
    /// cannot be read, or tells its text late.
    fn paste_watch(&self, ctx: &ITfContext, edit: &PasteEdit) -> Option<(usize, usize, wingosen_typing::PasteWatch)> {
        if is_imm_emulated(ctx) || self.inner.borrow().as_keys {
            return None;
        }
        let units = wingosen_typing::PasteWatch::units(&edit.key, &edit.text);
        let before = Rc::new(RefCell::new(String::new()));
        let out = before.clone();
        let ctx2 = ctx.clone();
        self.edit(ctx, false, move |ec| {
            if let Some(sel) = edit::selection(&ctx2, ec)? {
                *out.borrow_mut() = edit::text_before(&sel, ec, units)?;
            }
            Ok(())
        });
        let watch = wingosen_typing::PasteWatch::new(&before.borrow(), &edit.key, &edit.text)?;
        Some((ctx_id(ctx), units, watch))
    }

    /// Pastes `Inner::paste_edit`, the key behind it. When that cannot be
    /// done, the plan for the key instead.
    fn paste_macro(&self, ctx: &ITfContext, vk: usize, lparam: LPARAM) -> Option<Plan> {
        let edit = self.inner.borrow_mut().paste_edit.take().filter(|e| e.ctx == ctx_id(ctx));
        if let Some(edit) = &edit
            && crate::convert_key::paste::start(edit.key.chars().count(), &edit.text, self.paste_watch(ctx, edit))
        {
            crate::convert_key::paste::hold(vk, lparam);
            // The keys just sent come behind this.
            if self.inner.borrow().composition.is_some() {
                self.end_composition(ctx);
            }
            let mut inner = self.inner.borrow_mut();
            inner.symbol_edit = None;
            inner.symbols.forget();
            inner.recall = None;
            inner.word.moved();
            // The keys held behind the paste are counted when they arrive.
            inner.tail.reset();
            return None;
        }
        // Where the field does not show the key, only pasting replaces it.
        let unseen = self.inner.borrow().symbol_edit.as_ref().is_some_and(|e| e.unseen);
        Some(edit.and_then(|e| e.instead).filter(|_| !unseen).unwrap_or_else(|| {
            self.inner.borrow_mut().symbol_edit = None;
            self.plan_without_symbol(ctx, vk)
        }))
    }

    /// The plan for a key whose macro cannot be written.
    fn plan_without_symbol(&self, ctx: &ITfContext, vk: usize) -> Plan {
        if self.inner.borrow().english {
            return self.english_plan(Some(ctx), vk);
        }
        let usual = self.plan_quick(ctx, vk).unwrap_or_else(|| self.plan_key(ctx, vk));
        self.keep_behind(vk, usual)
    }

    /// A key while a macro's text is pasted: ours goes to the app, the user's
    /// waits to go behind the text. None when no paste is under way, and for
    /// one of the user's that waited and is now typed.
    fn key_in_paste(&self, vk: usize, lparam: LPARAM, down: bool) -> Option<bool> {
        if !crate::convert_key::paste::holding() {
            return None;
        }
        if imm::no_scan_code(lparam) {
            let typed = !is_toggle_or_shift(vk) && !modifier_down() && crate::convert_key::paste::came_back(vk);
            return if typed { None } else { Some(false) };
        }
        if is_toggle_or_shift(vk) || modifier_down() {
            self.tap_down(vk);
            return Some(false);
        }
        if down {
            crate::convert_key::paste::hold(vk, lparam);
        } else {
            crate::convert_key::paste::claim();
        }
        Some(true)
    }

    fn commit_with(&self, ctx: &ITfContext, c: char) -> bool {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        // Word writes a move directly in this edit, after the commit: Word
        // refuses an edit of its own right after it ("app busy"). Word copies
        // text an input method edits to the clipboard, which is kept around
        // the edit, before it: a peek says whether the word end moves a key.
        let styled = self.rewrites_committed(ctx);
        let kept = if styled && !crate::convert_key::running() && {
            let mut inner = self.inner.borrow_mut();
            inner.word.end_word(c);
            inner.word.end_moves_back()
        } {
            crate::convert_key::settle_kept();
            match crate::convert_key::keep_clipboard_typing() {
                Ok(kept) => Some(kept),
                Err(_) => {
                    config::log("rewrite: clipboard cannot be kept, a move is not written");
                    None
                }
            }
        } else {
            None
        };
        let can_write = kept.is_some();
        let in_terminal = c == ' ' && self.fixes_in_terminal();
        let wrote = Rc::new(Cell::new(false));
        let wrote2 = wrote.clone();
        let ran = self.edit(ctx, true, move |ec| {
            let Some(comp) = this.inner.borrow().composition.clone() else { return Ok(()) };
            let (text, chars, changed, shown, drops) = {
                // A letter before the composition that the word does not hold
                // makes it part of a longer word.
                let prefix = this.inner.borrow().prefix.clone();
                let joined = this.inner.borrow().lock_boundary
                    || composition_joins_letters(ec, &comp, &prefix).unwrap_or(false);
                let mut inner = this.inner.borrow_mut();
                inner.word.set_joined(joined);
                // The word as ending it leaves it: an English word comes back.
                // Only the composition's range is rewritten, so a change to
                // the text before it (the prefix) is not made.
                let shown = inner.word.shown().to_owned();
                let ended = inner.word.end_word(c);
                let note = inner.word.end_note();
                if !note.is_empty() {
                    config::detail(&format!("composition {note}"));
                }
                let changed = ended != format!("{shown}{c}");
                // Where Space may drop keys and changes the word, it is typed
                // once written, so the word keeps what Backspace brings back.
                let mut drops = inner.word.drops_tail() && changed;
                // A key moved back across the Space before the word changes
                // text before the composition: written once it commits, over
                // the word as the engine ends it without the move ("rôi"
                // ends as "rooi ").
                let moves_back = inner.word.end_moves_back();
                if moves_back {
                    drops = false;
                }
                let ended = if moves_back { inner.word.end_without_move().to_owned() } else { ended };
                let text = match ended.strip_prefix(inner.prefix.as_str()) {
                    Some(rest) => rest.to_owned(),
                    None => {
                        // The part before the composition cannot change here.
                        drops = false;
                        let mut t = shown.strip_prefix(inner.prefix.as_str()).unwrap_or(&shown).to_owned();
                        t.push(c);
                        t
                    }
                };
                // Letters the composition commits, for recall: the key is
                // counted on its own.
                let chars = text.chars().count() - 1;
                (text, chars, changed, shown, drops)
            };
            // Not written, the word stays as the composition shows it.
            set_composition_text(&ctx2, ec, &comp, &text)?;
            this.inner.borrow_mut().symbols.wrote(&text);
            // A changed word is typed once written too: the engine then knows
            // an abbreviation it expanded at punctuation was used, so a
            // take-back before it and one after are not in a row. Only a
            // Space that may drop keys is taken back.
            let mut moved = None;
            if changed {
                let mut inner = this.inner.borrow_mut();
                let whole = inner.word.type_key(c, &shown).to_owned();
                if inner.word.take_reach() > 0 {
                    moved = Some((inner.word.take_replaced(), whole));
                } else if !drops && !in_terminal {
                    // A guess written stays for Backspace to take back.
                    inner.word.forget_dropped();
                }
            } else if this.inner.borrow().word.follows_sentence() {
                // Unchanged, the key still ends the word in the engine, which
                // goes on with the sentence: the field may not show the text
                // committed (Chromium), so it cannot be read back from there.
                this.inner.borrow_mut().word.type_key(c, &shown);
            }
            {
                // A word the ending changed is not what its keys type again.
                let keys = this.inner.borrow_mut().comp_keys.take().filter(|k| !k.is_empty() && !changed);
                let recall = keys.and_then(|keys| remembered(&ctx2, &this.inner.borrow(), keys, chars, 1));
                this.inner.borrow_mut().recall = recall;
            }
            let (locked, outside) = {
                let inner = this.inner.borrow();
                (inner.lock_boundary, inner.prefix.clone())
            };
            this.inner.borrow_mut().set_lock_boundary(false);
            this.finish_composition(ec);
            this.inner.borrow_mut().after_commit = true;
            this.inner.borrow_mut().back_lock = locked;
            this.inner.borrow_mut().back_prefix = outside;
            let mut text = text;
            if let Some((replaced, whole)) = moved.take_if(|_| styled) {
                let written = if can_write {
                    crate::in_place::rewrite_before(&ctx2, ec, &replaced, &whole)
                } else {
                    Ok(None)
                };
                wrote2.set(matches!(written, Ok(Some(_))));
                match written {
                    Ok(Some(true)) => {
                        config::detail("rewrite: key moved back across a Space");
                        text = whole;
                    }
                    written => {
                        // The key stays as typed; the engine hears the move
                        // was dropped.
                        config::log(&format!("rewrite: move not written: {written:?}"));
                        this.inner.borrow_mut().word.field_edit_failed();
                    }
                }
            }
            if let Some((replaced, whole)) = moved {
                this.inner.borrow_mut().symbols.wrote(&whole);
                let sink: ITfCompositionSink = this.to_interface();
                match rewrite_before_caret(&ctx2, ec, &sink, &replaced, &whole) {
                    Ok(Some(true)) => {
                        config::detail("composition: key moved back across a Space");
                        text = whole;
                    }
                    written => {
                        // The key stays as typed; the engine hears the move
                        // was dropped.
                        config::log(&format!("composition: move not written: {written:?}"));
                        this.inner.borrow_mut().word.field_edit_failed();
                    }
                }
            }
            if in_terminal {
                let mut inner = this.inner.borrow_mut();
                if inner.word.can_take_back() {
                    let left = format!("{}{text}", inner.back_prefix);
                    inner.terminal_back = Some((ctx_id(&ctx2), left, console_clicks()));
                    // Only one used from here on keeps Backspace from giving the word back.
                    imm::shortcut_or_click();
                }
            } else {
                this.arm_take_back(&ctx2, ec, &text);
            }
            Ok(())
        });
        // Nothing written: no restore is due, which could take a copy the
        // user makes meanwhile for Word's.
        if let Some(kept) = kept {
            if ran && wrote.get() { crate::convert_key::after_typing_edit(kept) } else { crate::convert_key::drop_kept() }
        }
        ran
    }

    /// After a word end that left `text` before the caret: where it dropped
    /// keys or changed the word, the Backspace right after brings them back
    /// while the caret and the text before it are as left.
    fn arm_take_back(&self, ctx: &ITfContext, ec: u32, text: &str) {
        let can_take_back = self.inner.borrow().word.can_take_back();
        // Bookkeeping only: the word end is written whatever happens here.
        if can_take_back
            && let Ok(Some(sel)) = edit::selection(ctx, ec)
            && let Ok(left) = edit::text_before(&sel, ec, LEAD_READ)
            && wingosen_typing::ends_as_typed(&left, text)
            && let Ok(caret) = unsafe { sel.Clone() }
            && unsafe { caret.Collapse(ec, TF_ANCHOR_START) }.is_ok()
        {
            let mut inner = self.inner.borrow_mut();
            inner.back_at = Some((ctx_id(ctx), left, caret));
            // Only clicks after this Space keep Backspace from bringing
            // the keys back.
            inner.word_watch = clickwatch::starts();
            inner.word_presses = clickwatch::presses();
            config::detail("composition: Space dropped keys, Backspace may bring them back");
        } else {
            self.inner.borrow_mut().word.forget_take_back();
        }
    }

    /// Whether this app keeps an edit to committed text written through TSF
    /// with each letter's style (`in_place::rewrite_before`): Word and
    /// PowerPoint (RewriteCommittedProcs). A composition reopened over the
    /// text would give it the style at the caret.
    fn rewrites_committed(&self, ctx: &ITfContext) -> bool {
        config::rewrites_committed() && !is_transitory(ctx) && !is_imm_emulated(ctx) && !read_only(ctx)
    }

    /// Whether macros with symbols are written as in Word, the clipboard kept around them.
    /// PowerPoint takes them as any other app does.
    fn symbols_as_in_word(&self, ctx: &ITfContext) -> bool {
        config::convert_in_place() && self.rewrites_committed(ctx)
    }


    /// Whether Backspace right after a word end could take it back here,
    /// so Space may drop keys: Chromium fields (transitory, not IMM32) and
    /// Firefox pages, where a composition can be started again over the word
    /// to bring them back. Not in fields that hide their text, nor in IMM32 windows
    /// (Excel's cell editor). Shift is the caller's: only Shift+Space is
    /// left to the app.
    fn composition_gives_back(&self, ctx: &ITfContext) -> bool {
        // A word longer than the text read back at Backspace could not be
        // found there again.
        let short = self.inner.borrow().word.shown().chars().count() < MAX_WORD_CHARS;
        short && self.composition_route_gives_back(ctx)
    }

    /// Whether this composition route can take a word end back at all,
    /// whatever the word.
    fn composition_route_gives_back(&self, ctx: &ITfContext) -> bool {
        // A terminal is left as a console is: what Backspace could take back
        // (dropped keys, chat abbreviations, guesses) changes commands.
        !self.web_terminal_here()
            // As-keys apps take back in their own way (`take_back_as_keys`).
            && !self.inner.borrow().as_keys
            && !self.inner.borrow().hidden.contains(&ctx_id(ctx))
            // Chromium and Firefox compose over the text before the caret;
            // Word and PowerPoint keep a direct edit there (`rewrites_committed`).
            && (is_transitory(ctx) || self.firefox_composes() || self.rewrites_committed(ctx))
            && !is_imm_emulated(ctx)
            // Without the click watch Backspace cannot tell the caret stayed:
            // keys dropped could not come back.
            && clickwatch::start()
    }

    /// Whether Enter in a code editor's terminal brings the word back to
    /// English (`less`, shown as `les`), with no macro, abbreviation or
    /// guess (`Word::line_end_restores`).
    fn terminal_line_changes(&self) -> bool {
        let mut inner = self.inner.borrow_mut();
        inner.word.set_drop_tail(false);
        inner.word.set_gives_back(false);
        inner.word.set_guess_writes(false);
        inner.word.set_line_macros(false);
        let restores = inner.word.line_end_restores();
        inner.word.set_line_macros(true);
        restores
    }

    /// Whether the focused field of a code editor may be its integrated
    /// terminal: every field there counts as one until it shows a key it
    /// was given (`TerminalCheck`). Only composition fields reach here.
    fn web_terminal_here(&self) -> bool {
        config::code_editor() && !self.inner.borrow().terminal.normal()
    }

    /// Whether Space fixes typos in this code editor's terminal, see `config::fixes_commands`.
    fn fixes_in_terminal(&self) -> bool {
        self.web_terminal_here() && self.inner.borrow().word.on_command_line() && clickwatch::start()
    }

    /// Whether this Backspace is right after a Space that fixed a word there.
    fn plan_terminal_back(&self, ctx: &ITfContext) -> bool {
        if !self.fixes_in_terminal() || self.has_queue(ctx) {
            return false;
        }
        let inner = self.inner.borrow();
        // The wheel may move the caret of a program that takes it, such as Vim.
        let here = inner.terminal_back.as_ref().is_some_and(|(id, _, clicks)| *id == ctx_id(ctx) && *clicks == console_clicks());
        here && inner.word.can_take_back()
    }

    /// Brings back the keys of the word the last Space fixed in a code editor's terminal. What was
    /// committed is the shell's by now, so it is erased and typed with keys. The word then stays
    /// as typed. False leaves the Backspace to the app.
    fn take_back_in_terminal(&self) -> bool {
        let mut inner = self.inner.borrow_mut();
        let Some((_, left, _)) = inner.terminal_back.take() else { return false };
        let back = inner.word.take_back(&left);
        inner.word.moved();
        drop(inner);
        // As at Enter (`Plan::TerminalLine`): Backspace right behind the commit would cut it short.
        let place = || (unsafe { GetForegroundWindow() }, imm::focus(), console_clicks());
        let before = place();
        std::thread::sleep(TERMINAL_ENTER_WAIT);
        // The keys go wherever the focus is once they arrive, and with Ctrl held they would be
        // shortcuts.
        if place() != before || imm::shortcut_or_click() {
            config::detail("terminal: not brought back, another place or a shortcut");
            return false;
        }
        let done = back.is_some_and(|(delete, insert)| {
            let sent = imm::send_in_order(delete, &insert).is_some();
            if sent {
                // Only the Backspaces come back as keys: Chromium types the letters itself.
                self.inner.borrow_mut().terminal_keys.sent(delete, now_ms());
            }
            sent
        });
        config::detail(&format!("terminal: brought back: {}", yes_no(done)));
        done
    }

    /// Keeps keys in order around `take_back_in_terminal`. The keys it sent are the terminal's
    /// (false). One the user typed before they all arrived is claimed (true) and sent again behind
    /// them, then handled as if typed there (None).
    fn key_behind_terminal(&self, vk: usize, lparam: LPARAM, asks: bool) -> Option<bool> {
        if !config::code_editor() || is_toggle_or_shift(vk) {
            return None;
        }
        let mut inner = self.inner.borrow_mut();
        let from = if imm::from_us() {
            KeyFrom::Us
        } else if imm::sent_again() {
            KeyFrom::SentAgain
        } else {
            KeyFrom::User
        };
        inner.asks_first |= asks;
        let counts = asks || !inner.asks_first;
        match inner.terminal_keys.key(from, counts, now_ms()) {
            KeyGoes::ToApp => Some(false),
            KeyGoes::Here => None,
            KeyGoes::Behind if asks => Some(true),
            KeyGoes::Behind => {
                if !imm::send_again(vk, lparam) {
                    return None;
                }
                inner.terminal_keys.sent_again(now_ms());
                drop(inner);
                // Ctrl+Shift with this key is no switch, though the key is handled later.
                self.tap_down(vk);
                Some(true)
            }
        }
    }

    /// Brings back the keys the last Space dropped by composing over what it
    /// left, since these fields drop edits outside a composition. The
    /// composition stays open: the word goes on as before the Space. False
    /// leaves the Backspace to the app.
    fn take_back_in_composition(&self, ctx: &ITfContext) -> bool {
        // Word gets a direct edit, the clipboard kept around it.
        let styled = self.rewrites_committed(ctx);
        let kept = if styled {
            crate::convert_key::settle_kept();
            // A conversion running would take Word's copy for the user's.
            match (!crate::convert_key::running()).then(crate::convert_key::keep_clipboard_typing) {
                Some(Ok(kept)) => Some(kept),
                _ => {
                    config::log("take back: clipboard cannot be kept, left to the app");
                    let mut inner = self.inner.borrow_mut();
                    inner.word.forget_take_back();
                    inner.back_at = None;
                    return false;
                }
            }
        } else {
            None
        };
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let eaten = Rc::new(Cell::new(false));
        let eaten2 = eaten.clone();
        let reopened = Rc::new(Cell::new(false));
        let reopened2 = reopened.clone();
        let ran = self.edit(ctx, true, move |ec| {
            if this.inner.borrow().composition.is_some() {
                return Ok(());
            }
            let found = take_back_caret(&this.inner.borrow(), &ctx2, ec)?;
            let Some((sel, text)) = found else {
                config::detail("take back: caret not where the Space left it");
                return Ok(());
            };
            let moved = this.inner.borrow().word.takes_back_move();
            // A Space Chromium reports as U+00A0 is the one typed.
            let text = wingosen_typing::as_typed(&text);
            let Some((del_chars, insert)) = this.inner.borrow_mut().word.take_back(&text) else {
                config::detail("take back: field changed, left to the app");
                return Ok(());
            };
            reopened2.set(true);
            if styled {
                let tail = last_chars(&text, del_chars);
                match crate::in_place::rewrite_before(&ctx2, ec, &tail, &insert) {
                    Ok(Some(shown)) => {
                        // Written, the Backspace is spent.
                        eaten2.set(true);
                        config::detail("take back: written in place");
                        let word = this.inner.borrow().word.shown().to_owned();
                        let mut inner = this.inner.borrow_mut();
                        if !shown || (moved && !word.is_empty()) {
                            inner.word.moved();
                        } else if !word.is_empty() {
                            // No composition holds the word brought back: the
                            // next letter goes on with it from the text.
                            inner.seed_next = Some(word);
                            inner.after_commit = false;
                        }
                    }
                    written => config::log(&format!("take back: not written: {written:?}")),
                }
                return Ok(());
            }
            if moved {
                // The words a move changed come back as typed, composed over
                // as the move wrote them. A word end moved it: no word is left
                // open after them.
                let tail = last_chars(&text, del_chars);
                let sink: ITfCompositionSink = this.to_interface();
                match rewrite_before_caret(&ctx2, ec, &sink, &tail, &insert) {
                    Ok(Some(shown)) => {
                        // Written, the Backspace is spent.
                        eaten2.set(true);
                        config::detail("take back: move put back");
                        if !shown || !this.inner.borrow().word.shown().is_empty() {
                            this.inner.borrow_mut().word.moved();
                        }
                    }
                    written => config::log(&format!("take back: move not put back: {written:?}")),
                }
                return Ok(());
            }
            // The composition holds the engine's whole word again, not only
            // the part that changes: Backspaces after it then stay in the
            // word as typed, a locked start with them.
            let (shown, start) = {
                let inner = this.inner.borrow();
                // What was outside the composition before the Space stays
                // outside: text the field had before the word. A start the
                // engine committed inside it goes back in.
                let shown = inner.word.shown();
                let start = if shown.starts_with(&inner.back_prefix) { &inner.back_prefix } else { inner.word.committed() };
                (shown.to_owned(), start.to_owned())
            };
            let word = shown.strip_prefix(start.as_str()).filter(|w| w.ends_with(&insert)).unwrap_or("").to_owned();
            let range = match (!word.is_empty()).then_some(word.as_str()) {
                Some(word) => {
                    // What the Space left in place of the word: its text before
                    // the caret, as many characters as the edit keeps and deletes.
                    let kept = word.chars().count() - insert.chars().count();
                    let mut tail: Vec<char> = text.chars().rev().take(kept + del_chars).collect();
                    tail.reverse();
                    word_range(&sel, ec, &tail.into_iter().collect::<String>())?
                }
                None => None,
            };
            let cc: ITfContextComposition = ctx2.cast()?;
            let sink: ITfCompositionSink = this.to_interface();
            let started = range.and_then(|r| unsafe { cc.StartComposition(ec, &r, &sink) }.ok());
            let Some(comp) = started else {
                config::detail("take back: no composition over the word, left to the app");
                return Ok(());
            };
            {
                let mut inner = this.inner.borrow_mut();
                inner.prefix = start;
                // The keys typed since do not spell the composition.
                inner.comp_keys = None;
                inner.composition = Some(comp.clone());
                inner.comp_started = Some(std::time::Instant::now());
                inner.after_commit = false;
                inner.seed_next = None;
                inner.recall = None;
                // A lock before the word holds it again, as before the Space:
                // emptied by Backspace, the composition does not take up
                // the locked word.
                if inner.back_lock {
                    inner.set_lock_boundary(true);
                }
            }
            let wide: Vec<u16> = word.encode_utf16().collect();
            let written = unsafe { comp.GetRange() }.and_then(|range| unsafe { range.SetText(ec, 0, &wide) }.map(|()| range));
            let range = match written {
                Ok(range) => range,
                Err(e) => {
                    // Nothing came back: close the composition and forget
                    // the word, and the Backspace goes to the app.
                    config::log(&format!("take back failed: {e:?}"));
                    this.finish_composition(ec);
                    return Ok(());
                }
            };
            // The word is back: the Backspace is spent even if the caret
            // cannot be placed, or it would delete what came back.
            eaten2.set(true);
            config::detail("take back: keys brought back in a composition");
            if let Some(atom) = attr::current() {
                let _ = attr::apply(&ctx2, ec, &range, atom);
            }
            let caret = unsafe { range.Collapse(ec, TF_ANCHOR_END) }.and_then(|()| edit::set_caret(&ctx2, ec, &range));
            if let Err(e) = caret {
                config::log(&format!("take back: caret not moved: {e:?}"));
            }
            Ok(())
        });
        // One Backspace only, taken back or not: a later one deletes.
        let mut inner = self.inner.borrow_mut();
        inner.word.forget_take_back();
        inner.back_at = None;
        let eaten = ran && eaten.get();
        if reopened.get() && !eaten {
            // Reopened for an edit that was not made, by any of the failures
            // above: nothing was taken back.
            inner.word.take_back_failed();
        }
        if !eaten {
            // The app deletes as for a Backspace passed on (`note_caret_key`):
            // the next letter may go on the word now before the caret.
            inner.after_commit = false;
            inner.set_lock_boundary(false);
            inner.seed_next = None;
        }
        drop(inner);
        // The styled take-back eats the Backspace only once it wrote.
        if let Some(kept) = kept {
            if eaten { crate::convert_key::after_typing_edit(kept) } else { crate::convert_key::drop_kept() }
        }
        eaten
    }

    fn end_composition(&self, ctx: &ITfContext) {
        let this = self.to_object();
        self.edit(ctx, true, move |ec| {
            this.finish_composition(ec);
            Ok(())
        });
    }

    /// Enter in a composition: it ends with the word as Enter ends it (a
    /// macro expands, as `commit_with` does for Space), and the key goes on
    /// to the app. Chat abbreviations expand where a Space could be taken
    /// back, as on Linux, though Enter cannot be.
    fn end_composition_at_line_end(&self, ctx: &ITfContext) {
        let gives_back = self.composition_gives_back(ctx);
        // No macros at Enter in a terminal, see `TerminalLine`.
        let terminal = self.web_terminal_here();
        self.inner.borrow_mut().word.set_line_macros(!terminal);
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let ran = self.edit(ctx, true, move |ec| {
            let comp = this.inner.borrow().composition.clone();
            if let Some(comp) = comp {
                let text = {
                    // A letter before the composition that the word does not
                    // hold makes it part of a longer word.
                    let prefix = this.inner.borrow().prefix.clone();
                    let joined = this.inner.borrow().lock_boundary
                        || composition_joins_letters(ec, &comp, &prefix).unwrap_or(false);
                    let mut inner = this.inner.borrow_mut();
                    inner.word.set_joined(joined);
                    inner.word.set_drop_tail(false);
                    inner.word.set_gives_back(gives_back);
                    // A guess only where Backspace could take one back.
                    inner.word.set_guess_writes(gives_back);
                    let shown = inner.word.shown().to_owned();
                    let ended = inner.word.end_line();
                    // Only the composition's range is rewritten: a change to
                    // the text before it (the prefix) is not made.
                    let text = ended.strip_prefix(inner.prefix.as_str()).map(str::to_owned);
                    text.filter(|_| ended != shown).map(|text| (text, shown))
                };
                if let Some((text, shown)) = text {
                    match set_composition_text(&ctx2, ec, &comp, &text) {
                        Ok(()) => {
                            // Typed too, so an abbreviation kept counts as kept.
                            this.inner.borrow_mut().word.type_line_end(&shown);
                            config::detail("composition: line end changes the word");
                        }
                        Err(e) => config::log(&format!("composition: line end not written: {e:?}")),
                    }
                }
            }
            this.finish_composition(ec);
            Ok(())
        });
        self.inner.borrow_mut().word.set_line_macros(true);
        if !ran {
            config::detail("composition: line end, no edit session");
        }
        // As `note_caret_key` does for other keys that end a composition.
        self.inner.borrow_mut().set_lock_boundary(false);
    }

    /// Keeps the word of the composition a Left key ends, for a tone typed
    /// once the caret is back at its end. The key is counted here: it is
    /// posted to the window again, and posted keys never reach the input
    /// method (only keys from the input queue do; logged in Writer and WPS).
    fn remember_for_left(&self, ctx: &ITfContext) {
        let (keys, chars) = {
            let inner = self.inner.borrow();
            let shown = inner.word.shown();
            let chars = shown.strip_prefix(inner.prefix.as_str()).unwrap_or(shown).chars().count();
            (inner.comp_keys.clone().filter(|k| !k.is_empty()), chars)
        };
        let recall = keys
            .filter(|_| chars > 0)
            .and_then(|keys| remembered(ctx, &self.inner.borrow(), keys, chars, 0))
            .map(|r| Recall { left: 1, ..r });
        config::detail(&format!("recall: word kept at a Left key: {}", yes_no(recall.is_some())));
        self.inner.borrow_mut().recall = recall;
    }

    fn finish_composition(&self, ec: u32) {
        let comp = {
            let mut inner = self.inner.borrow_mut();
            // After a word end the sentence Đoán dấu guesses goes on.
            inner.word.reset_word();
            inner.comp_keys = None;
            inner.held = None;
            inner.prefix.clear();
            inner.composition.take()
        };
        if let Some(c) = comp {
            let _ = unsafe { c.EndComposition(ec) };
        }
    }

    fn attach_edit_sink(&self, ctx: Option<ITfContext>) {
        let old = self.inner.borrow_mut().edit_sink.take();
        if let Some((source, cookie)) = old {
            let _ = unsafe { source.UnadviseSink(cookie) };
        }
        let Some(ctx) = ctx else { return };
        let Ok(source) = ctx.cast::<ITfSource>() else { return };
        let sink: ITfTextEditSink = self.to_interface();
        let Ok(unknown) = sink.cast::<IUnknown>() else { return };
        match unsafe { source.AdviseSink(&ITfTextEditSink::IID, &unknown) } {
            Ok(cookie) => self.inner.borrow_mut().edit_sink = Some((source, cookie)),
            Err(e) => config::log(&format!("text edit sink not available: {e:?}")),
        }
    }

    fn focus_changed(&self, doc: Option<&ITfDocumentMgr>) {
        // Chromium may hand a shared context to another field.
        self.inner.borrow_mut().url_fields.clear();
        {
            let mut inner = self.inner.borrow_mut();
            // Excel moves a cell's first letter into an editor it opens
            // right then, ending the composition the letter started there.
            // The next letter carries the word on there, see `carry_plan`.
            let just_started = inner.comp_started.is_some_and(|t| t.elapsed().as_millis() < 200);
            // Excel changes focus twice for this: kept through both.
            if let Some(held) = inner.held.take()
                && just_started
                && inner.composition.is_some()
            {
                clickwatch::start();
                clickwatch::take();
                inner.held_carry = Some((held, std::time::Instant::now()));
            }
            if inner.composition.is_some() && just_started {
                let keys = inner.comp_keys.clone().filter(|k| !k.is_empty());
                let chars = inner.word.shown().chars().count();
                if let Some(keys) = keys
                    && chars > 0
                {
                    clickwatch::start();
                    clickwatch::take();
                    inner.carry = Some((keys, chars, std::time::Instant::now()));
                }
            }
            inner.word.forget_take_back();
            inner.broken = None;
            // The word brought back is in the field left behind.
            if std::mem::take(&mut inner.seed_restored) {
                inner.seed_next = None;
            }
            inner.back_at = None;
            inner.window_back_at = None;
            inner.retoned = None;
            inner.retone_plan = None;
            inner.private = None;
            inner.shows_text = None;
            inner.letter_after = None;
            inner.password = None;
            // The caret is wherever the new field has it.
            if let Some(after) = &mut inner.after_caret {
                after.moved();
            }
            inner.firefox_end = None;
            inner.rescue.forget();
            inner.quick.forget();
            let just_now = now_ms().saturating_sub(inner.symbol_at) <= MOVED_LETTER_MS;
            inner.symbols.field_changed(just_now);
            inner.symbol_edit = None;
            inner.capital.forget();
            inner.word.reset();
            // A lock in the document left behind does not join words here.
            inner.set_lock_boundary(false);
            inner.composition = None;
            inner.adopt = None;
            inner.key_seen = false;
            // An app may open its command line on the first letter and move
            // the letter there: the word goes on.
            if !inner.sent_keys || now_ms().saturating_sub(inner.tail_at) > MOVED_LETTER_MS {
                inner.tail.reset();
            }
            inner.slash.moved();
            inner.queued = None;
            inner.terminal.focus();
            inner.late.forget();
            // A word kept for its window is checked at the next key instead.
            if inner.recall.as_ref().is_some_and(|r| r.hwnd == 0) {
                inner.recall = None;
            }
            own_forget(&mut inner);
        }
        let ctx = doc.and_then(|d| unsafe { d.GetTop() }.ok());
        let (line, console) = self.focus_facts(doc, ctx.as_ref());
        let mut inner = self.inner.borrow_mut();
        inner.console = console || inner.force_console;
        drop(inner);
        config::log(&line);
        let old_words = doc.is_some() && self.inner.borrow().sent_keys && config::telegram();
        // Clicks before the first letter count too.
        crate::old_word::enable(old_words && clickwatch::start());
        crate::old_word::moved();
        self.attach_edit_sink(ctx);
        // No document: the user went to another app (measured on Windows 11
        // Notepad; the key sink's OnSetFocus is not called then). The word
        // was reset above, so the run it ended is learned before the save.
        if doc.is_none() {
            if wingosen_typing::save_now() {
                config::detail("learned: saving on focus out");
            }
        } else {
            // Another app may have learned or forgotten meanwhile.
            reload_learned();
        }
    }

    /// The focus line for the log, text-free, and whether the thread is a
    /// console's. ngosen-settings reads the line back for its report.
    fn focus_facts(&self, doc: Option<&ITfDocumentMgr>, ctx: Option<&ITfContext>) -> (String, bool) {
        let open = self.inner.borrow().thread_mgr.as_ref().and_then(|tm| {
            compartment(&tm.cast().ok()?, &GUID_COMPARTMENT_KEYBOARD_OPENCLOSE)
        });
        let disabled = ctx.and_then(|c| compartment(&c.cast().ok()?, &GUID_COMPARTMENT_KEYBOARD_DISABLED));
        // Transitory contexts are the ones Windows builds for apps that only
        // speak IMM32; their text is a stand-in, not the app's document.
        let transitory =
            ctx.and_then(|c| unsafe { c.GetStatus() }.ok()).map(|s| s.dwStaticFlags & TS_SS_TRANSITORY != 0);
        let emulated = ctx.map(is_imm_emulated);
        // Consoles (Windows Terminal, conhost) activate TSF with TF_TMAE_CONSOLE.
        let active_flags = self
            .inner
            .borrow()
            .thread_mgr
            .as_ref()
            .and_then(|tm| unsafe { tm.cast::<ITfThreadMgrEx>().ok()?.GetActiveFlags().ok() });
        let console = active_flags.is_some_and(|f| f & TF_TMAE_CONSOLE != 0);
        let line = format!(
            "focus: document {}, context {}, transitory {transitory:?}, imm emulated {emulated:?}, keyboard open {open:?}, disabled {disabled:?}, active flags {active_flags:x?}",
            yes_no(doc.is_some()),
            yes_no(ctx.is_some())
        );
        (line, console)
    }
}

/// Reads an integer TSF compartment; None when it is unset.
fn compartment(mgr: &ITfCompartmentMgr, id: &GUID) -> Option<i32> {
    let value = unsafe { mgr.GetCompartment(id).ok()?.GetValue().ok()? };
    let v = unsafe { &value.Anonymous.Anonymous };
    (v.vt == VT_I4).then(|| unsafe { v.Anonymous.lVal })
}

/// A word just finished, followed by `after` typed characters, kept from its keys
/// where the app's own account of its text cannot be used: windows that hide
/// it, and IMM32 windows that report a caret past their text (Excel's cell
/// editor). Only while clicks are watched: a click moves the caret off it.
fn remembered(ctx: &ITfContext, inner: &Inner, keys: String, chars: usize, after: usize) -> Option<Recall> {
    let id = ctx_id(ctx);
    let hidden = inner.hidden.contains(&id);
    // IMM32 windows: Excel's cell editor reports text it cannot be trusted
    // with; LibreOffice and WPS report none. Java is left out: IntelliJ
    // mangles Backspaces sent to its window.
    let window = if hidden || !is_imm_emulated(ctx) { None } else { imm::focus() };
    let kept = hidden || window.is_some_and(|h| imm::answers_feed(h) || !imm::is_java(h));
    if !kept || !clickwatch::start() {
        return None;
    }
    // Only a click after the word moves the caret off it.
    clickwatch::take();
    let hwnd = window.map_or(0, |h| h.0 as usize);
    // Retyped in a composition, after Backspaces: see `retype_word`.
    Some(Recall { ctx: id, keys, chars, after, retype: window.is_some(), hwnd, left: 0 })
}

/// Takes over the one composition another context left in this one: a
/// composition of ours started over its text replaces it.
fn take_over_composition(cc: &ITfContextComposition, ec: u32, sink: &ITfCompositionSink) -> Option<ITfComposition> {
    let views = unsafe { cc.EnumCompositions() }.ok()?;
    let mut v = [None];
    let mut got = 0;
    unsafe { views.Next(&mut v, &mut got) }.ok()?;
    let view = v[0].take()?;
    if let Ok(c) = unsafe { cc.TakeOwnership(ec, &view, sink) } {
        return Some(c);
    }
    let range = unsafe { view.GetRange() }.ok()?;
    match unsafe { cc.StartComposition(ec, &range, sink) } {
        Ok(c) => Some(c),
        Err(e) => {
            config::log(&format!("composition not taken over: {e}"));
            None
        }
    }
}

/// See `Word::sync_text`.
/// The end of `text` a `type_key` result replaces: `before`, the word
/// given to it, and `reach` characters before that (a key moved back across
/// a Space). None when the text read does not hold them.
fn reached<'a>(text: &'a str, before: &str, reach: usize) -> Option<&'a str> {
    let word_start = text.len().checked_sub(before.len())?;
    if !text.ends_with(before) {
        return None;
    }
    let start = match reach {
        0 => word_start,
        n => text[..word_start].char_indices().rev().nth(n - 1)?.0,
    };
    Some(&text[start..])
}

/// Starts the word over with these keys.
fn type_keys(inner: &mut Inner, keys: &str) {
    inner.word.reset();
    for k in keys.chars() {
        let shown = inner.word.shown().to_owned();
        inner.word.type_key(k, &shown);
    }
}

fn sync_word(inner: &mut Inner, text: &str) {
    inner.word.sync_text(text);
    let note = inner.word.lead_note();
    if !note.is_empty() {
        config::detail(&format!("sync: {note} ({})", inner.word.lead_counts()));
    }
}

/// Whether a word end may be rewritten through the window: only where the
/// delete and insert go to the window together, in order, before any later
/// key (an Edit control, or Backspaces and characters sent straight to the
/// window), and at the end of a word.
/// Whether the focused window is a plain Edit control that takes edits
/// (`imm_end_safe`).
fn imm_edit_rewrites() -> bool {
    imm::focus().is_some_and(|hwnd| {
        imm::document_feed(hwnd).is_some_and(|feed| feed.is_edit_control()) && imm::edit_takes_rewrites(hwnd)
    })
}

/// Whether the window draws the field itself: neither an Edit control nor
/// Scintilla.
fn draws_own_field(feed: &imm::Feed, hwnd: HWND) -> bool {
    !feed.is_edit_control() && !imm::is_scintilla(hwnd)
}

/// Whether a macro may be written in a window that draws its own field. Such
/// a window cannot say whether it holds a selection or several carets, but
/// the word was typed whole just now: Backspaces and characters do to it what
/// the letters did. Not where the keys go another way, nor when the text read
/// may lack the last of them.
fn drawn_macro_safe(inner: &Inner, feed: &imm::Feed, hwnd: HWND) -> bool {
    inner.transitory == Transitory::MessageChars
        && !inner.as_keys
        && !inner.console
        && !inner.sent_keys
        && !config::excel()
        && draws_own_field(feed, hwnd)
        && !inner.late.unsure()
        && !feed.char_after().is_some_and(is_word_char)
}

fn imm_end_safe(inner: &Inner, feed: &imm::Feed, hwnd: HWND) -> bool {
    // An Edit control (Notepad before Windows 11) has one caret, and a
    // selection in it is the app's to replace; one that filters what is typed
    // is left out, as EM_REPLACESEL would get past the filter. Otherwise
    // messagechars only for Scintilla, which can say there is one plain
    // caret; other windows could select, overtype or hold several carets.
    let plain = if feed.is_edit_control() {
        !feed.has_selection() && imm::edit_takes_rewrites(hwnd)
    } else {
        inner.transitory == Transitory::MessageChars && imm::scintilla_plain_caret(hwnd)
    };
    plain && !feed.char_after().is_some_and(is_word_char)
}

/// Forgets the word's keys when a mouse button went down since the last
/// look: a click can move the caret to an identical word, select or paste,
/// and the text may read the same. Arrows and shortcuts do the same in
/// `note_caret_key`. False when clicks cannot be seen: a word end then
/// leaves the word alone.
fn check_clicks(inner: &mut Inner) -> bool {
    if !clickwatch::start() {
        return false;
    }
    if clickwatch::starts() != inner.word_watch {
        // Started since the last look, by any caller: clicks before that
        // were not seen.
        inner.word_watch = clickwatch::starts();
        inner.word_presses = clickwatch::presses();
        inner.word.moved();
        return true;
    }
    let presses = clickwatch::presses();
    if presses != inner.word_presses {
        inner.word_presses = presses;
        inner.word.moved();
    }
    true
}

/// As `check_clicks`, while a composition is open: a click keeps the word it
/// shows, which the next key types on, and forgets only the text before it,
/// so no key moves back across a Space into text the caret may have left.
fn check_clicks_composing(inner: &mut Inner) -> bool {
    if !clickwatch::start() {
        return false;
    }
    let (starts, presses) = (clickwatch::starts(), clickwatch::presses());
    if starts != inner.word_watch || presses != inner.word_presses {
        inner.word_watch = starts;
        inner.word_presses = presses;
        inner.word.forget_lead();
    }
    true
}

/// Forgets the word's keys when a Scintilla editor's caret is in another
/// document or on another line: a tab change (Ctrl+wheel over the tabs)
/// keeps the same window, Backspace can join lines, and the feed shows one
/// line, whose text may read the same.
/// Whether the window's caret is where the last Space left it: the same
/// editor, document and position, with the same text before it.
fn window_back_here(inner: &Inner, hwnd: HWND, feed: &imm::Feed) -> bool {
    inner.window_back_at.as_ref().is_some_and(|(h, caret, tail)| {
        *h == hwnd.0 as usize
            && caret.is_some()
            && imm::window_caret(hwnd) == *caret
            && feed.before().ends_with(tail.as_str())
    })
}

fn check_document(inner: &mut Inner, hwnd: HWND) {
    let document = imm::scintilla_place(hwnd);
    if document != inner.word_document {
        inner.word_document = document;
        inner.word.moved();
    }
}

fn own_set(inner: &mut Inner, w: String) {
    inner.own_seen.push_back((w.clone(), std::time::Instant::now()));
    while inner.own_seen.len() > 128 {
        inner.own_seen.pop_front();
    }
    inner.own = Some(w);
    inner.own_prev = None;
}

fn own_forget(inner: &mut Inner) {
    // The caret may be on another word now: its keys are not these.
    inner.word.reset();
    inner.own_line.reset();
    inner.own = None;
    inner.own_prev = None;
    inner.own_seen.clear();
}

fn yes_no(b: bool) -> &'static str {
    if b { "yes" } else { "no" }
}

/// The word right before an empty selection, when nothing word-like follows
/// the caret.
/// Whether the field has a letter right before the composition's word (before
/// `prefix`, the part of the word already in the field). Not after it: the
/// separator that ends the word goes between them, and Chromium editors (VS
/// Code) report text after the caret that a delete has just removed. False
/// when the text cannot be read.
fn composition_joins_letters(ec: u32, comp: &ITfComposition, prefix: &str) -> Result<bool> {
    let range = unsafe { comp.GetRange()? };
    let start = unsafe { range.Clone()? };
    unsafe { start.Collapse(ec, TF_ANCHOR_START)? };
    let before = edit::text_before(&start, ec, prefix.encode_utf16().count() + 2)?;
    let Some(rest) = before.strip_suffix(prefix) else { return Ok(false) };
    Ok(rest.chars().next_back().is_some_and(wingosen_typing::joins_word))
}

fn word_to_recompose(ec: u32, sel: &ITfRange, letter_after: Option<char>, inner: &Inner) -> Result<Option<String>> {
    if !edit::is_empty(sel, ec)? {
        config::detail("composition: selection not empty, no word picked up");
        return Ok(None);
    }
    let Ok(text) = edit::text_before(sel, ec, READ_BACK) else {
        config::detail("composition: text before the caret unreadable");
        return Ok(None);
    };
    // VS Code may still report a letter it has just replaced after the caret:
    // a word taken up again ends at the caret unless that letter stood there as it began.
    let ends_here = inner.letter_after.is_some_and(|c| c != letter_after)
        && trailing_word(&text).is_some_and(|w| inner.word.has_reopened(w));
    if letter_after.is_some() && !ends_here {
        config::detail("composition: letter after the caret, no word picked up");
        return Ok(None);
    }
    let word = trailing_word(&text).filter(|w| !w.is_empty()).map(str::to_owned);
    if word.is_none() {
        config::detail(&format!("composition: no word in {} chars before the caret", text.chars().count()));
    }
    Ok(word)
}

/// The range of `word` right before the empty selection `sel`, or None when
/// the text there is shorter.
fn word_range(sel: &ITfRange, ec: u32, word: &str) -> Result<Option<ITfRange>> {
    let units = word.encode_utf16().count() as i32;
    let r = unsafe { sel.Clone()? };
    let mut moved = 0i32;
    unsafe { r.ShiftStart(ec, -units, &mut moved, std::ptr::null())? };
    if moved != -units {
        return Ok(None);
    }
    config::detail(&format!("composition: composed over {units} units before the caret"));
    Ok(Some(r))
}

/// The last `n` characters of `text`.
fn last_chars(text: &str, n: usize) -> String {
    let mut tail: Vec<char> = text.chars().rev().take(n).collect();
    tail.reverse();
    tail.into_iter().collect()
}

/// Writes `new` over `replaced`, the text right before the caret, by
/// composing over it and ending the composition at once: fields on a
/// composition route drop edits outside one. None when nothing was
/// written; else whether the text read back ends with `new`.
fn rewrite_before_caret(
    ctx: &ITfContext,
    ec: u32,
    sink: &ITfCompositionSink,
    replaced: &str,
    new: &str,
) -> Result<Option<bool>> {
    let Some(sel) = edit::selection(ctx, ec)? else { return Ok(None) };
    if !edit::is_empty(&sel, ec)? {
        return Ok(None);
    }
    // The words before the composition are the engine's, not read: the app
    // may have changed them (Word capitalizes a sentence's first word).
    if !wingosen_typing::ends_as_typed(&edit::text_before(&sel, ec, LEAD_READ)?, replaced) {
        config::detail("composition: text before the caret is not what the move replaces");
        return Ok(None);
    }
    let Some(range) = word_range(&sel, ec, replaced)? else { return Ok(None) };
    let cc: ITfContextComposition = ctx.cast()?;
    let comp = unsafe { cc.StartComposition(ec, &range, sink)? };
    let wide: Vec<u16> = new.encode_utf16().collect();
    let written = unsafe { comp.GetRange() }.and_then(|r| unsafe { r.SetText(ec, 0, &wide) }.map(|()| r));
    if let Ok(r) = &written {
        let caret = unsafe { r.Collapse(ec, TF_ANCHOR_END) }.and_then(|()| edit::set_caret(ctx, ec, r));
        if let Err(e) = caret {
            config::log(&format!("composition: caret not moved after a rewrite: {e:?}"));
        }
    }
    let _ = unsafe { comp.EndComposition(ec) };
    if let Err(e) = written {
        config::log(&format!("composition: rewrite failed: {e:?}"));
        return Ok(None);
    }
    // Written: a failed read only says the text cannot be checked.
    let back = match edit::selection(ctx, ec) {
        Ok(Some(sel)) => edit::text_before(&sel, ec, LEAD_READ).unwrap_or_default(),
        _ => String::new(),
    };
    Ok(Some(wingosen_typing::ends_as_typed(&back, new)))
}

fn set_composition_text(ctx: &ITfContext, ec: u32, comp: &ITfComposition, text: &str) -> Result<()> {
    let range = write_composition_text(ctx, ec, comp, text)?;
    unsafe { range.Collapse(ec, TF_ANCHOR_END)? };
    edit::set_caret(ctx, ec, &range)
}

/// `set_composition_text` with the caret left where it is.
fn write_composition_text(ctx: &ITfContext, ec: u32, comp: &ITfComposition, text: &str) -> Result<ITfRange> {
    let range = unsafe { comp.GetRange()? };
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe { range.SetText(ec, 0, &wide)? };
    if let Some(atom) = attr::current() {
        let _ = attr::apply(ctx, ec, &range, atom);
    }
    Ok(range)
}

impl ITfDisplayAttributeProvider_Impl for TextService_Impl {
    fn EnumDisplayAttributeInfo(&self) -> Result<IEnumTfDisplayAttributeInfo> {
        guard("EnumDisplayAttributeInfo", || Ok(attr::infos()))
    }

    fn GetDisplayAttributeInfo(&self, guid: *const GUID) -> Result<ITfDisplayAttributeInfo> {
        guard("GetDisplayAttributeInfo", || {
            if guid.is_null() {
                return Err(windows::Win32::Foundation::E_INVALIDARG.into());
            }
            attr::info(unsafe { &*guid })
        })
    }
}

impl ITfTextInputProcessor_Impl for TextService_Impl {
    fn Activate(&self, ptim: Ref<ITfThreadMgr>, tid: u32) -> Result<()> {
        self.ActivateEx(ptim, tid, 0)
    }

    fn Deactivate(&self) -> Result<()> {
        guard("Deactivate", || {
            // Never started, see `secure`.
            if self.inner.borrow().thread_mgr.is_none() {
                return Ok(());
            }
            // A thread that ends with Ngo Sen still chosen (a window closing,
            // also one behind) is no switch: taken for one, the program moved
            // the whole session to English.
            if crate::tray::still_chosen() {
                crate::tray::tell_ended();
            } else {
                crate::tray::tell(false);
            }
            crate::logwin::close();
            // Needs the thread manager, which is let go further down.
            self.remove_button(true);
            self.attach_edit_sink(None);
            repost::close();
            stop_looking();
            clickwatch::on_press(None);
            clickwatch::stop();
            crate::old_word::enable(false);
            crate::convert_key::cancel();
            crate::convert_key::settle_kept();
            crate::notice::close();
            self.inner.borrow_mut().own_watch = false;
            let (tm, tid, cookie) = {
                let mut inner = self.inner.borrow_mut();
                inner.composition = None;
                // As at a focus change: a pending take-back would keep the
                // run open, and the save below would miss it.
                inner.word.forget_take_back();
                inner.word.reset();
                (inner.thread_mgr.take(), inner.tid, inner.thread_mgr_cookie.take())
            };
            // The app may close next: what it learned since the last save,
            // the run just ended above included, would be lost.
            match wingosen_typing::save_and_wait() {
                Ok(true) => config::detail("learned: saved at deactivate"),
                Ok(false) => {}
                Err(e) => config::log(&format!("learned: not saved at deactivate: {e}")),
            }
            if let Some(tm) = tm {
                if let Ok(km) = tm.cast::<ITfKeystrokeMgr>() {
                    // Taken first: TSF may call back into this service.
                    let convert = self.inner.borrow_mut().convert_preserved.take();
                    if let Some(key) = convert {
                        unpreserve_convert(&km, key);
                    }
                    forget_switch_held();
                    let _ = unsafe { km.UnadviseKeyEventSink(tid) };
                }
                if let (Some(cookie), Ok(source)) = (cookie, tm.cast::<ITfSource>()) {
                    let _ = unsafe { source.UnadviseSink(cookie) };
                }
            }
            // Taken first: a borrow in the loop head would live through the loop.
            let watches = {
                let mut inner = self.inner.borrow_mut();
                [inner.settings_watch.take(), inner.mode_watch.take()]
            };
            for watch in watches {
                if let Some((comp, cookie)) = watch
                    && let Ok(source) = comp.cast::<ITfSource>()
                {
                    let _ = unsafe { source.UnadviseSink(cookie) };
                }
            }
            config::log("deactivated");
            Ok(())
        })
    }
}

impl ITfTextInputProcessorEx_Impl for TextService_Impl {
    fn ActivateEx(&self, ptim: Ref<ITfThreadMgr>, tid: u32, flags: u32) -> Result<()> {
        guard("ActivateEx", || {
            if secure(flags) {
                return Ok(());
            }
            let tm = ptim.ok()?.clone();
            // Before the settings are read: a save in between still rings.
            self.watch_settings(&tm);
            let activated = (|| -> Result<()> {
                {
                    let mut inner = self.inner.borrow_mut();
                    inner.thread_mgr = Some(tm.clone());
                    inner.tid = tid;
                    inner.mode = config::edit_mode();
                    inner.chromium_composes = false;
                    inner.url_fields.clear();
                    inner.transitory = config::transitory();
                    inner.route = config::route();
                    inner.ignore_after_caret = config::ignore_after_caret();
                    inner.after_caret = config::suggests_after_caret().then(Default::default);
                    inner.firefox_end = None;
                    inner.sent_keys = config::listed_sent_keys();
                    inner.console_del = inner.sent_keys || config::console_del();
                    inner.force_console = inner.sent_keys || config::listed_console();
                    inner.console_erase = config::console_erase();
                    config::console_may_change();
                    inner.lock_key = config::lock_word_key();
                    inner.rescue.on = config::retype_after_switch();
                    config::load_own_rule();
                    inner.convert_key = config::convert_key();
                    inner.quick_options = config::quick_options();
                    inner.capital_options = config::capital_options();
                    inner.guess = config::guess_options();
                    inner.fixes_commands = config::fixes_commands();
                    inner.fix_misspellings = config::fix_misspellings();
                    inner.logging = config::reload_log_level() >= 1;
                    wingosen_typing::set_settings(config::typing_settings());
                    wingosen_typing::set_raw_after_slash(config::raw_after_slash());
                    config::load_macros();
                    // The lists, then the user's words (about 45 ms), off this thread.
                    wingosen_typing::preload_lists(config::dictionary_words);
                    preload_store_if_used(inner.guess);
                    inner.word.reload();
                }
                if self.inner.borrow().mode == EditMode::Composition {
                    start_composition_mode();
                }
                let km: ITfKeystrokeMgr = tm.cast()?;
                let key_sink: ITfKeyEventSink = self.to_interface();
                unsafe { km.AdviseKeyEventSink(tid, &key_sink, true)? };
                self.preserve_convert_key();

                let source: ITfSource = tm.cast()?;
                let tm_sink: ITfThreadMgrEventSink = self.to_interface();
                let unknown: IUnknown = tm_sink.cast()?;
                let cookie = unsafe { source.AdviseSink(&ITfThreadMgrEventSink::IID, &unknown)? };
                self.inner.borrow_mut().thread_mgr_cookie = Some(cookie);

                self.follow_mode();
                self.fit_button();
                crate::tray::tell(true);
                crate::logwin::open();
                let focus = unsafe { tm.GetFocus() }.ok();
                self.focus_changed(focus.as_ref());
                let (mode, transitory) = {
                    let inner = self.inner.borrow();
                    (inner.mode, inner.transitory)
                };
                let dll = crate::register::dll_name();
                config::log(&format!("activated, {dll}, mode {mode:?}, transitory {transitory:?}, flags {flags:#x}"));
                Ok(())
            })();
            if activated.is_err() {
                // Deactivate does not follow a failed activation.
                self.unwatch_settings();
                crate::logwin::close();
                let (tm, convert) = {
                    let mut inner = self.inner.borrow_mut();
                    (inner.thread_mgr.clone(), inner.convert_preserved.take())
                };
                if let Some(km) = tm.and_then(|tm| tm.cast::<ITfKeystrokeMgr>().ok())
                    && let Some(key) = convert
                {
                    unpreserve_convert(&km, key);
                }
            }
            if activated.is_ok() {
                // Only now: Deactivate, which drops it, follows success alone.
                let this = self.to_object();
                clickwatch::on_press(Some(std::rc::Rc::new(move || this.press_in_field())));
            }
            activated
        })
    }
}

impl ITfKeyEventSink_Impl for TextService_Impl {
    fn OnSetFocus(&self, foreground: BOOL) -> Result<()> {
        guard("OnSetFocus", || {
            {
                let mut inner = self.inner.borrow_mut();
                inner.tap.reset();
            }
            {
                // Back from another window, the caret may be where it was:
                // Backspace there deletes.
                let mut inner = self.inner.borrow_mut();
                inner.word.forget_take_back();
                inner.broken = None;
                inner.back_at = None;
                inner.window_back_at = None;
                inner.retoned = None;
                inner.retone_plan = None;
                inner.rescue.forget();
            }
            if foreground.as_bool() {
                // The icon may have come or gone while another app was in front.
                self.meet_tray();
                let mut inner = self.inner.borrow_mut();
                inner.word.reset();
                inner.tail.reset();
                inner.recall = None;
                own_forget(&mut inner);
            }
            Ok(())
        })
    }

    fn OnTestKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        guard("OnTestKeyDown", || {
            if imm::is_ours(wparam.0) || self.sent_key_back(wparam.0, lparam, true) {
                return Ok(false.into());
            }
            if let Some(eaten) = self.key_behind_terminal(wparam.0, lparam, true) {
                return Ok(eaten.into());
            }
            if let Some(eaten) = self.key_in_paste(wparam.0, lparam, false) {
                return Ok(eaten.into());
            }
            if self.inner.borrow().english {
                self.tap_down(wparam.0);
                crate::old_word::moved();
                let plan = self.plan_english_all(pic.as_ref(), wparam.0);
                self.note_late(wparam.0, plan == Plan::Pass);
                self.inner.borrow_mut().tested = Some((wparam.0, plan));
                self.follow_english_key(pic.as_ref(), wparam.0, lparam.0, plan == Plan::Pass, true);
                return Ok((plan != Plan::Pass).into());
            }
            self.watch_overwrite(wparam.0);
            self.tap_down(wparam.0);
            if !std::mem::replace(&mut self.inner.borrow_mut().key_seen, true) {
                config::log(&format!("first key after focus, context {}", yes_no(pic.is_some())));
            }
            let Some(ctx) = pic.as_ref() else {
                if letter_for(wparam.0).is_some() {
                    config::log("letter key without a context");
                }
                return Ok(false.into());
            };
            if self.keyboard_off(ctx) {
                return Ok(self.replaced_key(ctx, wparam.0).is_some().into());
            }
            if self.rescue_key(ctx, wparam.0) {
                return Ok(true.into());
            }
            if self.confirm_vanished(ctx, wparam.0) {
                self.inner.borrow_mut().swallow = Some(wparam.0);
                return Ok(true.into());
            }
            let plan = self.plan_all(ctx, wparam.0);
            self.watch_letter(ctx, wparam.0, plan);
            self.note_caret_key(wparam.0, plan);
            self.inner.borrow_mut().tested = Some((wparam.0, plan));
            if matches!(plan, Plan::Pass | Plan::Behind(_)) && self.console_on() {
                self.console_pass(wparam.0);
            }
            Ok((plan != Plan::Pass || self.replaced_key(ctx, wparam.0).is_some()).into())
        })
    }

    fn OnKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        guard("OnKeyDown", || {
            if imm::is_ours(wparam.0) || self.sent_key_back(wparam.0, lparam, false) {
                return Ok(false.into());
            }
            if let Some(eaten) = self.key_behind_terminal(wparam.0, lparam, false) {
                return Ok(eaten.into());
            }
            if let Some(eaten) = self.key_in_paste(wparam.0, lparam, true) {
                return Ok(eaten.into());
            }
            if self.inner.borrow().english {
                // Ctrl and Shift come here without OnTestKeyDown.
                self.tap_down(wparam.0);
                let tested = self.inner.borrow_mut().tested.take().filter(|(vk, _)| *vk == wparam.0);
                let plan = tested.map_or_else(
                    || {
                        let plan = self.plan_english_all(pic.as_ref(), wparam.0);
                        self.note_late(wparam.0, plan == Plan::Pass);
                        plan
                    },
                    |(_, plan)| plan,
                );
                self.follow_english_key(pic.as_ref(), wparam.0, lparam.0, plan == Plan::Pass, false);
                let Some(ctx) = pic.as_ref() else {
                    return Ok(matches!(plan, Plan::Behind(c) if self.queue_keys(0, &c.to_string())).into());
                };
                let (plan, kept) = match self.settle_symbol(ctx, plan, wparam, lparam) {
                    Ok(settled) => settled,
                    Err(eaten) => return Ok(eaten.into()),
                };
                let eaten = match plan {
                    Plan::Queue(key) => self.queue_key(ctx, key),
                    Plan::Behind(c) => self.queue_keys(0, &c.to_string()),
                    _ => self.write_symbol(ctx, plan, kept, wparam, lparam),
                };
                return Ok(eaten.into());
            }
            // Not every app tests a key first; seen twice, a key counts once.
            self.watch_overwrite(wparam.0);
            // Ctrl and Shift come here without OnTestKeyDown.
            self.tap_down(wparam.0);
            let Some(ctx) = pic.as_ref() else { return Ok(false.into()) };
            if self.keyboard_off(ctx) {
                return Ok(self.type_replaced(ctx, wparam.0).into());
            }
            if self.inner.borrow_mut().swallow.take() == Some(wparam.0) {
                return Ok(true.into());
            }
            if self.take_back_rescue(ctx, wparam.0) {
                return Ok(true.into());
            }
            let tested = self.inner.borrow_mut().tested.take();
            let (tested, plan) = match tested {
                Some((vk, plan)) if vk == wparam.0 => (true, plan),
                _ => {
                    if self.confirm_vanished(ctx, wparam.0) {
                        return Ok(true.into());
                    }
                    let plan = self.plan_all(ctx, wparam.0);
                    self.watch_letter(ctx, wparam.0, plan);
                    self.note_caret_key(wparam.0, plan);
                    (false, plan)
                }
            };
            let (plan, symbol_kept) = match self.settle_symbol(ctx, plan, wparam, lparam) {
                Ok(settled) => settled,
                Err(eaten) => return Ok(eaten.into()),
            };
            let eaten = match plan {
                // Written above.
                Plan::Paste => true,
                Plan::Pass => {
                    if !tested && self.console_on() {
                        self.console_pass(wparam.0);
                    }
                    false
                }
                Plan::Behind(c) => {
                    if !tested {
                        self.console_pass(wparam.0);
                    }
                    self.queue_keys(0, &c.to_string())
                }
                Plan::Game => self.type_in_game(ctx, Some((wparam, lparam))),
                Plan::Cell(letter) => self.end_in_cell(ctx, letter, wparam, lparam),
                // A digit the old Windows layout would turn into a letter is
                // left to `type_replaced`.
                Plan::SendAgain(target) => {
                    self.replaced_key(ctx, wparam.0).is_none() && repost::key(HWND(target as *mut _), wparam, lparam)
                }
                Plan::Console(ch) => self.type_console(ctx, ch),
                Plan::Command(ch) => self.type_command(ch),
                Plan::TerminalBack => self.take_back_in_terminal(),
                Plan::CommandBack => {
                    // Sent again it comes back with nothing to take back, and is counted then.
                    let done = self.take_back_command(ctx)
                        || (is_imm_emulated(ctx) && imm::focus().is_some_and(|h| repost::key(h, wparam, lparam)));
                    if !done {
                        self.console_pass(wparam.0);
                    }
                    done
                }
                Plan::ConsoleLine if self.inner.borrow().sent_keys => {
                    self.end_console_line(ctx);
                    // Enter went with the word.
                    true
                }
                Plan::ConsoleLine => {
                    self.end_console_line(ctx);
                    // Sent again where an IMM32 app drops a key claimed and
                    // handed back, as for `EndCompositionLine`.
                    is_imm_emulated(ctx) && imm::focus().is_some_and(|h| repost::key(h, wparam, lparam))
                }
                Plan::TerminalLine => {
                    self.end_composition_at_line_end(ctx);
                    // xterm.js reads a composition by a length it updates in
                    // a task of its own after each change: Enter right behind
                    // the word would run the line without its last letters.
                    // The page runs in another process, so waiting here lets
                    // that task run; keys typed meanwhile stay behind Enter.
                    std::thread::sleep(TERMINAL_ENTER_WAIT);
                    is_imm_emulated(ctx) && imm::focus().is_some_and(|h| repost::key(h, wparam, lparam))
                }
                Plan::Letter(ch) if self.uses_composition(ctx) => {
                    let start = std::time::Instant::now();
                    let eaten = self.type_in_composition(ctx, ch);
                    // Time only, never the text.
                    config::detail(&format!("composition: letter in {} us", start.elapsed().as_micros()));
                    eaten
                }
                Plan::Letter(ch) if self.inner.borrow().as_keys => self.type_as_keys(ch),
                Plan::Letter(ch) => self.type_in_place(ctx, ch),
                Plan::Hold(key) => {
                    // The window the key was typed in: the edit may move focus.
                    let target = imm::focus();
                    let done = self.hold_key(ctx, key);
                    // Enter goes on to the app, behind the text. A key not
                    // written is sent again, as an IMM32 app drops one claimed
                    // and handed back.
                    (done && !matches!(key, Held::Line | Held::Leave))
                        || (self.replaced_key(ctx, wparam.0).is_none() && target.is_some_and(|h| repost::key(h, wparam, lparam)))
                }
                Plan::Back => self.composition_backspace(ctx),
                Plan::CommitWith(c) => self.commit_with(ctx, c),
                Plan::Imm(ch) => self.type_imm(ctx, ch),
                Plan::WindowRetone(ch, planned) => {
                    // Not written: the key goes on, sent again, as an IMM32
                    // app drops a key claimed and handed back.
                    let target = imm::focus().filter(|h| h.0 as usize == planned);
                    target.is_some_and(|h| {
                        self.retone_in_window(ctx, h, ch)
                            || (is_imm_emulated(ctx) && self.replaced_key(ctx, wparam.0).is_none() && repost::key(h, wparam, lparam))
                    })
                }
                Plan::ImmLine => {
                    // The window Enter was typed in: the edit may make the
                    // app move focus (EN_CHANGE), and Enter belongs here.
                    let target = imm::focus();
                    self.end_line_in_window();
                    self.inner.borrow_mut().late.forget();
                    // Enter goes on to the app, behind the word: sent again,
                    // as an IMM32 app drops a key claimed and handed back.
                    is_imm_emulated(ctx) && target.is_some_and(|h| repost::key(h, wparam, lparam))
                }
                Plan::Queue(key) => self.queue_key(ctx, key),
                Plan::Type(c) => self.type_plain(ctx, c),
                Plan::Recall => {
                    let replay = self.inner.borrow_mut().replay.take();
                    replay.is_some_and(|(n, keys)| {
                        let sent = imm::send_keys(n, &keys);
                        config::detail(&format!("recall: word sent again, {} keys: {}", keys.chars().count(), yes_no(sent)));
                        sent
                    })
                }
                Plan::Retype(ch) => self.retype_word(ctx, ch),
                Plan::Quick(edit) => self.quick_write(ctx, edit),
                Plan::WindowQuick(edit, hwnd) => self.window_quick(edit, hwnd),
                Plan::Symbol | Plan::ComposedSymbol | Plan::WindowSymbol(_) => {
                    self.write_symbol(ctx, plan, symbol_kept, wparam, lparam)
                }
                Plan::ConsoleSymbol => {
                    let target = imm::focus();
                    // Not written: the Space goes on, sent again where an
                    // IMM32 app drops a key claimed and handed back. That
                    // one comes back here and is counted then.
                    self.symbol_console(ctx)
                        || (is_imm_emulated(ctx) && target.is_some_and(|h| repost::key(h, wparam, lparam)))
                        || {
                            self.console_pass(wparam.0);
                            false
                        }
                }
                Plan::Mend => {
                    self.mend(ctx)
                        || ((is_imm_emulated(ctx) || firefox_drops(wparam.0))
                            && imm::focus().is_some_and(|h| repost::key(h, wparam, lparam)))
                }
                Plan::TakeBack if self.uses_composition(ctx) => {
                    let done = self.take_back_in_composition(ctx);
                    if !done {
                        // The app deletes the word end: the sentence no
                        // longer ends there.
                        self.inner.borrow_mut().word.moved();
                    }
                    done
                }
                Plan::TakeBack if self.inner.borrow().as_keys => {
                    let done = self.take_back_as_keys(ctx);
                    if !done {
                        self.own_key(VK_BACK.0 as usize);
                    }
                    done
                }
                Plan::TakeBack => {
                    // A claimed Backspace handed back is dropped by an IMM32
                    // app: send it again, it comes back with nothing to take
                    // back and goes through.
                    self.take_back_in_place(ctx)
                        || (is_imm_emulated(ctx) && imm::focus().is_some_and(|h| repost::key(h, wparam, lparam)))
                }
                Plan::WindowTakeBack(planned, document) => {
                    // Only to the window and document the plan was made for:
                    // focus or the tab may have changed since. An Edit
                    // control has one document: a selection made since is
                    // refused by `take_back_in_window`, which hands the key
                    // back.
                    let same = |h: &HWND| {
                        h.0 as usize == planned
                            && (imm::is_edit_class(*h) || imm::scintilla_caret(*h).is_some_and(|(d, _)| d == document))
                    };
                    match imm::focus().filter(same) {
                        Some(h) => self.take_back_in_window(h) || repost::key(h, wparam, lparam),
                        None => {
                            let mut inner = self.inner.borrow_mut();
                            inner.word.forget_take_back();
                            inner.window_back_at = None;
                            false
                        }
                    }
                }
                Plan::EndLine | Plan::EndCompositionLine => {
                    if plan == Plan::EndLine {
                        self.end_line_in_place(ctx);
                    } else {
                        self.end_composition_at_line_end(ctx);
                    }
                    // Enter always goes on to the app, behind the word: sent
                    // again where an IMM32 app or Firefox drops a key claimed
                    // and handed back, as for `EndComposition`.
                    (is_imm_emulated(ctx) || firefox_drops(wparam.0))
                        && imm::focus().is_some_and(|h| repost::key(h, wparam, lparam))
                }
                Plan::EndComposition => {
                    // Only where the Left key is sent again below and so
                    // comes back through `recall_plan` to be counted.
                    let left = wparam.0 == VK_LEFT.0 as usize && !modifier_down() && !key_down(VK_SHIFT.0);
                    let emulated = is_imm_emulated(ctx);
                    if left && emulated {
                        self.remember_for_left(ctx);
                    }
                    // The window the key was typed in: the edit may move focus.
                    let target = imm::focus();
                    {
                        let mut inner = self.inner.borrow_mut();
                        let shown = inner.word.shown().to_owned();
                        inner.symbols.wrote_as_shown(&shown);
                    }
                    self.end_composition(ctx);
                    // An IMM32 app drops a key we claimed and hand back, and a
                    // key left to it in OnTestKeyDown arrives before the word
                    // (Java). Firefox drops keys as well (`firefox_drops`), and
                    // Word some (`word_drops`). Send the key again behind the
                    // word; it comes back here with no composition and goes
                    // through.
                    let drops = emulated || firefox_drops(wparam.0) || word_drops(wparam.0);
                    let sent = drops && target.is_some_and(|h| repost::key(h, wparam, lparam));
                    if left && !(sent && emulated) {
                        // The key goes to the app unseen: the caret is lost.
                        self.inner.borrow_mut().recall = None;
                    }
                    sent
                }
            };
            Ok((eaten || self.type_replaced(ctx, wparam.0)).into())
        })
    }

    fn OnTestKeyUp(&self, pic: Ref<ITfContext>, w: WPARAM, l: LPARAM) -> Result<BOOL> {
        guard("OnTestKeyUp", || {
            if imm::no_scan_code(l) {
                crate::convert_key::paste::came_up(w.0);
            }
            self.inner.borrow_mut().rescue.key_up(w.0);
            if self.inner.borrow().english {
                self.tap_up(pic.as_ref(), w.0);
                return Ok(false.into());
            }
            if w.0 == VK_BACK.0 as usize && !imm::from_us() {
                self.inner.borrow_mut().overwrite.key(OverwriteKey::BackspaceUp, now_ms());
            }
            self.tap_up(pic.as_ref(), w.0);
            Ok(pic.as_ref().is_some_and(|ctx| self.shortcut_let_go(ctx, w.0)).into())
        })
    }

    fn OnKeyUp(&self, pic: Ref<ITfContext>, w: WPARAM, l: LPARAM) -> Result<BOOL> {
        guard("OnKeyUp", || {
            if imm::no_scan_code(l) {
                crate::convert_key::paste::came_up(w.0);
            }
            self.inner.borrow_mut().rescue.key_up(w.0);
            if self.inner.borrow().english {
                self.tap_up(pic.as_ref(), w.0);
                return Ok(false.into());
            }
            if w.0 == VK_BACK.0 as usize && !imm::from_us() {
                self.inner.borrow_mut().overwrite.key(OverwriteKey::BackspaceUp, now_ms());
            }
            self.tap_up(pic.as_ref(), w.0);
            Ok(match pic.as_ref() {
                Some(ctx) if self.shortcut_let_go(ctx, w.0) => self.type_in_game(ctx, None),
                _ => false,
            }
            .into())
        })
    }

    fn OnPreservedKey(&self, pic: Ref<ITfContext>, guid: *const GUID) -> Result<BOOL> {
        guard("OnPreservedKey", || {
            let convert = self.inner.borrow().convert_preserved;
            if let Some(key) = convert.filter(|k| !guid.is_null() && unsafe { *guid } == convert_guid(*k)) {
                self.inner.borrow_mut().tap.spoil();
                // A key held down repeats: one conversion until it is let
                // go, or a conversion that changes its own result (Unicode
                // to VIQR doubles each backslash) would run again.
                if held_since_press(0x78) {
                    return Ok(true.into());
                }
                // The selection is what gets converted, not a word half typed.
                self.end_any_composition(None);
                config::log(&format!("convert key: {}", key.label()));
                match pic.as_ref().map(|ctx| self.convert_in_place(ctx)) {
                    Some(InPlace::Done) => {}
                    Some(InPlace::Miss(miss)) => {
                        config::log(&format!("convert in place: {miss:?}"));
                        crate::notice::show("Chưa chuyển mã", &miss.message());
                    }
                    Some(InPlace::Clipboard) | None => crate::convert_key::start(),
                }
                return Ok(true.into());
            }
            Ok(false.into())
        })
    }
}

impl ITfCompartmentEventSink_Impl for TextService_Impl {
    fn OnChange(&self, guid: *const GUID) -> Result<()> {
        guard("OnChange", || {
            if !guid.is_null() && unsafe { *guid } == SETTINGS_COMPARTMENT {
                self.reload_settings();
            } else if !guid.is_null() && unsafe { *guid } == MODE_COMPARTMENT {
                self.follow_mode();
            }
            Ok(())
        })
    }
}

/// 1 while the UniKey style types English. Must match ngosen-tray's mode.rs.
const MODE_COMPARTMENT: GUID = GUID::from_u128(0x7d0e3a94_52c6_4b1f_8e27_c41b96f0da35);

/// The settings window bumps this global compartment after it saves a
/// setting; every process reads its settings again (measured 2026-12-09,
/// Start search included once it may read the key).
const SETTINGS_COMPARTMENT: GUID = GUID::from_u128(0xe4c81f5d_fcd7_439d_b220_ae29997eae1e);

/// Whether Word loses `vk` when it ends a composition and is handed back: the
/// keys that move the caret (PageUp to Down), Delete and the function keys.
/// Tab and Enter work. Not F10 or a key with Alt, which Windows does not send
/// as WM_KEYDOWN.
fn word_drops(vk: usize) -> bool {
    matches!(vk, 0x21..=0x28 | 0x2E | 0x70..=0x78 | 0x7A..=0x87) && !key_down(VK_MENU.0) && config::drops_returned_key()
}

/// Whether Firefox loses `vk` when it is claimed and handed back: every key
/// but those Windows does not send as WM_KEYDOWN, F10 and keys with Alt.
fn firefox_drops(vk: usize) -> bool {
    vk != 0x79 && !key_down(VK_MENU.0) && imm::focus().is_some_and(imm::is_mozilla)
}

/// What new typing settings make stale: words and keys kept for the
/// caret's place, which were typed for the old settings.
fn forget_kept_words(inner: &mut Inner) {
    inner.late.forget();
    inner.word.moved();
    // A tone taken back with the old settings' keys.
    inner.retoned = None;
    inner.retone_plan = None;
    inner.tail.reset();
    inner.recall = None;
    inner.replay = None;
    inner.seed_next = None;
    inner.broken = None;
    inner.after_commit = false;
    inner.set_lock_boundary(false);
    inner.carry = None;
    inner.adopt = None;
    inner.reseed = None;
    inner.expect = None;
    inner.vanished = None;
    inner.vanished_word = None;
    inner.watch_raw.clear();
    own_forget(inner);
}

fn other_modifier_down() -> bool {
    [VK_MENU, VK_LWIN, VK_RWIN].iter().any(|k| key_down(k.0))
}

/// The window of the field that has the focus, as TSF knows it.
fn focused_window(tm: &ITfThreadMgr) -> Option<HWND> {
    let view = unsafe { tm.GetFocus().ok()?.GetTop().ok()?.GetActiveView().ok()? };
    let hwnd = unsafe { view.GetWnd() }.ok()?;
    (!hwnd.0.is_null()).then_some(hwnd)
}

fn tap_key(vk: usize) -> TapKey {
    match vk {
        v if v == VK_CONTROL.0 as usize => TapKey::Ctrl,
        v if v == VK_SHIFT.0 as usize => TapKey::Shift,
        _ => TapKey::Other,
    }
}

thread_local! {
    /// The key (F9) of a conversion hotkey press not yet let go, and the
    /// timer that watches for its release.
    static SWITCH_HELD: Cell<Option<(i32, usize)>> = const { Cell::new(None) };
}

/// Whether `vk` is still down since a press already handled: a repeat.
/// Otherwise notes the press and watches for its release. A key's state,
/// not a time: Filter Keys may delay the first repeat by seconds. The sink
/// never sees a key go up while Alt is held, so it is read from the keyboard.
fn held_since_press(vk: i32) -> bool {
    if SWITCH_HELD.get().is_some_and(|(held, _)| held == vk && key_is_down(vk)) {
        return true;
    }
    forget_switch_held();
    unsafe extern "system" fn check(_hwnd: HWND, _msg: u32, _id: usize, _time: u32) {
        if SWITCH_HELD.get().is_some_and(|(vk, _)| !key_is_down(vk)) {
            forget_switch_held();
        }
    }
    let timer = unsafe { SetTimer(None, 0, 50, Some(check)) };
    SWITCH_HELD.set(Some((vk, timer)));
    false
}

fn forget_switch_held() {
    if let Some((_, timer)) = SWITCH_HELD.take()
        && timer != 0
    {
        let _ = unsafe { KillTimer(None, timer) };
    }
}

/// How long Windows may take to show its box after a very short key press.
const BOX_MS: u32 = 50;

thread_local! {
    /// A shortcut let go before the box showed: the timer, and where to look.
    static LOOK_AGAIN: RefCell<Option<(usize, windows_core::ComObject<TextService>, ITfContext)>> = const { RefCell::new(None) };
}

fn look_again(service: windows_core::ComObject<TextService>, ctx: &ITfContext) {
    unsafe extern "system" fn look(_hwnd: HWND, _msg: u32, _id: usize, _time: u32) {
        let _ = guard("shortcut check", || {
            if let Some((service, ctx)) = stop_looking()
                && service.may_be_shortcut(&ctx)
                && imm::composition_box_shown()
            {
                service.type_in_game(&ctx, None);
            }
            Ok(())
        });
    }
    stop_looking();
    let timer = unsafe { SetTimer(None, 0, BOX_MS, Some(look)) };
    if timer != 0 {
        LOOK_AGAIN.set(Some((timer, service, ctx.clone())));
    }
}

fn stop_looking() -> Option<(windows_core::ComObject<TextService>, ITfContext)> {
    let (timer, service, ctx) = LOOK_AGAIN.take()?;
    let _ = unsafe { KillTimer(None, timer) };
    Some((service, ctx))
}

/// The key's physical state: the key sink sees no release of a key pressed
/// with Alt.
fn key_is_down(vk: i32) -> bool {
    let state = unsafe { GetAsyncKeyState(vk) };
    state < 0
}

fn convert_guid(key: ConvertKey) -> GUID {
    match key {
        ConvertKey::CtrlShiftF9 => GUID::from_u128(0x3c1d7e52_a0b4_4c8f_9d26_51e8f0b7a303),
        ConvertKey::CtrlAltF9 => GUID::from_u128(0x3c1d7e52_a0b4_4c8f_9d26_51e8f0b7a304),
    }
}

fn convert_prekey(key: ConvertKey) -> TF_PRESERVEDKEY {
    const VK_F9: u32 = 0x78;
    match key {
        ConvertKey::CtrlShiftF9 => TF_PRESERVEDKEY { uVKey: VK_F9, uModifiers: TF_MOD_CONTROL | TF_MOD_SHIFT },
        ConvertKey::CtrlAltF9 => TF_PRESERVEDKEY { uVKey: VK_F9, uModifiers: TF_MOD_CONTROL | TF_MOD_ALT },
    }
}

fn unpreserve_convert(km: &ITfKeystrokeMgr, key: ConvertKey) {
    let _ = unsafe { km.UnpreserveKey(&convert_guid(key), &convert_prekey(key)) };
}

pub(crate) fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

impl TextService_Impl {
    /// Subscribes to the settings window's bump and to the mode.
    fn watch_settings(&self, tm: &ITfThreadMgr) {
        match self.watch_compartment(tm, &SETTINGS_COMPARTMENT) {
            Ok(w) => self.inner.borrow_mut().settings_watch = Some(w),
            Err(e) => config::log(&format!("settings: compartment unavailable: {e:?}")),
        }
        match self.watch_compartment(tm, &MODE_COMPARTMENT) {
            Ok(w) => self.inner.borrow_mut().mode_watch = Some(w),
            Err(e) => config::log(&format!("mode: compartment unavailable: {e:?}")),
        }
    }

    /// The mode changed, or this thread just started. Under Vietnamese, Windows' own keyboards
    /// switch and the mode says nothing.
    fn follow_mode(&self) {
        let value = {
            let inner = self.inner.borrow();
            inner.mode_watch.as_ref().and_then(|(comp, _)| unsafe { comp.GetValue() }.ok())
        };
        let set = value.is_some_and(|v| i32::try_from(&v) == Ok(1));
        let english = set && crate::tray::under_english();
        // Also when nothing changes here: the thread's service before this one may have left it.
        crate::langbar::set_english(english);
        if english == std::mem::replace(&mut self.inner.borrow_mut().english, english) {
            return;
        }
        let kept = self.inner.borrow_mut().rescue.take();
        self.leave_typed_text();
        let mut inner = self.inner.borrow_mut();
        forget_kept_words(&mut inner);
        inner.word.reset();
        inner.tested = None;
        inner.swallow = None;
        inner.tap.mode_changed();
        inner.symbols.set_plain(english);
        inner.slash.moved();
        inner.quick.forget();
        inner.capital.forget();
        drop(inner);
        self.preserve_convert_key();
        let button = self.inner.borrow().button.clone();
        if let Some(button) = button {
            button.redraw_icon();
        }
        // The background program may have ended without a word.
        self.fit_button();
        config::log(if english { "mode: English" } else { "mode: Vietnamese" });
        if !english && let Some(ctx) = self.focused_context() {
            self.retype_kept(&ctx, kept);
        }
    }

    /// Switches the mode for every app, in place of ngosen-tray.
    fn switch_mode(&self) {
        let (mode, tid, english) = {
            let inner = self.inner.borrow();
            (inner.mode_watch.as_ref().map(|(comp, _)| comp.clone()), inner.tid, inner.english)
        };
        let Some(mode) = mode else { return };
        let value = windows::Win32::System::Variant::VARIANT::from(i32::from(!english));
        if let Err(e) = unsafe { mode.SetValue(tid, &value) } {
            config::log(&format!("mode: not switched: {e:?}"));
        }
    }

    fn watch_compartment(&self, tm: &ITfThreadMgr, id: &GUID) -> Result<(ITfCompartment, u32)> {
        let comp = unsafe { tm.GetGlobalCompartment()?.GetCompartment(id)? };
        let sink: ITfCompartmentEventSink = self.to_interface();
        let unknown: IUnknown = sink.cast()?;
        let cookie = unsafe { comp.cast::<ITfSource>()?.AdviseSink(&ITfCompartmentEventSink::IID, &unknown)? };
        Ok((comp, cookie))
    }

    fn unwatch_settings(&self) {
        let watches = {
            let mut inner = self.inner.borrow_mut();
            [inner.settings_watch.take(), inner.mode_watch.take()]
        };
        for (comp, cookie) in watches.into_iter().flatten() {
            if let Ok(source) = comp.cast::<ITfSource>() {
                let _ = unsafe { source.UnadviseSink(cookie) };
            }
        }
    }

    /// Reads the settings the settings window offers again. The edit mode
    /// is not one of them: the input method picks it per app, and the keys
    /// for testing (Mode, Route, Transitory, the per-app lists) still apply
    /// when an app starts using the input method.
    fn reload_settings(&self) {
        let logging = config::reload_log_level() >= 1;
        let was = std::mem::replace(&mut self.inner.borrow_mut().logging, logging);
        if logging && !was {
            // Logging just turned on: note the field already focused, which
            // no focus change will report.
            // No focused document is worth a line too.
            let tm = self.inner.borrow().thread_mgr.clone();
            let doc = tm.and_then(|tm| unsafe { tm.GetFocus() }.ok());
            let ctx = doc.as_ref().and_then(|d| unsafe { d.GetTop() }.ok());
            let (line, _) = self.focus_facts(doc.as_ref(), ctx.as_ref());
            config::log(&line);
        }
        let switched = config::load_own_rule();
        let typing = config::typing_settings();
        // A save that leaves typing as it was (the taskbar icon, the lock
        // key) keeps the word being typed. Compared with this thread's word:
        // another thread of the process may have taken up the settings.
        // The engine keeps a sentence's fixing level to its end: a new level
        // ends the word as new typing settings do.
        let guess = config::guess_options();
        // The option decides whether a composition left open is a word typed
        // as it is: a new value ends the word too.
        let raw_after_slash = config::raw_after_slash();
        // New words give new lists, built off this thread (about 45 ms) and
        // taken up at the next focus change or click.
        wingosen_typing::preload_lists(config::dictionary_words);
        let changed = {
            let inner = self.inner.borrow();
            switched
                || inner.word.built_for_other(&typing)
                || inner.guess.fixing != guess.fixing
                || raw_after_slash != wingosen_typing::raw_after_slash_on()
        };
        wingosen_typing::set_settings(typing);
        wingosen_typing::set_raw_after_slash(raw_after_slash);
        if changed {
            // The word is forgotten below: a composition left open would be
            // rewritten from nothing by the next key.
            self.end_any_composition(None);
            let mut inner = self.inner.borrow_mut();
            // Keys kept to replay a word were typed for the old settings.
            forget_kept_words(&mut inner);
            inner.word.reload();
        }
        // Macros reach the word being typed without ending it.
        config::load_macros();
        let mut inner = self.inner.borrow_mut();
        inner.lock_key = config::lock_word_key();
        inner.rescue.on = config::retype_after_switch();
        inner.convert_key = config::convert_key();
        inner.quick_options = config::quick_options();
        inner.quick.forget();
        inner.symbols.forget();
        inner.capital_options = config::capital_options();
        inner.capital.forget();
        inner.guess = guess;
        inner.fixes_commands = config::fixes_commands();
        inner.fix_misspellings = config::fix_misspellings();
        preload_store_if_used(inner.guess);
        let button = inner.button.clone();
        drop(inner);
        self.preserve_convert_key();
        // Quên hết rings this too, once the files are forgotten.
        reload_learned();
        // The taskbar keeps the icon it last asked for.
        if let Some(button) = button {
            button.redraw_icon();
        }
        self.fit_button();
        config::log("settings: read again");
    }

    /// On Windows 11 the background program's icon is the one icon once it is
    /// on the taskbar (a second V beside VIE showed the same thing twice).
    /// Until then Explorer hides it behind the overflow arrow and this button
    /// stands in, as it does after the user closed the icon. On Windows 10
    /// it is left out wherever the icon is: coming and going with V/E, it moved
    /// the icon, and the window behind the arrow, from under a second click.
    /// Listed under English it stays there, drawn empty while the icon shows
    /// V/E: without it Windows keeps a V there that never turns to E.
    /// Never there when the user hid the icon.
    fn fit_button(&self) {
        let english = crate::tray::under_english();
        let wanted = wingosen_typing::mode_button_wanted(
            config::windows_10(),
            english,
            config::tray_hidden(english),
            config::tray_icon_placed(),
            crate::tray::icon_shown(),
        );
        let blank = wingosen_typing::mode_button_blank(
            config::windows_10(),
            english,
            config::tray_icon_placed(),
            crate::tray::icon_shown(),
        );
        let (button, tm) = {
            // Called back while a key holds the state: left to the next focus change.
            let Ok(inner) = self.inner.try_borrow_mut() else { return };
            (inner.button.clone(), inner.thread_mgr.clone())
        };
        match (button, tm) {
            (Some(button), _) if wanted => button.set_blank(blank),
            (Some(_), _) => self.remove_button(false),
            (None, Some(tm)) if wanted => self.add_button(&tm, blank),
            _ => {}
        }
    }

    /// The background program may have been closed or started since: it shows
    /// the icon, and a new one does not know this thread is on.
    fn meet_tray(&self) {
        self.fit_button();
        crate::tray::tell_new();
    }

    /// Puts the V button in the taskbar's input indicator.
    fn add_button(&self, tm: &ITfThreadMgr, blank: bool) {
        let tm2 = tm.clone();
        let this = self.to_object();
        let switch = std::rc::Rc::new(move || this.switch_mode());
        let button = windows_core::ComObject::new(ModeButton::new(Box::new(move || focused_window(&tm2)), switch, blank));
        let item: ITfLangBarItemButton = button.to_interface();
        match tm.cast::<ITfLangBarItemMgr>().and_then(|mgr| unsafe { mgr.AddItem(&item) }) {
            Ok(()) => {
                config::detail("mode button added");
                self.inner.borrow_mut().button = Some(button);
            }
            Err(e) => {
                button.detach();
                config::log(&format!("mode button not added: {e:?}"));
            }
        }
    }

    /// `ending`: the input method goes away with it. Otherwise a button Windows
    /// did not let go stays, to be tried again at the next focus change.
    fn remove_button(&self, ending: bool) {
        let Some(button) = self.inner.borrow_mut().button.take() else { return };
        if ending {
            button.detach();
        }
        let tm = self.inner.borrow().thread_mgr.clone();
        let item: ITfLangBarItemButton = button.to_interface();
        let removed = tm
            .ok_or_else(|| windows_core::Error::from(windows::Win32::Foundation::E_UNEXPECTED))
            .and_then(|tm| tm.cast::<ITfLangBarItemMgr>())
            .and_then(|mgr| unsafe { mgr.RemoveItem(&item) });
        if let Err(e) = removed {
            config::log(&format!("mode button not removed: {e:?}"));
            if !ending {
                self.inner.borrow_mut().button = Some(button);
            }
        } else if !ending {
            button.detach();
        }
    }

    /// Tells the background program when UniKey, EVKey or OpenKey rewrites
    /// the word being typed. Only what kind of key came is looked at.
    fn watch_overwrite(&self, vk: usize) {
        if imm::from_us() {
            return;
        }
        let key = match vk {
            // VNI types its marks with digits.
            0x41..=0x5A | 0x30..=0x39 => OverwriteKey::Letter,
            _ if vk == VK_BACK.0 as usize => OverwriteKey::Backspace,
            _ if vk == VK_PACKET.0 as usize => OverwriteKey::Foreign,
            _ if is_toggle_or_shift(vk) => return,
            _ => OverwriteKey::Other,
        };
        if self.inner.borrow_mut().overwrite.key(key, now_ms()) {
            config::log("keys: another program rewrote the word");
            crate::tray::tell_overwritten();
        }
    }

    fn tap_down(&self, vk: usize) {
        // Any key after a move or take-back, Ctrl for Ctrl+C included, stops
        // the clipboard checks it left: a copy now is the user's.
        crate::convert_key::note_clipboard_change();
        crate::convert_key::key_after_typing_edit();
        let key = tap_key(vk);
        let mut inner = self.inner.borrow_mut();
        // Any key but a modifier ends the lock's hold on the word, as on
        // Linux: the next tap no longer swaps it (Ctrl+C ends it at C).
        if !is_toggle_or_shift(vk) && !matches!(vk, 0x5B | 0x5C) {
            inner.word.forget_lock();
        }
        let starts = key != TapKey::Other && !inner.tap.held();
        if starts {
            inner.tap_clicks = if clickwatch::start() { clickwatch::count() } else { u32::MAX };
            inner.lock_had_comp = inner.composition.is_some();
        }
        inner.tap.down(key, now_ms());
        // Alt or Win held from before: Ctrl+Alt is a shortcut, and
        // Windows may not pass Alt or Win to this sink.
        if starts && other_modifier_down() {
            inner.tap.down(TapKey::Other, now_ms());
        }
    }

    fn tap_up(&self, ctx: Option<&ITfContext>, vk: usize) {
        let (tap, lock_key) = {
            let mut inner = self.inner.borrow_mut();
            // Also when the app does not dispatch the timer's messages.
            if SWITCH_HELD.get().is_some_and(|(held, _)| !key_is_down(held)) {
                forget_switch_held();
            }
            // Keys pressed with Alt do not reach this sink, only Alt's
            // release: Ctrl+Alt+Z must not count as Ctrl tapped alone.
            if matches!(vk, 0x12 | 0xA4 | 0xA5) {
                inner.tap.spoil();
            }
            let tap = inner.tap.up(tap_key(vk), now_ms());
            // u32::MAX: clicks could not be watched; take the tap anyway.
            let clean = !other_modifier_down()
                && (inner.tap_clicks == u32::MAX || inner.tap_clicks == clickwatch::count());
            (if clean { tap } else { Tap::None }, inner.lock_key)
        };
        // Ctrl+Shift (Tap::CtrlShift) is Windows' switch between its
        // keyboards: not a lock tap. The lock rewrites the word: never in a
        // field that turned the keyboard off.
        if tap == Tap::CtrlShift && crate::tray::under_english() {
            match own_mode::tap_goes(crate::tray::tapped()) {
                TapGoes::Nowhere => {}
                TapGoes::ToTray => crate::tray::tell_switch_tap(),
                TapGoes::ToMode => self.switch_mode(),
            }
        }
        if let Tap::Single(key) = tap
            && Some(key) == lock_key
            && !self.inner.borrow().english
            && !ctx.is_some_and(keyboard_disabled)
        {
            self.lock_word(ctx);
        }
    }

    /// The lock key was tapped: the word stays as shown (no English word
    /// back, no keys dropped at its end) and the next key starts a new word,
    /// as on Linux. A tap between words changes nothing.
    fn lock_word(&self, ctx: Option<&ITfContext>) {
        let (had_comp, seeded, watched) = {
            let mut inner = self.inner.borrow_mut();
            let had_comp = std::mem::take(&mut inner.lock_had_comp);
            // A symbol key typed before the tap stays as typed too.
            inner.symbols.forget();
            // A retoned word stays as it is, and the keys after the tap are
            // typed as letters.
            inner.retoned = None;
            inner.retone_plan = None;
            inner.caret_gate.typed(clicks_now());
            // A click before the tap moved the caret then, not after the lock.
            let watched = check_clicks(&mut inner);
            clickwatch::take();
            // A word just rewritten outside its composition, for the next
            // letter to compose over (`seed_next`), or one Excel moved into a
            // new context, for the next letter to carry on (`carry`).
            let carried = inner.carry.take().is_some() | inner.adopt.take().is_some() | inner.held_carry.take().is_some();
            (had_comp, inner.seed_next.take().is_some() || carried, watched)
        };
        // A composition still open (Shift taps pass to the app) is committed
        // as shown; one that ended at the press already is.
        let open = self.inner.borrow().composition.is_some();
        if open {
            self.end_any_composition(ctx);
        }
        if open || had_comp || seeded {
            let mut inner = self.inner.borrow_mut();
            // The next letter must not compose over the word again.
            inner.after_commit = true;
            inner.set_lock_boundary(true);
            inner.seed_next = None;
            inner.recall = None;
            inner.word.reset();
            config::detail("lock key: composed word kept as shown");
            return;
        }
        let Some(ctx) = ctx else { return };
        if self.has_queue(ctx) {
            // Letters typed before the tap have not reached the word yet.
            self.queue_key(ctx, Queued::Lock);
            return;
        }
        // Without the click watch the caret may have moved to another word
        // that reads the same: the word is kept, never swapped.
        if watched && self.swaps_in_place(ctx) {
            let this = self.to_object();
            let ctx2 = ctx.clone();
            let done = Rc::new(Cell::new(false));
            let done2 = done.clone();
            match self.request(ctx, sync_flags(true), move |ec| {
                done2.set(this.lock_or_swap_here(&ctx2, ec)?);
                Ok(())
            }) {
                Granted::Ran if done.get() => return,
                // Busy: a queued tap would only lock, at the caret it finds
                // then. The plain lock below reads the word now.
                _ => {}
            }
        }
        if !self.refresh_word(ctx) {
            // The field could not be read now: lock once it can, before the
            // keys that follow.
            self.queue_key(ctx, Queued::Lock);
            return;
        }
        let composed = self.uses_composition(ctx);
        let mut inner = self.inner.borrow_mut();
        if lock_shown_word(&mut inner) && composed {
            // A composition started by the next letter would take the word
            // before the caret up again.
            inner.after_commit = true;
            inner.set_lock_boundary(true);
        }
    }

    /// Whether a tap of the lock key may swap the word in place: the route
    /// that rewrites words with TSF edits (Notepad, Word). Compositions are
    /// committed by the tap, as Linux's preedit is; the window, console and
    /// as-keys routes would rewrite with keys sent while Ctrl may still look
    /// held (Ctrl+Backspace deletes a word).
    fn swaps_in_place(&self, ctx: &ITfContext) -> bool {
        {
            let inner = self.inner.borrow();
            if inner.as_keys
                || !matches!(inner.mode, EditMode::Auto | EditMode::InPlace)
                || !inner.verified.contains(&ctx_id(ctx))
            {
                return false;
            }
        }
        !self.console_on()
            && !self.uses_composition(ctx)
            && !read_only(ctx)
            && !(self.wants_window(ctx) && imm::focus().and_then(imm::document_feed).is_some())
    }

    /// In a read/write session: locks the word before the caret, or swaps
    /// one locked already between its keys and its marks (`Word::tap_lock`).
    /// False when the caret is not right after a word it can see, which
    /// leaves the tap to the plain lock.
    fn lock_or_swap_here(&self, ctx: &ITfContext, ec: u32) -> Result<bool> {
        let Some(sel) = edit::selection(ctx, ec)? else { return Ok(false) };
        if !edit::is_empty(&sel, ec)? {
            return Ok(false);
        }
        // Mid-word a swap would rewrite only part of the word, or leave a
        // combining mark after it on another letter.
        if self.inside_word(&sel, ec, wingosen_typing::joins_word)? {
            return Ok(false);
        }
        let Ok(text) = edit::text_before(&sel, ec, LEAD_READ) else { return Ok(false) };
        let (del_chars, insert, shown) = {
            let mut inner = self.inner.borrow_mut();
            // A tap queued by a busy app runs late: a click since then put
            // the caret after another word, which the lock must not swap.
            check_clicks(&mut inner);
            // Nor an identical word the app moved the caret to.
            let here = inner.lock_at.take().is_some_and(|(id, caret)| {
                id == ctx_id(ctx) && unsafe { sel.IsEqualStart(ec, &caret, TF_ANCHOR_START) }.is_ok_and(|b| b.as_bool())
            });
            if !here {
                inner.word.forget_lock();
            }
            sync_word(&mut inner, &text);
            if !inner.word.shown().chars().last().is_some_and(is_word_char) {
                return Ok(true);
            }
            let Some((del_chars, insert)) = inner.word.tap_lock() else {
                config::detail("lock key: word kept as shown");
                inner.lock_at = caret_at(ctx, &sel, ec);
                return Ok(true);
            };
            (del_chars, insert, inner.word.shown().to_owned())
        };
        let delete = utf16_len_of_last_chars(&text, del_chars);
        if let Err(e) = edit::replace_before(ctx, ec, &sel, delete, &insert, TF_ST_CORRECTION) {
            config::log(&format!("lock key: swap failed: {e:?}"));
            self.keep_word_as_shown(ctx, ec)?;
            return Ok(true);
        }
        let read = READ_BACK.max(shown.encode_utf16().count());
        let back = match edit::selection(ctx, ec)? {
            Some(sel) => edit::text_before(&sel, ec, read).unwrap_or_default(),
            None => String::new(),
        };
        if back.ends_with(&shown) {
            config::detail("lock key: word swapped");
            let caret = edit::selection(ctx, ec)?.and_then(|sel| caret_at(ctx, &sel, ec));
            let mut inner = self.inner.borrow_mut();
            inner.expect = Some(shown);
            inner.lock_at = caret;
        } else {
            // Counts only: never the text.
            config::log(&format!("lock key: swap read back {} chars", back.chars().count()));
            self.keep_word_as_shown(ctx, ec)?;
        }
        Ok(true)
    }

    /// After a swap that did not land: the tap still keeps the word the
    /// field shows, as a plain lock does.
    fn keep_word_as_shown(&self, ctx: &ITfContext, ec: u32) -> Result<()> {
        let mut inner = self.inner.borrow_mut();
        inner.word.moved();
        if let Some(sel) = edit::selection(ctx, ec)?
            && let Ok(text) = edit::text_before(&sel, ec, LEAD_READ)
        {
            sync_word(&mut inner, &text);
            lock_shown_word(&mut inner);
        }
        Ok(())
    }

    /// Brings the word in step with the field before a tap of the lock key:
    /// on the window, console and as-keys routes a letter the app typed
    /// itself reaches the word only at the next key. False when the field
    /// could not be read now.
    fn refresh_word(&self, ctx: &ITfContext) -> bool {
        self.refresh_late_word(ctx) || self.sync_now(ctx)
    }

    /// `refresh_word` on the routes that read the word a key late. False on
    /// the others, which keep it in step after each key. The window goes
    /// before as-keys, as in `plan_key`: letters build the word there.
    fn refresh_late_word(&self, ctx: &ITfContext) -> bool {
        if self.console_on() {
            let mut inner = self.inner.borrow_mut();
            let inner = &mut *inner;
            inner.word.sync(inner.tail.word());
            return true;
        }
        if self.wants_window(ctx)
            && let Some(hwnd) = imm::focus()
            && let Some(feed) = self.window_feed(hwnd)
            && !feed.has_selection()
        {
            let mut inner = self.inner.borrow_mut();
            // As the next key will check it: a lock on a line or document not
            // seen yet would be forgotten there.
            if imm::is_scintilla(hwnd) {
                check_document(&mut inner, hwnd);
            }
            sync_word(&mut inner, &feed.before());
            return true;
        }
        if self.inner.borrow().as_keys {
            if let Some(w) = self.own_word(ctx) {
                self.inner.borrow_mut().word.sync(&w);
            }
            return true;
        }
        false
    }

    /// Commits an open composition as it stands. When the app is busy the
    /// edit is queued; when it cannot run at all the composition is let go,
    /// so the next word never builds on it.
    /// A button pressed in the focused field, before the app moves its caret:
    /// an open composition ends where it stands. Chromium and Word end it
    /// themselves; Qt (Telegram) would move it to the click instead, so the
    /// word being edited landed there.
    fn press_in_field(&self) {
        // Busy (the hook ran inside the service's own code): left alone.
        let open = self.inner.try_borrow_mut().is_ok_and(|inner| inner.composition.is_some());
        if open {
            config::log("click: composition ended in place");
            // Ended, or let go when the edit is refused or queued: either
            // way no key writes into it again.
            self.end_any_composition(None);
            // As when the app ends it (OnCompositionTerminated): the caret
            // is about to move, so the word's keys are not the text's.
            self.inner.borrow_mut().word.reset();
        }
    }

    fn end_any_composition(&self, ctx: Option<&ITfContext>) {
        let Some(comp) = self.inner.borrow().composition.clone() else { return };
        let ctx = match ctx {
            Some(c) => Some(c.clone()),
            None => unsafe { comp.GetRange().and_then(|r| r.GetContext()) }.ok(),
        };
        let this = self.to_object();
        let ended = comp.clone();
        let body = move |ec| {
            let mine = this.inner.borrow().composition.as_ref() == Some(&ended);
            if mine {
                this.finish_composition(ec);
            } else {
                let _ = unsafe { ended.EndComposition(ec) };
            }
            Ok(())
        };
        let granted = match ctx {
            Some(ctx) => match self.request(&ctx, sync_flags(true), body) {
                Granted::Busy => {
                    // Detached now: a key typed before the queued edit runs
                    // must start a new composition, not write into this one.
                    {
                        let mut inner = self.inner.borrow_mut();
                        inner.composition = None;
                        inner.held = None;
                        inner.comp_keys = None;
                        inner.prefix.clear();
                    }
                    let ended = comp.clone();
                    let body = move |ec| {
                        let _ = unsafe { ended.EndComposition(ec) };
                        Ok(())
                    };
                    self.request(&ctx, TF_ES_ASYNC | TF_ES_READWRITE, body)
                }
                g => g,
            },
            None => Granted::Refused,
        };
        if !matches!(granted, Granted::Ran) {
            config::log("mode: composition could not be ended; let go");
            let mut inner = self.inner.borrow_mut();
            inner.composition = None;
            inner.held = None;
            inner.comp_keys = None;
            inner.prefix.clear();
        }
    }

    /// Keeps the conversion hotkey from the app, or gives back the one kept
    /// before, on activation and when the settings or the mode change.
    fn preserve_convert_key(&self) {
        let (tm, tid, want, had) = {
            let inner = self.inner.borrow();
            // In English every key is the app's.
            (inner.thread_mgr.clone(), inner.tid, inner.convert_key.filter(|_| !inner.english), inner.convert_preserved)
        };
        if want == had {
            return;
        }
        let Some(km) = tm.and_then(|tm| tm.cast::<ITfKeystrokeMgr>().ok()) else { return };
        if let Some(had) = had {
            unpreserve_convert(&km, had);
        }
        let mut kept = None;
        if let Some(key) = want {
            let desc: Vec<u16> = key.label().encode_utf16().collect();
            match unsafe { km.PreserveKey(tid, &convert_guid(key), &convert_prekey(key), &desc) } {
                Ok(()) => kept = Some(key),
                Err(e) => config::log(&format!("convert key {}: not kept ({e})", key.label())),
            }
        }
        self.inner.borrow_mut().convert_preserved = kept;
    }

}

impl ITfThreadMgrEventSink_Impl for TextService_Impl {
    fn OnInitDocumentMgr(&self, _pdim: Ref<ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnUninitDocumentMgr(&self, _pdim: Ref<ITfDocumentMgr>) -> Result<()> {
        Ok(())
    }

    fn OnSetFocus(&self, focus: Ref<ITfDocumentMgr>, _prev: Ref<ITfDocumentMgr>) -> Result<()> {
        guard("ThreadMgr OnSetFocus", || {
            self.meet_tray();
            config::console_may_change();
            self.focus_changed(focus.as_ref());
            Ok(())
        })
    }

    fn OnPushContext(&self, _pic: Ref<ITfContext>) -> Result<()> {
        guard("OnPushContext", || {
            // Called back while a key holds the state: left to the next focus change.
            if let Ok(mut inner) = self.inner.try_borrow_mut() {
                // Another field: a sentence or a pair started here does not
                // go on there.
                inner.capital.forget();
                inner.rescue.forget();
                inner.quick.forget();
                inner.symbols.forget();
            }
            Ok(())
        })
    }

    fn OnPopContext(&self, _pic: Ref<ITfContext>) -> Result<()> {
        guard("OnPopContext", || {
            // Called back while a key holds the state: left to the next focus change.
            if let Ok(mut inner) = self.inner.try_borrow_mut() {
                // Another field: a sentence or a pair started here does not
                // go on there.
                inner.capital.forget();
                inner.rescue.forget();
                inner.quick.forget();
                inner.symbols.forget();
            }
            Ok(())
        })
    }
}

impl ITfTextEditSink_Impl for TextService_Impl {
    fn OnEndEdit(&self, pic: Ref<ITfContext>, ec: u32, _record: Ref<ITfEditRecord>) -> Result<()> {
        guard("OnEndEdit", || {
            let Some(ctx) = pic.as_ref() else { return Ok(()) };
            if let Some(units) = crate::convert_key::paste::watched(ctx_id(ctx))
                && let Ok(Some(sel)) = edit::selection(ctx, ec)
                && let Ok(before) = edit::text_before(&sel, ec, units)
            {
                crate::convert_key::paste::field_reads(&before);
            }
            let Ok(mut inner) = self.inner.try_borrow_mut() else { return Ok(()) };
            // In window-path contexts the word is read from the app's window
            // at each key; the context's own text may be a stand-in.
            if inner.via_window.contains(&ctx_id(ctx)) || (inner.console_del && inner.console) {
                return Ok(());
            }
            if inner.composition.is_some() {
                return Ok(());
            }
            let sel = edit::selection(ctx, ec)?;
            if config::code_editor()
                && !inner.terminal.normal()
                && let Some(sel) = &sel
            {
                // A read that fails proves nothing: the field stays a terminal.
                if let (Ok(before), Ok(after)) = (edit::text_before(sel, ec, wingosen_typing::TERMINAL_READ), edit::char_after(sel, ec))
                    && inner.terminal.edited(&before, after.is_some())
                {
                    config::log("terminal check: the field shows its keys, not a terminal");
                }
            }
            let caret = match &sel {
                Some(sel) => edit::is_empty(sel, ec)?,
                None => false,
            };
            if let Some(sel) = sel.as_ref().filter(|_| caret && !inner.english && imm::focus().is_some_and(imm::is_mozilla)) {
                if edit::char_after(sel, ec)?.is_none() {
                    inner.firefox_end = Some(std::time::Instant::now());
                }
            }
            let before = match &sel {
                Some(sel) if at_word_end(sel, ec)? => edit::text_before(sel, ec, LEAD_READ)?,
                _ => String::new(),
            };
            let id = ctx_id(ctx);
            if let Some((watched, seen)) = inner.watch_letter
                && watched == id
            {
                let after = sel.as_ref().map(|s| edit::char_after(s, ec)).transpose()?.flatten();
                if !before.is_empty() {
                    inner.watch_letter = Some((id, true));
                } else if seen && after.is_none() {
                    // The letter was taken out of an emptied field with no key
                    // pressed: the app may keep its text elsewhere.
                    inner.watch_letter = None;
                    inner.vanished = Some(id);
                    inner.vanished_word = Some(id);
                }
            }
            match trailing_word(&before) {
                Some(w) => config::detail(&format!("end edit: word of {} chars before the caret", w.chars().count())),
                None => config::detail("end edit: no word before the caret"),
            }
            // Chromium's composition fields keep no committed text, so an
            // empty read there says nothing about the caret: the sentence
            // Đoán dấu guesses is kept from the words committed. Caret keys,
            // clicks and Backspace outside a word end it instead.
            let composes = match inner.mode {
                EditMode::Composition => true,
                EditMode::InPlace => false,
                EditMode::Auto => inner.no_in_place.contains(&id),
            };
            // Nothing before the caret and nothing after it: an empty read,
            // not a caret moved to the start of the text.
            let read_nothing = caret
                && before.is_empty()
                && sel.as_ref().is_some_and(|s| matches!(edit::char_after(s, ec), Ok(None)));
            if before.split_whitespace().nth(1).is_some() {
                inner.shows_text = Some(id);
            }
            let keeps = inner.word.guesses() || inner.shows_text != Some(id);
            if read_nothing && composes && is_transitory(ctx) && keeps && inner.word.follows_sentence() {
                config::detail("end edit: field shows no text, sentence kept");
                return Ok(());
            }
            // Keys sent as keys report each step of the rewrite; the word
            // is kept from the keys instead (`own_word`), with their history.
            if !inner.as_keys {
                // No click since the last key: text the app changed further
                // back (AutoCorrect) does not mean the caret moved.
                let stayed = clickwatch::start()
                    && clickwatch::starts() == inner.word_watch
                    && clickwatch::presses() == inner.word_presses;
                inner.word.set_caret_stayed(stayed);
                sync_word(&mut inner, &before);
            }
            Ok(())
        })
    }
}

impl ITfCompositionSink_Impl for TextService_Impl {
    fn OnCompositionTerminated(&self, _ec: u32, _comp: Ref<ITfComposition>) -> Result<()> {
        guard("OnCompositionTerminated", || {
            let mut inner = self.inner.borrow_mut();
            if inner.composition.take().is_some() {
                let shown = inner.word.shown().to_owned();
                inner.symbols.cut_off(&shown);
            }
            inner.held = None;
            inner.comp_keys = None;
            inner.prefix.clear();
            inner.word.reset();
            Ok(())
        })
    }
}
