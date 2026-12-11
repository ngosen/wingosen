//! The text service. Letter keys that only append a letter go to the app
//! untouched; a key that changes the word (a tone or a vowel mark) is eaten
//! and the word is rewritten in place. The document is the source of truth:
//! after every edit the word left of the caret is read back (`OnEndEdit`) and
//! the engine is brought in step with it.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Variant::{VT_I4, VT_UNKNOWN, VariantClear};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardState, MAPVK_VK_TO_VSC, MapVirtualKeyW, ToUnicode, VK_BACK, VK_CAPITAL,
    VK_CONTROL, VK_LEFT, VK_LWIN, VK_MENU, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::TextServices::{
    GUID_PROP_INPUTSCOPE, IS_ALPHANUMERIC_PIN, IS_ALPHANUMERIC_PIN_SET, IS_NUMERIC_PASSWORD, IS_NUMERIC_PIN,
    IS_PASSWORD, IS_PRIVATE, ITfInputScope, InputScope,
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
    TF_ST_CORRECTION, TF_TMAE_CONSOLE, TS_SD_READONLY, TS_SS_TRANSITORY,
};
use windows_core::{BOOL, GUID, IUnknown, IUnknownImpl, Interface, Ref, Result, implement};
use wingosen_typing::{LEAD_CHARS, 
    ConsoleTail, MAX_WORD_CHARS, ModifierTap, Tap, TapKey, Word, console_rewrite, is_word_char, suffix_edit, trailing_word,
};

use crate::attr;
use crate::langbar::ModeButton;
use crate::clickwatch;
use crate::config::{self, EditMode, Route, Transitory};
use crate::edit::{self, EditSession};
use crate::guard;
use crate::imm;
use crate::repost;
use crate::sta::Sta;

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Plan {
    /// Let the app handle the key.
    Pass,
    /// Type this letter through the engine.
    Letter(char),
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
    /// Rewrite the word in a console by sending DEL characters.
    Console(char),
    /// Enter in a console that brings an English word back: rewritten as
    /// for `Console`, then Enter goes on to the console.
    ConsoleLine,
    /// Enter in a code editor's terminal that brings an English word back:
    /// finish the composition with it, then wait before Enter goes on, so
    /// the terminal reads the whole word before it runs the line.
    TerminalLine,
    /// A key that types text, put behind an edit the app has not taken yet.
    Queue(Queued),
    /// Delete the last word of a field that hides its text and send its keys
    /// again with this one, so the word is composed again.
    Recall,
    /// Delete the last word through the app's window and compose it again
    /// from its keys with this letter (Excel's cell editor).
    Retype(char),
    /// Backspace right after a Space that dropped keys (`dduowjcd` gave
    /// `được `): the keys come back in place.
    TakeBack,
    /// The same through this window and editor document (Notepad++ swaps
    /// documents in one window when its tab changes).
    WindowTakeBack(usize, isize),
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
    edit_sink: Option<(ITfSource, u32)>,
    word: Word,
    /// What Đoán dấu does, from the settings, see `config::guess_options`.
    guess: wingosen_typing::GuessOptions,
    /// The last key's context guesses, see `set_guess_here`.
    guess_here: bool,
    mode: EditMode,
    transitory: Transitory,
    route: Route,
    /// Whether this service last saw logging on: each apartment notes its
    /// own focused field when logging turns on.
    logging: bool,
    ignore_after_caret: bool,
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
    /// The start of the word left of an open composition, outside it: the
    /// word was there before the composition began. Composing over it
    /// instead makes Zalo and Discord keep the old text next to the new.
    prefix: String,
    /// The word just rewritten before the caret, for the next composition:
    /// the app may not report the rewrite yet.
    seed_next: Option<String>,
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
    /// The word a separator just ended, for a Backspace over that separator.
    own_prev: Option<String>,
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
    /// Ctrl+Shift tapped on their own switches Vietnamese and English.
    tap: ModifierTap,
    /// The key whose tap alone keeps the word as shown, see
    /// `config::lock_word_key`.
    lock_key: Option<TapKey>,
    /// A composition was open when the lock key went down: it ends at the
    /// press (a modifier), so its release cannot see the word any more.
    lock_had_comp: bool,
    /// The word being composed started right after a locked word: emptied
    /// with Backspace, the next letter must not compose over that word.
    lock_boundary: bool,
    /// Clicks seen when the chord began: a click while it is held makes it
    /// a Ctrl+Shift+click, not a switch.
    tap_clicks: u32,
    /// English: every key goes to the app untouched.
    english: bool,
    /// The focused field turned the keyboard off, see `keyboard_off`.
    keyboard_off: bool,
    /// Whether the context asks not to be learned from, read once per
    /// focus, see `private_field`.
    private: Option<(usize, bool)>,
    /// The mode shared by every process, and the cookie of our sink on it.
    shared: Option<(ITfCompartment, u32)>,
    /// The V/E button in the taskbar.
    button: Option<windows_core::ComObject<ModeButton>>,
    /// Keys and length of a word whose composition a new context cut short,
    /// and when.
    carry: Option<(String, usize, std::time::Instant)>,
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
    /// The context and caret the lock key last left a word at in place: a
    /// further tap swaps that word only with the caret still there.
    lock_at: Option<(usize, ITfRange)>,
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
    composition: Option<ITfComposition>,
    /// Set once the first key after a focus change has been logged.
    key_seen: bool,
    /// Experimental switch for the console path.
    console_del: bool,
    /// Clicks seen when the console tail was last trusted.
    console_clicks: u32,
    /// Mouse presses seen when the word's keys were last trusted, see
    /// `check_clicks`.
    word_presses: u32,
    /// The click watch's start count when the word's keys were last trusted.
    word_watch: u32,
    /// The Scintilla document and line the word's keys were typed on.
    word_document: Option<(isize, isize)>,
    /// This process is listed in ConsoleProcs.
    force_console: bool,
    /// The focused thread activated TSF for a console (TF_TMAE_CONSOLE).
    console: bool,
    /// What the console typed since its caret last jumped.
    tail: ConsoleTail,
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
                edit_sink: None,
                word: Word::new(),
                guess: wingosen_typing::GuessOptions { marks: false, fixing: wingosen_typing::Fixing::Off },
                guess_here: false,
                mode: EditMode::Auto,
                transitory: Transitory::Off,
                route: Route::Transitory,
                logging: false,
                ignore_after_caret: false,
                no_in_place: HashSet::new(),
                watch_letter: None,
                vanished: None,
                watch_raw: String::new(),
                vanished_word: None,
                hidden: HashSet::new(),
                comp_keys: None,
                recall: None,
                replay: None,
                prefix: String::new(),
                seed_next: None,
                after_commit: false,
                as_keys: config::listed_as_keys(),
                own: None,
                own_seen: std::collections::VecDeque::new(),
                own_prev: None,
                own_clicks: 0,
                own_watch: false,
                own_sent: None,
                expect: None,
                types_all: config::listed_types_all(),
                comp_started: None,
                tap: ModifierTap::new(),
                lock_key: Some(TapKey::Ctrl),
                lock_had_comp: false,
                lock_boundary: false,
                tap_clicks: 0,
                english: false,
                keyboard_off: false,
                private: None,
                shared: None,
                button: None,
                carry: None,
                adopt: None,
                reseed: None,
                dropped_at: None,
                swallow: None,
                back_at: None,
                lock_at: None,
                window_back_at: None,
                back_lock: false,
                back_prefix: String::new(),
                window_back: false,
                verified: HashSet::new(),
                via_window: HashSet::new(),
                imm_checked: HashSet::new(),
                composition: None,
                key_seen: false,
                console_del: false,
                console_clicks: 0,
                word_presses: 0,
                word_watch: 0,
                word_document: None,
                force_console: false,
                console: false,
                tail: ConsoleTail::default(),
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

fn is_imm_emulated(ctx: &ITfContext) -> bool {
    let Ok(doc) = (unsafe { ctx.GetDocumentMgr() }) else { return false };
    let Ok(mgr) = doc.cast::<ITfCompartmentMgr>() else { return false };
    compartment(&mgr, &GUID_EMULATED_DOCUMENT_MGR).is_some_and(|v| v & 1 != 0)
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
const PRIVATE_SCOPES: [InputScope; 6] =
    [IS_PRIVATE, IS_PASSWORD, IS_NUMERIC_PASSWORD, IS_NUMERIC_PIN, IS_ALPHANUMERIC_PIN, IS_ALPHANUMERIC_PIN_SET];

/// Whether the field set the keyboard-disabled compartment, as browsers do
/// for password fields.
fn keyboard_disabled(ctx: &ITfContext) -> bool {
    ctx.cast().ok().and_then(|c| compartment(&c, &GUID_COMPARTMENT_KEYBOARD_DISABLED)).is_some_and(|v| v != 0)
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
    /// edit back only after they process it. Keys that arrive closer than
    /// about 20 ms apart then read a stale word, so the tone lands on the
    /// last letter ("laaus" gives "laaá"). A composition keeps the word
    /// itself, so these threads switch to it. Checked per key: the focus
    /// window may not exist yet when the service activates.
    fn compose_in_chromium(&self) {
        {
            let inner = self.inner.borrow();
            // Zalo (Electron) cuts a composition mid-word: it keeps its keys path.
            if inner.mode != EditMode::Auto || inner.as_keys || inner.types_all || inner.console {
                return;
            }
        }
        if imm::focus().is_some_and(imm::is_chromium) {
            self.inner.borrow_mut().mode = EditMode::Composition;
            start_composition_mode();
            config::log("chromium window: composition mode");
        }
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
    /// (`Word::set_guess_writes`). Not as keys (Zalo), in a console or in a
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
            inner.guess.any() && !inner.as_keys && !(inner.console_del && inner.console)
        } && !keyboard_disabled(ctx)
            && !private
            && if self.wants_window(ctx) && self.inner.borrow().via_window.contains(&ctx_id(ctx)) {
            // Only Scintilla on messagechars writes and takes back a guess
            // (`imm_end_safe`).
            self.inner.borrow().transitory == Transitory::MessageChars && imm::focus().is_some_and(imm::is_scintilla)
        } else {
            !self.uses_composition(ctx) || self.composition_route_gives_back(ctx)
        };
        let mut inner = self.inner.borrow_mut();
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
            config::log(if off { "keys: the field turned the keyboard off, passed as typed" } else { "keys: the field turned the keyboard on" });
            // As at a focus change: the word as shown stays, and nothing typed
            // before the switch is joined, rewritten or taken back after it.
            // The composition may belong to a context under this one.
            self.end_any_composition(None);
            let mut inner = self.inner.borrow_mut();
            inner.after_commit = false;
            inner.set_lock_boundary(false);
            inner.word.forget_take_back();
            inner.back_at = None;
            inner.window_back_at = None;
            inner.word.reset();
            inner.tail.reset();
            inner.composition = None;
            inner.adopt = None;
            // Keys passed through moved the caret where it cannot be followed.
            inner.recall = None;
            // A letter watched before the switch is not replayed after it.
            inner.watch_letter = None;
            inner.watch_raw.clear();
            inner.vanished = None;
            inner.vanished_word = None;
            inner.seed_next = None;
            own_forget(&mut inner);
        }
        off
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

    /// Whether the field asks not to be learned from: input scope
    /// IS_PRIVATE (Chromium's Incognito and Guest fields), a password or a
    /// PIN. Đoán dấu does not run there, so nothing typed there is learned.
    /// None when the app was busy or a scope it gave could not be read:
    /// asked again at the next key. An app that keeps no scope is not
    /// private.
    fn private_field(&self, ctx: &ITfContext) -> Option<bool> {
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
            out.set(found.iter().any(|s| PRIVATE_SCOPES.contains(s)));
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
        // Only routes that can take a word end back turn these on (in place,
        // Scintilla, Chromium compositions): elsewhere Space drops no keys
        // and chat abbreviations stay as typed.
        {
            let word = &mut self.inner.borrow_mut().word;
            word.set_drop_tail(false);
            word.set_gives_back(false);
        }
        // What the field does with this key is watched from here on, not
        // what it did with the last one.
        self.inner.borrow_mut().terminal.key();
        let plan = self.plan_key(ctx, vk);
        if plan != Plan::TakeBack && !matches!(plan, Plan::WindowTakeBack(..)) {
            // Only a Backspace right after the Space takes the keys back:
            // any other key ends it, even one the field then ignores.
            let mut inner = self.inner.borrow_mut();
            inner.word.expire_take_back();
            inner.back_at = None;
            inner.window_back_at = None;
        }
        plan
    }

    fn plan_key(&self, ctx: &ITfContext, vk: usize) -> Plan {
        self.compose_in_chromium();
        self.set_guess_here(ctx);
        let composing = self.inner.borrow().composition.is_some();
        if modifier_down() {
            // A shortcut (Ctrl+Z, Ctrl+V) may change the text out of sight.
            self.inner.borrow_mut().recall = None;
            return if composing { Plan::EndComposition } else { Plan::Pass };
        }
        // Replaying a remembered word (carry, recall) sends letter keys
        // only, so those paths see a composing digit as punctuation.
        let plain_letter = letter_for(vk);
        let letter = plain_letter.or_else(|| self.composing_key(vk));
        if std::mem::take(&mut self.inner.borrow_mut().window_back) {
            self.follow_window_backspace();
        }
        if vk == 0x08 && !composing && self.wants_window(ctx) {
            self.inner.borrow_mut().window_back = true;
        }
        if self.console_on() {
            // Only keys that consult the engine sync it: syncing on Backspace
            // after a Space would drop the keys of the word it brings back.
            // Enter ends the word too, with no macro: the console runs the
            // line as typed, but an English word comes back (`less`).
            let enter = vk == VK_RETURN.0 as usize && !modifier_down();
            let Some(ch) = letter.or_else(|| word_end_char(vk)).or(enter.then_some('\n')) else { return Plan::Pass };
            // A click can paste (right click) or move the caret: the tail
            // kept from the keys no longer ends the line. Without the click
            // watch word ends are left alone.
            let watched = clickwatch::start();
            // Wheel turns too: a terminal app (Vim) may move its cursor on them.
            let clicks = clickwatch::count();
            let mut inner = self.inner.borrow_mut();
            let inner = &mut *inner;
            if !watched && letter.is_none() {
                return Plan::Pass;
            }
            if clicks != inner.console_clicks {
                inner.console_clicks = clicks;
                inner.tail.reset();
                inner.word.moved();
            }
            if letter.is_none() && inner.tail.word().is_empty() {
                return Plan::Pass;
            }
            inner.word.sync(inner.tail.word());
            if enter {
                inner.word.set_line_macros(false);
                let restores = inner.word.line_end_restores();
                inner.word.set_line_macros(true);
                return if restores { Plan::ConsoleLine } else { Plan::Pass };
            }
            let changes = if letter.is_some() { inner.word.would_change(ch) } else { inner.word.end_changes(ch) };
            return if changes { Plan::Console(ch) } else { Plan::Pass };
        }
        if letter.is_some() && self.inner.borrow().composition.is_none() {
            // A click before this letter: the word typed from here is new.
            check_clicks(&mut self.inner.borrow_mut());
        }
        if letter.is_some() {
            self.check_hidden_text(ctx);
        }
        if let Some(ch) = letter
            && self.wants_window(ctx)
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
            // Only Scintilla on messagechars restores here: other windows
            // end words as before, without a read of their whole text.
            && self.inner.borrow().transitory == Transitory::MessageChars
            && imm::focus().is_some_and(imm::is_scintilla)
            && self.wants_window(ctx)
            && let Some(plan) = self.plan_imm_end(ctx, c)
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
                Some(ch) if !read_only(ctx) => Plan::Letter(ch),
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
                        let gives_back = !shifted_space && self.composition_gives_back(ctx);
                        if c == ' ' && gives_back {
                            self.inner.borrow_mut().word.set_drop_tail(true);
                        }
                        self.inner.borrow_mut().word.set_gives_back(gives_back);
                        // A guess only where Backspace can take it back.
                        self.inner.borrow_mut().word.set_guess_writes(gives_back);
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
                    let plan = if back && self.inner.borrow().back_at.is_some() { self.plan_take_back(ctx) } else { Plan::Pass };
                    if back && plan == Plan::Pass {
                        self.inner.borrow_mut().terminal.back();
                    }
                    if back && plan == Plan::Pass && self.inner.borrow().word.guesses() {
                        // Deletes text the field may not show: the sentence
                        // Đoán dấu guesses no longer ends there.
                        self.inner.borrow_mut().word.moved();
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
                config::detail("letter: probe in a new context");
                Plan::Letter(ch)
            }
            Some(ch) => {
                if self.has_queue(ctx) {
                    config::detail("letter: behind a queued edit");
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
                } else if self.inner.borrow().types_all {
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
            None => self.plan_word_end(ctx, vk),
        }
    }

    /// Backspace in a context that takes in-place edits, right after a Space
    /// that dropped keys: claimed to bring them back.
    fn plan_take_back(&self, ctx: &ITfContext) -> Plan {
        {
            let mut inner = self.inner.borrow_mut();
            // Only routes that can bring the keys back set `back_at`.
            if inner.as_keys {
                return Plan::Pass;
            }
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
        if letter.is_none() && is_printable(vk) && typed_char(vk).is_some() {
            r.after += 1;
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

    /// Takes over the composition another context left here and ends it as
    /// the word `keys` spell.
    fn finish_carried(&self, ctx: &ITfContext, keys: String) {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        self.edit(ctx, true, move |ec| {
            let cc: ITfContextComposition = ctx2.cast()?;
            let sink: ITfCompositionSink = this.to_interface();
            let Some(c) = take_over_composition(&cc, ec, &sink) else { return Ok(()) };
            let text = {
                let mut inner = this.inner.borrow_mut();
                inner.word.reset();
                for k in keys.chars() {
                    let shown = inner.word.shown().to_owned();
                    inner.word.type_key(k, &shown);
                }
                inner.composition = Some(c.clone());
                inner.word.shown().to_owned()
            };
            set_composition_text(&ctx2, ec, &c, &text)?;
            this.finish_composition(ec);
            // The key that ends the word is counted when it goes through.
            let recall = remembered(&ctx2, &this.inner.borrow(), keys.clone(), text.chars().count(), 0);
            this.inner.borrow_mut().recall = recall;
            Ok(())
        });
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
        inner.console_del && inner.console
    }

    /// Updates the console tail for a key the console handles itself.
    fn console_pass(&self, vk: usize) {
        let mut inner = self.inner.borrow_mut();
        if modifier_down() {
            inner.tail.reset();
        } else if let Some(ch) = letter_for(vk) {
            inner.tail.push(ch);
        } else if vk == VK_BACK.0 as usize {
            inner.tail.back();
        } else if is_printable(vk) {
            // Space, digits, punctuation: only a word boundary matters.
            inner.tail.push(' ');
        } else if !is_toggle_or_shift(vk) {
            // Arrows, Home, Enter, Tab, Escape: the caret may be anywhere now.
            inner.tail.reset();
        }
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
        let text = console_rewrite(&old, &new);
        let done = self.commit_text(ctx, &text);
        // A new line starts, rewritten or not.
        self.inner.borrow_mut().tail.reset();
        // Counts only: never the text.
        config::detail(&format!("console: line end, send {} units, {}", text.encode_utf16().count(), yes_no(done)));
    }

    fn type_console(&self, ctx: &ITfContext, ch: char) -> bool {
        let start = std::time::Instant::now();
        let old = self.inner.borrow().tail.word().to_owned();
        let new = self.inner.borrow_mut().word.type_key(ch, &old).to_owned();
        let text = console_rewrite(&old, &new);
        let done = self.commit_text(ctx, &text);
        {
            let mut inner = self.inner.borrow_mut();
            if done {
                inner.tail.replace_word(&new);
            } else {
                // The key goes to the console as a plain letter.
                inner.tail.push(ch);
            }
        }
        // Counts and times only: never the text.
        config::detail(&format!(
            "console: send {} units, {}, {} us",
            text.encode_utf16().count(),
            if done { "done" } else { "FAILED" },
            start.elapsed().as_micros()
        ));
        done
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
        let Some(feed) = imm::document_feed(hwnd) else { return };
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
        let Some(feed) = imm::document_feed(hwnd) else {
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
        Some(if inner.word.would_change(ch) { Plan::Imm(ch) } else { Plan::Pass })
    }

    /// Plans Space or punctuation through the app's window: sent with the
    /// word when ending it changes it. None as in `plan_imm`.
    fn plan_imm_end(&self, ctx: &ITfContext, c: char) -> Option<Plan> {
        let hwnd = imm::focus()?;
        let feed = imm::document_feed(hwnd)?;
        let before = feed.before();
        let mut inner = self.inner.borrow_mut();
        inner.via_window.insert(ctx_id(ctx));
        check_document(&mut inner, hwnd);
        if trailing_word(&before).is_none() || !check_clicks(&mut inner) || !imm_end_safe(&inner, &feed, hwnd) {
            return Some(Plan::Pass);
        }
        sync_word(&mut inner, &before);
        // Backspace right after can take back dropped keys or a guess
        // (`plan_window_take_back`).
        inner.word.set_drop_tail(true);
        inner.word.set_gives_back(true);
        inner.word.set_guess_writes(true);
        Some(if inner.word.end_changes(c) { Plan::Imm(c) } else { Plan::Pass })
    }

    /// Backspace in Scintilla right after a Space that dropped keys, with
    /// the text before the caret still as that Space left it. None leaves
    /// the key to the other routes.
    fn plan_window_take_back(&self, ctx: &ITfContext) -> Option<Plan> {
        let hwnd = imm::focus()?;
        let scintilla = self.wants_window(ctx)
            && self.inner.borrow().transitory == Transitory::MessageChars
            && imm::is_scintilla(hwnd);
        let feed = if scintilla { imm::document_feed(hwnd) } else { None };
        let mut inner = self.inner.borrow_mut();
        let here = feed.as_ref().is_some_and(|feed| {
            window_back_here(&inner, hwnd, feed) && imm_end_safe(&inner, feed, hwnd)
        });
        if !here || !check_clicks(&mut inner) || !inner.word.can_take_back() {
            config::detail("take back: window text not as the Space left it");
            return None;
        }
        let (document, _) = imm::scintilla_caret(hwnd)?;
        Some(Plan::WindowTakeBack(hwnd.0 as usize, document))
    }

    /// Brings back the keys the last Space dropped, through the window.
    /// False leaves the Backspace to the app.
    fn take_back_in_window(&self, hwnd: HWND) -> bool {
        let edit = Some(hwnd).and_then(|hwnd| {
            let feed = imm::document_feed(hwnd)?;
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
            // keys would land after what is left.
            if !imm::scintilla_changeable(hwnd, del_chars) {
                // The word was reopened for an edit that is not made.
                self.inner.borrow_mut().word.take_back_failed();
                return None;
            }
            Some((hwnd, del_chars, insert))
        });
        let mut inner = self.inner.borrow_mut();
        // One Backspace only, taken back or not: a later one deletes.
        inner.word.forget_take_back();
        inner.window_back_at = None;
        let Some((hwnd, del_chars, insert)) = edit else {
            config::detail("take back: field changed, left to the app");
            return false;
        };
        // The word comes back as typed, so the Backspace is not the app's:
        // nothing to follow at the next key.
        inner.window_back = false;
        drop(inner);
        imm::scintilla_undo_group(hwnd, true);
        imm::scintilla_replace_before(hwnd, del_chars, &insert);
        imm::scintilla_undo_group(hwnd, false);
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
        let feed = imm::document_feed(hwnd);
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
                let safe = check_clicks(&mut inner) && imm_end_safe(&inner, feed, hwnd);
                sync_word(&mut inner, &before);
                // Text styled as protected refuses deletion: previewed first,
                // so a word left alone keeps its keys.
                let fits = |new: &str| imm::scintilla_changeable(hwnd, suffix_edit(word, new).0);
                if safe && inner.word.end_changes(ch) && fits(&inner.word.end_word(ch)) {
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
        // UTF-8 bytes), so a caret moved during it does not arm a take-back.
        let deleted_bytes: usize = word.chars().rev().take(del_chars).map(char::len_utf8).sum();
        let caret_after = imm::scintilla_caret(hwnd).map(|(doc, pos)| (doc, pos - deleted_bytes as isize + insert.len() as isize));
        let read_us = start.elapsed().as_micros();
        let variant = self.inner.borrow().transitory;
        let done = match variant {
            Transitory::Off => false,
            // A read-only control would ignore the key; EM_REPLACESEL would not.
            _ if feed.is_edit_control() => imm::edit_read_only(hwnd) || imm::replace_in_edit(hwnd, &feed, delete, insert),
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
        // Where the Space dropped keys, the Backspace right after brings them
        // back if the text before the caret still ends the same.
        let tail = (done
            && rewrite
            && self.inner.borrow().word.can_take_back()
            && caret_after.is_some()
            && imm::scintilla_caret(hwnd) == caret_after)
            .then(|| imm::document_feed(hwnd))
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
            edit::replace_before(&ctx2, ec, &sel, 0, &text, TF_ST_CORRECTION)?;
            done2.set(true);
            Ok(())
        });
        ran && done.get()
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
                config::detail("edit session refused: app busy");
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
            // The field turned the keyboard off before the app let this key
            // in: it goes in as typed, rewriting nothing.
            Queued::Text(c) | Queued::Letter(c) if off => (0, c.to_string()),
            Queued::Back if empty => {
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
                let ignore_after = self.inner.borrow().ignore_after_caret;
                let mid_word = !ignore_after && edit::char_after(&sel, ec)?.is_some_and(is_word_char);
                let text = if empty && !mid_word { edit::text_before(&sel, ec, LEAD_READ)? } else { String::new() };
                match trailing_word(&text) {
                    Some(before) => {
                        sync_word(&mut self.inner.borrow_mut(), &text);
                        let new = self.inner.borrow_mut().word.type_key(ch, before).to_owned();
                        let (del_chars, insert) = suffix_edit(before, &new);
                        (utf16_len_of_last_chars(before, del_chars), insert.to_owned())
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
        let ignore_after = self.inner.borrow().ignore_after_caret;
        match edit::char_after(sel, ec) {
            Ok(after) if ignore_after || !after.is_some_and(is_word_char) => {}
            // Mid-word, or the caret cannot be shown to end the word.
            _ => return Ok(None),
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

    fn type_in_place(&self, ctx: &ITfContext, ch: char) -> bool {
        if self.has_queue(ctx) {
            return self.queue_key(ctx, Queued::Letter(ch));
        }
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let eaten = Rc::new(Cell::new(false));
        let eaten2 = eaten.clone();
        let dropped = Rc::new(Cell::new(false));
        let dropped2 = dropped.clone();
        let granted = self.request(ctx, sync_flags(true), move |ec| {
            let Some(sel) = edit::selection(&ctx2, ec)? else {
                config::log("in-place: no selection");
                this.refuse_in_place(&ctx2);
                return Ok(());
            };
            if !edit::is_empty(&sel, ec)? && this.inner.borrow_mut().word.is_word_end(ch) {
                // Space or punctuation replaces a selection: the app's job.
                return Ok(());
            }
            if !edit::is_empty(&sel, ec)? {
                // A selection running to the end of the text is an inline
                // suggestion (address bars). It is dropped in an edit of its
                // own and the letter typed in a second one: Chromium applies
                // both in one edit with a range one short and leaves the
                // suggestion's last character behind.
                let recent = this.inner.borrow().dropped_at.is_some_and(|t| t.elapsed().as_millis() < 300);
                if edit::char_after(&sel, ec)?.is_none() && !recent {
                    edit::clear(&sel, ec)?;
                    dropped2.set(true);
                } else {
                    config::log("in-place: selection not empty");
                }
                return Ok(());
            }
            let ignore_after = this.inner.borrow().ignore_after_caret;
            if !ignore_after && edit::char_after(&sel, ec)?.is_some_and(is_word_char) {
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
            let (del_chars, insert) = suffix_edit(before, &new);
            let delete = utf16_len_of_last_chars(before, del_chars);
            if let Err(e) = edit::replace_before(&ctx2, ec, &sel, delete, insert, TF_ST_CORRECTION) {
                config::log(&format!("in-place edit failed: {e:?}"));
                this.refuse_in_place(&ctx2);
                return Ok(());
            }
            eaten2.set(true);
            // Read back: an app that ignores the edit or hides its text gets
            // a composition from the next key on. A split word can be longer
            // than a word read before it.
            let read = READ_BACK.max(new.encode_utf16().count());
            let back = match edit::selection(&ctx2, ec)? {
                Some(sel) => edit::text_before(&sel, ec, read).unwrap_or_default(),
                None => String::new(),
            };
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
        match granted {
            Granted::Ran => eaten.get(),
            // Queued, a separator could land after a caret move.
            Granted::Busy if self.inner.borrow_mut().word.is_word_end(ch) => false,
            Granted::Busy => self.queue_key(ctx, Queued::Letter(ch)),
            Granted::Refused => false,
        }
    }

    /// Enter in a context that takes in-place edits: the word is rewritten as
    /// Enter ends it, if it still is one that changes. The key itself is
    /// left to the app either way, so nothing here can lose it.
    fn end_line_in_place(&self, ctx: &ITfContext) {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        let granted = self.request(ctx, sync_flags(true), move |ec| {
            let Some(sel) = edit::selection(&ctx2, ec)? else { return Ok(()) };
            let ignore_after = this.inner.borrow().ignore_after_caret;
            if !edit::is_empty(&sel, ec)? || (!ignore_after && edit::char_after(&sel, ec)?.is_some_and(is_word_char)) {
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
        let watched = in_place && inner.mode == EditMode::Auto && !inner.no_in_place.contains(&id);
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
        // VK_PROCESSKEY and VK_PACKET carry text, ours included (SendInput).
        let types_text = is_printable(vk) || letter_for(vk).is_some() || matches!(vk, 0x08 | 0xE5 | 0xE7);
        // Num Lock, Scroll Lock, volume and media keys leave the caret alone.
        let still = matches!(vk, 0x90 | 0x91 | 0xAD..=0xB3);
        // Enter that ends the word first needs it, and its lock boundary, as
        // they are: `OnKeyDown` forgets them once the word is written.
        if matches!(plan, Plan::EndLine | Plan::EndCompositionLine | Plan::ConsoleLine | Plan::TerminalLine) {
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
            let mut inner = self.inner.borrow_mut();
            inner.after_commit = false;
            inner.set_lock_boundary(false);
            inner.seed_next = None;
            if letter_for(vk).is_none() {
                let sep = is_printable(vk) && typed_char(vk).is_some_and(|c| !is_word_char(c)) && !modifier_down();
                inner.expect = sep.then(String::new);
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
        if w.is_empty() {
            inner.word.reset();
        } else {
            inner.word.sync(&w);
        }
        if inner.word.would_change(ch) {
            config::detail("as keys: letter changes the word");
            Plan::Letter(ch)
        } else {
            own_set(inner, format!("{w}{ch}"));
            Plan::Pass
        }
    }

    /// `as_keys`: Space or punctuation is sent with the word when ending the
    /// word changes it, else left to the app (`own_key` follows it).
    fn plan_as_keys_end(&self, ctx: &ITfContext, vk: usize) -> Plan {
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
        inner.word.sync(&w);
        if inner.word.end_changes(c) {
            config::detail("as keys: word end changes the word");
            Plan::Letter(c)
        } else {
            Plan::Pass
        }
    }

    /// Whether the context shows a caret with nothing selected and no
    /// letter of the word after it; false when it cannot be read.
    fn caret_ends_word(&self, ctx: &ITfContext) -> bool {
        let ctx2 = ctx.clone();
        let ignore_after = self.inner.borrow().ignore_after_caret;
        let ends = Rc::new(Cell::new(false));
        let ends2 = ends.clone();
        self.edit(ctx, false, move |ec| {
            if let Some(sel) = edit::selection(&ctx2, ec)? {
                let after = edit::char_after(&sel, ec)?;
                ends2.set(edit::is_empty(&sel, ec)? && (ignore_after || !after.is_some_and(is_word_char)));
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
                if *own != text {
                    config::detail("as keys: text not caught up, word kept from the keys");
                }
                Some(own.clone())
            }
            (_, Some(text)) => {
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
                config::detail("as keys: text not caught up, word kept from the keys");
                Some(own.clone())
            }
            (_, None) => {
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
        let (old, cur): (Vec<char>, Vec<char>) = (before.chars().collect(), new.chars().collect());
        let head = old.iter().zip(&cur).take_while(|(a, b)| a == b).count();
        let tail = old[head..].iter().rev().zip(cur[head..].iter().rev()).take_while(|(a, b)| a == b).count();
        let gone = &old[head..old.len() - tail];
        let insert: String = cur[head..cur.len() - tail].iter().collect();
        let skip: usize = old[old.len() - tail..].iter().map(|c| c.len_utf16()).sum();
        let delete: usize = gone.iter().map(|c| c.len_utf16()).sum();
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
        // The app may report the text between those keys too.
        let mut inner = self.inner.borrow_mut();
        let end: String = old[old.len() - tail..].iter().collect();
        let mut step: Vec<char> = old[..old.len() - tail].to_vec();
        for _ in gone {
            step.pop();
            own_set(&mut inner, step.iter().collect::<String>() + &end);
        }
        for c in insert.chars() {
            step.push(c);
            own_set(&mut inner, step.iter().collect::<String>() + &end);
        }
        let ends = inner.word.is_word_end(ch);
        if let Some(ended) = new.strip_suffix(ch).filter(|_| ends) {
            // The word ended: as after a separator left to the app.
            let ended = ended.to_owned();
            own_set(&mut inner, String::new());
            inner.own_prev = Some(ended).filter(|w| !w.is_empty());
        } else {
            own_set(&mut inner, new);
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
                    let after_commit = std::mem::take(&mut this.inner.borrow_mut().after_commit);
                    let next = this.inner.borrow_mut().seed_next.take();
                    let mode = this.inner.borrow().mode;
                    let read_from_text = next.is_none();
                    let seed = match mode {
                        // Just rewritten by us: the app may not report it yet.
                        EditMode::Composition if next.is_some() => next,
                        EditMode::Composition if !after_commit => word_to_recompose(ec, &sel)?,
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
                        if inner.reseed.is_none() && seed.is_none() {
                            // A word typed afresh: the sentence goes on.
                            inner.word.reset_word();
                        } else {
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
                this.finish_composition(ec);
                if is_imm_emulated(&ctx2) || is_transitory(&ctx2) {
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

    fn composition_backspace(&self, ctx: &ITfContext) -> bool {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        self.edit(ctx, true, move |ec| {
            let Some(comp) = this.inner.borrow().composition.clone() else { return Ok(()) };
            let mut shorter = this.inner.borrow().word.shown().to_owned();
            shorter.pop();
            // The keys no longer spell the word.
            this.inner.borrow_mut().comp_keys = None;
            this.inner.borrow_mut().word.sync(&shorter);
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

    fn commit_with(&self, ctx: &ITfContext, c: char) -> bool {
        let this = self.to_object();
        let ctx2 = ctx.clone();
        self.edit(ctx, true, move |ec| {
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
            // A changed word is typed once written too: the engine then knows
            // an abbreviation it expanded at punctuation was used, so a
            // take-back before it and one after are not in a row. Only a
            // Space that may drop keys is taken back.
            if changed {
                let mut inner = this.inner.borrow_mut();
                inner.word.type_key(c, &shown);
                if !drops {
                    // A guess written stays for Backspace to take back.
                    inner.word.forget_dropped();
                }
            } else if this.inner.borrow().word.guesses() {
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
            // Where the Space dropped keys, the Backspace right after brings
            // them back while the caret and the text before it are as left.
            let can_take_back = this.inner.borrow().word.can_take_back();
            // Bookkeeping only: the Space is written whatever happens here.
            if can_take_back
                && let Ok(Some(sel)) = edit::selection(&ctx2, ec)
                && let Ok(left) = edit::text_before(&sel, ec, LEAD_READ)
                && left.ends_with(&text)
                && let Ok(caret) = unsafe { sel.Clone() }
                && unsafe { caret.Collapse(ec, TF_ANCHOR_START) }.is_ok()
            {
                let mut inner = this.inner.borrow_mut();
                inner.back_at = Some((ctx_id(&ctx2), left, caret));
                // Only clicks after this Space keep Backspace from bringing
                // the keys back.
                inner.word_watch = clickwatch::starts();
                inner.word_presses = clickwatch::presses();
                config::detail("composition: Space dropped keys, Backspace may bring them back");
            } else {
                this.inner.borrow_mut().word.forget_take_back();
            }
            Ok(())
        })
    }

    /// Whether Backspace right after a word end could take it back here,
    /// so Space may drop keys: Chromium fields (transitory, not IMM32),
    /// where a composition can be started again over the word to bring
    /// them back. Not in fields that hide their text, nor in IMM32 windows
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
            // As-keys apps take nothing back (`plan_take_back`).
            && !self.inner.borrow().as_keys
            && !self.inner.borrow().hidden.contains(&ctx_id(ctx))
            && is_transitory(ctx)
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

    /// Brings back the keys the last Space dropped by composing over what it
    /// left, since these fields drop edits outside a composition. The
    /// composition stays open: the word goes on as before the Space. False
    /// leaves the Backspace to the app.
    fn take_back_in_composition(&self, ctx: &ITfContext) -> bool {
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
            let Some((del_chars, insert)) = this.inner.borrow_mut().word.take_back(&text) else {
                config::detail("take back: field changed, left to the app");
                return Ok(());
            };
            reopened2.set(true);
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
        {
            let mut inner = self.inner.borrow_mut();
            // Excel moves a cell's first letter into an editor it opens
            // right then, ending the composition the letter started there.
            // The next letter carries the word on there, see `carry_plan`.
            let just_started = inner.comp_started.is_some_and(|t| t.elapsed().as_millis() < 200);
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
            inner.back_at = None;
            inner.window_back_at = None;
            inner.private = None;
            inner.word.reset();
            // A lock in the document left behind does not join words here.
            inner.set_lock_boundary(false);
            inner.composition = None;
            inner.adopt = None;
            inner.key_seen = false;
            inner.tail.reset();
            inner.queued = None;
            inner.terminal.focus();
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
        self.attach_edit_sink(ctx);
        if config::code_editor() {
            // Whether it may learn changes with a screen reader (`config::learning`).
            let guess = self.inner.borrow().guess;
            preload_store_if_used(guess);
        }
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
    /// console's. settings/Machine.cs reads the line back for its report.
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
fn imm_end_safe(inner: &Inner, feed: &imm::Feed, hwnd: HWND) -> bool {
    // Messagechars only for Scintilla, which can say there is one plain
    // caret; other windows could select, overtype or hold several carets.
    // Edit controls are left out: a rewrite there would get past their key
    // filters and split their single undo step.
    inner.transitory == Transitory::MessageChars
        && !feed.is_edit_control()
        && imm::scintilla_plain_caret(hwnd)
        && !feed.char_after().is_some_and(is_word_char)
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
            && imm::scintilla_caret(hwnd) == *caret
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
    while inner.own_seen.len() > 64 {
        inner.own_seen.pop_front();
    }
    inner.own = Some(w);
    inner.own_prev = None;
}

fn own_forget(inner: &mut Inner) {
    // The caret may be on another word now: its keys are not these.
    inner.word.reset();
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

fn word_to_recompose(ec: u32, sel: &ITfRange) -> Result<Option<String>> {
    if !edit::is_empty(sel, ec)? {
        config::detail("composition: selection not empty, no word picked up");
        return Ok(None);
    }
    if edit::char_after(sel, ec)?.is_some_and(is_word_char) {
        config::detail("composition: letter after the caret, no word picked up");
        return Ok(None);
    }
    let Ok(text) = edit::text_before(sel, ec, READ_BACK) else {
        config::detail("composition: text before the caret unreadable");
        return Ok(None);
    };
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

fn set_composition_text(ctx: &ITfContext, ec: u32, comp: &ITfComposition, text: &str) -> Result<()> {
    let range = unsafe { comp.GetRange()? };
    let wide: Vec<u16> = text.encode_utf16().collect();
    unsafe { range.SetText(ec, 0, &wide)? };
    if let Some(atom) = attr::current() {
        let _ = attr::apply(ctx, ec, &range, atom);
    }
    unsafe { range.Collapse(ec, TF_ANCHOR_END)? };
    edit::set_caret(ctx, ec, &range)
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
            // Needs the thread manager, which is let go further down.
            self.remove_button();
            self.attach_edit_sink(None);
            repost::close();
            clickwatch::stop();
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
                    let _ = unsafe { km.UnadviseKeyEventSink(tid) };
                }
                if let (Some(cookie), Ok(source)) = (cookie, tm.cast::<ITfSource>()) {
                    let _ = unsafe { source.UnadviseSink(cookie) };
                }
            }
            // Taken first: a borrow in the loop head would live through the loop.
            let watches = {
                let mut inner = self.inner.borrow_mut();
                [inner.shared.take(), inner.settings_watch.take()]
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
            let tm = ptim.ok()?.clone();
            // Before the settings are read: a save in between still rings.
            self.watch_settings(&tm);
            let activated = (|| -> Result<()> {
                {
                    let mut inner = self.inner.borrow_mut();
                    inner.thread_mgr = Some(tm.clone());
                    inner.tid = tid;
                    inner.mode = config::edit_mode();
                    inner.transitory = config::transitory();
                    inner.route = config::route();
                    inner.ignore_after_caret = config::ignore_after_caret();
                    inner.console_del = config::console_del();
                    inner.force_console = config::listed_console();
                    inner.lock_key = config::lock_word_key();
                    inner.guess = config::guess_options();
                    inner.logging = config::reload_log_level() >= 1;
                    wingosen_typing::set_settings(config::typing_settings());
                    config::load_macros();
                    wingosen_typing::preload_lists();
                    preload_store_if_used(inner.guess);
                    inner.word.reload();
                }
                if self.inner.borrow().mode == EditMode::Composition {
                    start_composition_mode();
                }
                let km: ITfKeystrokeMgr = tm.cast()?;
                let key_sink: ITfKeyEventSink = self.to_interface();
                unsafe { km.AdviseKeyEventSink(tid, &key_sink, true)? };

                let source: ITfSource = tm.cast()?;
                let tm_sink: ITfThreadMgrEventSink = self.to_interface();
                let unknown: IUnknown = tm_sink.cast()?;
                let cookie = unsafe { source.AdviseSink(&ITfThreadMgrEventSink::IID, &unknown)? };
                self.inner.borrow_mut().thread_mgr_cookie = Some(cookie);

                self.watch_mode(&tm);
                self.add_button(&tm);
                let focus = unsafe { tm.GetFocus() }.ok();
                self.focus_changed(focus.as_ref());
                let (mode, transitory) = {
                    let inner = self.inner.borrow();
                    (inner.mode, inner.transitory)
                };
                config::log(&format!("activated, mode {mode:?}, transitory {transitory:?}, flags {flags:#x}"));
                Ok(())
            })();
            if activated.is_err() {
                // Deactivate does not follow a failed activation.
                self.unwatch_settings();
            }
            activated
        })
    }
}

impl ITfKeyEventSink_Impl for TextService_Impl {
    fn OnSetFocus(&self, foreground: BOOL) -> Result<()> {
        guard("OnSetFocus", || {
            self.inner.borrow_mut().tap.reset();
            {
                // Back from another window, the caret may be where it was:
                // Backspace there deletes.
                let mut inner = self.inner.borrow_mut();
                inner.word.forget_take_back();
                inner.back_at = None;
                inner.window_back_at = None;
            }
            if foreground.as_bool() {
                let mut inner = self.inner.borrow_mut();
                inner.word.reset();
                inner.tail.reset();
                inner.recall = None;
                own_forget(&mut inner);
            }
            Ok(())
        })
    }

    fn OnTestKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, _lparam: LPARAM) -> Result<BOOL> {
        guard("OnTestKeyDown", || {
            self.tap_down(wparam.0);
            if self.inner.borrow().english {
                return Ok(false.into());
            }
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
                return Ok(false.into());
            }
            if self.confirm_vanished(ctx, wparam.0) {
                self.inner.borrow_mut().swallow = Some(wparam.0);
                return Ok(true.into());
            }
            let plan = self.plan(ctx, wparam.0);
            self.watch_letter(ctx, wparam.0, plan);
            self.note_caret_key(wparam.0, plan);
            self.inner.borrow_mut().tested = Some((wparam.0, plan));
            if plan == Plan::Pass && self.console_on() {
                self.console_pass(wparam.0);
            }
            Ok((plan != Plan::Pass).into())
        })
    }

    fn OnKeyDown(&self, pic: Ref<ITfContext>, wparam: WPARAM, lparam: LPARAM) -> Result<BOOL> {
        guard("OnKeyDown", || {
            // Ctrl and Shift come here without OnTestKeyDown.
            self.tap_down(wparam.0);
            if self.inner.borrow().english {
                return Ok(false.into());
            }
            let Some(ctx) = pic.as_ref() else { return Ok(false.into()) };
            if self.keyboard_off(ctx) {
                return Ok(false.into());
            }
            if self.inner.borrow_mut().swallow.take() == Some(wparam.0) {
                return Ok(true.into());
            }
            let tested = self.inner.borrow_mut().tested.take();
            let (tested, plan) = match tested {
                Some((vk, plan)) if vk == wparam.0 => (true, plan),
                _ => {
                    if self.confirm_vanished(ctx, wparam.0) {
                        return Ok(true.into());
                    }
                    let plan = self.plan(ctx, wparam.0);
                    self.watch_letter(ctx, wparam.0, plan);
                    self.note_caret_key(wparam.0, plan);
                    (false, plan)
                }
            };
            let eaten = match plan {
                Plan::Pass => {
                    if !tested && self.console_on() {
                        self.console_pass(wparam.0);
                    }
                    false
                }
                Plan::Console(ch) => self.type_console(ctx, ch),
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
                Plan::Back => self.composition_backspace(ctx),
                Plan::CommitWith(c) => self.commit_with(ctx, c),
                Plan::Imm(ch) => self.type_imm(ctx, ch),
                Plan::Queue(key) => self.queue_key(ctx, key),
                Plan::Recall => {
                    let replay = self.inner.borrow_mut().replay.take();
                    replay.is_some_and(|(n, keys)| {
                        let sent = imm::send_keys(n, &keys);
                        config::detail(&format!("recall: word sent again, {} keys: {}", keys.chars().count(), yes_no(sent)));
                        sent
                    })
                }
                Plan::Retype(ch) => self.retype_word(ctx, ch),
                Plan::TakeBack if self.uses_composition(ctx) => {
                    let done = self.take_back_in_composition(ctx);
                    if !done {
                        // The app deletes the word end: the sentence no
                        // longer ends there.
                        self.inner.borrow_mut().word.moved();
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
                    // focus or the tab may have changed since.
                    let same = |h: &HWND| {
                        h.0 as usize == planned && imm::scintilla_caret(*h).is_some_and(|(d, _)| d == document)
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
                    // again where an IMM32 app drops a key claimed and handed
                    // back, as for `EndComposition`.
                    is_imm_emulated(ctx) && imm::focus().is_some_and(|h| repost::key(h, wparam, lparam))
                }
                Plan::EndComposition => {
                    // Only where the Left key is sent again below and so
                    // comes back through `recall_plan` to be counted.
                    let left = wparam.0 == VK_LEFT.0 as usize && !modifier_down() && !key_down(VK_SHIFT.0);
                    if left && is_imm_emulated(ctx) {
                        self.remember_for_left(ctx);
                    }
                    self.end_composition(ctx);
                    // An IMM32 app drops a key we claimed and hand back, and a
                    // key left to it in OnTestKeyDown arrives before the word
                    // (Java). Send the key again behind the word; it comes
                    // back here with no composition and goes through.
                    let sent = is_imm_emulated(ctx) && imm::focus().is_some_and(|h| repost::key(h, wparam, lparam));
                    if left && !sent {
                        // The key goes to the app unseen: the caret is lost.
                        self.inner.borrow_mut().recall = None;
                    }
                    sent
                }
            };
            Ok(eaten.into())
        })
    }

    fn OnTestKeyUp(&self, pic: Ref<ITfContext>, w: WPARAM, _l: LPARAM) -> Result<BOOL> {
        guard("OnTestKeyUp", || {
            self.tap_up(pic.as_ref(), w.0);
            Ok(false.into())
        })
    }

    fn OnKeyUp(&self, pic: Ref<ITfContext>, w: WPARAM, _l: LPARAM) -> Result<BOOL> {
        guard("OnKeyUp", || {
            self.tap_up(pic.as_ref(), w.0);
            Ok(false.into())
        })
    }

    fn OnPreservedKey(&self, _pic: Ref<ITfContext>, _guid: *const GUID) -> Result<BOOL> {
        Ok(false.into())
    }
}

impl ITfCompartmentEventSink_Impl for TextService_Impl {
    fn OnChange(&self, guid: *const GUID) -> Result<()> {
        guard("OnChange", || {
            if !guid.is_null() && unsafe { *guid } == SETTINGS_COMPARTMENT {
                self.reload_settings();
                return Ok(());
            }
            let Some(vietnamese) = self.shared_mode() else { return Ok(()) };
            let mut inner = self.inner.borrow_mut();
            if inner.english == !vietnamese {
                return Ok(());
            }
            inner.english = !vietnamese;
            drop(inner);
            self.end_any_composition(None);
            forget_for_mode(&mut self.inner.borrow_mut());
            self.show_mode();
            // The app that switched may not be able to save it.
            config::save_vietnamese(vietnamese);
            config::log(&format!("mode: {} (switched in another window)", mode_name(vietnamese)));
            Ok(())
        })
    }
}

/// Vietnamese (1) or English (0), shared by every process through a global
/// compartment: a switch in one app reaches all of them, elevated and
/// sandboxed ones included (measured 2026-12-07).
const MODE_COMPARTMENT: GUID = GUID::from_u128(0x5e0f1c2a_8b7d_4e63_a1f4_3c9d2b6e7a10);

/// The settings window bumps this global compartment after it saves a
/// setting; every process reads its settings again (measured 2026-12-09,
/// Start search included once it may read the key).
const SETTINGS_COMPARTMENT: GUID = GUID::from_u128(0xe4c81f5d_fcd7_439d_b220_ae29997eae1e);

/// What a switch makes stale: words and keys kept for the caret's place.
/// In English keys pass without the checks that would clear them when the
/// caret moves, so after a switch the caret may be anywhere.
fn forget_for_mode(inner: &mut Inner) {
    // Keys typed in the other mode were not seen: the caret may be anywhere.
    inner.word.moved();
    inner.tail.reset();
    inner.recall = None;
    inner.replay = None;
    inner.seed_next = None;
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

fn mode_name(vietnamese: bool) -> &'static str {
    if vietnamese { "Vietnamese" } else { "English" }
}

fn tap_key(vk: usize) -> TapKey {
    match vk {
        v if v == VK_CONTROL.0 as usize => TapKey::Ctrl,
        v if v == VK_SHIFT.0 as usize => TapKey::Shift,
        _ => TapKey::Other,
    }
}

fn now_ms() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
}

impl TextService_Impl {
    /// Subscribes to the settings window's bump.
    fn watch_settings(&self, tm: &ITfThreadMgr) {
        let got = (|| -> Result<(ITfCompartment, u32)> {
            let comp = unsafe { tm.GetGlobalCompartment()?.GetCompartment(&SETTINGS_COMPARTMENT)? };
            let sink: ITfCompartmentEventSink = self.to_interface();
            let unknown: IUnknown = sink.cast()?;
            let cookie = unsafe { comp.cast::<ITfSource>()?.AdviseSink(&ITfCompartmentEventSink::IID, &unknown)? };
            Ok((comp, cookie))
        })();
        match got {
            Ok(w) => self.inner.borrow_mut().settings_watch = Some(w),
            Err(e) => config::log(&format!("settings: compartment unavailable: {e:?}")),
        }
    }

    fn unwatch_settings(&self) {
        let watch = self.inner.borrow_mut().settings_watch.take();
        if let Some((comp, cookie)) = watch
            && let Ok(source) = comp.cast::<ITfSource>()
        {
            let _ = unsafe { source.UnadviseSink(cookie) };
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
        let typing = config::typing_settings();
        // A save that leaves typing as it was (the taskbar icon, the lock
        // key) keeps the word being typed. Compared with this thread's word:
        // another thread of the process may have taken up the settings.
        // The engine keeps a sentence's fixing level to its end: a new level
        // ends the word as new typing settings do.
        let guess = config::guess_options();
        let changed = {
            let inner = self.inner.borrow();
            inner.word.built_for_other(&typing) || inner.guess.fixing != guess.fixing
        };
        wingosen_typing::set_settings(typing);
        if changed {
            // The word is forgotten below: a composition left open would be
            // rewritten from nothing by the next key.
            self.end_any_composition(None);
            let mut inner = self.inner.borrow_mut();
            // Keys kept to replay a word were typed for the old settings.
            forget_for_mode(&mut inner);
            inner.word.reload();
        }
        // Macros reach the word being typed without ending it.
        config::load_macros();
        let mut inner = self.inner.borrow_mut();
        inner.lock_key = config::lock_word_key();
        inner.guess = guess;
        preload_store_if_used(inner.guess);
        let button = inner.button.clone();
        drop(inner);
        // Quên hết rings this too, once the files are forgotten.
        reload_learned();
        // The taskbar keeps the icon it last asked for.
        if let Some(button) = button {
            button.redraw_icon();
        }
        config::log("settings: read again");
    }

    /// Subscribes to the shared mode; the first process after sign-in sets
    /// it from the saved value.
    fn watch_mode(&self, tm: &ITfThreadMgr) {
        let got = (|| -> Result<(ITfCompartment, u32)> {
            let comp = unsafe { tm.GetGlobalCompartment()?.GetCompartment(&MODE_COMPARTMENT)? };
            let sink: ITfCompartmentEventSink = self.to_interface();
            let unknown: IUnknown = sink.cast()?;
            let cookie = unsafe { comp.cast::<ITfSource>()?.AdviseSink(&ITfCompartmentEventSink::IID, &unknown)? };
            Ok((comp, cookie))
        })();
        match got {
            Ok(shared) => self.inner.borrow_mut().shared = Some(shared),
            Err(e) => {
                config::log(&format!("mode: shared compartment unavailable: {e:?}"));
                return;
            }
        }
        let vietnamese = match self.shared_mode() {
            Some(v) => {
                // Start search may have switched with no app able to save it.
                config::save_vietnamese(v);
                v
            }
            None => {
                let v = config::saved_vietnamese();
                // Set first: our own sink hears this change too.
                self.inner.borrow_mut().english = !v;
                self.set_shared_mode(v);
                v
            }
        };
        self.inner.borrow_mut().english = !vietnamese;
        config::log(&format!("mode: {}", mode_name(vietnamese)));
    }

    /// Puts the V/E button in the taskbar's input indicator.
    fn add_button(&self, tm: &ITfThreadMgr) {
        let english = self.inner.borrow().english;
        let this = self.to_object();
        let tm2 = tm.clone();
        let button = windows_core::ComObject::new(ModeButton::new(
            english,
            Box::new(move |english| {
                if this.inner.borrow().english != english {
                    this.switch_mode(None, "taskbar");
                }
            }),
            Box::new(move || focused_window(&tm2)),
        ));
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

    fn remove_button(&self) {
        let Some(button) = self.inner.borrow_mut().button.take() else { return };
        button.detach();
        let tm = self.inner.borrow().thread_mgr.clone();
        let item: ITfLangBarItemButton = button.to_interface();
        let removed = tm
            .ok_or_else(|| windows_core::Error::from(windows::Win32::Foundation::E_UNEXPECTED))
            .and_then(|tm| tm.cast::<ITfLangBarItemMgr>())
            .and_then(|mgr| unsafe { mgr.RemoveItem(&item) });
        if let Err(e) = removed {
            config::log(&format!("mode button not removed: {e:?}"));
        }
    }

    fn show_mode(&self) {
        let (button, english) = {
            let inner = self.inner.borrow();
            (inner.button.clone(), inner.english)
        };
        if let Some(button) = button {
            button.set_english(english);
        }
    }

    fn shared_mode(&self) -> Option<bool> {
        let inner = self.inner.borrow();
        let comp = &inner.shared.as_ref()?.0;
        let value = unsafe { comp.GetValue().ok()? };
        let v = unsafe { &value.Anonymous.Anonymous };
        (v.vt == VT_I4).then(|| unsafe { v.Anonymous.lVal } != 0)
    }

    fn set_shared_mode(&self, vietnamese: bool) -> bool {
        let (comp, tid) = {
            let inner = self.inner.borrow();
            (inner.shared.as_ref().map(|m| m.0.clone()), inner.tid)
        };
        let Some(comp) = comp else { return false };
        let value = windows::Win32::System::Variant::VARIANT::from(i32::from(vietnamese));
        match unsafe { comp.SetValue(tid, &value) } {
            Ok(()) => true,
            Err(e) => {
                config::log(&format!("mode: not shared: {e:?}"));
                false
            }
        }
    }

    fn tap_down(&self, vk: usize) {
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
        // Alt or Win held from before: Ctrl+Shift+Alt is a shortcut too, and
        // Windows may not pass Alt or Win to this sink.
        if starts && other_modifier_down() {
            inner.tap.down(TapKey::Other, now_ms());
        }
    }

    fn tap_up(&self, ctx: Option<&ITfContext>, vk: usize) {
        let (tap, lock_key) = {
            let mut inner = self.inner.borrow_mut();
            let tap = inner.tap.up(tap_key(vk), now_ms());
            // u32::MAX: clicks could not be watched; take the tap anyway.
            let clean = !other_modifier_down()
                && (inner.tap_clicks == u32::MAX || inner.tap_clicks == clickwatch::count());
            (if clean { tap } else { Tap::None }, inner.lock_key)
        };
        match tap {
            Tap::CtrlShift => self.switch_mode(ctx, "Ctrl+Shift"),
            // The lock rewrites the word: never in a field that turned the
            // keyboard off. Ctrl+Shift still switches the mode there.
            Tap::Single(key) if Some(key) == lock_key && !ctx.is_some_and(keyboard_disabled) => self.lock_word(ctx),
            _ => {}
        }
    }

    /// The lock key was tapped: the word stays as shown (no English word
    /// back, no keys dropped at its end) and the next key starts a new word,
    /// as on Linux. A tap between words changes nothing.
    fn lock_word(&self, ctx: Option<&ITfContext>) {
        let (had_comp, seeded, watched) = {
            let mut inner = self.inner.borrow_mut();
            let had_comp = std::mem::take(&mut inner.lock_had_comp);
            if inner.english {
                return;
            }
            // A click before the tap moved the caret then, not after the lock.
            let watched = check_clicks(&mut inner);
            clickwatch::take();
            // A word just rewritten outside its composition, for the next
            // letter to compose over (`seed_next`), or one Excel moved into a
            // new context, for the next letter to carry on (`carry`).
            let carried = inner.carry.take().is_some() | inner.adopt.take().is_some();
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
        let ignore_after = self.inner.borrow().ignore_after_caret;
        if !ignore_after && edit::char_after(&sel, ec)?.is_some_and(wingosen_typing::joins_word) {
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
        if self.console_on() {
            let mut inner = self.inner.borrow_mut();
            let inner = &mut *inner;
            inner.word.sync(inner.tail.word());
            return true;
        }
        if self.inner.borrow().as_keys {
            if let Some(w) = self.own_word(ctx) {
                self.inner.borrow_mut().word.sync(&w);
            }
            return true;
        }
        if self.wants_window(ctx)
            && let Some(hwnd) = imm::focus()
            && let Some(feed) = imm::document_feed(hwnd)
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
        self.sync_now(ctx)
    }

    /// Commits an open composition as it stands. When the app is busy the
    /// edit is queued; when it cannot run at all the composition is let go,
    /// so the next word never builds on it.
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
            inner.comp_keys = None;
            inner.prefix.clear();
        }
    }

    fn switch_mode(&self, ctx: Option<&ITfContext>, how: &str) {
        let vietnamese = self.inner.borrow().english;
        // The word typed so far stays as it is.
        self.end_any_composition(ctx);
        self.inner.borrow_mut().english = !vietnamese;
        forget_for_mode(&mut self.inner.borrow_mut());
        self.show_mode();
        self.set_shared_mode(vietnamese);
        config::save_vietnamese(vietnamese);
        config::log(&format!("mode: {} ({how})", mode_name(vietnamese)));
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
            self.focus_changed(focus.as_ref());
            Ok(())
        })
    }

    fn OnPushContext(&self, _pic: Ref<ITfContext>) -> Result<()> {
        Ok(())
    }

    fn OnPopContext(&self, _pic: Ref<ITfContext>) -> Result<()> {
        Ok(())
    }
}

impl ITfTextEditSink_Impl for TextService_Impl {
    fn OnEndEdit(&self, pic: Ref<ITfContext>, ec: u32, _record: Ref<ITfEditRecord>) -> Result<()> {
        guard("OnEndEdit", || {
            let Some(ctx) = pic.as_ref() else { return Ok(()) };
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
            if read_nothing && composes && is_transitory(ctx) && inner.word.guesses() {
                config::detail("end edit: field shows no text, sentence kept");
                return Ok(());
            }
            // Keys sent as keys report each step of the rewrite; the word
            // is kept from the keys instead (`own_word`), with their history.
            if !inner.as_keys {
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
            inner.composition = None;
            inner.comp_keys = None;
            inner.prefix.clear();
            inner.word.reset();
            Ok(())
        })
    }
}
