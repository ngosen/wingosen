//! The Đoán dấu store, opened once per process. Every app loads the input
//! method, so the 12 MB table is shared: the service maps the installed file
//! and hands the view here, and each process keeps only what it parses itself
//! (the names list, what it learned).

use std::panic::RefUnwindSafe;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

pub use ngosen_bamboo::typing::{Fixing, Store};

/// What Đoán dấu does where it runs, from the settings: add marks to words
/// typed without them (GuessDiacritics), fix mistyped words (FixTypos). The
/// defaults are the Linux addon's: marks off, fixing on. Fixing is one
/// switch, as on Linux (ngosen/ngosen#1421): on, it is at its strongest;
/// tests pin other levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuessOptions {
    pub marks: bool,
    pub fixing: Fixing,
}

impl Default for GuessOptions {
    fn default() -> Self {
        Self { marks: false, fixing: Fixing::Strong }
    }
}

impl GuessOptions {
    /// Marks on and fixing at its default.
    pub const MARKS: Self = Self { marks: true, fixing: Fixing::Strong };

    /// Whether Đoán dấu has anything to do, so the store is needed.
    pub fn any(&self) -> bool {
        self.marks || self.fixing != Fixing::Off
    }
}

/// The options the settings give: GuessDiacritics and FixTypos, each on only
/// at 1, as on Linux for new installs. Install writes FixTypos 1 for users of
/// earlier releases, who had it on by default. A value the window does not
/// offer reads as the default, as the window reads it. GuessFixStrength, an
/// earlier choice of level, is not read.
pub fn guess_options(marks: Option<u32>, fix: Option<u32>) -> GuessOptions {
    GuessOptions {
        marks: marks == Some(1),
        fixing: if fix == Some(1) { GuessOptions::default().fixing } else { Fixing::Off },
    }
}

/// The shipped table, shared with every process that maps the same file.
pub type SharedTable = Arc<dyn AsRef<[u8]> + Send + Sync + RefUnwindSafe>;

/// Where the store comes from: the table, the extras list beside it, and the
/// file it learns into.
pub struct StoreFiles {
    pub table: SharedTable,
    pub extras: Vec<u8>,
    pub learned: PathBuf,
}

/// How opening went, for the log: the time it took, or why it failed, and the
/// store's own problem with its learned file.
pub struct Opened {
    pub ms: f64,
    pub result: Result<Option<String>, String>,
}

static STORE: OnceLock<Option<Store>> = OnceLock::new();

/// The store, once a thread has opened it; None before that or when it could
/// not be opened. Never waits.
pub fn store() -> Option<&'static Store> {
    STORE.get().and_then(Option::as_ref)
}

/// A thread is opening the store, or one has.
static STARTED: AtomicBool = AtomicBool::new(false);

/// Opens the store on a thread of its own, once per process: `files` maps the
/// table and reads the rest, and `done` hears how it went. When it fails, as
/// while the installer swaps the files, the next call tries again.
pub fn preload_store(
    files: impl FnOnce() -> Result<StoreFiles, String> + Send + 'static,
    done: impl FnOnce(Opened) + Send + 'static,
) {
    if STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let spawned = std::thread::Builder::new().name("wingosen-store".into()).spawn(move || {
        let start = Instant::now();
        let result = files().and_then(open);
        let ms = start.elapsed().as_secs_f64() * 1e3;
        let result = match result {
            Ok(store) => {
                let problem = store.problem();
                let _ = STORE.set(Some(store));
                if let Some(opened) = self::store() {
                    crate::learning::opened(opened);
                }
                Ok(problem)
            }
            Err(e) => {
                STARTED.store(false, Ordering::Release);
                Err(e)
            }
        };
        done(Opened { ms, result });
    });
    if spawned.is_err() {
        STARTED.store(false, Ordering::Release);
    }
}

/// The store `files` describe, learning off until the user's setting turns it on.
pub fn open(files: StoreFiles) -> Result<Store, String> {
    Store::open_shared(files.table, &files.extras, files.learned)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// timsen's test table (GPL-3.0-or-later), tests/fixtures/tiny.timsen.
    const TINY: &[u8] = include_bytes!("../tests/data/tiny.timsen");

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wingosen-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn opens_with_a_shared_table() {
        let dir = temp("guess");
        let learned = dir.join("learned-diacritics");
        let table: SharedTable = Arc::new(TINY.to_vec());
        let store = open(StoreFiles { table, extras: Vec::new(), learned: learned.clone() }).expect("store opens");
        assert_eq!(store.problem(), None);
        // Learning starts off, so saving writes no file.
        store.save_and_wait().unwrap();
        assert!(!learned.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_table_that_does_not_load_fails() {
        let table: SharedTable = Arc::new(vec![0u8; 64]);
        let files = StoreFiles { table, extras: Vec::new(), learned: temp("none").join("learned") };
        assert!(open(files).is_err());
    }

    #[test]
    fn a_failed_open_is_tried_again() {
        let (tx, rx) = std::sync::mpsc::channel();
        let tx2 = tx.clone();
        preload_store(|| Err("files missing".into()), move |o| tx.send(o.result.is_err()).unwrap());
        assert!(rx.recv().unwrap());
        assert!(store().is_none());
        let learned = temp("retry").join("learned-diacritics");
        preload_store(
            move || Ok(StoreFiles { table: Arc::new(TINY.to_vec()), extras: Vec::new(), learned }),
            move |o| tx2.send(o.result.is_err()).unwrap(),
        );
        assert!(!rx.recv().unwrap());
        assert!(store().is_some());
    }
}
