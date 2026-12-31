//! The settings window and the input method share
//! `settings/keys.tsv`. These checks keep the Rust side in step with it:
//! every key is read, and the defaults match the core's.

use wingosen_typing::{INPUT_METHODS, TypingSettings};

struct Key {
    name: String,
    kind: String,
    default: String,
    values: Vec<String>,
}

fn keys() -> Vec<Key> {
    let text = include_str!("../../../settings/keys.tsv");
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let f: Vec<&str> = l.split('\t').collect();
            assert_eq!(f.len(), 4, "four tab-separated fields: {l:?}");
            Key {
                name: f[0].to_string(),
                kind: f[1].to_string(),
                default: f[2].to_string(),
                values: f[3].split('|').map(str::to_string).collect(),
            }
        })
        .collect()
}

fn key(name: &str) -> Key {
    keys().into_iter().find(|k| k.name == name).unwrap_or_else(|| panic!("{name} missing"))
}

const CONFIG: &str = include_str!("../../wingosen-tsf/src/config.rs");
const TRAY: &str = include_str!("../../ngosen-tray/src/app.rs");
/// Settings only the tray program reads.
const TRAY_ONLY: &[&str] = &["UpdateCheck"];

#[test]
fn every_key_is_read_by_the_input_method() {
    for k in keys() {
        let reader = if TRAY_ONLY.contains(&k.name.as_str()) { TRAY } else { CONFIG };
        assert!(reader.contains(&format!("w!(\"{}\")", k.name)), "{} is not read", k.name);
        assert!(matches!(k.kind.as_str(), "string" | "dword"), "{}: type {}", k.name, k.kind);
        assert!(k.values.contains(&k.default), "{}: default not among its values", k.name);
    }
}

#[test]
fn input_methods_are_the_cores_that_a_us_layout_can_type() {
    let k = key("InputMethod");
    // The French VNI preset needs é, è, ç, à, which the US layout the
    // profile keeps never types; config.rs refuses it.
    let typable: Vec<String> =
        INPUT_METHODS.iter().filter(|m| !m.starts_with("VNI B")).map(|m| m.to_string()).collect();
    assert_eq!(k.values, typable);
    // The tray and the input method take the same ones.
    let taken: Vec<String> = wingosen_typing::input_methods().map(str::to_string).collect();
    assert_eq!(taken, k.values);
    assert_eq!(k.default, TypingSettings::default().input_method);
}

#[test]
fn modern_style_default_matches_the_core() {
    let k = key("ModernStyle");
    let on = TypingSettings::default().modern_tone_place;
    assert_eq!(k.default, if on { "1" } else { "0" });
}

#[test]
fn restore_default_matches_the_core() {
    let k = key("AutoNonVnRestore");
    assert_eq!(k.values, ["1", "0"]);
    let on = TypingSettings::default().restore_non_vietnamese;
    assert_eq!(k.default, if on { "1" } else { "0" });
}

#[test]
fn extra_keys_are_dropped_until_0_as_in_the_core() {
    let k = key("DropExtraKeys");
    assert_eq!(k.values, ["1", "0"]);
    assert_eq!(k.default, if TypingSettings::default().drops_extra_keys { "1" } else { "0" });
    assert!(CONFIG.contains("settings.drops_extra_keys = dword_value(&w!(\"DropExtraKeys\")) != Some(0);"));
}

#[test]
fn short_typing_and_preferring_english_are_off_until_1_as_in_the_core() {
    let core = TypingSettings::default();
    for (name, field, on) in [
        ("ShortFinals", "short_finals", core.short_finals),
        ("ShortOnsets", "short_onsets", core.short_onsets),
        ("PreferEnglish", "prefers_english", core.prefers_english),
    ] {
        let k = key(name);
        assert_eq!(k.values, ["1", "0"]);
        assert_eq!(k.default, if on { "1" } else { "0" });
        assert!(CONFIG.contains(&format!("settings.{field} = dword_value(&w!(\"{name}\")) == Some(1);")), "{name}");
    }
}

#[test]
fn w_and_bracket_values_are_the_linux_names_with_the_cores_defaults() {
    use wingosen_typing::{BracketMode, W2uMode, bracket_mode, w2u_mode};
    let w = key("W2U");
    let b = key("BracketTransform");
    assert_eq!(w.values, ["disabled", "non-start", "everywhere"]);
    assert_eq!(b.values, w.values);
    let modes: Vec<_> = w.values.iter().map(|v| w2u_mode(v)).collect();
    assert_eq!(modes, [Some(W2uMode::Disabled), Some(W2uMode::NonStart), Some(W2uMode::Everywhere)]);
    let modes: Vec<_> = b.values.iter().map(|v| bracket_mode(v)).collect();
    assert_eq!(modes, [Some(BracketMode::Disabled), Some(BracketMode::NonStart), Some(BracketMode::Everywhere)]);
    assert_eq!(w2u_mode(&w.default), Some(TypingSettings::default().w2u));
    assert_eq!(bracket_mode(&b.default), Some(TypingSettings::default().brackets));
    // As the Linux file spells them, and unknown values.
    assert_eq!(w2u_mode("Non-Start"), Some(W2uMode::NonStart));
    assert_eq!(w2u_mode("2"), None);
    assert_eq!(bracket_mode(""), None);
}

#[test]
fn raw_word_after_slash_is_on_unless_0_as_on_linux() {
    let k = key("RawWordAfterSlash");
    assert_eq!((k.kind.as_str(), k.default.as_str()), ("dword", "1"));
    assert_eq!(k.values, ["1", "0"]);
    // Nothing read yet: on.
    assert!(wingosen_typing::raw_after_slash_on());
}

#[test]
fn lock_word_key_values_mean_what_the_window_says() {
    use wingosen_typing::{TapKey, lock_word_key};
    let k = key("LockWordKey");
    assert_eq!(k.values, ["ctrl", "shift", "off"]);
    assert_eq!(lock_word_key(Some("ctrl")), Some(Some(TapKey::Ctrl)));
    assert_eq!(lock_word_key(Some("shift")), Some(Some(TapKey::Shift)));
    assert_eq!(lock_word_key(Some("off")), Some(None));
    // Unset reads as the table's default.
    assert_eq!(lock_word_key(None), lock_word_key(Some(&k.default)));
    // The window matches values without case; so does the input method.
    assert_eq!(lock_word_key(Some("Shift")), Some(Some(TapKey::Shift)));
    assert_eq!(lock_word_key(Some("alt")), None);
}

#[test]
fn tray_icon_values_mean_what_the_window_says() {
    use wingosen_typing::{tray_hidden, tray_letters};
    let k = key("TrayIcon");
    assert_eq!(k.values, ["colour", "letters", "hidden"]);
    assert!(!tray_letters(Some("colour")));
    assert!(tray_letters(Some("letters")));
    assert!(tray_letters(Some("Letters")));
    assert_eq!(tray_letters(None), tray_letters(Some(&k.default)));
    assert!(!tray_letters(Some("hidden")));
    assert!(tray_hidden(Some("hidden"), false));
    assert!(!tray_hidden(Some("hidden"), true), "ENG for both: the icon stays");
    assert!(tray_hidden(Some("Hidden"), false));
    assert!(!tray_hidden(Some("colour"), false));
    assert!(!tray_hidden(Some("letters"), false));
    assert_eq!(tray_hidden(None, false), tray_hidden(Some(&k.default), false));
}

#[test]
fn the_taskbar_shows_one_v() {
    use wingosen_typing::{button_only, mode_button_blank as blank, mode_button_wanted as button};
    // Windows 11 under Vietnamese: the icon on the taskbar, or the button in its place.
    assert!(!button(false, false, false, true, true));
    assert!(button(false, false, false, false, true), "the icon is still behind the arrow");
    assert!(button(false, false, false, true, false), "the program does not start with Windows");
    // Windows 10 under Vietnamese: the icon, wherever it is.
    assert!(!button(true, false, false, false, true));
    assert!(button(true, false, false, false, false), "the program is not running");
    // Under English, Windows would keep a V there that never turns to E.
    for windows_10 in [false, true] {
        for (placed, shown) in [(false, false), (false, true), (true, false), (true, true)] {
            assert!(button(windows_10, true, false, placed, shown));
            assert!(!blank(windows_10, false, placed, shown));
        }
        assert!(blank(windows_10, true, true, true), "the icon shows V and E");
        assert!(!blank(windows_10, true, true, false), "the button is the one V / E");
    }
    assert!(!blank(false, true, false, true), "the icon is still behind the arrow");
    // The one keyboard of an English language: the button, and no icon.
    assert!(button_only(true, true, false, true));
    assert!(!button_only(false, true, false, true), "Windows' own keyboard has no button");
    assert!(!button_only(true, false, false, true), "no app showed the button yet: the icon is all there is");
    assert!(!button_only(true, true, true, true), "off the list, only the icon can tell");
    assert!(!button_only(true, true, false, false), "the user turned the input indicator off");
    // Hidden: VIE alone.
    for windows_10 in [false, true] {
        assert!(!button(windows_10, false, true, true, true));
        assert!(!button(windows_10, false, true, false, false));
    }
}

#[test]
fn a_version_fits_a_window_property() {
    use wingosen_typing::{pack_version, unpack_version};
    for (v, text) in [((1, 9, 7), "1.9.7"), ((0, 0, 1), "0.0.1"), ((127, 255, 65535), "127.255.65535")] {
        let packed = pack_version(v.0, v.1, v.2).unwrap();
        assert!(packed <= i32::MAX as usize, "{text}: a 32-bit app reads the same");
        assert_eq!(unpack_version(packed), text);
    }
    assert_eq!(pack_version(0, 0, 0), None);
    assert_eq!(pack_version(128, 0, 0), None);
    assert_eq!(pack_version(1, 256, 0), None);
}

#[test]
fn macro_switches_mean_what_the_window_says() {
    use wingosen_typing::{capitalize_macros, chat_shorthand_on, macros_on};
    let switches: [(&str, fn(Option<u32>) -> bool); 3] =
        [("Macros", macros_on), ("CapitalizeMacros", capitalize_macros), ("ChatShorthand", chat_shorthand_on)];
    for (name, read) in switches {
        let k = key(name);
        assert_eq!(k.values, ["1", "0"], "{name}");
        assert!(read(Some(1)), "{name}");
        assert!(!read(Some(0)), "{name}");
        // Unset reads as the table's default.
        assert_eq!(read(None), read(Some(k.default.parse().unwrap())), "{name}");
    }
}

#[test]
fn guess_settings_mean_what_the_window_says() {
    use wingosen_typing::{Fixing, GuessOptions, guess_options};
    let marks = key("GuessDiacritics");
    let fix = key("FixTypos");
    assert_eq!(marks.values, ["1", "0"]);
    assert_eq!(fix.values, ["1", "0"]);
    let table = guess_options(Some(marks.default.parse().unwrap()), Some(fix.default.parse().unwrap()));
    // Unset reads as the table's defaults, which are Linux's for new
    // installs: marks off, fixing off.
    assert_eq!(guess_options(None, None), table);
    assert_eq!(table, GuessOptions { marks: false, fixing: Fixing::Off });
    // On means the strongest level (one switch, no level).
    assert_eq!(guess_options(Some(0), Some(1)), GuessOptions::default());
    assert_eq!(GuessOptions::default().fixing, Fixing::Strong);
    assert_eq!(guess_options(Some(1), Some(0)), GuessOptions { marks: true, fixing: Fixing::Off });
    // Values the window does not offer read as its defaults.
    assert_eq!(guess_options(Some(2), Some(2)), table);
    // The level is no setting any more.
    assert!(keys().iter().all(|k| k.name != "GuessFixStrength"));
}

#[test]
fn fixing_misspellings_is_on_unless_turned_off() {
    let k = key("FixMisspellings");
    assert_eq!((k.values, k.default.as_str()), (vec!["1".to_string(), "0".to_string()], "1"));
    use wingosen_typing::fix_misspellings;
    assert!(fix_misspellings(None) && fix_misspellings(Some(1)) && fix_misspellings(Some(2)));
    assert!(!fix_misspellings(Some(0)));
}

#[test]
fn learning_settings_mean_what_the_window_says() {
    use wingosen_typing::{keep_after, learn_on};
    let learn = key("LearnDiacritics");
    let keep = key("KeepAfter");
    assert_eq!(learn.values, ["1", "0"]);
    assert_eq!(keep.values, ["1", "2", "3"]);
    // Unset reads as the table's defaults, which are Linux's: learning on,
    // a word stays as typed after it is put back twice.
    assert_eq!(learn_on(None), learn_on(Some(learn.default.parse().unwrap())));
    assert!(learn_on(None));
    assert_eq!(keep_after(None), keep.default.parse::<u8>().unwrap());
    for v in &keep.values {
        assert_eq!(keep_after(Some(v.parse().unwrap())), v.parse::<u8>().unwrap());
    }
    assert!(!learn_on(Some(0)));
}

#[test]
fn the_window_calls_the_functions_the_dll_exports() {
    // Forgetting and converting go through the DLL, which holds the files' lock.
    let lib = include_str!("../../wingosen-tsf/src/lib.rs");
    let window = include_str!("../../ngosen-settings/src/dll.rs");
    for (name, args) in [
        ("NgoSenForgetLearned", ""),
        ("NgoSenLearnedWords", "out: *mut u16, cap: i32"),
        ("NgoSenForgetWord", "text: *const u16, len: i32"),
        ("NgoSenLearnedText", "out: *mut u16, cap: i32"),
        ("NgoSenTakeInLearned", "text: *const u16, len: i32"),
    ] {
        assert!(lib.contains(&format!("extern \"system\" fn {name}({args}) -> i32")), "{name}");
        assert!(window.contains(&format!("s!(\"{name}\")")), "{name}");
    }
    assert!(lib.contains("extern \"system\" fn NgoSenConvertText("));
    assert!(window.contains("s!(\"NgoSenConvertText\")"));
}

#[test]
fn the_check_page_reads_the_focus_line_the_input_method_writes() {
    // ngosen-settings takes each app's last "focus: document yes|no, ..."
    // line from the log for the copied report.
    let service = include_str!("../../wingosen-tsf/src/service.rs");
    let page = include_str!("../../ngosen-settings/src/machine.rs");
    assert!(service.contains("\"focus: document {}, context {}, "), "the focus line changed");
    assert!(page.contains("\"focus: document yes, context yes,\""), "machine.rs no longer matches the focus line");
    assert!(service.contains("fn yes_no(b: bool) -> &'static str"), "yes_no writes yes|no");
}

#[test]
fn convert_keys_are_the_cores_charsets_and_defaults() {
    let from = key("ConvertFrom");
    let to = key("ConvertTo");
    assert_eq!(from.values, wingosen_typing::charsets());
    assert_eq!(to.values, from.values);
    let d = wingosen_typing::ConvertSettings::default();
    assert_eq!((from.default.as_str(), to.default.as_str()), (d.from.as_str(), d.to.as_str()));
    assert_eq!(key("ConvertCase").default, d.case.to_string());
    assert_eq!(key("ConvertStripDiacritics").default, if d.strip_diacritics { "1" } else { "0" });
}

#[test]
fn convert_hotkey_values_are_the_keys_the_input_method_knows() {
    use wingosen_typing::{ConvertKey, convert_key};
    let k = key("ConvertHotkey");
    let keys: Vec<_> = k.values.iter().map(|v| convert_key(Some(v))).collect();
    assert_eq!(keys, [None, Some(ConvertKey::CtrlShiftF9), Some(ConvertKey::CtrlAltF9)]);
    assert_eq!(convert_key(Some(&k.default)), None);
}

#[test]
fn capital_switches_read_as_one_until_the_second_is_written() {
    use wingosen_typing::{CapitalOptions, capital_options};
    let of = |after_punctuation, start_of_text| CapitalOptions { after_punctuation, start_of_text };
    // Settings from up to 1.7: either value turned on both.
    assert_eq!(capital_options(None, None, None), of(false, false));
    assert_eq!(capital_options(Some(1), None, None), of(true, true));
    assert_eq!(capital_options(Some(0), None, Some(0)), of(false, false));
    assert_eq!(capital_options(Some(0), None, Some(1)), of(true, true));
    // Then each on its own, and the older value counts for nothing.
    assert_eq!(capital_options(Some(1), Some(0), Some(1)), of(true, false));
    assert_eq!(capital_options(None, Some(1), None), of(false, true));
    assert_eq!(capital_options(None, Some(0), Some(1)), of(false, false));
    for name in ["AutoCapitalizeAfterPunctuation", "CapitalizeLineStart"] {
        assert_eq!(key(name).default, "0");
    }
    // The window keeps the older one out.
    assert!(keys().iter().all(|k| k.name != "CapitalizeStartOfText"));
}

#[test]
fn output_charsets_are_ones_the_core_knows() {
    let k = key("OutputCharset");
    let offered: Vec<String> = wingosen_typing::OUTPUT_CHARSETS.iter().map(|c| c.to_string()).collect();
    assert_eq!(k.values, offered);
    assert_eq!(k.default, TypingSettings::default().output_charset);
    let known = wingosen_typing::charsets();
    for c in wingosen_typing::OUTPUT_CHARSETS {
        assert!(known.iter().any(|k| k == c), "{c} is not a core charset name");
    }
}
