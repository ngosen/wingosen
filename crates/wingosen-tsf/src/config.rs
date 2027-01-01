//! Per-user settings under HKCU\Software\NgoSen, read when the service
//! activates and again when the settings window saves.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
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
/// transitory context, which does not hold the document). The value
/// Transitory picks another variant, to measure them against each other;
/// unset, it is MessageChars, the one measured best.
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
    string_at(w!("Software\\NgoSen"), *name)
}

fn string_at(key: windows_core::PCWSTR, name: windows_core::PCWSTR) -> Option<String> {
    // Room for lists of executable names; a value that does not fit fails
    // the whole read (ERROR_MORE_DATA).
    let mut buf = [0u16; 1024];
    let mut size = std::mem::size_of_val(&buf) as u32;
    let rc = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            name,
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
    list_has_this_app(string_value(name).as_deref().unwrap_or(default))
}

fn list_has_this_app(list: &str) -> bool {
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
        Some("off") => Transitory::Off,
        _ => Transitory::MessageChars,
    }
}

/// Which transitory contexts take the window path. Unset, only those
/// Windows builds for IMM32 apps; Route=transitory, any of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Route {
    /// Any transitory context whose window answers a document feed.
    Transitory,
    /// Only contexts Windows builds for IMM32 apps (CUAS).
    Emulated,
}

pub fn route() -> Route {
    match string_value(&w!("Route")).as_deref() {
        Some("transitory") => Route::Transitory,
        _ => Route::Emulated,
    }
}

/// Apps listed in IgnoreAfterCaretProcs (default code.exe marktext.exe) let
/// the in-place path rewrite a word with a letter after the caret: they keep
/// stale text there. Elsewhere such a letter means the caret is inside a
/// word, and the key goes to the app; rewriting the part before the caret
/// turned "té|t" + s into "test" in Notepad.
const IGNORE_AFTER_CARET_PROCS: &str = "code.exe marktext.exe";

/// Apps listed in SuggestAfterCaretProcs (default searchapp.exe, Windows
/// 10's Start search) show the rest of a suggestion as text after the caret,
/// not selected: a letter there means the caret is inside a word only after
/// a key or a click moved it (`AfterCaret`).
const SUGGEST_AFTER_CARET_PROCS: &str = "searchapp.exe";

pub fn suggests_after_caret() -> bool {
    listed(&w!("SuggestAfterCaretProcs"), SUGGEST_AFTER_CARET_PROCS)
}

/// Apps listed in ConvertInPlaceProcs (default winword.exe) get the
/// conversion key's letters replaced where they stand, so each keeps its
/// style, and undone in one step. Elsewhere the key goes through the
/// clipboard: Notepad undid an edit in place in two steps, and plain text
/// has no style to keep.
const CONVERT_IN_PLACE_PROCS: &str = "winword.exe";

pub fn convert_in_place() -> bool {
    listed(&w!("ConvertInPlaceProcs"), CONVERT_IN_PLACE_PROCS)
}

/// Apps listed in RewriteCommittedProcs (default winword.exe powerpnt.exe)
/// keep a direct edit to text already committed, with each letter's style:
/// a word end is taken back and a key moved across a Space that way.
/// Unset, a ConvertInPlaceProcs that is set still decides, as it did alone.
const REWRITE_COMMITTED_PROCS: &str = "winword.exe powerpnt.exe";

pub fn rewrites_committed() -> bool {
    let set = string_value(&w!("RewriteCommittedProcs")).or_else(|| string_value(&w!("ConvertInPlaceProcs")));
    list_has_this_app(set.as_deref().unwrap_or(REWRITE_COMMITTED_PROCS))
}

/// Apps listed in RepostKeyProcs (default winword.exe) lose some keys that
/// end a composition when they are claimed and handed back: the first arrow
/// after a word did not move the caret.
const REPOST_KEY_PROCS: &str = "winword.exe";

pub fn drops_returned_key() -> bool {
    listed(&w!("RepostKeyProcs"), REPOST_KEY_PROCS)
}

pub fn ignore_after_caret() -> bool {
    listed(&w!("IgnoreAfterCaretProcs"), IGNORE_AFTER_CARET_PROCS)
}

/// Whether consoles type directly, rewriting words with DEL characters.
/// Console=off makes a console type raw letters.
pub fn console_del() -> bool {
    string_value(&w!("Console")).as_deref() != Some("off")
}

/// Apps listed in AsKeysProcs (default zalo.exe) get changed letters as
/// Backspace and WM_CHAR sent to their window, from a word kept from the
/// keys, instead of an in-place edit. Zalo reports its text late and now
/// and then drops an in-place edit made right after another one ("khôoog").
/// Discord does better with a composition: it redraws on every deletion.
const AS_KEYS_PROCS: &str = "zalo.exe";

/// Chromium browsers, whose address bar is a URL field of the browser's
/// own (`TextService::compose_in_chromium`); Cốc Cốc's is browser.exe.
/// Electron and WebView2 apps have none.
const BROWSER_PROCS: &str = "msedge.exe chrome.exe brave.exe vivaldi.exe opera.exe browser.exe \
     arc.exe avastbrowser.exe chromium.exe comet.exe epic.exe slimjet.exe thorium.exe whale.exe";

/// Whether this process is a Chromium browser (BrowserProcs overrides the
/// list). Read once: the process does not change.
pub fn browser_process() -> bool {
    static BROWSER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *BROWSER.get_or_init(|| listed(&w!("BrowserProcs"), BROWSER_PROCS))
}

/// Word, whatever the lists say: it may copy while its text is rewritten.
pub fn word_app() -> bool {
    runs_as("winword.exe")
}

/// Excel, whatever the lists say: its cell editor takes rewrites only through
/// the paths made for it.
pub fn excel() -> bool {
    runs_as("excel.exe")
}

fn runs_as(name: &str) -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name()?.to_str().map(str::to_ascii_lowercase))
        .is_some_and(|exe| exe == name)
}

pub fn listed_as_keys() -> bool {
    listed(&w!("AsKeysProcs"), AS_KEYS_PROCS)
}

/// Apps listed in TypesAllProcs (default systemsettings.exe searchapp.exe)
/// get every letter typed in place by the input method, not only the ones
/// that change a word. Settings' search box takes a passed letter late, so
/// the next letter read the word without it ("cascb ạn" at 30 ms a key).
/// Windows 10's Start search does the same while it opens ("dduowgnf").
/// Firefox is not one: it refuses an edit made right after another one.
const TYPES_ALL_PROCS: &str = "systemsettings.exe searchapp.exe";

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

/// Whether this process is listed in ConsoleProcs, see `wingosen_typing::console_procs`.
pub fn listed_console() -> bool {
    list_has_this_app(wingosen_typing::console_procs(string_value(&w!("ConsoleProcs")).as_deref()))
}

/// Apps listed in SentKeysProcs (default AutoCAD, UltraViewer, Telegram and Zed) do
/// not show their text, and take a composition badly or not at all: AutoCAD
/// crashed on one in its command line and shows none of its letters in MTEXT
/// (reported by VietTelex and Goxvi). The word is kept from the keys, as in a
/// console, and rewritten with Backspaces and characters queued with SendInput.
/// UltraViewer's remote window takes no composition either: Windows showed
/// one in a box of its own, and the text reached the other machine at Enter.
/// It passes queued keys on.
/// Telegram's search leaves a composition out of what it looks for, so nothing
/// was found until the word ended (#384).
/// Zed underlines a composition whatever its display attribute (#388), and in
/// one does not type over the quote or bracket it closed by itself.
const SENT_KEYS_PROCS: &str = "acad.exe acadlt.exe ultraviewer_desktop.exe telegram.exe zed.exe";

pub fn listed_sent_keys() -> bool {
    listed(&w!("SentKeysProcs"), SENT_KEYS_PROCS)
}

/// Telegram Desktop, whatever the lists say: it cuts a long typed text.
pub fn telegram() -> bool {
    runs_as("telegram.exe")
}

/// `sent_keys` apps that take a pasted macro: one of several lines is only
/// ever pasted.
pub fn pastes_macros() -> bool {
    telegram() || runs_as("zed.exe")
}

/// Photo and video editors whose shortcuts are plain letters: a letter that
/// Windows shows in a box of its own there was pressed as a shortcut.
/// GIMP's text tool and fields draw the composition themselves; Inkscape's
/// text tool leaves it to Windows, so Inkscape cannot be here.
const SHORTCUT_APPS: [&str; 7] = [
    "lightroom.exe",
    "photoshop.exe",
    "illustrator.exe",
    "indesign.exe",
    "adobe premiere pro.exe",
    "afterfx.exe",
    "resolve.exe",
];

const GIMP: [&str; 5] = ["gimp.exe", "gimp-2.10.exe", "gimp-3.exe", "gimp-3.0.exe", "gimp-3.2.exe"];

/// Whether this process is one of them. Asked at each key, read once.
pub fn shortcut_app() -> bool {
    static SHORTCUTS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *SHORTCUTS.get_or_init(|| gimp() || SHORTCUT_APPS.iter().any(|name| runs_as(name)))
}

/// Whether this process is GIMP, whose windows keep a caret of Windows' even
/// while its canvas has the keyboard.
pub fn gimp() -> bool {
    static IS_GIMP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IS_GIMP.get_or_init(|| GIMP.iter().any(|name| runs_as(name)))
}

/// The classic console window is conhost.exe itself, and the input method
/// runs in it; Windows Terminal and other terminals run it in their own
/// process.
pub fn console_erase() -> wingosen_typing::ConsoleErase {
    let classic = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name()?.to_str().map(|n| n.eq_ignore_ascii_case("conhost.exe")))
        .unwrap_or(false);
    if classic { wingosen_typing::ConsoleErase::Backspace } else { wingosen_typing::ConsoleErase::Del }
}

thread_local! {
    /// The last read: the ssh or WSL program found, or none.
    static CLASSIC_REMOTE: std::cell::Cell<Option<Option<u32>>> = const { std::cell::Cell::new(None) };
}

/// The classic console's erase character now: DEL while ssh or WSL runs in
/// it (`classic_console_erase`). A process snapshot takes ~8 ms (measured,
/// Windows 10 VM), so it is read once after `console_may_change`, not at
/// every rewrite; while ssh runs, only that it still runs is checked, as a
/// dropped connection gives cmd back without a key. 0x08 when it cannot be
/// read.
pub fn classic_console_erase_now() -> wingosen_typing::ConsoleErase {
    use wingosen_typing::ConsoleErase;
    let remote = match CLASSIC_REMOTE.get() {
        Some(Some(pid)) if still_running(pid) => Some(pid),
        Some(None) => None,
        _ => {
            let start = std::time::Instant::now();
            let read = read_classic_console_remote();
            // Time only: the process list is not logged.
            detail(&format!("console: remote {} read in {} us", read.is_some_and(|r| r.is_some()), start.elapsed().as_micros()));
            let remote = read.flatten();
            CLASSIC_REMOTE.set(read);
            remote
        }
    };
    if remote.is_some() { ConsoleErase::Del } else { ConsoleErase::Backspace }
}

fn still_running(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject};
    let Ok(h) = (unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }) else { return false };
    let running = unsafe { WaitForSingleObject(h, 0) } == WAIT_TIMEOUT;
    unsafe {
        let _ = CloseHandle(h);
    }
    running
}

/// A program may have started or ended in the console: at Enter, at a
/// shortcut (Ctrl+C, Ctrl+D) and when the console gets the focus.
pub fn console_may_change() {
    CLASSIC_REMOTE.set(None);
}

fn read_classic_console_remote() -> Option<Option<u32>> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut procs = Vec::new();
    let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    let mut more = unsafe { Process32FirstW(snap, &mut entry) }.is_ok();
    while more {
        let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
        procs.push((entry.th32ProcessID, entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..len])));
        more = unsafe { Process32NextW(snap, &mut entry) }.is_ok();
    }
    unsafe {
        let _ = CloseHandle(snap);
    }
    // This process is the console's conhost.exe.
    let own = std::process::id();
    Some(wingosen_typing::classic_console_remote(procs.iter().map(|(pid, ppid, exe)| (*pid, *ppid, exe.as_str())), own))
}

/// InputMethod is one of the names Ngo Sen lists on Linux ("Telex", "VNI",
/// "VIQR"...), Telex when unset. ModernStyle keeps the Linux option's name and
/// default: 1 types "hoà", "thuý"; 0 types "hòa", "thúy". W2U and
/// BracketTransform keep the Linux names and values too (disabled,
/// non-start, everywhere). AutoNonVnRestore, on unless 0 as on Linux, gives
/// back the keys of a word that is not Vietnamese (`rose`, `windows`).
/// PreferEnglish, off unless 1, keeps `is` and `of` where they would type í and ò.
/// DropExtraKeys, on unless 0, lets Space drop keys (`đượcd`) and split words (`côngty`).
/// ShortFinals and ShortOnsets, off unless 1, type ng nh ch and đ ph gi qu
/// with one key; the core does so in Telex and VNI only.
pub fn typing_settings() -> wingosen_typing::TypingSettings {
    let mut settings = wingosen_typing::TypingSettings::default();
    // string_value lowercases; the core wants the name as it lists it.
    if let Some(name) = string_value(&w!("InputMethod")) {
        match wingosen_typing::input_method(&name) {
            Some(m) => settings.input_method = m.to_string(),
            None => log("InputMethod not known, typing Telex"),
        }
    }
    let own = own_rule();
    if let Some(m) = own.as_ref().and_then(|r| r.method) {
        settings.input_method = m.to_string();
    }
    settings.modern_tone_place = dword_value(&w!("ModernStyle")) != Some(0);
    settings.restore_non_vietnamese = dword_value(&w!("AutoNonVnRestore")) != Some(0);
    settings.prefers_english = dword_value(&w!("PreferEnglish")) == Some(1);
    settings.drops_extra_keys = dword_value(&w!("DropExtraKeys")) != Some(0);
    if let Some(value) = string_value(&w!("W2U")) {
        match wingosen_typing::w2u_mode(&value) {
            Some(mode) => settings.w2u = mode,
            None => log("W2U not known, keeping the default"),
        }
    }
    // Consoles hand text to programs that read Unicode: legacy charsets
    // would only garble them.
    if !console_host() {
        settings.output_charset = own.and_then(|r| r.charset).unwrap_or_else(output_charset).to_string();
    }
    if let Some(value) = string_value(&w!("BracketTransform")) {
        match wingosen_typing::bracket_mode(&value) {
            Some(mode) => settings.brackets = mode,
            None => log("BracketTransform not known, keeping the default"),
        }
    }
    settings.short_finals = dword_value(&w!("ShortFinals")) == Some(1);
    settings.short_onsets = dword_value(&w!("ShortOnsets")) == Some(1);
    settings
}

/// Chuyển mã's settings, read at each conversion so the settings window's
/// last change applies: ConvertFrom, ConvertTo, ConvertCase and
/// ConvertStripDiacritics, the Linux names.
pub fn convert_settings() -> wingosen_typing::ConvertSettings {
    wingosen_typing::convert_settings(
        string_value(&w!("ConvertFrom")).as_deref(),
        string_value(&w!("ConvertTo")).as_deref(),
        dword_value(&w!("ConvertCase")),
        dword_value(&w!("ConvertStripDiacritics")),
    )
}

/// ConvertHotkey: the key that converts the selection in an app, off
/// unless ctrl+shift+f9 or ctrl+alt+f9.
pub fn convert_key() -> Option<wingosen_typing::ConvertKey> {
    if app_off() {
        return None;
    }
    wingosen_typing::convert_key(string_value(&w!("ConvertHotkey")).as_deref())
}

/// RawWordAfterSlash: a word that starts with `/` is typed as it is, on
/// unless 0, as on Linux.
pub fn raw_after_slash() -> bool {
    dword_value(&w!("RawWordAfterSlash")) != Some(0)
}

/// AutoCapitalizeAfterPunctuation and CapitalizeLineStart, off unless 1, as
/// on Linux; see `wingosen_typing::capital_options` for the earlier
/// CapitalizeStartOfText.
pub fn capital_options() -> wingosen_typing::CapitalOptions {
    wingosen_typing::capital_options(
        dword_value(&w!("AutoCapitalizeAfterPunctuation")),
        dword_value(&w!("CapitalizeLineStart")),
        dword_value(&w!("CapitalizeStartOfText")),
    )
}

/// DoubleSpaceToPeriod and DoubleHyphenToEmDash, off unless 1, as on Linux.
pub fn quick_options() -> wingosen_typing::QuickOptions {
    wingosen_typing::QuickOptions {
        double_space: dword_value(&w!("DoubleSpaceToPeriod")) == Some(1),
        double_hyphen: dword_value(&w!("DoubleHyphenToEmDash")) == Some(1),
    }
}

/// AppRules: this app's own settings, over the ones for all apps.
static OWN_RULE: Mutex<Option<wingosen_typing::AppRule>> = Mutex::new(None);
/// Whether they leave its keys as typed; read at each key.
static APP_OFF: AtomicBool = AtomicBool::new(false);

/// Reads them again, before the settings they override. True when the app was
/// turned off or on.
pub fn load_own_rule() -> bool {
    let exe = std::env::current_exe().ok().and_then(|p| Some(p.file_name()?.to_str()?.to_owned()));
    let rule = exe.and_then(|exe| {
        let args = std::env::args_os().filter_map(|a| a.into_string().ok());
        let app = wingosen_typing::webview_host(&exe, args).unwrap_or(exe);
        wingosen_typing::app_rule(&multi_sz(w!("Software\\NgoSen"), w!("AppRules")), &app)
    });
    if let Some(r) = &rule {
        let or_all = |v: Option<&'static str>| v.unwrap_or("as all apps");
        let typos = r.fixes_typos.map(|on| if on { "fixed" } else { "kept" });
        log(&format!(
            "app rule: off {}, method {}, charset {}, typos {}",
            r.off,
            or_all(r.method),
            or_all(r.charset),
            or_all(typos)
        ));
    }
    let off = rule.as_ref().is_some_and(|r| r.off);
    *OWN_RULE.lock().unwrap_or_else(PoisonError::into_inner) = rule;
    APP_OFF.swap(off, Ordering::Relaxed) != off
}

pub fn own_rule() -> Option<wingosen_typing::AppRule> {
    OWN_RULE.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

pub fn app_off() -> bool {
    APP_OFF.load(Ordering::Relaxed)
}

/// OutputCharset, as the menu marks it: Unicode unless it names one of
/// OUTPUT_CHARSETS. An app's own rule may type another.
pub fn output_charset() -> &'static str {
    string_value(&w!("OutputCharset")).and_then(|name| wingosen_typing::output_charset(&name)).unwrap_or("Unicode")
}

/// Whether this process hosts consoles (conhost, OpenConsole, Windows
/// Terminal, ConsoleProcs such as Alacritty), which always get Unicode. A
/// terminal inside another app (VS Code's) shares that app's charset.
pub fn console_host() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name()?.to_str().map(str::to_ascii_lowercase))
        .is_some_and(|n| wingosen_typing::is_console_exe(&n, string_value(&w!("ConsoleProcs")).as_deref()))
}

/// InputMethod, as the menu marks it; an app's own rule may type another.
pub fn input_method() -> &'static str {
    string_value(&w!("InputMethod")).and_then(|name| wingosen_typing::input_method(&name)).unwrap_or("Telex")
}

/// Whether macros are on, as `macro_settings` reads it.
pub fn macros_on() -> bool {
    wingosen_typing::macros_on(dword_value(&w!("Macros")))
}

/// AutoNonVnRestore, as typing_settings reads it, for the menus.
pub fn restore_on() -> bool {
    dword_value(&w!("AutoNonVnRestore")) != Some(0)
}

/// EnableDictionary, for the menus: on only at 1, as on Linux.
pub fn dictionary_on() -> bool {
    dword_value(&w!("EnableDictionary")) == Some(1)
}

/// CapitalizeMacros: a macro typed with a capital comes out capitalized.
pub fn capitalize_macros_on() -> bool {
    wingosen_typing::capitalize_macros(dword_value(&w!("CapitalizeMacros")))
}

/// The key whose tap alone keeps the word as shown: LockWordKey=ctrl (the
/// default, as on Linux), shift or off. Alt is not offered: Windows does not
/// pass it to the input method's key sink.
/// Cứu chữ (on when unset, as on Linux).
pub fn retype_after_switch() -> bool {
    dword_value(&w!("RetypeAfterSwitch")) != Some(0)
}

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
        std::env::current_exe().is_ok() && !code_editor() && !crate::langbar::sandboxed() && !elevated()
    });
    let learn = wingosen_typing::learn_on(dword_value(&w!("LearnDiacritics")));
    (learn && app && guess.any(), wingosen_typing::keep_after(dword_value(&w!("KeepAfter"))))
}

/// Largest macro table read, in UTF-16 units: the most lines the table may
/// hold at their longest, with room to spare.
const MAX_TABLE_UNITS: usize = 9 * 1024 * 1024;

/// Held from reading the settings to handing them on: of two threads that
/// read them, the one that read last publishes last.
static MACROS_LOADING: Mutex<()> = Mutex::new(());

/// Gives the typing core the user's macros and the chat abbreviations: the
/// Macros, CapitalizeMacros and ChatShorthand switches, and the table in the
/// subkey Macros (lines of "abbreviation<TAB>text", see `StoredTable`), those
/// for typing English by themselves. The subkey
/// is not readable from app containers (Start search), where macros then stay
/// off. Read on each activation and each save: a save while no service in the
/// process was active reaches it at the next activation. Unchanged, it costs
/// a few registry reads.
pub fn load_macros() {
    let _loading = MACROS_LOADING.lock().unwrap_or_else(PoisonError::into_inner);
    let on = wingosen_typing::macros_on(dword_value(&w!("Macros")));
    let capitalize = wingosen_typing::capitalize_macros(dword_value(&w!("CapitalizeMacros")));
    let stored = if on { stored_macros() } else { Default::default() };
    let both = dword_value(&w!("MacrosInEnglish")) == Some(1);
    let lines = wingosen_typing::join_table(stored.lines.clone(), &stored.apart);
    let english = wingosen_typing::english_table(stored, both);
    log(&format!("macros: {}, {} lines, {} in English", if on { "on" } else { "off" }, lines.len(), english.len()));
    wingosen_typing::set_macros(on, capitalize, lines);
    wingosen_typing::set_english_macros(capitalize, english);
    let chat = wingosen_typing::chat_shorthand_on(default_was_on(&w!("ChatShorthand")));
    let file = if chat { kept_shorthand_file() } else { None };
    log(&format!("chat shorthand: {}, kept keys {}", if chat { "on" } else { "off" }, if file.is_some() { "from file" } else { "none" }));
    wingosen_typing::set_chat_shorthand(chat, file.as_deref());
}

/// The stored table; empty when the subkey is missing, unreadable or too
/// large. The text is never logged.
fn stored_macros() -> wingosen_typing::StoredTable {
    let part = |value| multi_sz(w!("Software\\NgoSen\\Macros"), value);
    wingosen_typing::StoredTable {
        lines: part(w!("Table")),
        apart: part(w!("Templates")),
        english: part(w!("English")),
        vietnamese: part(w!("VietnameseOnly")),
    }
}

/// DictionaryWords: words counted as Vietnamese on top of the core's list
/// while EnableDictionary is 1 (off unless 1, as on Linux). A REG_MULTI_SZ in
/// the main key, which app containers such as Start search read too. The
/// words are never logged.
pub fn dictionary_words() -> Vec<String> {
    if dword_value(&w!("EnableDictionary")) != Some(1) {
        return Vec::new();
    }
    let words = wingosen_typing::dictionary_words(&multi_sz(w!("Software\\NgoSen"), w!("DictionaryWords")));
    log(&format!("dictionary: {} words added", words.len()));
    words
}

/// A REG_MULTI_SZ value of HKCU's `key`; none when missing, unreadable or
/// too large.
fn multi_sz(key: windows_core::PCWSTR, value: windows_core::PCWSTR) -> Vec<String> {
    let read = |buf: Option<&mut [u16]>, size: &mut u32| unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key,
            value,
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
        log("a multi-string value is too large, left out");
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
/// them (off when unset), FixTypos fixes mistyped words (off when unset). The
/// names and defaults are the Linux addon's. The earlier GuessMarks and
/// GuessFixStrength are not read.
pub fn guess_options() -> wingosen_typing::GuessOptions {
    let own = own_rule().and_then(|r| r.fixes_typos).map(u32::from);
    wingosen_typing::guess_options(dword_value(&w!("GuessDiacritics")), own.or_else(|| default_was_on(&w!("FixTypos"))))
}

/// Whether typos are fixed on a command line: only where this app's own rule says so, as commands
/// and passwords are typed there too.
pub fn fixes_commands() -> bool {
    own_rule().and_then(|r| r.fixes_typos) == Some(true)
}

/// Whether Space puts mixed-up hỏi and ngã right (FixMisspellings, on when unset, as on Linux).
pub fn fix_misspellings() -> bool {
    wingosen_typing::fix_misspellings(dword_value(&w!("FixMisspellings")))
}

/// A switch that was on by default before settings version 1. Install
/// writes 1 for an earlier user it finds the switch unset for, and marks the
/// account with SettingsVersion. Another account on the computer is marked
/// only when it installs too: until then, unset still means on there.
fn default_was_on(name: &windows_core::PCWSTR) -> Option<u32> {
    dword_value(name).or_else(|| dword_value(&w!("SettingsVersion")).is_none().then_some(1))
}

/// TrayIcon=letters shows a plain V in the taskbar instead of the colour
/// logo.
pub fn tray_letters() -> bool {
    wingosen_typing::tray_letters(string_value(&w!("TrayIcon")).as_deref())
}

/// Whether Ctrl+Shift is the input method's to act on while ngosen-tray is gone.
pub fn ctrl_shift_stands_in() -> bool {
    let layout = string_at(w!("Keyboard Layout\\Toggle"), w!("Layout Hotkey"));
    let taken = string_value(&w!("SwitchTapTaken"));
    wingosen_typing::own_mode::stands_in(language_key().as_deref(), layout.as_deref(), taken.as_deref())
}

fn language_key() -> Option<String> {
    let key = w!("Keyboard Layout\\Toggle");
    string_at(key, w!("Language Hotkey")).or_else(|| string_at(key, w!("Hotkey")))
}

/// Whether Windows switches between languages with Ctrl+Shift.
pub fn windows_has_ctrl_shift() -> bool {
    language_key().as_deref() == Some("2")
}

/// TrayIcon=hidden: neither the background program's icon nor the V button.
pub fn tray_hidden(english: bool) -> bool {
    wingosen_typing::tray_hidden(string_value(&w!("TrayIcon")).as_deref(), english)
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
    wingosen_typing::forget_all(&dir.join("learned-diacritics"))
}

/// Whether the background program has put its icon on the taskbar (its
/// TrayIconPlaced value, 2 after "Thoát Ngó Sen"); read at each activation
/// and focus.
pub fn tray_icon_placed() -> bool {
    dword_value(&w!("TrayIconPlaced")) == Some(1)
}

/// Whether this is Windows 10 (build below 22000), read once.
pub fn windows_10() -> bool {
    static WIN10: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *WIN10.get_or_init(|| {
        let mut buf = [0u16; 16];
        let mut size = std::mem::size_of_val(&buf) as u32;
        let rc = unsafe {
            RegGetValueW(
                windows::Win32::System::Registry::HKEY_LOCAL_MACHINE,
                w!("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"),
                w!("CurrentBuildNumber"),
                RRF_RT_REG_SZ,
                None,
                Some(buf.as_mut_ptr().cast()),
                Some(&mut size),
            )
        };
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        rc.is_ok() && String::from_utf16_lossy(&buf[..len]).trim().parse::<u32>().is_ok_and(|b| b < 22000)
    })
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

/// Whether Log >= 2. Gates work done only for a log line: the in-memory
/// ring (`detail`) takes lines whatever the setting, so anything costly or
/// touching the app must stay behind this check.
pub fn detail_on() -> bool {
    log_level() >= 2
}

/// One line per key decision: kept in the in-memory ring always, written to
/// the file only when Log >= 2. Never includes the typed text.
pub fn detail(msg: &str) {
    let line = prefixed(msg);
    if detail_on() {
        write_line(&line);
    }
    wingosen_typing::typing_log::record(line);
}

/// Writes to the debugger and, when HKCU\Software\NgoSen\Log >= 1, to
/// %LOCALAPPDATA%\NgoSen\ime.log (tsf.log until the first test builds,
/// which wrote words into it; the installer deletes that one). Sandboxed apps cannot write there; the
/// failure is ignored.
/// Every line also goes to the in-memory ring that "Lưu nhật ký gõ" saves.
/// ime.log is set aside as ime.old.log past 5 MB.
pub fn log(msg: &str) {
    let line = prefixed(msg);
    if log_level() >= 1 {
        write_line(&line);
    }
    wingosen_typing::typing_log::record(line);
}

/// "[exe:pid] msg"; the prefix is worked out once per process.
pub fn prefixed(msg: &str) -> String {
    static PREFIX: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    let prefix = PREFIX.get_or_init(|| {
        let exe = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_default();
        format!("[{exe}:{}] ", std::process::id())
    });
    let mut line = String::with_capacity(prefix.len() + msg.len());
    line.push_str(prefix);
    line.push_str(msg);
    line
}

static CAP_CHECK: Mutex<wingosen_typing::typing_log::CapCheck> = Mutex::new(wingosen_typing::typing_log::CapCheck::new());

fn write_line(line: &str) {
    let line = format!("{line}\n");
    unsafe { OutputDebugStringW(&HSTRING::from(line.as_str())) };
    if let Some(dir) = std::env::var_os("LOCALAPPDATA") {
        let dir = std::path::Path::new(&dir).join("NgoSen");
        let mut check = CAP_CHECK.lock().unwrap_or_else(PoisonError::into_inner);
        wingosen_typing::typing_log::append_line(&dir, &line, &mut check, wingosen_typing::typing_log::LOG_CAP_BYTES, RotateLock::take);
    }
}

/// Held while ime.log is set aside, by every process that writes it. Must
/// match the other writer's name (wingosen-tsf config.rs, ngosen-tray sys.rs).
struct RotateLock(windows::Win32::Foundation::HANDLE);

impl RotateLock {
    /// Waits a moment at most: the log never holds up typing.
    fn take() -> Option<RotateLock> {
        use windows::Win32::Foundation::{CloseHandle, WAIT_ABANDONED_0, WAIT_OBJECT_0};
        use windows::Win32::System::Threading::{CreateMutexW, WaitForSingleObject};
        let h = unsafe { CreateMutexW(None, false, windows_core::w!("Local\\NgoSenLogRotate")) }.ok()?;
        let got = unsafe { WaitForSingleObject(h, 100) };
        if got == WAIT_OBJECT_0 || got == WAIT_ABANDONED_0 {
            Some(RotateLock(h))
        } else {
            let _ = unsafe { CloseHandle(h) };
            None
        }
    }
}

impl Drop for RotateLock {
    fn drop(&mut self) {
        unsafe {
            let _ = windows::Win32::System::Threading::ReleaseMutex(self.0);
            let _ = windows::Win32::Foundation::CloseHandle(self.0);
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
