//! What a save writes and what Undo puts back. The registry itself is behind a trait, so this is
//! tested on Linux.

use crate::keys::{self, CAPITALS, LINE_START, OLD_LINE_START};
use crate::macros;
use crate::words::{CAPITALS_COMMAND, ONE_CAPITALS_COMMAND};
use std::io::{Error, ErrorKind, Result};

const SZ: u32 = 1;
const EXPAND_SZ: u32 = 2;
const DWORD: u32 = 4;
const MULTI_SZ: u32 = 7;

/// The key a value lives in.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Area {
    /// Software\NgoSen
    Main,
    /// Software\NgoSen\Macros: its own key, which app containers may not read.
    Macros,
}

/// A value as the registry holds it, so Undo puts back exactly what was there.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Value {
    pub kind: u32,
    pub data: Vec<u8>,
}

pub trait Registry {
    /// None when it is not there; an error when it cannot be read.
    fn read(&self, area: Area, name: &str) -> Result<Option<Value>>;
    /// None removes the value.
    fn write(&mut self, area: Area, name: &str, value: Option<&Value>) -> Result<()>;
}

impl Value {
    pub fn dword(n: u32) -> Value {
        Value { kind: DWORD, data: n.to_le_bytes().into() }
    }
    pub fn text(s: &str) -> Value {
        Value { kind: SZ, data: utf16(s) }
    }
    /// An empty string ends such a list for whoever reads it, so none goes in.
    pub fn list<S: AsRef<str>>(lines: &[S]) -> Value {
        let kept = lines.iter().map(AsRef::as_ref).filter(|l| !l.is_empty() && !l.contains('\0'));
        let mut data: Vec<u8> = kept.flat_map(utf16).collect();
        data.extend([0, 0]);
        Value { kind: MULTI_SZ, data }
    }
    pub fn as_dword(&self) -> Option<u32> {
        (self.kind == DWORD).then(|| self.data.as_slice().try_into().ok().map(u32::from_le_bytes)).flatten()
    }
    pub fn as_text(&self) -> Option<String> {
        matches!(self.kind, SZ | EXPAND_SZ).then(|| self.strings().next().unwrap_or_default())
    }
    pub fn as_list(&self) -> Option<Vec<String>> {
        (self.kind == MULTI_SZ).then(|| self.strings().take_while(|s| !s.is_empty()).collect())
    }
    fn strings(&self) -> impl Iterator<Item = String> {
        let units: Vec<u16> = self.data.as_chunks::<2>().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        units.split(|u| *u == 0).map(String::from_utf16_lossy).collect::<Vec<_>>().into_iter()
    }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect()
}

/// One value a save changed.
#[derive(Clone, Debug)]
pub struct Change {
    pub area: Area,
    pub name: &'static str,
    pub before: Option<Value>,
    /// What the save wrote: Undo is offered only while it is still there.
    pub after: Option<Value>,
}

/// The setting as one of its values, read as the input method reads it.
pub fn try_get(reg: &dyn Registry, name: &str) -> Result<&'static str> {
    let dword = |name: &str| reg.read(Area::Main, name).map(|v| v.and_then(|v| v.as_dword()));
    let Some(spec) = keys::spec(name) else { return Ok("") };
    if [CAPITALS, LINE_START].contains(&name) {
        let on = wingosen_typing::capital_options(dword(CAPITALS)?, dword(LINE_START)?, dword(OLD_LINE_START)?);
        let on = if name == CAPITALS { on.after_punctuation } else { on.start_of_text };
        return Ok(if on { "1" } else { "0" });
    }
    let stored = reg.read(Area::Main, name)?;
    let stored = stored.and_then(|v| if spec.dword { v.as_dword().map(|n| n.to_string()) } else { v.as_text() });
    Ok(spec.read(stored.as_deref(), dword(keys::SETTINGS_VERSION)?.is_some()))
}

/// The same to show: the default when it cannot be read.
pub fn get(reg: &dyn Registry, name: &str) -> &'static str {
    try_get(reg, name).unwrap_or_else(|_| keys::spec(name).map_or("", |s| s.default))
}

fn put(
    reg: &mut dyn Registry,
    done: &mut Vec<Change>,
    area: Area,
    name: &'static str,
    after: Option<Value>,
) -> Result<()> {
    // Read first: a value that cannot be read could not be put back either.
    let before = reg.read(area, name)?;
    reg.write(area, name, after.as_ref())?;
    done.push(Change { area, name, before, after });
    Ok(())
}

/// Saves several settings as one change, leaving out those that already hold the value. When one
/// cannot be written, those before it are put back.
pub fn save(reg: &mut dyn Registry, values: &[(&str, &str)]) -> Result<Vec<Change>> {
    let mut done = vec![];
    let all = values.iter().try_for_each(|(name, value)| {
        let known = keys::spec(name).and_then(|s| Some((s, s.values.iter().find(|v| *v == value)?)));
        let Some((spec, value)) = known else {
            return Err(Error::new(ErrorKind::InvalidInput, format!("{name}: {value} is not one of its values")));
        };
        if try_get(reg, spec.name)? == *value {
            return Ok(());
        }
        // Each switch decides alone from now on: the other keeps what it was under the one switch.
        if [CAPITALS, LINE_START].contains(&spec.name) {
            let other = if spec.name == CAPITALS { LINE_START } else { CAPITALS };
            let split = reg.read(Area::Main, LINE_START)?.and_then(|v| v.as_dword()).is_some();
            if !split {
                let was = Value::dword((try_get(reg, other)? == "1") as u32);
                put(reg, &mut done, Area::Main, other, Some(was))?;
            }
            let new = Value::dword((*value == "1") as u32);
            put(reg, &mut done, Area::Main, spec.name, Some(new))?;
            if reg.read(Area::Main, OLD_LINE_START)?.is_some() {
                put(reg, &mut done, Area::Main, OLD_LINE_START, None)?;
            }
            return Ok(());
        }
        let new = if spec.dword { Value::dword(value.parse().unwrap_or(0)) } else { Value::text(value) };
        put(reg, &mut done, Area::Main, spec.name, Some(new))
    });
    match all {
        Ok(()) => Ok(done),
        Err(e) => {
            let _ = undo(reg, &done);
            Err(e)
        }
    }
}

/// Saves a whole list (the macro table, the added words).
pub fn save_list<S: AsRef<str>>(
    reg: &mut dyn Registry,
    area: Area,
    name: &'static str,
    lines: &[S],
) -> Result<Vec<Change>> {
    let mut done = vec![];
    put(reg, &mut done, area, name, Some(Value::list(lines)))?;
    Ok(done)
}

/// Saves the macro table as one change, in the two parts it is stored in. The part kept apart goes first:
/// a macro that moves between them is in both for a moment, never in neither.
pub fn save_macros(reg: &mut dyn Registry, table: &[(String, String)]) -> Result<Vec<Change>> {
    let (lines, apart) = wingosen_typing::split_table(table);
    let mut done = vec![];
    let all = [(macros::TEMPLATES, apart), (macros::NAME, lines)].into_iter().try_for_each(|(name, part)| {
        if part.is_empty() && reg.read(Area::Macros, name)?.is_none() {
            return Ok(());
        }
        put(reg, &mut done, Area::Macros, name, Some(Value::list(&part)))
    });
    if let Err(e) = all {
        let _ = undo(reg, &done);
        return Err(e);
    }
    Ok(done)
}

/// Two saves one after the other as one, whose Undo goes back to before the first. When another save came
/// in between, only the later one.
pub fn join(first: &[Change], later: &[Change]) -> Vec<Change> {
    let same = |a: &Change, b: &Change| a.area == b.area && a.name == b.name;
    let mut all = later.to_vec();
    for f in first {
        match all.iter_mut().find(|l| same(l, f)) {
            Some(l) if l.before == f.after => l.before.clone_from(&f.before),
            Some(_) => return later.to_vec(),
            None => all.push(f.clone()),
        }
    }
    all
}

/// The saved macro table; an error when it cannot be read, which is not an empty one.
pub fn macro_table(reg: &dyn Registry) -> Result<Vec<(String, String)>> {
    let part = |name: &str| {
        let not_one = || Error::new(ErrorKind::InvalidData, format!("{name} is not a list"));
        reg.read(Area::Macros, name)?.map_or(Ok(vec![]), |v| v.as_list().ok_or_else(not_one))
    };
    Ok(wingosen_typing::parse_table(&wingosen_typing::join_table(part(macros::NAME)?, &part(macros::TEMPLATES)?)))
}

/// A saved list; empty when there is none.
pub fn list(reg: &dyn Registry, area: Area, name: &str) -> Vec<String> {
    reg.read(area, name).ok().flatten().and_then(|v| v.as_list()).unwrap_or_default()
}

/// Whether every value is still the one the save wrote: the tray menu may have saved since.
pub fn still_saved(reg: &dyn Registry, changes: &[Change]) -> bool {
    changes.iter().all(|c| reg.read(c.area, c.name).is_ok_and(|now| now == c.after))
}

/// Puts back exactly what was there before, unset included.
pub fn undo(reg: &mut dyn Registry, changes: &[Change]) -> Result<()> {
    changes.iter().rev().try_for_each(|c| reg.write(c.area, c.name, c.before.as_ref()))
}

/// A choice from the tray menu: `value` None flips the setting. Returns what changed.
pub fn menu(reg: &mut dyn Registry, name: &str, value: Option<&str>) -> Result<Vec<Change>> {
    if value.is_none()
        && let Some(old) = [CAPITALS, OLD_LINE_START].into_iter().find(|n| *n == name)
    {
        // The menu of an input method from before the merge: on only at 1, each its own value.
        let on = reg.read(Area::Main, old)?.and_then(|v| v.as_dword()) == Some(1);
        let mut done = vec![];
        put(reg, &mut done, Area::Main, old, Some(Value::dword(!on as u32)))?;
        return Ok(done);
    }
    if [CAPITALS_COMMAND, ONE_CAPITALS_COMMAND].contains(&name) {
        // One item for both: off when either is on. The older menu shows only the first of them.
        let lines = name == CAPITALS_COMMAND && try_get(reg, LINE_START)? == "1";
        let on = lines || try_get(reg, CAPITALS)? == "1";
        let value = if on { "0" } else { "1" };
        return save(reg, &[(CAPITALS, value), (LINE_START, value)]);
    }
    let value = match value {
        Some(v) => v,
        None if try_get(reg, name)? == "0" => "1",
        None => "0",
    };
    save(reg, &[(name, value)])
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    #[derive(Default)]
    struct Fake {
        values: BTreeMap<(Area, String), Value>,
        /// Refuses to write this one.
        locked: &'static str,
        /// Refuses to be read.
        closed: bool,
    }
    impl Registry for Fake {
        fn read(&self, area: Area, name: &str) -> Result<Option<Value>> {
            if self.closed {
                return Err(ErrorKind::PermissionDenied.into());
            }
            Ok(self.values.get(&(area, name.into())).cloned())
        }
        fn write(&mut self, area: Area, name: &str, value: Option<&Value>) -> Result<()> {
            if name == self.locked {
                return Err(ErrorKind::PermissionDenied.into());
            }
            match value {
                Some(v) => self.values.insert((area, name.into()), v.clone()),
                None => self.values.remove(&(area, name.into())),
            };
            Ok(())
        }
    }
    fn with(values: &[(&str, Value)]) -> Fake {
        Fake {
            values: values.iter().map(|(n, v)| ((Area::Main, n.to_string()), v.clone())).collect(),
            ..Fake::default()
        }
    }
    fn marked() -> Fake {
        with(&[(keys::SETTINGS_VERSION, Value::dword(1))])
    }

    #[test]
    fn a_value_of_the_wrong_type_counts_as_unset() {
        let reg = with(&[
            ("InputMethod", Value::dword(1)),
            ("ModernStyle", Value::text("0")),
            ("SettingsVersion", Value::text("1")),
        ]);
        assert_eq!(get(&reg, "InputMethod"), "Telex");
        assert_eq!(get(&reg, "ModernStyle"), "1");
        // The mark is one only as a DWORD.
        assert_eq!(get(&reg, "FixTypos"), "1");
        assert_eq!(get(&marked(), "FixTypos"), "0");
    }

    #[test]
    fn undo_puts_back_the_very_bytes_and_unset() {
        // As another program may write it: no closing zero, another case.
        let odd = Value { kind: EXPAND_SZ, data: utf16("vni")[..6].to_vec() };
        let mut reg = with(&[("InputMethod", odd.clone()), ("SettingsVersion", Value::dword(1))]);
        assert_eq!(get(&reg, "InputMethod"), "VNI");
        let done = save(&mut reg, &[("InputMethod", "Telex"), ("FixTypos", "1")]).unwrap();
        assert_eq!((get(&reg, "InputMethod"), get(&reg, "FixTypos")), ("Telex", "1"));
        assert!(still_saved(&reg, &done));
        undo(&mut reg, &done).unwrap();
        assert_eq!(reg.read(Area::Main, "InputMethod").unwrap(), Some(odd));
        assert_eq!(reg.read(Area::Main, "FixTypos").unwrap(), None);
        assert!(!still_saved(&reg, &done));
    }

    #[test]
    fn saving_the_value_in_use_writes_nothing() {
        let mut reg = marked();
        assert!(save(&mut reg, &[("ModernStyle", "1")]).unwrap().is_empty());
        assert_eq!(reg.values.len(), 1);
        assert!(save(&mut reg, &[("ModernStyle", "2")]).is_err());
        assert!(save(&mut reg, &[("Nonsense", "1")]).is_err());
    }

    #[test]
    fn a_refused_write_puts_back_the_ones_before_it() {
        let mut reg = marked();
        reg.locked = "ConvertTo";
        assert!(save(&mut reg, &[("ConvertFrom", "VIQR"), ("ConvertTo", "VISCII")]).is_err());
        assert_eq!(reg.values.len(), 1);
    }

    #[test]
    fn a_setting_that_cannot_be_read_is_not_taken_as_saved() {
        let mut reg = marked();
        reg.closed = true;
        assert_eq!(get(&reg, "InputMethod"), "Telex");
        assert!(save(&mut reg, &[("InputMethod", "Telex")]).is_err());
        assert!(menu(&mut reg, "Macros", None).is_err());
    }

    #[test]
    fn a_capital_switch_saved_alone_leaves_the_other_as_it_was() {
        let both = |reg: &Fake| (get(reg, CAPITALS), get(reg, LINE_START));
        // As the one switch wrote them: both on, by either value.
        for old in [CAPITALS, OLD_LINE_START] {
            for (name, after) in [(CAPITALS, ("0", "1")), (LINE_START, ("1", "0"))] {
                let mut reg = with(&[(old, Value::dword(1))]);
                assert_eq!(both(&reg), ("1", "1"));
                let done = save(&mut reg, &[(name, "0")]).unwrap();
                assert_eq!(both(&reg), after, "{old}, {name}");
                undo(&mut reg, &done).unwrap();
                assert_eq!((both(&reg), reg.values.len()), (("1", "1"), 1));
            }
        }
        for (name, after) in [(CAPITALS, ("1", "0")), (LINE_START, ("0", "1"))] {
            let mut reg = Fake::default();
            save(&mut reg, &[(name, "1")]).unwrap();
            assert_eq!(both(&reg), after);
            menu(&mut reg, CAPITALS_COMMAND, None).unwrap();
            assert_eq!(both(&reg), ("0", "0"));
            menu(&mut reg, CAPITALS_COMMAND, None).unwrap();
            assert_eq!(both(&reg), ("1", "1"));
        }
        // The menu of an app opened before the upgrade shows it off here.
        let mut reg = Fake::default();
        save(&mut reg, &[(LINE_START, "1")]).unwrap();
        menu(&mut reg, ONE_CAPITALS_COMMAND, None).unwrap();
        assert_eq!(both(&reg), ("1", "1"));
        menu(&mut reg, ONE_CAPITALS_COMMAND, None).unwrap();
        assert_eq!(both(&reg), ("0", "0"));
    }

    #[test]
    fn the_capital_switches_take_the_old_value_with_them() {
        let mut reg = with(&[(OLD_LINE_START, Value::dword(1)), ("SettingsVersion", Value::dword(1))]);
        assert_eq!(get(&reg, CAPITALS), "1");
        let done = save(&mut reg, &[(CAPITALS, "0")]).unwrap();
        assert_eq!(get(&reg, CAPITALS), "0");
        assert!(still_saved(&reg, &done));
        // An older menu writes the old value again: Undo is withdrawn.
        reg.write(Area::Main, OLD_LINE_START, Some(&Value::dword(1))).unwrap();
        assert!(!still_saved(&reg, &done));
        undo(&mut reg, &done).unwrap();
        assert_eq!(reg.read(Area::Main, OLD_LINE_START).unwrap(), Some(Value::dword(1)));
        assert_eq!(reg.read(Area::Main, CAPITALS).unwrap(), None);
        assert_eq!(get(&reg, CAPITALS), "1");
    }

    #[test]
    fn the_menu_flips_what_is_stored() {
        let mut reg = marked();
        menu(&mut reg, "Macros", None).unwrap();
        assert_eq!(get(&reg, "Macros"), "0");
        menu(&mut reg, "Macros", None).unwrap();
        assert_eq!(get(&reg, "Macros"), "1");
        menu(&mut reg, "InputMethod", Some("VNI")).unwrap();
        assert_eq!(get(&reg, "InputMethod"), "VNI");
        assert!(menu(&mut reg, "InputMethod", Some("VNI")).unwrap().is_empty());
        menu(&mut reg, CAPITALS_COMMAND, None).unwrap();
        assert_eq!(get(&reg, CAPITALS), "1");
        // Before the merge each menu item had its own value, and neither touched the other.
        menu(&mut reg, OLD_LINE_START, None).unwrap();
        menu(&mut reg, CAPITALS, None).unwrap();
        assert_eq!(reg.read(Area::Main, CAPITALS).unwrap(), Some(Value::dword(0)));
        assert_eq!(reg.read(Area::Main, OLD_LINE_START).unwrap(), Some(Value::dword(1)));
    }

    #[test]
    fn a_list_reads_back_without_what_would_end_it() {
        let mut reg = marked();
        let done = save_list(&mut reg, Area::Macros, "Table", &["vn\tViệt Nam", "", "a\0b", "->\t→"]).unwrap();
        let read = reg.read(Area::Macros, "Table").unwrap().unwrap();
        assert_eq!(read.as_list().unwrap(), ["vn\tViệt Nam", "->\t→"]);
        assert!(still_saved(&reg, &done));
        save_list(&mut reg, Area::Macros, "Table", &[] as &[&str]).unwrap();
        assert_eq!(reg.read(Area::Macros, "Table").unwrap().unwrap().as_list().unwrap().len(), 0);
    }

    #[test]
    fn macros_of_several_lines_are_kept_apart_from_the_table() {
        let all = |list: &[(&str, &str)]| -> Vec<(String, String)> {
            list.iter().map(|(k, t)| (k.to_string(), t.to_string())).collect()
        };
        let mut reg = marked();
        save_macros(&mut reg, &all(&[("vn", "Việt Nam")])).unwrap();
        assert!(reg.read(Area::Macros, "Templates").unwrap().is_none(), "nothing to keep apart, nothing written");
        let table = all(&[("mau", "một\n\nhai 😀"), ("vn", "Việt Nam"), ("dai", &"x".repeat(501))]);
        let done = save_macros(&mut reg, &table).unwrap();
        assert_eq!(list(&reg, Area::Macros, "Table"), ["vn\tViệt Nam"]);
        assert_eq!(macro_table(&reg).unwrap(), table);
        assert!(still_saved(&reg, &done));
        undo(&mut reg, &done).unwrap();
        assert_eq!(macro_table(&reg).unwrap(), all(&[("vn", "Việt Nam")]));

        // Two saves, one Undo.
        let first = save_macros(&mut reg, &all(&[("vn", "một\nhai")])).unwrap();
        let later = save_macros(&mut reg, &all(&[("vn", "ba")])).unwrap();
        let both = join(&first, &later);
        assert!(still_saved(&reg, &both));
        undo(&mut reg, &both).unwrap();
        assert_eq!(macro_table(&reg).unwrap(), all(&[("vn", "Việt Nam")]));
        assert_eq!(join(&later, &later)[0].before, later[0].before, "not one after the other");
        reg.values.retain(|k, _| k.1 != "Templates");

        // Refused halfway, nothing changed.
        reg.locked = "Table";
        assert!(save_macros(&mut reg, &table).is_err());
        assert!(reg.read(Area::Macros, "Templates").unwrap().is_none());
        reg.closed = true;
        assert!(macro_table(&reg).is_err());
    }
}
