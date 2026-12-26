//! The settings and their values, from the table the input method follows too.

use std::sync::LazyLock;

pub struct Spec {
    pub name: &'static str,
    pub dword: bool,
    pub default: &'static str,
    pub values: Vec<&'static str>,
}

/// Every setting, in the table's order.
pub static ALL: LazyLock<Vec<Spec>> = LazyLock::new(|| {
    include_str!("../../../settings/keys.tsv")
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            Spec { name: f[0], dword: f[1] == "dword", default: f[2], values: f[3].split('|').collect() }
        })
        .collect()
});

/// Capitals after a sentence. Until LINE_START is written it covers the start of a line too, as the
/// input method reads it (`wingosen_typing::capital_options`).
pub const CAPITALS: &str = "AutoCapitalizeAfterPunctuation";
/// Capitals at the start of a line. A name of its own: OLD_LINE_START means both here.
pub const LINE_START: &str = "CapitalizeLineStart";
/// The second switch of the first versions; at 1 it turns both on until LINE_START is written.
pub const OLD_LINE_START: &str = "CapitalizeStartOfText";
/// Set by the installer once these two are written out: unset before that means on
/// (wingosen-tsf, config::default_was_on).
pub const SETTINGS_VERSION: &str = "SettingsVersion";
pub const SPELLED_OUT: [&str; 2] = ["ChatShorthand", "FixTypos"];

pub fn spec(name: &str) -> Option<&'static Spec> {
    ALL.iter().find(|s| s.name == name)
}

impl Spec {
    /// One of the values, compared without case as the input method does.
    pub fn known(&self, value: &str) -> Option<&'static str> {
        let value = value.to_lowercase();
        self.values.iter().copied().find(|v| v.to_lowercase() == value)
    }

    /// What the setting means: `stored` is None when unset or of the wrong type, `marked` whether
    /// SETTINGS_VERSION is there.
    pub fn read(&self, stored: Option<&str>, marked: bool) -> &'static str {
        match stored {
            None if !marked && SPELLED_OUT.contains(&self.name) => "1",
            None => self.default,
            Some(v) => self.known(v).unwrap_or(self.default),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_value_as_the_input_method_does() {
        let method = spec("InputMethod").unwrap();
        assert_eq!(method.read(None, true), "Telex");
        assert_eq!(method.read(Some("vni"), true), "VNI");
        assert_eq!(method.read(Some("nonsense"), true), "Telex");
        assert_eq!(spec("ConvertFrom").unwrap().read(Some("unicode TỔ HỢP"), true), "Unicode tổ hợp");
    }

    #[test]
    fn unset_before_the_installer_marked_it_is_on() {
        let fix = spec("FixTypos").unwrap();
        assert_eq!((fix.read(None, false), fix.read(None, true)), ("1", "0"));
        assert_eq!(fix.read(Some("0"), false), "0");
        assert_eq!(spec("GuessDiacritics").unwrap().read(None, false), "0");
    }
}
