//! When Đoán dấu learns in this process, and when what it learned is saved.
//! Every app has its own store on the same files: the core joins their saves.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::guess::{Store, StoreFiles, store};
use ngosen_bamboo::typing::LearningMode;

/// Whether `LearnDiacritics` (a DWORD, unset meaning on, as on Linux) lets
/// Đoán dấu learn.
pub fn learn_on(value: Option<u32>) -> bool {
    value != Some(0)
}

/// How many times a changed word is put back before it stays as typed:
/// `KeepAfter` 1, 2 or 3; anything else is the default, 2.
pub fn keep_after(value: Option<u32>) -> u8 {
    match value {
        Some(n @ 1..=3) => n as u8,
        _ => 2,
    }
}

/// Editors where people type identifiers and commands: they guess but do
/// not learn, and their integrated terminal is told apart
/// (`TerminalCheck`). Names as the executable is called, compared without
/// case; other editors built from VS Code are known by their files
/// (`vscode_files`).
const CODE_EDITORS: [&str; 7] = [
    "code.exe",
    "code - insiders.exe",
    "vscodium.exe",
    "cursor.exe",
    "windsurf.exe",
    "antigravity.exe",
    "antigravity ide.exe",
];

/// Whether the app run from `exe` (its full path) is VS Code or an editor
/// built from it (Cursor, Windsurf, Antigravity, Kiro, Trae…). Without
/// `look_at_files`, only by its name: the caller decides whether reading
/// the folder may hold up the app (a network share).
pub fn is_code_editor(exe: &Path, look_at_files: bool) -> bool {
    let named = exe.file_name().and_then(|n| n.to_str()).is_some_and(|n| CODE_EDITORS.iter().any(|e| e.eq_ignore_ascii_case(n)));
    named || look_at_files && exe.parent().is_some_and(vscode_files)
}

/// Whether `dir` holds VS Code's workbench next to its executable: in
/// `resources\app`, or in a folder named after the build's commit (VS Code
/// since 1.10x keeps it in `<commit>\resources\app`).
fn vscode_files(dir: &Path) -> bool {
    // Folders that link elsewhere are not followed: a link to a share that
    // is slow or gone would hold up any app that asks.
    let real_dir = |d: &Path| std::fs::symlink_metadata(d).is_ok_and(|m| m.is_dir() && !m.file_type().is_symlink());
    let workbench = |d: &Path| {
        let resources = d.join("resources");
        let app = resources.join("app");
        let out = app.join("out");
        // In this order: each part is looked at only once the one above it
        // is known to be no link.
        real_dir(&resources)
            && real_dir(&app)
            && std::fs::symlink_metadata(app.join("product.json")).is_ok_and(|m| m.is_file() && !m.file_type().is_symlink())
            && real_dir(&out)
            && real_dir(&out.join("vs"))
            && real_dir(&out.join("vs").join("workbench"))
    };
    if workbench(dir) {
        return true;
    }
    let Ok(entries) = std::fs::read_dir(dir) else { return false };
    // Only names that look like a commit are looked into, among the first
    // entries: VS Code's folder holds a handful, and an app in a folder like
    // System32 is not held up reading thousands.
    entries.flatten().take(64).any(|e| {
        let name = e.file_name();
        let commit = name.to_str().is_some_and(|n| (7..=40).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_hexdigit()));
        commit && e.file_type().is_ok_and(|t| t.is_dir() && !t.is_symlink()) && workbench(&e.path())
    })
}

/// While typing, what was learned is saved at most this often.
/// How long a save started on its own thread may still be writing.
const SAVE_RUNS: Duration = Duration::from_secs(10);

pub const SAVE_EVERY: Duration = Duration::from_secs(5 * 60);

/// What a store in this process has been told and when it last saved.
#[derive(Debug, Default)]
pub struct Saver {
    want: bool,
    keep_after: u8,
    learning: bool,
    /// Learned while learning was on and not saved since: frozen keeps it.
    owed: bool,
    last_save: Option<Instant>,
}

/// What `Saver::apply` did, for the log.
#[derive(Debug, PartialEq, Eq)]
pub enum Applied {
    Same,
    On,
    /// Frozen: what was learned still applies, nothing more is learned.
    Off,
}

impl Saver {
    /// Takes up the settings; `apply` passes them to the store.
    pub fn want(&mut self, learn: bool, keep_after: u8) {
        self.want = learn;
        self.keep_after = keep_after;
    }

    /// Passes the wanted state to `store`. Every app has its own store on the
    /// same files, so learning off is the core's Frozen, never its Off: Off
    /// drops this store's pending counts, which its next save would take out
    /// of every app's files.
    pub fn apply(&mut self, store: &Store) -> Applied {
        store.set_kept_after(self.keep_after);
        if self.want == self.learning {
            return Applied::Same;
        }
        store.set_learning_mode(if self.want { LearningMode::Learn } else { LearningMode::Frozen });
        if self.learning {
            self.owed = true;
        }
        self.learning = self.want;
        if self.want { Applied::On } else { Applied::Off }
    }

    /// Whether a save is due at `now`; it is counted as done.
    pub fn save_due(&mut self, now: Instant) -> bool {
        if !self.learning {
            return false;
        }
        match self.last_save {
            Some(at) if now.duration_since(at) < SAVE_EVERY => false,
            Some(_) => {
                self.last_save = Some(now);
                true
            }
            // The first key after the store opened starts the clock.
            None => {
                self.last_save = Some(now);
                false
            }
        }
    }

    /// Whether to save now, as when the field loses focus: while learning,
    /// or once after it stopped for what was learned before; counted as done.
    pub fn save_now(&mut self, now: Instant) -> bool {
        let due = self.learning || self.owed;
        if due {
            self.last_save = Some(now);
        }
        due
    }

    /// Whether to wait for a save as the app may close: while learning, while
    /// owed, or within `SAVE_RUNS` of a save that may still be writing.
    /// Otherwise there is nothing to write, and waiting for the files' lock
    /// could hold up the app. Counted as done.
    pub fn save_at_exit(&mut self, now: Instant) -> bool {
        let running = self.last_save.is_some_and(|at| now.duration_since(at) < SAVE_RUNS);
        let due = self.learning || std::mem::take(&mut self.owed) || running;
        if due {
            self.last_save = Some(now);
        }
        due
    }
}

static SAVER: Mutex<Saver> = Mutex::new(Saver { want: false, keep_after: 2, learning: false, owed: false, last_save: None });
static RELOADING: AtomicBool = AtomicBool::new(false);

fn saver() -> std::sync::MutexGuard<'static, Saver> {
    SAVER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Takes up the learning settings for this process, now or once the store
/// opens. `learn` already holds whether this app may learn at all.
pub fn set_learning(learn: bool, keep_after: u8) -> Applied {
    let mut saver = saver();
    saver.want(learn, keep_after);
    match store() {
        Some(store) => saver.apply(store),
        None => Applied::Same,
    }
}

/// Whether the store learns now.
pub fn learning_on() -> bool {
    saver().learning
}

/// Sets up a store just opened: it writes only into the folder the installer
/// made (a packaged app's new folder would be its own copy), and keeps no
/// recency, which only the suggestion box reads and which processes would
/// write over each other.
pub(crate) fn opened(store: &Store) -> Applied {
    store.set_creating_dir(false);
    store.set_saving_recency(false);
    // A store opens with learning off in the core's sense, see `Saver::apply`.
    // Under the lock: another thread may have applied the settings to it
    // since it was published.
    let mut saver = saver();
    store.set_learning_mode(LearningMode::Frozen);
    saver.learning = false;
    saver.apply(store)
}

/// Saves in the background when one is due; costs a clock read otherwise.
/// Set in a process that must not write the user's learned files (run as
/// administrator): saves and reads again are skipped. It may still guess
/// with what the files held when they opened.
static FILES_LEFT_ALONE: AtomicBool = AtomicBool::new(false);

pub fn leave_files_alone() {
    FILES_LEFT_ALONE.store(true, Ordering::Release);
}

fn files_left_alone() -> bool {
    FILES_LEFT_ALONE.load(Ordering::Acquire)
}

pub fn save_if_due() -> bool {
    if files_left_alone() {
        return false;
    }
    let Some(store) = store() else { return false };
    if !saver().save_due(Instant::now()) {
        return false;
    }
    store.save();
    true
}

/// Saves in the background, as when the user leaves a field.
pub fn save_now() -> bool {
    if files_left_alone() {
        return false;
    }
    let Some(store) = store() else { return false };
    if !saver().save_now(Instant::now()) {
        return false;
    }
    store.save();
    true
}

/// Saves and waits until it is written, as when the app lets the input
/// method go; an error says what was not saved.
pub fn save_and_wait() -> Result<bool, String> {
    if files_left_alone() {
        return Ok(false);
    }
    let Some(store) = store() else { return Ok(false) };
    let owed = {
        let mut saver = saver();
        let owed = saver.owed;
        if !saver.save_at_exit(Instant::now()) {
            return Ok(false);
        }
        owed
    };
    let saved = store.save_and_wait();
    if saved.is_err() && owed {
        // Tried again at the next focus change or deactivation.
        saver().owed = true;
    }
    saved.map(|()| true)
}

/// Takes in what other apps saved or forgot, on a thread of its own: reading
/// waits for the files' lock and for this app's save. `done` hears whether it
/// read them, or why it failed.
pub fn reload_soon(done: impl FnOnce(Result<bool, String>) + Send + 'static) {
    if files_left_alone() {
        return;
    }
    let Some(store) = store() else { return };
    if RELOADING.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("wingosen-reload".into()).spawn(move || {
        let result = store.reload_if_changed();
        RELOADING.store(false, Ordering::Release);
        done(result);
    });
    if spawned.is_err() {
        RELOADING.store(false, Ordering::Release);
    }
}

/// Forgets everything Đoán dấu learned into `learned`, for the settings
/// window. Apps that have them open drop what they learned when they next
/// read or save. Chat abbreviations kept as typed stay: the user picked them.
/// The folder must exist: one made here by a packaged app would be its own.
/// Returns what failed, in words for the log.
pub fn forget_all(learned: &std::path::Path) -> Result<(), String> {
    Store::forget_files_in_existing_dir(learned).map_err(|e| format!("learned words: {e}"))
}

/// Begins what is said when the learned words' file is there but holds
/// something else, as after a power cut. Reading it again never helps; only
/// `forget_all` moves it away.
const DAMAGED: &str = "damaged learned words: ";

/// Whether `problem`, from a call of the settings window, is a damaged file.
pub fn is_damaged(problem: &str) -> bool {
    problem.starts_with(DAMAGED)
}

/// A store of the settings window's own, opened for one call: the window has
/// the process's store only while Đoán chữ is on, and opening one takes some
/// 50 ms. It learns nothing; a word it forgets leaves the files at once, under
/// their lock, and apps that have them open drop it when they next read them.
fn for_window(files: StoreFiles) -> Result<Store, String> {
    let learned = files.learned.clone();
    let store = crate::guess::open(files)?;
    store.set_creating_dir(false);
    store.set_saving_recency(false);
    // Bytes that are no text come as an error of reading, like a busy file's.
    let not_text = || std::fs::read(&learned).is_ok_and(|bytes| std::str::from_utf8(&bytes).is_err());
    match store.problem() {
        // Not read: an empty list would say nothing was learned.
        Some(problem) if problem.starts_with("not a valid file") || not_text() => Err(format!("{DAMAGED}{problem}")),
        Some(problem) => Err(problem),
        None => Ok(store),
    }
}

/// The learned words the table lacks, for the settings window: one line each,
/// the word, a tab and its count.
pub fn new_words(files: StoreFiles) -> Result<String, String> {
    let store = for_window(files)?;
    Ok(store.new_words().iter().map(|(word, count)| format!("{word}\t{count}\n")).collect())
}

/// Everything learned, as its file holds it, for a backup; empty when nothing
/// was learned. What an app learned and has not saved yet is not there.
pub fn learned_text(files: StoreFiles) -> Result<String, String> {
    let learned = files.learned.clone();
    // Opened first: a file that does not read makes no backup.
    let store = for_window(files)?;
    if !learned.exists() {
        return Ok(String::new());
    }
    // Opening goes on without the files' lock; this does not. It finishes a
    // forget another app began, so what was forgotten is not in the text.
    store.reload()?;
    match std::fs::read_to_string(&learned) {
        // Lines as the core writes them: it reads a file an editor changed too.
        Ok(text) => Ok(text.lines().flat_map(|line| [line, "\n"]).collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(format!("learned words: {e}")),
    }
}

/// Adds what a backup holds to what was learned, each run of words at the
/// larger of its two counts. As when learning, new words past what the core
/// keeps make the least learned ones fade. A text that does not read changes
/// nothing.
pub fn take_in_learned(files: StoreFiles, text: &str) -> Result<(), String> {
    for_window(files)?.take_in(text)
}

/// Forgets one learned word, with every run of words that holds it. False
/// when it was not there.
pub fn forget_word(files: StoreFiles, word: &str) -> Result<bool, String> {
    for_window(files)?.forget_word(word)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_read_as_on_linux() {
        assert!(learn_on(None));
        assert!(learn_on(Some(1)));
        assert!(learn_on(Some(7)));
        assert!(!learn_on(Some(0)));
        assert_eq!(keep_after(None), 2);
        assert_eq!(keep_after(Some(1)), 1);
        assert_eq!(keep_after(Some(3)), 3);
        assert_eq!(keep_after(Some(0)), 2);
        assert_eq!(keep_after(Some(5)), 2);
    }

    #[test]
    fn code_editors_do_not_learn() {
        for exe in ["Code.exe", "Code - Insiders.exe", "VSCodium.exe", "Cursor.exe", "windsurf.exe", "Antigravity IDE.exe"] {
            assert!(is_code_editor(Path::new(exe), false), "{exe}");
        }
        for exe in ["notepad.exe", "chrome.exe", "Codeblocks.exe", ""] {
            assert!(!is_code_editor(Path::new(exe), true), "{exe}");
        }
    }

    /// An editor folder with VS Code's workbench under `inner`.
    fn editor_dir(name: &str, inner: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("wingosen-editor-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let app = dir.join(inner).join("resources").join("app");
        std::fs::create_dir_all(app.join("out").join("vs").join("workbench")).unwrap();
        std::fs::write(app.join("product.json"), "{}").unwrap();
        dir
    }

    #[test]
    fn editors_built_from_vscode_are_known_by_their_files() {
        // Kiro, Trae: workbench next to the executable.
        let dir = editor_dir("flat", "");
        assert!(is_code_editor(&dir.join("Kiro.exe"), true));
        // VS Code 1.10x: in a folder named after the commit.
        let dir2 = editor_dir("commit", "fd90a6deb0");
        assert!(is_code_editor(&dir2.join("Trae.exe"), true));
        // On a share, by name only.
        assert!(!is_code_editor(&dir2.join("Trae.exe"), false));
        // Not in any other folder, nor without product.json.
        let dir3 = editor_dir("other", "plugins");
        assert!(!is_code_editor(&dir3.join("App.exe"), true));
        std::fs::remove_file(dir.join("resources").join("app").join("product.json")).unwrap();
        assert!(!is_code_editor(&dir.join("Kiro.exe"), true));
        assert!(!is_code_editor(Path::new("/nonexistent/x/app.exe"), true));
        for d in [dir, dir2, dir3] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn linked_folders_are_not_followed() {
        let real = editor_dir("linked-real", "");
        let dir = std::env::temp_dir().join(format!("wingosen-editor-linked-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::os::unix::fs::symlink(real.join("resources"), dir.join("resources")).unwrap();
        assert!(!is_code_editor(&dir.join("Kiro.exe"), true));
        std::fs::remove_file(dir.join("resources")).unwrap();
        std::os::unix::fs::symlink(&real, dir.join("fd90a6deb0")).unwrap();
        assert!(!is_code_editor(&dir.join("Kiro.exe"), true));
        // The same files, not linked, are found.
        assert!(is_code_editor(&real.join("Kiro.exe"), true));
        for d in [dir, real] {
            std::fs::remove_dir_all(d).unwrap();
        }
    }

    fn tiny_store(name: &str) -> (Store, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("wingosen-learning-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let table: crate::guess::SharedTable = std::sync::Arc::new(include_bytes!("../tests/data/tiny.timsen").to_vec());
        let files = crate::guess::StoreFiles { table, extras: Vec::new(), learned: dir.join("learned-diacritics") };
        (crate::guess::open(files).unwrap(), dir)
    }

    #[test]
    fn learning_switches_any_number_of_times() {
        let (store, dir) = tiny_store("cycle");
        let mut s = Saver::default();
        for _ in 0..3 {
            s.want(true, 2);
            assert_eq!(s.apply(&store), Applied::On);
            assert_eq!(s.apply(&store), Applied::Same);
            assert!(s.save_now(Instant::now()));
            s.want(false, 3);
            assert_eq!(s.apply(&store), Applied::Off);
            assert!(s.save_now(Instant::now()), "for what was learned before the switch");
            assert!(s.save_at_exit(Instant::now()), "owed until the app may close");
            assert!(!s.save_at_exit(Instant::now() + SAVE_RUNS), "a frozen store has nothing more to save");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn forgetting_keeps_the_chosen_abbreviations_and_needs_the_folder() {
        let dir = std::env::temp_dir().join(format!("wingosen-forget-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let learned = dir.join("learned-diacritics");
        let shorthand = dir.join("kept-chat-shorthand");
        std::fs::write(&learned, "x").unwrap();
        std::fs::write(dir.join("learned-diacritics.kept"), "x").unwrap();
        std::fs::write(&shorthand, "ko\t3\n").unwrap();
        forget_all(&learned).unwrap();
        assert!(!learned.exists());
        assert!(!dir.join("learned-diacritics.kept").exists());
        assert_eq!(std::fs::read_to_string(&shorthand).unwrap(), "ko\t3\n");
        std::fs::remove_dir_all(&dir).unwrap();
        let err = forget_all(&dir.join("learned-diacritics")).unwrap_err();
        assert!(err.contains("learned words"), "{err}");
        assert!(!dir.exists(), "no folder is made");
    }

    /// Files as the settings window opens them, beside what `text` says was learned.
    fn learned_files(name: &str, text: &str) -> (impl Fn() -> StoreFiles, std::path::PathBuf) {
        let dir = std::env::temp_dir().join(format!("wingosen-window-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let learned = dir.join("learned-diacritics");
        std::fs::write(&learned, text).unwrap();
        let files = move || StoreFiles {
            table: std::sync::Arc::new(include_bytes!("../tests/data/tiny.timsen").to_vec()),
            extras: Vec::new(),
            learned: learned.clone(),
        };
        (files, dir)
    }

    #[test]
    fn the_window_lists_and_forgets_single_words() {
        let (files, dir) = learned_files(
            "forget",
            "timsen-personal 1\n1\t4\tgemini\n1\t3\tzalopay\n2\t2\tgemini\tzalopay\n",
        );
        // Another app has the files open.
        let app = crate::guess::open(files()).unwrap();
        assert_eq!(new_words(files()).unwrap(), "gemini\t4\nzalopay\t3\n");
        assert_eq!(forget_word(files(), "gemini"), Ok(true));
        assert_eq!(new_words(files()).unwrap(), "zalopay\t3\n");
        let text = std::fs::read_to_string(dir.join("learned-diacritics")).unwrap();
        assert!(!text.contains("gemini"), "runs holding it go too: {text}");
        assert_eq!(app.reload_if_changed(), Ok(true));
        assert_eq!(app.new_words(), [("zalopay".to_string(), 3)]);
        assert_eq!(forget_word(files(), "gemini"), Ok(false));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn learned_words_move_to_another_machine() {
        let (from, from_dir) = learned_files("from", "timsen-personal 1\n1\t4\tgemini\n1\t3\tzalopay\n2\t2\tgemini\tzalopay\n");
        let (to, to_dir) = learned_files("to", "timsen-personal 1\n1\t9\tzalopay\n1\t5\tshopee\n");
        let text = learned_text(from()).unwrap();
        // Another app has the files open there.
        let app = crate::guess::open(to()).unwrap();
        for _ in 0..2 {
            take_in_learned(to(), &text).unwrap();
            assert_eq!(new_words(to()).unwrap(), "gemini\t4\nshopee\t5\nzalopay\t9\n");
        }
        assert!(learned_text(to()).unwrap().contains("2\t2\tgemini\tzalopay\n"), "runs of words come too");
        assert_eq!(app.reload_if_changed(), Ok(true));
        assert_eq!(app.new_words().len(), 3);
        // Cut short or another file: nothing changes.
        for bad in ["", "hello", "timsen-personal 1\n1\tx\tgemini\n"] {
            let before = learned_text(to()).unwrap();
            let _ = take_in_learned(to(), bad);
            assert_eq!(learned_text(to()).unwrap(), before, "{bad:?}");
        }
        std::fs::remove_dir_all(&from_dir).unwrap();
        std::fs::remove_dir_all(&to_dir).unwrap();
    }

    #[test]
    fn a_backup_has_the_cores_line_ends() {
        let (files, dir) = learned_files("lines", "timsen-personal 1\r\n1\t4\tgemini\r\n1\t3\tzalopay");
        assert_eq!(learned_text(files()).unwrap(), "timsen-personal 1\n1\t4\tgemini\n1\t3\tzalopay\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_backup_leaves_out_what_is_being_forgotten() {
        let text = "timsen-personal 1\n1\t4\tgemini\n";
        let (files, dir) = learned_files("forgetting", text);
        std::fs::write(dir.join("learned-diacritics.forgets"), "1 pending\n").unwrap();
        assert_eq!(learned_text(files()), Ok(String::new()));
        std::fs::remove_dir_all(&dir).unwrap();

        // The lock cannot be had: no text, rather than the forgotten one.
        let (files, dir) = learned_files("forget-locked", text);
        std::fs::write(dir.join("learned-diacritics.forgets"), "1 pending\n").unwrap();
        std::fs::create_dir(dir.join("learned-diacritics.lock")).unwrap();
        assert!(learned_text(files()).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_backup_of_learned_words_needs_a_file_that_reads() {
        let (files, dir) = learned_files("text", "");
        std::fs::remove_file(dir.join("learned-diacritics")).unwrap();
        assert_eq!(learned_text(files()), Ok(String::new()));
        take_in_learned(files(), "timsen-personal 1\n1\t4\tgemini\n").unwrap();
        assert_eq!(new_words(files()).unwrap(), "gemini\t4\n");
        std::fs::write(dir.join("learned-diacritics"), "not a dictionary\n").unwrap();
        assert!(learned_text(files()).is_err());
        assert!(take_in_learned(files(), "timsen-personal 1\n1\t4\tgemini\n").is_err());
        assert_eq!(std::fs::read_to_string(dir.join("learned-diacritics")).unwrap(), "not a dictionary\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn forgetting_a_word_stops_keeping_it_as_typed() {
        // A word put back with Backspace is learned and kept as typed.
        let (files, dir) = learned_files("kept", "timsen-personal 1\n1\t1\ttbong\n");
        let kept = dir.join("learned-diacritics.kept");
        std::fs::write(&kept, "ngosen-kept 1\nmihn\ntbong\n").unwrap();
        assert_eq!(forget_word(files(), "tbong"), Ok(true));
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "ngosen-kept 1\nmihn\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nothing_learned_yet_is_an_empty_list() {
        let (files, dir) = learned_files("empty", "");
        std::fs::remove_file(dir.join("learned-diacritics")).unwrap();
        assert_eq!(new_words(files()).unwrap(), "");
        assert_eq!(forget_word(files(), "gemini"), Ok(false));
        assert!(!dir.join("learned-diacritics").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_learned_file_that_does_not_read_is_an_error() {
        // Zeros are what a power cut left in the file once.
        for text in [&b"not a dictionary\n"[..], &[0; 8], b"\xff\xfe\x00"] {
            let (files, dir) = learned_files("broken", "");
            std::fs::write(dir.join("learned-diacritics"), text).unwrap();
            assert!(is_damaged(&new_words(files()).unwrap_err()));
            assert!(is_damaged(&learned_text(files()).unwrap_err()));
            assert!(is_damaged(&take_in_learned(files(), "").unwrap_err()));
            forget_all(&dir.join("learned-diacritics")).unwrap();
            assert_eq!(new_words(files()).unwrap(), "");
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }

    #[test]
    fn a_learned_file_that_cannot_be_opened_is_not_damaged() {
        let (files, dir) = learned_files("unopened", "");
        let learned = dir.join("learned-diacritics");
        std::fs::remove_file(&learned).unwrap();
        std::fs::create_dir(&learned).unwrap();
        assert!(!is_damaged(&new_words(files()).unwrap_err()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn saves_are_spaced_while_typing() {
        let mut s = Saver { learning: true, ..Saver::default() };
        let t = Instant::now();
        assert!(!s.save_due(t), "the first key starts the clock");
        assert!(!s.save_due(t + Duration::from_secs(60)));
        assert!(s.save_due(t + SAVE_EVERY));
        assert!(!s.save_due(t + SAVE_EVERY + Duration::from_secs(1)));
    }

    #[test]
    fn nothing_is_saved_or_due_while_not_learning() {
        let mut s = Saver::default();
        let t = Instant::now();
        assert!(!s.save_now(t));
        assert!(!s.save_due(t + SAVE_EVERY * 2));
    }

    #[test]
    fn what_was_learned_before_learning_stopped_is_saved_once() {
        let (store, dir) = tiny_store("owed");
        let mut s = Saver::default();
        s.want(true, 2);
        s.apply(&store);
        s.want(false, 2);
        s.apply(&store);
        let t = Instant::now();
        assert!(s.save_now(t), "at a focus change");
        assert!(s.save_now(t), "still owed: that save may not have started");
        assert!(s.save_at_exit(t), "as the app may close");
        assert!(!s.save_at_exit(t + SAVE_RUNS), "nothing left");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
