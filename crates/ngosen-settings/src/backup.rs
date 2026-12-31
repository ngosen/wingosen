//! Backup files: every setting, those of single apps, the macros, the added words and the chat
//! abbreviations kept as typed, as JSON.
//!
//! Everything sits under "windows": the Linux editions take any file with a top-level "config", "macros",
//! "dictionary" or "learned" for their own and replace the user's lists with what it holds.

use crate::apps;
use crate::json::Json;
use crate::keys::{self, CAPITALS, LINE_START, OLD_LINE_START, Spec};
use crate::linux_backup;
use crate::macros::{NAME, Pair, no_tabs, parts};
use crate::store::{Area, Registry, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::{Error, ErrorKind, Result};
use wingosen_typing::{
    AppRule, MAX_APP_RULES, MAX_DICTIONARY_WORDS, MAX_ENTRIES, Macro, Scope, dictionary_word, valid_abbreviation, valid_text,
};

const VERSION: i32 = 1;
/// A full macro table at its longest, each letter escaped, takes 48 MB; the rest is for years of learned words.
pub const MAX_BYTES: usize = 96 * 1024 * 1024;
/// The first line of the input method's file of learned words, and its highest count of one line.
const LEARNED_HEADER: &str = "timsen-personal 1\n";
const MAX_LEARNED_COUNT: u64 = 1 << 40;

pub const DAMAGED: &str = "Tệp sao lưu đã hỏng. Chưa đổi gì.";
pub const NEWER: &str = "Tệp này do bản Ngó Sen mới hơn tạo ra. Cập nhật Ngó Sen rồi khôi phục lại. Chưa đổi gì.";
const NOT_ONE: &str = "Đây không phải tệp sao lưu của Ngó Sen, hoặc tệp đã hỏng. Chưa đổi gì.";

/// Their default went from on to off. Install writes them out, and a backup and a restore always do: a
/// reader that knows only the earlier default takes a missing value as on. Unset in a file, they come from
/// 1.3 or earlier, where that meant on.
pub use crate::keys::SPELLED_OUT;

/// Settings of earlier versions with nothing left to set: a file holding one restores in full.
const REMOVED: &[&str] = &["SwitchNotice"];

/// Where the settings and the kept abbreviations live.
pub trait Place: Registry {
    /// The chat abbreviations kept as typed, in lower case.
    fn read_kept(&self) -> Result<BTreeSet<String>>;
    fn write_kept(&mut self, key: &str, kept: bool) -> Result<()>;
}

/// Reads a file with the chat abbreviations and the spelling dictionary of this build.
pub fn read_file(bytes: &[u8]) -> std::result::Result<Backup, String> {
    Backup::read(bytes, &crate::chat::keys(), crate::linux_backup::BUNDLED)
}

/// What a file holds. A list that is None is one the file does not have, which restoring leaves alone.
#[derive(Default, Debug)]
pub struct Backup {
    /// None for a setting that was never changed: restoring unsets it, so it goes on following the default.
    pub settings: Option<BTreeMap<&'static str, Option<&'static str>>>,
    pub macros: Option<Vec<Pair>>,
    pub words: Option<Vec<String>>,
    pub kept: Option<Vec<String>>,
    /// The settings of single apps.
    pub apps: Option<Vec<AppRule>>,
    /// What Đoán dấu learned, as the input method wrote it. Not part of `restore`, nor of its undo.
    pub learned: Option<String>,
    /// Entries of the file this version cannot use.
    pub skipped: usize,
    /// From a Linux edition: `words` join the ones here instead of replacing them, and `restore` counts
    /// how many were new in `added`.
    pub from_linux: bool,
    pub added: usize,
}

/// A log level is for one report, not for the next machine.
pub fn covered() -> impl Iterator<Item = &'static Spec> {
    keys::ALL.iter().filter(|s| s.name != "Log")
}

fn lines(reg: &dyn Registry, area: Area, name: &str) -> Result<Vec<String>> {
    let not_one = || Error::new(ErrorKind::InvalidData, format!("{name} is not a list"));
    reg.read(area, name)?.map_or(Ok(vec![]), |v| v.as_list().ok_or_else(not_one))
}

/// Keys match without case and the later macro wins, as everywhere.
fn usable_macros(pairs: Vec<Pair>, skipped: &mut usize) -> Vec<Pair> {
    let mut list = Vec::<Pair>::new();
    let mut at = HashMap::new();
    for mut p in pairs {
        if p.1.contains('\r') {
            p.1 = p.1.replace("\r\n", "\n");
        }
        if p.1.contains('\t') {
            p.1 = no_tabs(&p.1);
        }
        let key = p.0.to_lowercase();
        if !valid_abbreviation(&p.0) || !valid_text(&p.1) {
            *skipped += 1;
        } else if let Some(&i) = at.get(&key) {
            list[i] = p;
        } else if list.len() >= MAX_ENTRIES {
            *skipped += 1;
        } else {
            at.insert(key, list.len());
            list.push(p);
        }
    }
    list
}

fn usable_words<S: AsRef<str>>(raw: &[S], skipped: &mut usize) -> Vec<String> {
    let mut words = BTreeSet::new();
    for r in raw {
        match dictionary_word(r.as_ref()) {
            Some(w) if words.len() < MAX_DICTIONARY_WORDS || words.contains(&w) => _ = words.insert(w),
            _ => *skipped += 1,
        }
    }
    words.into_iter().collect()
}

/// An app whose settings this version does not know is left out, as it would only follow the others.
fn usable_apps(all: &[Json], skipped: &mut usize) -> Vec<AppRule> {
    let part = |a: &Json, name: &str| a.get(name).and_then(Json::scalar).unwrap_or("").replace('\t', " ");
    let line = |a: &Json| ["exe", "vietnamese", "inputMethod", "charset", "name"].map(|n| part(a, n)).join("\t");
    let read: Vec<AppRule> = all.iter().filter_map(|a| AppRule::read(&line(a))).filter(|r| !r.is_empty()).collect();
    let mut usable = apps::rules(&read.iter().map(AppRule::line).collect::<Vec<_>>());
    usable.truncate(MAX_APP_RULES);
    *skipped += all.len() - usable.len();
    usable
}

/// How a file of this edition names when a macro expands; one that always does has no name.
const SCOPES: [(&str, Scope); 2] = [("vietnamese", Scope::Vietnamese), ("english", Scope::English)];

/// The macros of a file; damaged when an entry is not one at all. `names`: those of the abbreviation, the
/// text and the scope.
pub fn macros<'a>(
    all: impl IntoIterator<Item = &'a Json>,
    names: [&str; 3],
    scopes: &[(&str, Scope)],
    skipped: &mut usize,
) -> std::result::Result<Vec<Pair>, String> {
    let part = |m: &'a Json, name: &str| m.get(name).and_then(Json::scalar);
    let scope = |m: &'a Json| match m.get(names[2]) {
        None => Some(Scope::Both),
        Some(s) => s.scalar().and_then(|s| Some(scopes.iter().find(|known| known.0 == s)?.1)),
    };
    let read = |m: &'a Json| Some(Macro(part(m, names[0])?.into(), part(m, names[1])?.into(), scope(m)?));
    let pairs: Option<Vec<Pair>> = all.into_iter().map(read).collect();
    Ok(usable_macros(pairs.ok_or(DAMAGED)?, skipped))
}

/// The chat abbreviations a file keeps as typed, those this version expands.
pub fn take_kept(kept: &[&str], abbreviations: &[&str], data: &mut Backup) {
    let known: BTreeSet<String> = abbreviations.iter().map(|a| a.to_lowercase()).collect();
    let mut found = vec![];
    for key in kept.iter().map(|k| k.to_lowercase()) {
        if !known.contains(&key) {
            data.skipped += 1;
        } else if !found.contains(&key) {
            found.push(key);
        }
    }
    // None this version expands: nothing to put in place of the user's.
    data.kept = Some(found).filter(|f| kept.is_empty() || !f.is_empty());
}

/// Read by the input method once the settings are in, so checked here first, as it reads them: how many
/// words, their count, the words.
pub fn is_learned(text: &str) -> bool {
    let Some(body) = text.strip_prefix(LEARNED_HEADER) else { return false };
    if body.is_empty() {
        return true;
    }
    let Some(body) = body.strip_suffix('\n') else { return false };
    body.split('\n').all(|line| {
        let f: Vec<&str> = line.split('\t').collect();
        (3..=5).contains(&f.len())
            && f[0].parse() == Ok(f.len() as u64 - 2)
            && f[1].parse::<u64>().is_ok_and(|n| n <= MAX_LEARNED_COUNT)
    })
}

impl Backup {
    pub fn is_empty(&self) -> bool {
        self.settings.is_none()
            && self.macros.is_none()
            && self.words.is_none()
            && self.kept.is_none()
            && self.apps.is_none()
            && self.learned.is_none()
    }

    /// What is held now. Fails when any part cannot be read: an empty list in its place would clear the
    /// user's on restoring.
    pub fn take(place: &dyn Place, abbreviations: &[&str]) -> Result<Backup> {
        let marked = place.read(Area::Main, keys::SETTINGS_VERSION)?.and_then(|v| v.as_dword()).is_some();
        let mut settings = BTreeMap::new();
        for spec in covered() {
            let raw = place.read(Area::Main, spec.name)?;
            let number = raw.as_ref().and_then(Value::as_dword);
            // As the input method takes it, None when it would use the default.
            let text = if spec.dword { number.map(|n| n.to_string()) } else { raw.and_then(|v| v.as_text()) };
            let mut value = text.and_then(|t| spec.known(&t));
            if value.is_none() && SPELLED_OUT.contains(&spec.name) {
                // An account install has not marked yet still has them on when unset; a number it does not
                // offer is off.
                value = Some(if marked || number.is_some() { spec.default } else { "1" });
            }
            settings.insert(spec.name, value);
        }
        let number = |name| place.read(Area::Main, name).map(|v| v.and_then(|v| v.as_dword()));
        if number(LINE_START)?.is_none() {
            // One switch for both; never changed stays so.
            if number(OLD_LINE_START)? == Some(1) {
                settings.insert(CAPITALS, Some("1"));
            }
            settings.insert(LINE_START, settings[CAPITALS]);
        }
        let kept = place.read_kept()?;
        let keys: BTreeSet<String> = abbreviations.iter().map(|a| a.to_lowercase()).collect();
        let mut skipped = 0;
        Ok(Backup {
            settings: Some(settings),
            macros: Some(crate::store::macro_table(place)?),
            words: Some(usable_words(&lines(place, Area::Main, "DictionaryWords")?, &mut skipped)),
            kept: Some(keys.intersection(&kept).cloned().collect()),
            apps: Some(apps::rules(&lines(place, Area::Main, apps::NAME)?)),
            ..Backup::default()
        })
    }

    /// `made`: the local time, as 2026-12-20T09:05:07.
    pub fn write(&self, program: &str, made: &str) -> String {
        let text = |s: &str| Json::Text(s.into());
        let map = |all: Vec<(&str, Json)>| Json::Map(all.into_iter().map(|(n, v)| (n.into(), v)).collect());
        let texts = |all: &Option<Vec<String>>| Json::List(all.iter().flatten().map(|s| text(s)).collect());
        let value = |s: &Spec| self.settings.as_ref().and_then(|all| all.get(s.name).copied());
        let settings = covered().filter_map(|s| Some((s.name, value(s)?.map_or(Json::Null, text))));
        // Those for typing English only are a list of their own: a version that knows no scopes would make
        // them expand while typing Vietnamese.
        let (english, others): (Vec<&Pair>, Vec<_>) = self.macros.iter().flatten().partition(|m| m.2 == Scope::English);
        let macros = |all: Vec<&Pair>| {
            let one = |m: &Pair| {
                let scope = SCOPES.iter().find(|s| s.1 == m.2).map(|s| ("scope", text(s.0)));
                map([("key", text(&m.0)), ("text", text(&m.1))].into_iter().chain(scope).collect())
            };
            Json::List(all.into_iter().map(one).collect())
        };
        let mut inside: Vec<_> = self.learned.iter().map(|l| ("learned", text(l))).collect();
        inside.extend([
            ("settings", map(settings.collect())),
            ("macros", macros(others)),
            ("englishMacros", macros(english)),
            ("words", texts(&self.words)),
            ("keptAbbreviations", texts(&self.kept)),
        ]);
        if let Some(all) = &self.apps {
            let value = |v: Option<&str>| v.map_or(Json::Null, text);
            let app = |r: &AppRule| {
                map(vec![
                    ("exe", text(&r.exe)),
                    ("name", text(&r.name)),
                    ("vietnamese", value(r.off.then_some("off"))),
                    ("inputMethod", value(r.method)),
                    ("charset", value(r.charset)),
                ])
            };
            inside.push(("apps", Json::List(all.iter().map(app).collect())));
        }
        let meta = map(vec![
            ("app", text("ngosen")),
            ("edition", text("windows")),
            ("version", Json::Number(VERSION.to_string())),
            ("program", text(program)),
            ("made", text(made)),
        ]);
        map(vec![("meta", meta), ("windows", map(inside))]).write()
    }

    /// Reads and checks a whole file before anything is written; the error is for the user. `bundled`:
    /// the spelling dictionary, for files of the Linux editions.
    pub fn read(bytes: &[u8], abbreviations: &[&str], bundled: &str) -> std::result::Result<Backup, String> {
        if bytes.len() > MAX_BYTES {
            return Err("Tệp quá lớn để là tệp sao lưu của Ngó Sen. Chưa đổi gì.".into());
        }
        let text = std::str::from_utf8(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes));
        let root = text.ok().and_then(Json::read).filter(|r| matches!(r, Json::Map(_))).ok_or(NOT_ONE)?;
        let Some(part) = root.get("windows") else {
            return linux_backup::read(&root, abbreviations, bundled)?.ok_or(NOT_ONE.into());
        };
        let version = root.get("meta").and_then(|m| m.get("version")).and_then(Json::scalar);
        match version.and_then(|v| v.parse::<i32>().ok()) {
            Some(n) if n > VERSION => return Err(NEWER.into()),
            Some(1..) if matches!(part, Json::Map(_)) => {}
            _ => return Err(DAMAGED.into()),
        }
        let list = |name: &str| match part.get(name) {
            None => Ok(None),
            Some(Json::List(all)) => Ok(Some(all)),
            _ => Err(DAMAGED),
        };
        let texts = |name: &str| {
            let Some(all) = list(name)? else { return Ok(None) };
            all.iter().map(Json::scalar).collect::<Option<Vec<_>>>().map(Some).ok_or(DAMAGED)
        };
        let mut data = Backup::default();
        match part.get("settings") {
            None => {}
            Some(Json::Map(all)) => {
                let settings = data.settings.insert(BTreeMap::new());
                for (name, value) in all {
                    let spec = covered().find(|s| s.name == name);
                    let known = spec.and_then(|s| Some((s.name, s.known(value.scalar()?)?)));
                    match (spec, known) {
                        (_, Some((name, value))) => _ = settings.insert(name, Some(value)),
                        (Some(s), None) if matches!(value, Json::Null) => {
                            settings.insert(s.name, SPELLED_OUT.contains(&s.name).then_some("1"));
                        }
                        _ if REMOVED.contains(&name.as_str()) => {}
                        _ => data.skipped += 1,
                    }
                }
                // Saved while one switch covered both.
                if !all.iter().any(|(name, _)| name == LINE_START)
                    && let Some(&both) = settings.get(CAPITALS)
                {
                    settings.insert(LINE_START, both);
                }
            }
            _ => return Err(DAMAGED.into()),
        }
        // Nothing usable in a list with entries: writing it would only clear the user's.
        if let Some(all) = list("macros")? {
            let all: Vec<&Json> = all.iter().chain(list("englishMacros")?.into_iter().flatten()).collect();
            let usable = macros(all.iter().copied(), ["key", "text", "scope"], &SCOPES, &mut data.skipped)?;
            if !all.is_empty() && usable.is_empty() {
                return Err(DAMAGED.into());
            }
            data.macros = Some(usable);
        }
        if let Some(all) = texts("words")? {
            let usable = usable_words(&all, &mut data.skipped);
            if !all.is_empty() && usable.is_empty() {
                return Err(DAMAGED.into());
            }
            data.words = Some(usable);
        }
        if let Some(all) = texts("keptAbbreviations")? {
            take_kept(&all, abbreviations, &mut data);
        }
        if let Some(all) = list("apps")? {
            let usable = usable_apps(all, &mut data.skipped);
            if !all.is_empty() && usable.is_empty() {
                return Err(DAMAGED.into());
            }
            data.apps = Some(usable);
        }
        match part.get("learned") {
            None => {}
            Some(Json::Text(s)) if s.is_empty() || is_learned(s) => {
                data.learned = Some(s.clone()).filter(|s| !s.is_empty())
            }
            _ => return Err(DAMAGED.into()),
        }
        if data.is_empty() { Err(DAMAGED.into()) } else { Ok(data) }
    }

    /// What the file holds, for the message after restoring it.
    pub fn summary(&self) -> String {
        let mut parts = vec![];
        if let Some(s) = &self.settings {
            parts.push(format!("{} cài đặt", s.len()));
        }
        if let Some(m) = &self.macros {
            parts.push(format!("{} gõ tắt", m.len()));
        }
        match &self.words {
            Some(_) if self.from_linux && self.added > 0 => parts.push(format!("thêm {} chữ của tôi", self.added)),
            Some(w) if !self.from_linux => parts.push(format!("{} chữ của tôi", w.len())),
            _ => {}
        }
        if let Some(k) = &self.kept {
            parts.push(format!("{} chữ viết tắt để nguyên", k.len()));
        }
        if let Some(a) = self.apps.as_ref().filter(|a| !a.is_empty()) {
            parts.push(format!("cài đặt riêng của {} app", a.len()));
        }
        parts.join(", ")
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Held {
    Value(Option<Value>),
    Kept(bool),
}
#[derive(Clone, PartialEq, Debug)]
enum Spot {
    Value(Area, &'static str),
    Kept(String),
}
/// One value a restore wrote.
#[derive(Clone, Debug)]
pub struct Step {
    spot: Spot,
    before: Held,
    after: Held,
    /// Values that mean something only together: undone all or none.
    group: String,
    /// Put back already, by an undo that an error then stopped.
    undone: bool,
}

impl Step {
    fn new(place: &dyn Place, area: Area, name: &'static str, after: Option<Value>, group: &str) -> Result<Step> {
        let before = Held::Value(place.read(area, name)?);
        Ok(Step {
            spot: Spot::Value(area, name),
            before,
            after: Held::Value(after),
            group: group.into(),
            undone: false,
        })
    }
    fn changes(&self) -> bool {
        self.before != self.after
    }
    fn put(&self, place: &mut dyn Place, back: bool) -> Result<()> {
        match (&self.spot, if back { &self.before } else { &self.after }) {
            (Spot::Value(area, name), Held::Value(v)) => place.write(*area, name, v.as_ref()),
            (Spot::Kept(key), Held::Kept(kept)) => place.write_kept(key, *kept),
            _ => Ok(()),
        }
    }
}

#[derive(Debug)]
pub enum Stopped {
    /// Everything is as it was.
    Unchanged,
    /// Some values could not be put back: for `undo`, or empty when only the abbreviations' file is not
    /// as it was.
    HalfDone(Vec<Step>),
}

/// Writes what the file holds and returns what changed, for `undo`. When a write fails, puts back those
/// before it.
pub fn restore(
    place: &mut dyn Place,
    data: &mut Backup,
    abbreviations: &[&str],
) -> std::result::Result<Vec<Step>, Stopped> {
    // Everything is read first: a place that cannot be read is not written.
    let mut steps = plan(place, data, abbreviations).map_err(|_| Stopped::Unchanged)?;
    let kept_before = if data.kept.is_some() { Some(place.read_kept().map_err(|_| Stopped::Unchanged)?) } else { None };
    let mut written = vec![];
    let mut failed = false;
    for (i, step) in steps.iter().enumerate().filter(|s| s.1.changes()) {
        if step.put(place, false).is_err() {
            failed = true;
            break;
        }
        written.push(i);
    }
    if !failed {
        return Ok(steps);
    }
    // One that cannot be put back does not stop the others.
    for (i, step) in steps.iter_mut().enumerate() {
        step.undone = !written.contains(&i);
    }
    for i in written.into_iter().rev() {
        steps[i].undone = steps[i].put(place, true).is_ok();
    }
    // The abbreviations share one file, which the refused write may have changed.
    let kept_same = kept_before.is_none_or(|before| place.read_kept().is_ok_and(|now| now == before));
    if steps.iter().any(|s| !s.undone) {
        Err(Stopped::HalfDone(steps))
    } else if !kept_same {
        Err(Stopped::HalfDone(vec![]))
    } else {
        Err(Stopped::Unchanged)
    }
}

fn plan(place: &dyn Place, data: &mut Backup, abbreviations: &[&str]) -> Result<Vec<Step>> {
    let mut steps = vec![];
    // A group is kept whole, so undo sees a later change to any of it.
    let mut want = |group: Vec<Step>| {
        if group.iter().any(Step::changes) {
            steps.extend(group);
        }
    };
    for spec in covered() {
        let held = |name| data.settings.as_ref().and_then(|s| s.get(name).copied());
        let value = |v: &str| if spec.dword { Value::dword(v.parse().unwrap_or(0)) } else { Value::text(v) };
        if spec.name == CAPITALS {
            // Read together, so put back together.
            let (sentences, lines) = (held(CAPITALS), held(LINE_START));
            if sentences.is_none() && lines.is_none() {
                continue;
            }
            // One the file does not have stays as it is here.
            let or_here = |held: Option<Option<&'static str>>, name| match held {
                Some(v) => Ok::<_, Error>(v),
                None => Ok(Some(crate::store::try_get(place, name)?)),
            };
            let (sentences, mut lines) = (or_here(sentences, CAPITALS)?, or_here(lines, LINE_START)?);
            if sentences == Some("1") && lines.is_none() {
                // Unset, it would follow the other.
                lines = Some("0");
            }
            // One switch for both, already as the file has them: nothing to save.
            let number = |name| place.read(Area::Main, name).map(|v| v.and_then(|v| v.as_dword()));
            if number(LINE_START)?.is_none()
                && number(OLD_LINE_START)?.is_none()
                && lines == sentences
                && number(CAPITALS)?.map(|n| n.to_string()).as_deref() == sentences
            {
                continue;
            }
            want(vec![
                Step::new(place, Area::Main, CAPITALS, sentences.map(value), CAPITALS)?,
                Step::new(place, Area::Main, LINE_START, lines.map(value), CAPITALS)?,
                Step::new(place, Area::Main, OLD_LINE_START, None, CAPITALS)?,
            ]);
            continue;
        }
        let Some(after) = held(spec.name).filter(|_| spec.name != LINE_START) else { continue };
        want(vec![Step::new(place, Area::Main, spec.name, after.map(value), spec.name)?]);
    }
    if let Some(macros) = &data.macros {
        // Parts of one table: put back together.
        let mut group = vec![];
        for (name, part) in parts(macros) {
            let has = place.read(Area::Macros, name)?.and_then(|v| v.as_list()).is_some_and(|l| !l.is_empty());
            if has || !part.is_empty() {
                group.push(Step::new(place, Area::Macros, name, Some(Value::list(&part)), NAME)?);
            }
        }
        want(group);
    }
    let mut want_list = |area, name, after: &[String]| -> Result<()> {
        // No list and an empty one are the same to the input method.
        let has = place.read(area, name)?.and_then(|v| v.as_list()).is_some_and(|l| !l.is_empty());
        if has || !after.is_empty() {
            want(vec![Step::new(place, area, name, Some(Value::list(after)), name)?]);
        }
        Ok(())
    };
    if let Some(words) = &data.words {
        if data.from_linux {
            let mine = usable_words(&lines(place, Area::Main, "DictionaryWords")?, &mut 0);
            // The user's own first: a full list leaves out the file's.
            let joined = usable_words(&[&mine[..], words].concat(), &mut data.skipped);
            data.added = joined.len() - mine.len();
            if data.added > 0 {
                want_list(Area::Main, "DictionaryWords", &joined)?;
            }
        } else {
            want_list(Area::Main, "DictionaryWords", words)?;
        }
    }
    if let Some(all) = &data.apps {
        want_list(Area::Main, apps::NAME, &all.iter().map(AppRule::line).collect::<Vec<_>>())?;
    }
    if let Some(kept) = &data.kept {
        let now = place.read_kept()?;
        let all: BTreeSet<String> = abbreviations.iter().map(|a| a.to_lowercase()).collect();
        for key in all {
            let (before, after) = (Held::Kept(now.contains(&key)), Held::Kept(kept.contains(&key)));
            if before != after {
                steps.push(Step { group: format!("kept {key}"), spot: Spot::Kept(key), before, after, undone: false });
            }
        }
    }
    Ok(steps)
}

/// Puts back what a restore replaced and returns how many it left, as they were changed again since. After
/// an error it can be called again for the rest.
pub fn undo(place: &mut dyn Place, steps: &mut [Step]) -> Result<usize> {
    let kept = if steps.iter().any(|s| matches!(s.spot, Spot::Kept(_))) { place.read_kept()? } else { BTreeSet::new() };
    let groups: BTreeSet<String> = steps.iter().filter(|s| !s.undone).map(|s| s.group.clone()).collect();
    let mut changed = BTreeSet::new();
    for step in steps.iter().filter(|s| groups.contains(&s.group)) {
        let now = match &step.spot {
            Spot::Value(area, name) => Held::Value(place.read(*area, name)?),
            Spot::Kept(key) => Held::Kept(kept.contains(key)),
        };
        if now != *(if step.undone { &step.before } else { &step.after }) {
            changed.insert(step.group.clone());
        }
    }
    for step in steps.iter_mut().rev().filter(|s| !s.undone && !changed.contains(&s.group)) {
        if step.changes() {
            step.put(place, true)?;
        }
        step.undone = true;
    }
    Ok(changed.len())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::cell::Cell;

    pub const ABBREVIATIONS: [&str; 4] = ["ko", "dc", "K", "đh"];

    /// Settings kept in memory, which can refuse.
    #[derive(Default)]
    pub struct Fake {
        values: BTreeMap<(Area, String), Value>,
        pub kept: BTreeSet<String>,
        unreadable: &'static str,
        /// The writes before one fails; that one only, unless `stuck`.
        fail_at: Option<usize>,
        stuck: bool,
        writes: Cell<usize>,
        /// A value that takes one write only.
        refuse_back: &'static str,
        kept_stuck: bool,
        /// Refuses a write after it spoiled the file.
        kept_garbles: bool,
    }
    fn area(name: &str) -> Area {
        if parts(&[]).iter().any(|p| p.0 == name) { Area::Macros } else { Area::Main }
    }
    pub fn pair(key: &str, text: &str, scope: Scope) -> Pair {
        Macro(key.into(), text.into(), scope)
    }
    fn refused<T>() -> Result<T> {
        Err(ErrorKind::PermissionDenied.into())
    }
    impl Fake {
        /// As install leaves an account.
        pub fn installed() -> Fake {
            let mut s = Fake::default();
            for (name, n) in [("SettingsVersion", 1), ("ChatShorthand", 0), ("FixTypos", 0)] {
                s.number(name, n);
            }
            s
        }
        fn set(&mut self, name: &str, value: Value) {
            self.values.insert((area(name), name.into()), value);
        }
        pub fn text(&mut self, name: &str, s: &str) {
            self.set(name, Value::text(s));
        }
        pub fn number(&mut self, name: &str, n: u32) {
            self.set(name, Value::dword(n));
        }
        pub fn list(&mut self, name: &str, lines: &[&str]) {
            self.set(name, Value::list(lines));
        }
        fn value(&self, name: &str) -> Option<&Value> {
            self.values.get(&(area(name), name.into()))
        }
        pub fn dword(&self, name: &str) -> Option<u32> {
            self.value(name)?.as_dword()
        }
        pub fn lines(&self, name: &str) -> Vec<String> {
            self.value(name).and_then(Value::as_list).unwrap_or_default()
        }
        pub fn same(&self, other: &Fake) -> bool {
            self.values == other.values && self.kept == other.kept
        }
        fn count(&self) -> Result<()> {
            let n = self.writes.get();
            self.writes.set(n + 1);
            if self.fail_at.is_some_and(|at| n == at || self.stuck && n > at) { refused() } else { Ok(()) }
        }
    }
    impl Registry for Fake {
        fn read(&self, area: Area, name: &str) -> Result<Option<Value>> {
            if name == self.unreadable { refused() } else { Ok(self.values.get(&(area, name.into())).cloned()) }
        }
        fn write(&mut self, area: Area, name: &str, value: Option<&Value>) -> Result<()> {
            if name == self.refuse_back && self.fail_at.is_some_and(|at| self.writes.get() > at) {
                return refused();
            }
            self.count()?;
            match value {
                Some(v) => self.values.insert((area, name.into()), v.clone()),
                None => self.values.remove(&(area, name.into())),
            };
            Ok(())
        }
    }
    impl Place for Fake {
        fn read_kept(&self) -> Result<BTreeSet<String>> {
            if self.unreadable == "kept" { refused() } else { Ok(self.kept.clone()) }
        }
        fn write_kept(&mut self, key: &str, kept: bool) -> Result<()> {
            if self.kept_garbles {
                self.kept.clear();
            }
            if self.kept_stuck || self.kept_garbles {
                return refused();
            }
            self.count()?;
            if kept {
                self.kept.insert(key.into())
            } else {
                self.kept.remove(key)
            };
            Ok(())
        }
    }

    fn mine() -> Fake {
        let mut s = Fake::installed();
        s.text("InputMethod", "VNI");
        for (name, n) in [("ModernStyle", 0), (CAPITALS, 1), ("Log", 2)] {
            s.number(name, n);
        }
        s.list("Table", &["vn\tViệt Nam", "g.h\tGitHub \"/\\\" 😀", ">=\t≥"]);
        s.list("DictionaryWords", &["khoai", "đắk"]);
        s.kept = ["ko".to_string(), "đh".into()].into();
        s
    }
    fn other() -> Fake {
        let mut s = Fake::installed();
        s.text("InputMethod", "telex + vni");
        for (name, n) in [("GuessDiacritics", 1), (OLD_LINE_START, 1), ("Log", 1)] {
            s.number(name, n);
        }
        s.list("Table", &["hn\tHà Nội"]);
        s.text("Elsewhere", "mine");
        s.kept = ["dc".to_string(), "old".into()].into();
        s
    }
    fn file(s: &Fake) -> String {
        Backup::take(s, &ABBREVIATIONS).unwrap().write("1.2.0", "2026-12-20T09:05:07")
    }
    fn read(text: &str) -> std::result::Result<Backup, String> {
        Backup::read(text.as_bytes(), &ABBREVIATIONS, "")
    }
    fn windows(inside: &str) -> String {
        format!("{{\"meta\":{{\"version\":1}},\"windows\":{{{inside}}}}}")
    }
    fn into(s: &mut Fake, text: &str) -> std::result::Result<Vec<Step>, Stopped> {
        restore(s, &mut read(text).unwrap(), &ABBREVIATIONS)
    }

    #[test]
    fn there_and_back_on_a_machine_with_other_settings() {
        let text = file(&mine());
        let mut there = other();
        let mut steps = into(&mut there, &text).unwrap();
        assert_eq!(there.value("InputMethod").unwrap().as_text().unwrap(), "VNI");
        assert_eq!(
            (there.dword("ModernStyle"), there.dword("GuessDiacritics"), there.dword("Log")),
            (Some(0), None, Some(1))
        );
        assert!(
            text.contains("\"FixTypos\": \"0\"")
                && text.contains("\"ChatShorthand\": \"0\"")
                && !text.contains("\"Log\"")
        );
        assert_eq!(there.lines("Table"), mine().lines("Table"));
        assert_eq!(there.lines("DictionaryWords"), ["khoai", "đắk"]);
        assert_eq!(there.kept.iter().map(String::as_str).collect::<Vec<_>>(), ["ko", "old", "đh"]);
        assert!(there.value("Elsewhere").is_some());
        assert_eq!(file(&there), text, "backed up again it is the same file");
        assert!(into(&mut there, &text).unwrap().is_empty());
        assert_eq!(read(&text).unwrap().skipped, 0);
        assert_eq!(undo(&mut there, &mut steps).unwrap(), 0);
        assert!(there.same(&other()));
    }

    #[test]
    fn a_file_the_earlier_window_wrote() {
        let sample = include_str!("../samples/windows-1.4.0.json");
        let mut old = read(sample).unwrap();
        assert!(old.apps.replace(vec![]).is_none(), "a file from before leaves the apps alone");
        let settings = old.settings.as_mut().unwrap();
        for new in ["FixMisspellings", "PreferEnglish", "DropExtraKeys", "MacrosInEnglish"] {
            assert!(settings.insert(new, None).is_none(), "and a setting it did not know");
        }
        assert_eq!(old.write("1.2.0", "2026-12-20T09:05:07"), file(&mine()));
    }

    #[test]
    fn a_setting_since_removed_is_no_loss() {
        let read = |all: &str| read(&windows(&format!(r#""settings":{{{all}}}"#))).unwrap();
        let old = read(r#""SwitchNotice":"top-left","LockWordKey":"shift""#);
        assert_eq!((old.settings.unwrap().len(), old.skipped), (1, 0));
        assert_eq!(read(r#""Unheard":"1""#).skipped, 1);
    }

    #[test]
    fn settings_of_single_apps_make_the_trip() {
        let mut one = mine();
        let lines = ["a.exe\toff\t\t\tApp \"A\"", "b.exe\t\tVNI\tTCVN3 (ABC)\tB"];
        one.list(apps::NAME, &lines);
        let mut to = other();
        to.list(apps::NAME, &["c.exe\toff\t\t\tC"]);
        let mut steps = into(&mut to, &file(&one)).unwrap();
        assert_eq!(to.lines(apps::NAME), lines);
        assert!(read(&file(&one)).unwrap().summary().ends_with("cài đặt riêng của 2 app"));
        undo(&mut to, &mut steps).unwrap();
        assert_eq!(to.lines(apps::NAME), ["c.exe\toff\t\t\tC"]);
        let some = read(&windows(
            r#""apps":[{"exe":"a.exe","vietnamese":"off"},{"exe":"b.exe","inputMethod":"new"},{"name":"x"}]"#,
        ))
        .unwrap();
        assert_eq!((some.apps.unwrap().len(), some.skipped), (1, 2));
        assert!(read(&windows(r#""apps":[{"exe":"b.exe"}]"#)).is_err());
    }

    #[test]
    fn every_setting_makes_the_trip() {
        for spec in covered() {
            for value in &spec.values {
                let mut one = Fake::installed();
                one.set(spec.name, if spec.dword { Value::dword(value.parse().unwrap()) } else { Value::text(value) });
                if spec.name == CAPITALS {
                    one.number(LINE_START, value.parse().unwrap());
                }
                let mut to = Fake::installed();
                into(&mut to, &file(&one)).unwrap();
                assert!(to.same(&one), "{} = {value}", spec.name);
            }
        }
    }

    #[test]
    fn the_two_whose_default_changed_are_spelled_out() {
        let off = file(&mine());
        let on = file(&Fake::default());
        assert!(on.contains("\"FixTypos\": \"1\"") && on.contains("\"ChatShorthand\": \"1\""));
        let mut odd = Fake::default();
        odd.number("FixTypos", 2);
        assert!(file(&odd).contains("\"FixTypos\": \"0\"") && file(&odd).contains("\"ChatShorthand\": \"1\""));
        let mut unmarked = Fake::default();
        into(&mut unmarked, &off).unwrap();
        assert_eq!((unmarked.dword("FixTypos"), unmarked.dword("ChatShorthand")), (Some(0), Some(0)));
        let old = read(&windows("\"settings\":{\"FixTypos\":null,\"ChatShorthand\":null,\"GuessDiacritics\":null}"))
            .unwrap()
            .settings
            .unwrap();
        assert_eq!((old["FixTypos"], old["ChatShorthand"], old["GuessDiacritics"]), (Some("1"), Some("1"), None));
    }

    #[test]
    fn what_changed_since_stays() {
        let mut there = other();
        let mut steps = into(&mut there, &file(&mine())).unwrap();
        there.text("InputMethod", "VIQR");
        there.kept.remove("ko");
        assert_eq!(undo(&mut there, &mut steps).unwrap(), 2);
        assert_eq!(there.value("InputMethod").unwrap().as_text().unwrap(), "VIQR");
        assert_eq!(there.kept, other().kept);
    }

    #[test]
    fn the_capital_switches_go_together() {
        let capitals = |value| Backup { settings: Some([(CAPITALS, value)].into()), ..Backup::default() };
        let old = || {
            let mut s = Fake::installed();
            s.number(OLD_LINE_START, 1);
            s
        };
        assert_eq!(Backup::take(&old(), &[]).unwrap().settings.unwrap()[CAPITALS], Some("1"));
        for value in [Some("0"), Some("1"), None] {
            let mut s = old();
            let steps = restore(&mut s, &mut capitals(value), &[]).unwrap();
            assert_eq!((s.dword(OLD_LINE_START), s.dword(CAPITALS)), (None, value.map(|v| v.parse().unwrap())));
            assert_eq!(undo(&mut s, &mut steps.clone()).unwrap(), 0);
            assert!(s.same(&old()));
            // The menu set it again: the old switch must not come back over it.
            let mut s = old();
            let mut steps = restore(&mut s, &mut capitals(value), &[]).unwrap();
            s.number(CAPITALS, 7);
            assert_eq!((undo(&mut s, &mut steps).unwrap(), s.dword(OLD_LINE_START)), (1, None));
        }
        let mut both = old();
        both.number(CAPITALS, 0);
        let mut steps = restore(&mut both, &mut capitals(Some("1")), &[]).unwrap();
        // Undone halfway, then changed by hand: the rest stays too.
        both.fail_at = Some(both.writes.get() + 1);
        assert!(undo(&mut both, &mut steps).is_err());
        both.number(OLD_LINE_START, 0);
        assert_eq!(undo(&mut both, &mut steps).unwrap(), 1);
        assert_eq!((both.dword(OLD_LINE_START), both.dword(CAPITALS)), (Some(0), Some(1)));
    }

    #[test]
    fn the_capital_switches_come_back_as_they_were() {
        let both = |s: &Fake| (crate::store::get(s, CAPITALS), crate::store::get(s, LINE_START));
        for (sentences, lines) in [("0", "0"), ("0", "1"), ("1", "0"), ("1", "1")] {
            let mut one = Fake::installed();
            crate::store::save(&mut one, &[(CAPITALS, sentences), (LINE_START, lines)]).unwrap();
            // Over one switch for both, on and off.
            for old in [0, 1] {
                let mut to = Fake::installed();
                to.number(OLD_LINE_START, old);
                into(&mut to, &file(&one)).unwrap();
                assert_eq!(both(&to), (sentences, lines));
            }
        }
        // Files from up to 1.7, and one with the second alone.
        for (part, want) in [
            ("\"AutoCapitalizeAfterPunctuation\":\"1\"", ("1", "1")),
            ("\"AutoCapitalizeAfterPunctuation\":\"0\"", ("0", "0")),
            ("\"AutoCapitalizeAfterPunctuation\":null", ("0", "0")),
            ("\"AutoCapitalizeAfterPunctuation\":\"1\",\"CapitalizeLineStart\":null", ("1", "0")),
            ("\"CapitalizeLineStart\":\"0\"", ("1", "0")),
            // A value of no use leaves the one here, which is on.
            ("\"AutoCapitalizeAfterPunctuation\":\"0\",\"CapitalizeLineStart\":\"7\"", ("0", "1")),
        ] {
            let mut to = other();
            into(&mut to, &windows(&format!("\"version\":1,\"settings\":{{{part}}}"))).unwrap();
            assert_eq!(both(&to), want, "{part}");
        }
    }

    #[test]
    fn a_refused_write_leaves_everything_as_it_was() {
        let text = file(&mine());
        let mut total = other();
        into(&mut total, &text).unwrap();
        let writes = total.writes.get();
        assert!(writes >= 8, "{writes}");
        for i in 0..writes {
            let mut s = Fake { fail_at: Some(i), ..other() };
            assert!(matches!(into(&mut s, &text), Err(Stopped::Unchanged)), "write {i}");
            assert!(s.same(&other()), "write {i}");
            let mut s = Fake { fail_at: Some(i), stuck: true, ..other() };
            match into(&mut s, &text) {
                Err(Stopped::Unchanged) => assert_eq!(i, 0),
                Err(Stopped::HalfDone(_)) => assert!(i > 0 && !s.same(&other())),
                Ok(_) => panic!("stuck at {i}"),
            }
        }
        let mut s = Fake { kept_stuck: true, ..other() };
        assert!(matches!(into(&mut s, &text), Err(Stopped::Unchanged)) && s.same(&other()));
        let mut s = Fake { kept_garbles: true, ..other() };
        assert!(matches!(into(&mut s, &text), Err(Stopped::HalfDone(_))));
        // One value that cannot be put back leaves the others as they were.
        let mut s = Fake { fail_at: Some(writes - 1), refuse_back: "InputMethod", ..other() };
        let Err(Stopped::HalfDone(mut left)) = into(&mut s, &text) else { panic!() };
        assert_eq!(left.iter().filter(|c| !c.undone).count(), 1);
        (s.refuse_back, s.fail_at) = ("", None);
        assert_eq!(undo(&mut s, &mut left).unwrap(), 0);
        assert!(s.same(&other()));
        // An undo cut short goes on from there.
        let mut s = other();
        let mut steps = into(&mut s, &text).unwrap();
        s.fail_at = Some(s.writes.get() + 3);
        assert!(undo(&mut s, &mut steps).is_err());
        assert_eq!(undo(&mut s, &mut steps).unwrap(), 0);
        assert!(s.same(&other()));
    }

    #[test]
    fn macros_of_several_lines_go_there_and_back_in_their_place() {
        let mut here = mine();
        here.list("Templates", &["1\tmau\tmột\n\nhai"]);
        let text = file(&here);
        let mut there = other();
        let mut steps = into(&mut there, &text).unwrap();
        assert_eq!((there.lines("Table"), there.lines("Templates")), (here.lines("Table"), here.lines("Templates")));
        assert_eq!(file(&there), text);
        // Changed since in one part, the table is not put back by halves.
        let mut changed = other();
        let mut half = into(&mut changed, &text).unwrap();
        changed.list("Table", &["a\tb"]);
        assert_eq!(undo(&mut changed, &mut half).unwrap(), 1);
        assert_eq!((changed.lines("Table").len(), changed.lines("Templates").len()), (1, 1));
        assert_eq!(undo(&mut there, &mut steps).unwrap(), 0);
        assert!(there.same(&other()));
        // A file without any clears those here.
        into(&mut here, &file(&other())).unwrap();
        assert!(here.lines("Templates").is_empty());
    }

    #[test]
    fn what_cannot_be_read_is_neither_saved_nor_written() {
        for part in ["Table", "Templates", "DictionaryWords", "InputMethod", OLD_LINE_START, "kept"] {
            let mut s = Fake { unreadable: part, ..other() };
            assert!(Backup::take(&s, &ABBREVIATIONS).is_err(), "{part}");
            assert!(matches!(into(&mut s, &file(&mine())), Err(Stopped::Unchanged)), "{part}");
            assert!(s.same(&other()), "{part}");
        }
        let mut s = Fake::installed();
        s.text("Table", "text");
        assert!(Backup::take(&s, &[]).is_err());
    }

    #[test]
    fn files_that_are_not_one_to_restore() {
        let text = file(&mine());
        for cut in (0..text.len()).step_by(37) {
            assert!(Backup::read(&text.as_bytes()[..cut], &ABBREVIATIONS, "").is_err(), "cut at {cut}");
        }
        for bad in ["", "[]", "{}", "null", "hn:Hà Nội", &format!("{text}x"), "{\"windows\":{\"words\":[\"a\"]}}"] {
            assert!(read(bad).is_err(), "{bad}");
        }
        assert!(read(&text.replace("\"version\": 1", "\"version\": 2")).unwrap_err().contains("mới hơn"));
        for bad in [
            "",
            "\"settings\":[]",
            "\"settings\":null",
            "\"macros\":{}",
            "\"macros\":[1]",
            "\"macros\":[{\"key\":\"a\"}]",
            "\"macros\":[{\"key\":\"a b\",\"text\":\"x\"}]",
            "\"words\":\"a\"",
            "\"words\":[{}]",
            "\"words\":[\"a b\"]",
            "\"keptAbbreviations\":{\"ko\":1}",
        ] {
            assert_eq!(read(&windows(bad)).unwrap_err(), DAMAGED, "{bad}");
        }
        assert!(Backup::read(&vec![b' '; MAX_BYTES + 1], &[], "").unwrap_err().contains("quá lớn"));
    }

    #[test]
    fn only_what_the_file_has_is_restored() {
        let part = "\u{feff}".to_string()
            + &windows(
                "\"settings\":{\"InputMethod\":\"vni\",\"ModernStyle\":0,\"LearnDiacritics\":false,\"New\":\"1\",\"W2U\":\"all\",\"Log\":\"2\"}",
            );
        assert_eq!(read(&part).unwrap().skipped, 3);
        let mut there = other();
        into(&mut there, &part).unwrap();
        assert_eq!(
            (there.dword("ModernStyle"), there.dword("LearnDiacritics"), there.lines("Table").len()),
            (Some(0), Some(0), 1)
        );
        let lists = read(&windows("\"macros\":[{\"key\":\"VN\",\"text\":\"a\"},{\"key\":\"vn\",\"text\":\"b\"},{\"key\":\"x y\",\"text\":\"c\"},{\"key\":\"l\",\"text\":\"a\\nb\"}],\"words\":[\"B\",\"a\",\"b\",\"a1\"],\"keptAbbreviations\":[\"KO\",\"nope\"]")).unwrap();
        assert_eq!(
            (lists.skipped, lists.macros.unwrap(), lists.words.unwrap(), lists.kept.unwrap()),
            (
                3,
                vec![pair("vn", "b", Scope::Both), pair("l", "a\nb", Scope::Both)],
                vec!["a".to_string(), "b".into()],
                vec!["ko".to_string()]
            )
        );
        let halves = read(&windows("\"macros\":[{\"key\":\"a\",\"text\":\"\\udc00\"},{\"key\":\"b\",\"text\":\"x\\ud83d\"},{\"key\":\"c\",\"text\":\"\\ud83d\\ude00\"}]")).unwrap();
        assert_eq!((halves.skipped, halves.macros.unwrap().len()), (2, 1));
        let unknown = windows("\"keptAbbreviations\":[\"nope\"],\"words\":[]");
        assert!(read(&unknown).unwrap().kept.is_none() && into(&mut other(), &unknown).unwrap().is_empty());
        // An empty list is the user's choice and clears the one here.
        into(&mut there, &windows("\"macros\":[]")).unwrap();
        assert!(there.lines("Table").is_empty());
    }

    #[test]
    fn a_macro_goes_with_its_scope() {
        let table = vec![
            pair("vn", "Việt Nam", Scope::Both),
            pair("ko", "không", Scope::Vietnamese),
            pair("tysm", "Thank you", Scope::English),
        ];
        let mut s = Fake::installed();
        crate::store::save_macros(&mut s, &table).unwrap();
        let file = Backup::take(&s, &ABBREVIATIONS).unwrap().write("", "");
        // What a version without scopes reads: nothing for typing English.
        let root = Json::read(&file).unwrap();
        let Some(Json::List(known)) = root.get("windows").and_then(|w| w.get("macros")) else { panic!() };
        assert_eq!(known.len(), 2);
        let mut there = other();
        let mut steps = into(&mut there, &file).unwrap();
        assert_eq!(crate::store::macro_table(&there).unwrap(), table);
        assert_eq!(undo(&mut there, &mut steps).unwrap(), 0);
        assert_eq!(there.values, other().values);
        let odd = file.replace("\"vietnamese\"", "\"sometimes\"");
        assert!(odd != file && read(&odd).is_err());
    }

    #[test]
    fn learned_words_go_only_when_asked_for() {
        let mut data = Backup::take(&mine(), &ABBREVIATIONS).unwrap();
        assert!(!data.write("", "").contains("learned"));
        data.learned = Some("timsen-personal 1\n1\t4\tgemini\n2\t2\tđi\thọc\n".into());
        assert_eq!(read(&data.write("", "")).unwrap().learned, data.learned);
        assert!(into(&mut mine(), &data.write("", "")).unwrap().is_empty());
        data.learned = Some(String::new());
        assert!(read(&data.write("", "")).unwrap().learned.is_none());
        for good in ["timsen-personal 1\\n", "timsen-personal 1\\n01\\t+4\\tgemini\\n1\\t1099511627776\\ta\\n"] {
            assert!(read(&windows(&format!("\"learned\":\"{good}\""))).unwrap().learned.is_some());
        }
        for bad in [
            "\"hello\"",
            "{}",
            "1",
            "null",
            "\"timsen-personal 12\\n\"",
            "\"timsen-personal 1\\n1\\tx\\tgemini\\n\"",
            "\"timsen-personal 1\\n2\\t1\\tgemini\\n\"",
            "\"timsen-personal 1\\n1\\t1\\tgem\"",
            "\"timsen-personal 1\\n\\n\"",
            "\"timsen-personal 1\\n1\\t4\\u0000\\tgemini\\n\"",
            "\"timsen-personal 1\\n1\\t\\tgemini\\n\"",
            "\"timsen-personal 1\\n1\\t++4\\tgemini\\n\"",
            "\"timsen-personal 1\\n1\\t1099511627777\\tgemini\\n\"",
        ] {
            assert!(read(&windows(&format!("\"learned\":{bad}"))).is_err(), "{bad}");
        }
    }
}
