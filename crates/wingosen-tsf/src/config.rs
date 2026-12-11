//! Per-user settings under HKCU\Software\NgoSen, read when the service
//! activates and again when the settings window saves.

use std::io::Write;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use windows::Win32::System::Diagnostics::Debug::OutputDebugStringW;
use windows::Win32::Foundation::WIN32_ERROR;
use windows::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RRF_RT_REG_MULTI_SZ, RRF_RT_REG_SZ, RegGetValueW,
};
use windows_core::{HSTRING, w};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditMode {
    /// Edit in place; fall back to a composition in contexts that refuse it.
    Auto,
    /// Always edit in place.
    InPlace,
    /// Always use a composition with no display attribute.
    Composition,
}

/// How a word is rewritten in apps that only speak IMM32 (TSF gives them a
/// transitory context, which does not hold the document). Experimental: the
/// variants exist to be measured against each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transitory {
    /// Treat the context like any other.
    Off,
    /// Ask the app to select the old letters, then commit the new ones.
    Reconvert,
    /// Send Backspace to the window directly, then commit the new letters.
    Message,
    /// Send Backspace and the new letters to the window directly.
    MessageChars,
    /// Queue fake keys with SendInput.
    SendInput,
}

fn string_value(name: &windows_core::PCWSTR) -> Option<String> {
    // Room for lists of executable names; a value that does not fit fails
    // the whole read (ERROR_MORE_DATA).
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\NgoSen"),
            *name,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if rc.is_err() {
        return None;
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..len]).to_ascii_lowercase())
}

/// Apps that get a composition from the first letter, besides Chromium
/// windows (see `TextService::compose_in_chromium`): Word and PowerPoint
/// undo a composed word in one step, as with Microsoft's Telex, and redraw
/// it once per key instead of several times.
const COMPOSITION_PROCS: &str = "winword.exe powerpnt.exe";

pub fn edit_mode() -> EditMode {
    match string_value(&w!("Mode")).as_deref() {
        Some("inplace") => EditMode::InPlace,
        Some("composition") => EditMode::Composition,
        _ if listed(&w!("CompositionProcs"), COMPOSITION_PROCS) => EditMode::Composition,
        _ => EditMode::Auto,
    }
}

/// Whether this process's executable is in the space-separated list stored
/// under `name`, or in `default` when the value is absent.
fn listed(name: &windows_core::PCWSTR, default: &str) -> bool {
    let list = string_value(name).unwrap_or_else(|| default.to_owned());
    let Some(exe) = std::env::current_exe().ok().and_then(|p| p.file_name()?.to_str().map(str::to_ascii_lowercase))
    else {
        return false;
    };
    list.split_whitespace().any(|n| n.eq_ignore_ascii_case(&exe))
}

pub fn transitory() -> Transitory {
    match string_value(&w!("Transitory")).as_deref() {
        Some("reconvert") => Transitory::Reconvert,
        Some("message") => Transitory::Message,
        Some("messagechars") => Transitory::MessageChars,
        Some("sendinput") => Transitory::SendInput,
        _ => Transitory::Off,
    }
}

/// Which transitory contexts take the window path (experimental).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Any transitory context whose window answers a document feed.
    Transitory,
    /// Only contexts Windows builds for IMM32 apps (CUAS).
    Emulated,
}

pub fn route() -> Route {
    match string_value(&w!("Route")).as_deref() {
        Some("emulated") => Route::Emulated,
        _ => Route::Transitory,
    }
}

/// Apps listed in IgnoreAfterCaretProcs (default code.exe marktext.exe) let
/// the in-place path rewrite a word with a letter after the caret: they keep
/// stale text there. Elsewhere such a letter means the caret is inside a
/// word, and the key goes to the app; rewriting the part before the caret
/// turned "té|t" + s into "test" in Notepad.
const IGNORE_AFTER_CARET_PROCS: &str = "code.exe marktext.exe";

pub fn ignore_after_caret() -> bool {
    listed(&w!("IgnoreAfterCaretProcs"), IGNORE_AFTER_CARET_PROCS)
}

/// Whether consoles type directly, rewriting words with DEL characters
/// (experimental). Without it a console types raw letters.
pub fn console_del() -> bool {
    string_value(&w!("Console")).as_deref() == Some("del")
}

/// Apps listed in AsKeysProcs (default zalo.exe) get changed letters as
/// Backspace and WM_CHAR sent to their window, from a word kept from the
/// keys, instead of an in-place edit. Zalo reports its text late and now
/// and then drops an in-place edit made right after another one ("khôoog").
/// Discord does better with a composition: it redraws on every deletion.
const AS_KEYS_PROCS: &str = "zalo.exe";

pub fn listed_as_keys() -> bool {
    listed(&w!("AsKeysProcs"), AS_KEYS_PROCS)
}

/// Apps listed in TypesAllProcs (default systemsettings.exe) get every
/// letter typed in place by the input method, not only the ones that change
/// a word. Settings' search box takes a passed letter late, so the next
/// letter read the word without it ("cascb ạn" at 30 ms a key). Firefox is
/// not one: it refuses an edit made right after another one.
const TYPES_ALL_PROCS: &str = "systemsettings.exe";

pub fn listed_types_all() -> bool {
    listed(&w!("TypesAllProcs"), TYPES_ALL_PROCS)
}

/// Apps listed in ComposeOverWordProcs (default notion.exe discord.exe) put
/// a word read before the caret into the composition, so a tone added after
/// coming back to it rewrites the word in one edit. Elsewhere the word is
/// rewritten with Backspace and WM_CHAR. Tone after coming back over a
/// space, keys / one edit: Notion 169 ms with a flicker / 121 ms without
/// one, Discord 72 / 58 ms, but Slack 48 / 67 ms. Teams types in
/// msedgewebview2.exe, shared with other apps, so it is not listed.
const COMPOSE_OVER_WORD_PROCS: &str = "notion.exe discord.exe";

pub fn compose_over_word() -> bool {
    listed(&w!("ComposeOverWordProcs"), COMPOSE_OVER_WORD_PROCS)
}

/// Whether a chosen composition is drawn without an underline. Set
/// PlainComposition to 0 to see the app's underline.
pub fn plain_composition() -> bool {
    dword_value(&w!("PlainComposition")) != Some(0)
}

/// Whether this process is listed in ConsoleProcs (experimental): a
/// space-separated list of executable names to treat as consoles, for
/// terminals such as Alacritty that drop committed text but do not say so.
pub fn listed_console() -> bool {
    listed(&w!("ConsoleProcs"), "")
}

/// InputMethod is one of the names Ngo Sen lists on Linux ("Telex", "VNI",
/// "VIQR"...), Telex when unset. ModernStyle keeps the Linux option's name and
/// default: 1 types "hoà", "thuý"; 0 types "hòa", "thúy".
pub fn typing_settings() -> wingosen_typing::TypingSettings {
    let mut settings = wingosen_typing::TypingSettings::default();
    // string_value lowercases; the core wants the name as it lists it.
    if let Some(name) = string_value(&w!("InputMethod")) {
        match wingosen_typing::INPUT_METHODS.iter().find(|m| m.eq_ignore_ascii_case(&name)) {
            // The French preset composes with é, è, ç, à, which the US layout
            // the profile keeps (for the number row) never types.
            Some(m) if m.starts_with("VNI B") => log("InputMethod needs a French layout, typing Telex"),
            Some(m) => settings.input_method = (*m).to_string(),
            None => log("InputMethod not known, typing Telex"),
        }
    }
    settings.modern_tone_place = dword_value(&w!("ModernStyle")) != Some(0);
    settings
}

/// The key whose tap alone keeps the word as shown: LockWordKey=ctrl (the
/// default, as on Linux), shift or off. Alt is not offered: Windows does not
/// pass it to the input method's key sink.
pub fn lock_word_key() -> Option<wingosen_typing::TapKey> {
    wingosen_typing::lock_word_key(string_value(&w!("LockWordKey")).as_deref()).unwrap_or_else(|| {
        log("LockWordKey not known, using Ctrl");
        Some(wingosen_typing::TapKey::Ctrl)
    })
}

/// Whether Đoán dấu learns in this process, and after how many put-backs a
/// word stays as typed: LearnDiacritics (off only at 0) and KeepAfter (1-3,
/// default 2). Code editors and app containers never learn: identifiers and
/// commands are not Vietnamese, and a sandboxed app cannot write the shared
/// file. Learning also needs Đoán dấu to run.
/// `langbar::elevated`, read once: such a process writes no learned file.
pub fn elevated() -> bool {
    static ELEVATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ELEVATED.get_or_init(|| {
        let elevated = crate::langbar::elevated();
        if elevated {
            // Saves and reads that would take the files' lock are skipped.
            wingosen_typing::leave_files_alone();
        }
        elevated
    })
}

/// Whether this process is a code editor whose integrated terminal must be
/// told apart from its other fields (`wingosen_typing::is_code_editor`).
pub fn code_editor() -> bool {
    static CODE_EDITOR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CODE_EDITOR.get_or_init(|| std::env::current_exe().is_ok_and(|e| wingosen_typing::is_code_editor(&e, on_local_disk(&e))))
}

/// Whether `path` is on a local fixed disk, reached through no link. Every
/// app asks at activation, on its input thread: a folder on a share that is
/// slow or gone would hold it up, so apps there are known by name only.
fn on_local_disk(path: &std::path::Path) -> bool {
    // DRIVE_FIXED, from WindowsProgramming, a feature not otherwise needed.
    const DRIVE_FIXED: u32 = 3;
    let mut folders: Vec<_> = path.ancestors().skip(1).collect();
    let Some(root) = folders.pop() else { return false };
    if unsafe { windows::Win32::Storage::FileSystem::GetDriveTypeW(&HSTRING::from(root.as_os_str())) } != DRIVE_FIXED {
        return false;
    }
    // From the root down, so no folder is looked at through a link above it.
    folders.iter().rev().all(|f| std::fs::symlink_metadata(f).is_ok_and(|m| !m.file_type().is_symlink()))
}

pub fn learning(guess: wingosen_typing::GuessOptions) -> (bool, u8) {
    static APP_LEARNS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let app = *APP_LEARNS.get_or_init(|| {
        // An app not known for sure (its path unread) learns nothing.
        std::env::current_exe().is_ok() && !crate::langbar::sandboxed() && !elevated()
    });
    let learn = wingosen_typing::learn_on(dword_value(&w!("LearnDiacritics")));
    (learn && app && guess.any() && editor_sees_terminal(), wingosen_typing::keep_after(dword_value(&w!("KeepAfter"))))
}

/// Whether a code editor's terminal is told apart from its other fields,
/// so the editor may learn: a field that may be the terminal gets no store
/// (`web_terminal_here`). Not with a screen reader, as the editor then turns
/// on xterm.js's screen reader mode, which lets every key into the
/// terminal's hidden field; nor in place, where keys are not watched.
/// Read again at each focus in a code editor: a screen reader may start
/// while it runs.
fn editor_sees_terminal() -> bool {
    !code_editor() || edit_mode() != EditMode::InPlace && !screen_reader()
}

fn screen_reader() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETSCREENREADER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut on = windows_core::BOOL(0);
    // Unread counts as running: learning is the safe side to lose.
    unsafe { SystemParametersInfoW(SPI_GETSCREENREADER, 0, Some((&mut on as *mut windows_core::BOOL).cast()), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)) }
        .map_or(true, |()| on.as_bool())
}

/// Largest macro table read, in UTF-16 units: the most lines the table may
/// hold at their longest, with room to spare.
const MAX_TABLE_UNITS: usize = 4 * 1024 * 1024;

/// Held from reading the settings to handing them on: of two threads that
/// read them, the one that read last publishes last.
static MACROS_LOADING: Mutex<()> = Mutex::new(());

/// Gives the typing core the user's macros and the chat abbreviations: the
/// Macros, CapitalizeMacros and ChatShorthand switches, and the table in the
/// subkey Macros (value Table, lines of "abbreviation<TAB>text"). The subkey
/// is not readable from app containers (Start search), where macros then stay
/// off. Read on each activation and each save: a save while no service in the
/// process was active reaches it at the next activation. Unchanged, it costs
/// a few registry reads.
pub fn load_macros() {
    let _loading = MACROS_LOADING.lock().unwrap_or_else(PoisonError::into_inner);
    let on = wingosen_typing::macros_on(dword_value(&w!("Macros")));
    let capitalize = wingosen_typing::capitalize_macros(dword_value(&w!("CapitalizeMacros")));
    let lines = if on { macro_lines() } else { Vec::new() };
    log(&format!("macros: {}, {} lines", if on { "on" } else { "off" }, lines.len()));
    wingosen_typing::set_macros(on, capitalize, lines);
    let chat = wingosen_typing::chat_shorthand_on(dword_value(&w!("ChatShorthand")));
    let file = if chat { kept_shorthand_file() } else { None };
    log(&format!("chat shorthand: {}, counts {}", if chat { "on" } else { "off" }, if file.is_some() { "in file" } else { "in memory" }));
    // Counting kept abbreviations writes only keys the built-in table has, so
    // code editors count too; the learning switch stops it everywhere.
    let learn = wingosen_typing::learn_on(dword_value(&w!("LearnDiacritics"))) && !elevated();
    wingosen_typing::set_chat_shorthand(chat, learn, file.as_deref());
}

/// The table's lines; none when the subkey is missing, unreadable or too
/// large. The text is never logged.
fn macro_lines() -> Vec<String> {
    let read = |buf: Option<&mut [u16]>, size: &mut u32| unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\NgoSen\\Macros"),
            w!("Table"),
            RRF_RT_REG_MULTI_SZ,
            None,
            buf.map(|b| b.as_mut_ptr().cast()),
            Some(size),
        )
    };
    let mut size = 0u32;
    if read(None, &mut size).is_err() {
        return Vec::new();
    }
    let units = size as usize / 2;
    if units > MAX_TABLE_UNITS {
        log("macros: the table is too large, left out");
        return Vec::new();
    }
    // The value may grow between the two reads: room for some more.
    let mut buf = vec![0u16; units + 1024];
    let mut size = (buf.len() * 2) as u32;
    if read(Some(&mut buf), &mut size).is_err() {
        return Vec::new();
    }
    buf.truncate(size as usize / 2);
    wingosen_typing::split_multi_sz(&buf)
}

/// What Đoán dấu does: GuessDiacritics adds marks to words typed without
/// them (off when unset), FixTypos fixes mistyped words (on when unset) at
/// GuessFixStrength. The names and defaults are the Linux addon's. The
/// earlier GuessMarks is not read: no settings window offered it, so only
/// test machines set it by hand.
pub fn guess_options() -> wingosen_typing::GuessOptions {
    let level = wingosen_typing::fix_strength(string_value(&w!("GuessFixStrength")).as_deref()).unwrap_or_else(|| {
        log("GuessFixStrength not known, using cautious");
        wingosen_typing::Fixing::Cautious
    });
    wingosen_typing::guess_options(dword_value(&w!("GuessDiacritics")), dword_value(&w!("FixTypos")), level)
}

/// TrayIcon=letters shows plain V / E in the taskbar instead of the colour
/// logos.
pub fn tray_letters() -> bool {
    wingosen_typing::tray_letters(string_value(&w!("TrayIcon")).as_deref())
}

/// Where the mode is remembered across sign-ins: a file, not the registry.
/// A packaged app (Windows 11 Notepad) writes HKCU into a private copy only
/// it reads, but changes to a file that already exists in AppData reach the
/// real file. The installer creates it; a packaged app never creates it, as
/// a new file would also be private.
fn mode_file() -> Option<std::path::PathBuf> {
    data_dir().map(|d| d.join("mode"))
}

/// Where Đoán dấu keeps what it learned, as Linux names it. Packaged apps
/// write it too: new files in a folder that exists outside the package reach
/// the real folder, measured on Windows 11 with and without file virtualization.
pub fn learned_diacritics_file() -> Option<std::path::PathBuf> {
    data_dir().map(|d| d.join("learned-diacritics"))
}

/// %LOCALAPPDATA%\NgoSen, which the installer creates.
fn data_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(|d| std::path::Path::new(&d).join("NgoSen"))
}

/// Where the chat abbreviations the user keeps as typed are counted, the
/// same file for every app and the settings window. The core writes it in
/// place, which reaches the real file from a packaged app; a file a packaged
/// app created would be its own copy, so there it counts in memory until the
/// installer has made the file. Those counts never join the shared file:
/// they could bring back an abbreviation set to expand again meanwhile.
fn kept_shorthand_file() -> Option<std::path::PathBuf> {
    let file = data_dir()?.join("kept-chat-shorthand");
    (!packaged() || file.exists()).then_some(file)
}

/// Forgets what every app learned, for the settings window (`forget_all`).
pub fn forget_learned() -> Result<(), String> {
    let dir = data_dir().ok_or("no LOCALAPPDATA")?;
    wingosen_typing::forget_all(&dir.join("learned-diacritics"), &dir.join("kept-chat-shorthand"))
}

/// Whether typing starts in Vietnamese after sign-in. No file (a new
/// install) means Vietnamese.
pub fn saved_vietnamese() -> bool {
    let text = mode_file().and_then(|f| std::fs::read_to_string(f).ok());
    text.as_deref().map(str::trim) != Some("english")
}

/// Remembers the mode for the next sign-in. Sandboxed apps (Start search)
/// cannot write; every app that hears of a switch also saves it.
pub fn save_vietnamese(on: bool) {
    if saved_vietnamese() == on {
        return;
    }
    let Some(file) = mode_file() else { return };
    if !packaged()
        && let Some(dir) = file.parent()
    {
        let _ = std::fs::create_dir_all(dir);
    }
    let text = if on { "vietnamese" } else { "english" };
    let opened = std::fs::OpenOptions::new().write(true).truncate(true).create(!packaged()).open(&file);
    let written = opened.and_then(|mut f| f.write_all(text.as_bytes()));
    if let Err(e) = written {
        log(&format!("mode: not saved ({e})"));
    }
}

fn dword_value(name: &windows_core::PCWSTR) -> Option<u32> {
    let mut value = 0u32;
    let mut size = 4u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\NgoSen"),
            *name,
            RRF_RT_REG_DWORD,
            None,
            Some((&mut value as *mut u32).cast()),
            Some(&mut size),
        )
    };
    rc.is_ok().then_some(value)
}

/// The Log setting; UNREAD until first used. Read again with the other
/// settings, so the window's switch reaches apps already open.
static LOG_LEVEL: AtomicU32 = AtomicU32::new(UNREAD);
const UNREAD: u32 = u32::MAX;
static LOG_LOADING: Mutex<()> = Mutex::new(());

fn log_level() -> u32 {
    match LOG_LEVEL.load(Ordering::Relaxed) {
        UNREAD => reload_log_level(),
        level => level,
    }
}

/// 0 off, 1 events, 2 each key decision too. Any other value is off, as
/// the settings window reads it (keys.tsv), so its switch tells the truth.
pub fn reload_log_level() -> u32 {
    // Of two threads that read the setting, the one that read last publishes last.
    let _loading = LOG_LOADING.lock().unwrap_or_else(PoisonError::into_inner);
    let level = match dword_value(&w!("Log")) {
        Some(level @ 0..=2) => level,
        _ => 0,
    };
    LOG_LEVEL.store(level, Ordering::Relaxed);
    level
}

pub fn detail_on() -> bool {
    log_level() >= 2
}

/// Like `log`, but only when Log >= 2: one line per key decision. Never
/// includes the typed text.
pub fn detail(msg: &str) {
    if detail_on() {
        write_line(msg);
    }
}

/// Writes to the debugger and, when HKCU\Software\NgoSen\Log >= 1, to
/// %LOCALAPPDATA%\NgoSen\ime.log (tsf.log until the first test builds,
/// which wrote words into it; the installer deletes that one). Sandboxed apps cannot write there; the
/// failure is ignored.
pub fn log(msg: &str) {
    if log_level() >= 1 {
        write_line(msg);
    }
}

fn write_line(msg: &str) {
    let pid = std::process::id();
    let exe = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    let line = format!("[{exe}:{pid}] {msg}\n");
    unsafe { OutputDebugStringW(&HSTRING::from(line.as_str())) };
    if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
        let dir = std::path::Path::new(&dir).join("NgoSen");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(mut f) =
            std::fs::OpenOptions::new().create(true).append(true).open(dir.join("ime.log"))
        {
            let _ = f.write_all(line.as_bytes());
        }
    }
}

/// Whether this process runs from an MSIX package, whose new files in
/// AppData and writes to HKCU are kept apart from everyone else's.
fn packaged() -> bool {
    thread_local! {
        static PACKAGED: bool = {
            let mut len = 0u32;
            // APPMODEL_ERROR_NO_PACKAGE (15700) when the process has no package.
            let rc = unsafe { GetCurrentPackageFullName(&mut len, None) };
            rc != WIN32_ERROR(15700)
        };
    }
    PACKAGED.with(|p| *p)
}
