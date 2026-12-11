//! When Đoán dấu learns in this process, and when what it learned is saved.
//! Every app has its own store on the same files: the core joins their saves.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::guess::{Store, store};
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

/// Editors with an integrated terminal, told apart from their other fields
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

/// Forgets everything Đoán dấu learned into `learned` and the chat
/// abbreviations counted in `shorthand`, for the settings window. Apps that
/// have them open drop what they learned when they next read or save. The
/// folder must exist: one made here by a packaged app would be its own.
/// Returns what failed, in words for the log.
pub fn forget_all(learned: &std::path::Path, shorthand: &std::path::Path) -> Result<(), String> {
    let diacritics = Store::forget_files_in_existing_dir(learned).map_err(|e| format!("learned words: {e}"));
    let chat = ngosen_bamboo::typing::ChatShorthand::forget_file(shorthand)
        .map_err(|e| format!("chat abbreviations: {e}"));
    match (diacritics, chat) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(a), Err(b)) => Err(format!("{a}; {b}")),
        (Err(e), Ok(())) | (Ok(()), Err(e)) => Err(e),
    }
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
    fn code_editors_are_known_by_name() {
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
    fn forgetting_empties_both_files_and_needs_the_folder() {
        let dir = std::env::temp_dir().join(format!("wingosen-forget-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let learned = dir.join("learned-diacritics");
        let shorthand = dir.join("kept-chat-shorthand");
        std::fs::write(&learned, "x").unwrap();
        std::fs::write(dir.join("learned-diacritics.kept"), "x").unwrap();
        std::fs::write(&shorthand, "ko\t3\n").unwrap();
        forget_all(&learned, &shorthand).unwrap();
        assert!(!learned.exists());
        assert!(!dir.join("learned-diacritics.kept").exists());
        assert_eq!(std::fs::read_to_string(&shorthand).unwrap(), "");
        std::fs::remove_dir_all(&dir).unwrap();
        let err = forget_all(&dir.join("learned-diacritics"), &dir.join("kept-chat-shorthand")).unwrap_err();
        assert!(err.contains("learned words"), "{err}");
        assert!(!dir.exists(), "no folder is made");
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
