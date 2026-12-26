//! Backup files of the Linux editions (fcitx5 and IBus write the same kind), turned into what this
//! version keeps.

use crate::backup::{self, Backup, DAMAGED, NEWER, SPELLED_OUT, covered, is_learned, take_kept};
use crate::json::Json;
use crate::keys::{self, CAPITALS, LINE_START, Spec};
use std::collections::{BTreeMap, BTreeSet};
use wingosen_typing::dictionary_word;

const NAMES: [&str; 14] = [
    "config",
    "macros",
    "keymaps",
    "rules",
    "switches",
    "emoji_words",
    "emoji_apps",
    "teencode_apps",
    "suggest_apps",
    "latex_apps",
    "dictionary",
    "dictionary_added",
    "learned",
    "kept_shorthand",
];

/// When a macro expands there; one without a scope has the first.
const SCOPES: [&str; 3] = ["Both", "Vietnamese", "English"];

/// The setting's name on Linux.
fn linux_name(name: &str) -> &str {
    match name {
        "Macros" => "EnableMacro",
        "CapitalizeMacros" => "CapitalizeMacro",
        "LockWordKey" => "LockWordModifier",
        "TrayIcon" => "TrayIconKind",
        "ConvertHotkey" => "ConvertKey",
        LINE_START => "CapitalizeStartOfText",
        same => same,
    }
}

/// Linux values and what they are here, for the settings whose values differ.
fn values(name: &str) -> Option<&'static [(&'static str, &'static str)]> {
    Some(match name {
        "LockWordKey" => &[("Ctrl", "ctrl"), ("Shift", "shift"), ("Disabled", "off")],
        "TrayIcon" => &[("Colour icon", "colour"), ("V / E", "letters")],
        // Only 1.15 to 1.17 wrote it; the last two became "Three times" there.
        "KeepAfter" => &[("Once", "1"), ("Two times", "2"), ("Three times", "3"), ("Five times", "3"), ("Never", "3")],
        "ConvertCase" => {
            &[("Keep", "0"), ("UPPER CASE", "1"), ("lower case", "2"), ("Sentence case", "3"), ("Title Case", "4")]
        }
        "ConvertHotkey" => &[("", "off"), ("Control+Shift+F9", "ctrl+shift+f9"), ("Control+Alt+F9", "ctrl+alt+f9")],
        _ => return None,
    })
}

/// Misspellings earlier versions had in their dictionary. A file holds the dictionary of its day, and
/// as added words these would never be corrected again.
const DROPPED: &str = "aỏi biêt bìh côt gém gềnh hũu kcách kgông khyển lâp lưc môt mộl nghiênh nghoèo nghuếch ngèo ngẹt ngệch ngịu nhiêt quuyết quạp sgần thữc tiẻn tryền têt viêc viọng đôc đẵ ũu";

const MY_WORDS: &str = "ngosen-my-words 1";

fn damaged<T>() -> Result<T, String> {
    Err(DAMAGED.into())
}
fn text(e: &Json) -> Result<&str, String> {
    e.scalar().ok_or(DAMAGED.into())
}
fn list<'a>(parent: &'a Json, name: &str) -> Result<Option<&'a Vec<Json>>, String> {
    match parent.get(name) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::List(all)) => Ok(Some(all)),
        _ => damaged(),
    }
}
fn map<'a>(parent: &'a Json, name: &str) -> Result<Option<&'a Json>, String> {
    match parent.get(name) {
        None | Some(Json::Null) => Ok(None),
        Some(e @ Json::Map(_)) => Ok(Some(e)),
        _ => damaged(),
    }
}
fn string<'a>(parent: &'a Json, name: &str) -> Result<Option<&'a str>, String> {
    match parent.get(name) {
        None | Some(Json::Null) => Ok(None),
        Some(Json::Text(s)) => Ok(Some(s)),
        _ => damaged(),
    }
}

/// None when the file is not a backup of a Linux edition. `bundled`: the spelling dictionary.
pub fn read(root: &Json, abbreviations: &[&str], bundled: &str) -> Result<Option<Backup>, String> {
    if !NAMES.iter().any(|n| root.get(n).is_some()) {
        return Ok(None);
    }
    if let Some(meta) = root.get("meta") {
        if !matches!(meta, Json::Map(_)) {
            return damaged();
        }
        // Emoji words or learned words to share, not a backup.
        if meta.get("kind").is_some() {
            return Ok(None);
        }
        if let Some(version) = meta.get("version") {
            match version.scalar().and_then(|v| v.parse::<i32>().ok()) {
                Some(1) => {}
                Some(2..) => return Err(NEWER.into()),
                _ => return damaged(),
            }
        }
    }
    let mut data = Backup { from_linux: true, ..Backup::default() };
    if let Some(config) = map(root, "config")? {
        let ibus = root.get("meta").and_then(|m| m.get("edition")).and_then(Json::scalar) == Some("ibus");
        read_settings(config, ibus, &mut data);
    }
    if let Some(all) = list(root, "macros")? {
        // Typing English there is another keyboard here, where no macro expands: left in, such a macro
        // would expand while typing Vietnamese.
        let english = |m: &&Json| m.get("Scope").and_then(Json::scalar) == Some("English");
        // A damaged entry stops the whole file, whichever kind it is.
        backup::macros(all, "Key", "Value", &mut 0)?;
        let scope = |m: &Json| m.get("Scope").is_none_or(|s| s.scalar().is_some_and(|s| SCOPES.contains(&s)));
        if !all.iter().all(scope) {
            return damaged();
        }
        data.english_macros = all.iter().filter(english).count();
        let usable = backup::macros(all.iter().filter(|m| !english(m)), "Key", "Value", &mut data.skipped)?;
        // Empty there says nothing about the table here.
        data.macros = Some(usable).filter(|m| !m.is_empty());
    }
    read_words(root, bundled, &mut data)?;
    // The chat abbreviations turned off there. A file without them leaves the ones here.
    if let Some(all) = list(root, "kept_shorthand")? {
        let kept = all.iter().map(text).collect::<Result<Vec<_>, _>>()?;
        take_kept(&kept, abbreviations, &mut data);
    }
    if data.is_empty() {
        return Err(format!(
            "Tệp này của Ngó Sen trên Linux, không có gì bản Windows dùng được. Chưa đổi gì.{}",
            crate::macros::english_only(data.english_macros)
        ));
    }
    Ok(Some(data))
}

fn read_settings(config: &Json, ibus: bool, data: &mut Backup) {
    let mut found = BTreeMap::new();
    for spec in covered() {
        // Settings only Linux has are not counted: there are dozens.
        let mut e = config.get(linux_name(spec.name));
        if e.is_none() && spec.name == "LockWordKey" {
            // Its name up to 1.5, when it was off unless chosen.
            e = config.get("MacroSkipTriggerModifier").filter(|e| e.scalar() != Some("Disabled"));
        }
        let Some(e) = e else { continue };
        let text = if spec.name == "ConvertHotkey" { key(e) } else { e.scalar() };
        match text.and_then(|t| value(spec, t)) {
            Some(v) => _ = found.insert(spec.name, v),
            None => data.skipped += 1,
        }
    }
    // Files from before these were split, read as Linux upgrades them. One switch covered both kinds of
    // capitals there from settings version 6 to 14, whatever the file says of the other, and in IBus
    // files, which hold no version, until they have the other. A file from before both says nothing of lines.
    let version = config.get(keys::SETTINGS_VERSION).and_then(Json::scalar).and_then(|v| v.parse::<i32>().ok());
    if let Some(both) = found.get(CAPITALS).copied()
        && (version.is_some_and(|v| (6..15).contains(&v)) || (ibus && config.get(linux_name(LINE_START)).is_none()))
    {
        found.insert(LINE_START, both);
    }
    if config.get("FixTypos").is_none()
        && let Some(guess) = found.get("GuessDiacritics").copied()
    {
        found.extend([("FixTypos", guess), ("GuessDiacritics", "0")]);
    }
    if found.is_empty() {
        return;
    }
    // Linux writes every setting, changed or not. One at its default goes back to never changed and
    // follows the default.
    let kept = |s: &&Spec| {
        found.get(s.name).map(|v| (s.name, (*v != s.default || SPELLED_OUT.contains(&s.name)).then_some(*v)))
    };
    data.settings = Some(covered().filter_map(|s| kept(&s)).collect());
}

fn value(spec: &Spec, text: &str) -> Option<&'static str> {
    match values(spec.name) {
        Some(map) => map.iter().find(|p| p.0.eq_ignore_ascii_case(text)).map(|p| p.1),
        None => spec.known(if spec.dword { switch(text).unwrap_or(text) } else { text }),
    }
}

fn switch(text: &str) -> Option<&str> {
    match text.to_ascii_lowercase().as_str() {
        "true" => Some("1"),
        "false" => Some("0"),
        _ => Some(text),
    }
}

/// A list of keys, {"0": "Control+Shift+F9"}; empty text for none.
fn key(e: &Json) -> Option<&str> {
    match e {
        Json::Map(keys) => match &keys[..] {
            [] => Some(""),
            [one] => one.1.scalar(),
            _ => None,
        },
        _ => e.scalar(),
    }
}

/// The words the user added. The dictionary in the file is the whole spelling dictionary with their
/// changes.
fn read_words(root: &Json, bundled: &str, data: &mut Backup) -> Result<(), String> {
    let lines =
        |text: &str| text.lines().map(str::trim).filter(|l| !l.is_empty()).map(String::from).collect::<Vec<_>>();
    let mut words = BTreeSet::new();
    let mut skipped = 0;
    let mut add = |raw: &str, words: &mut BTreeSet<String>| {
        let word = dictionary_word(raw);
        skipped += word.is_none() as usize;
        let is = word.is_some();
        words.extend(word);
        is
    };
    let dictionary = string(root, "dictionary")?;
    if let Some(added) = list(root, "dictionary_added")? {
        for e in added {
            add(text(e)?, &mut words);
        }
    } else if let Some(dictionary) = dictionary {
        for line in lines(dictionary) {
            add(&line, &mut words);
        }
    }
    if !words.is_empty() {
        // Out of the added ones too: a dictionary edited in an earlier version keeps its misspellings.
        for word in bundled.lines().filter_map(dictionary_word).chain(DROPPED.split(' ').map(String::from)) {
            words.remove(&word);
        }
    }
    if let Some(learned) = map(root, "learned")? {
        let text = string(learned, "dictionary")?.unwrap_or("");
        if !text.is_empty() {
            if !is_learned(text) {
                return damaged();
            }
            data.learned = Some(text.into());
        }
        // The words the user added for Đoán dấu: one list does both here. Phrases have no place in it.
        let mine = lines(string(learned, "my_words")?.unwrap_or(""));
        if mine.first().is_some_and(|l| l != MY_WORDS) {
            return damaged();
        }
        let own = mine.iter().skip(1).filter(|w| add(w, &mut words)).count();
        // On Linux they count whether or not the dictionary is on.
        if own > 0 {
            data.settings.get_or_insert_default().insert("EnableDictionary", Some("1"));
        }
    }
    data.skipped += skipped;
    data.words = Some(words.into_iter().collect::<Vec<_>>()).filter(|w| !w.is_empty());
    Ok(())
}

/// The spelling lists the Linux editions shipped, which a backup of theirs holds whole beside the
/// user's own words: the list of the pinned core, and the one before core 1.21 replaced it, as
/// files made by older editions still carry that one.
pub const BUNDLED: &str = concat!(
    include_str!("../../wingosen-typing/data/vietnamese.cm.dict"),
    "\n",
    include_str!("../../wingosen-typing/data/vietnamese-1.20.cm.dict"),
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backup::tests::{ABBREVIATIONS, Fake};
    use crate::backup::{restore, undo};
    use crate::keys::OLD_LINE_START;
    use wingosen_typing::MAX_DICTIONARY_WORDS;

    const SAMPLE: &str = include_str!("../samples/linux-fcitx5-1.19.0.json");

    fn read(text: &str) -> Result<Backup, String> {
        Backup::read(text.as_bytes(), &ABBREVIATIONS, BUNDLED)
    }
    fn config(inside: &str) -> Backup {
        read(&format!("{{\"config\":{{{inside}}}}}")).unwrap()
    }
    fn setting(data: &Backup, name: &str) -> Option<Option<&'static str>> {
        data.settings.as_ref().and_then(|s| s.get(name).copied())
    }
    fn mine() -> Fake {
        let mut s = Fake::installed();
        s.text("InputMethod", "VIQR");
        for (name, n) in [("Log", 2), ("KeepAfter", 3), ("ChatShorthand", 0), ("CapitalizeStartOfText", 1)] {
            s.number(name, n);
        }
        s.list("Table", &["cty\tcông ty"]);
        s.list("DictionaryWords", &["khum", "zalo"]);
        s.kept = ["ko".to_string()].into();
        s
    }
    fn words(s: &Fake) -> String {
        s.lines("DictionaryWords").join(" ")
    }

    #[test]
    fn a_file_of_the_fcitx5_edition() {
        let mut data = read(SAMPLE).unwrap();
        let want = [
            ("InputMethod", Some("VNI")),
            ("ModernStyle", Some("0")),
            ("W2U", Some("everywhere")),
            ("BracketTransform", Some("non-start")),
            ("ShortFinals", None),
            ("AutoNonVnRestore", None),
            ("OutputCharset", Some("VNI Windows")),
            ("EnableDictionary", Some("1")),
            ("DoubleSpaceToPeriod", Some("1")),
            ("DoubleHyphenToEmDash", None),
            ("AutoCapitalizeAfterPunctuation", Some("1")),
            ("LockWordKey", Some("shift")),
            ("TrayIcon", Some("letters")),
            ("Macros", Some("0")),
            ("ChatShorthand", Some("1")),
            ("GuessDiacritics", Some("1")),
            ("FixTypos", Some("1")),
            ("LearnDiacritics", None),
            ("ConvertFrom", Some("VIQR")),
            ("ConvertCase", Some("4")),
            ("ConvertHotkey", Some("ctrl+shift+f9")),
        ];
        for (name, value) in want {
            assert_eq!(setting(&data, name), Some(value), "{name}");
        }
        assert_eq!(data.words.as_ref().unwrap().join(" "), "gemini tbong zalo");
        assert_eq!(
            data.learned.as_deref(),
            Some("timsen-personal 1\n1\t4\tgemini\n1\t3\tzalopay\n2\t2\tgemini\tzalopay\n")
        );
        // The phrase "Ngó Sen".
        assert_eq!((data.skipped, data.macros.as_ref().unwrap().len()), (1, 4));

        let (mut there, was) = (mine(), mine());
        let mut steps = restore(&mut there, &mut data, &ABBREVIATIONS).unwrap();
        assert_eq!((words(&there).as_str(), data.added), ("gemini khum tbong zalo", 2));
        assert_eq!((there.lines("Table").len(), there.kept.contains("ko")), (4, true));
        assert_eq!(
            (there.dword("KeepAfter"), there.dword("Log"), there.dword("ChatShorthand")),
            (Some(3), Some(2), Some(1))
        );
        assert_eq!((there.dword(CAPITALS), there.dword(OLD_LINE_START)), (Some(1), None));
        assert_eq!(data.summary(), "27 cài đặt, 4 gõ tắt, thêm 2 chữ của tôi");
        assert_eq!(undo(&mut there, &mut steps).unwrap(), 0);
        assert!(there.same(&was));
    }

    #[test]
    fn a_file_of_the_ibus_edition_as_installed() {
        let mut data = read(include_str!("../samples/linux-ibus-1.10.1.json")).unwrap();
        assert!(data.words.is_none() && data.macros.is_none() && data.learned.is_none() && data.skipped == 0);
        let set: Vec<_> = data.settings.as_ref().unwrap().iter().filter(|s| s.1.is_some()).map(|s| *s.0).collect();
        assert_eq!(set, ["AutoCapitalizeAfterPunctuation", "CapitalizeLineStart", "ChatShorthand", "FixTypos"]);
        assert_eq!(data.summary(), "24 cài đặt");
        let mut there = mine();
        restore(&mut there, &mut data, &ABBREVIATIONS).unwrap();
        assert_eq!((there.lines("DictionaryWords").len(), there.lines("Table").len()), (2, 1));
    }

    #[test]
    fn dictionaries_of_other_versions() {
        let file = |words: &str| format!("{{\"dictionary\":\"{}\"}}", words.replace('\n', "\\n"));
        let part: Vec<&str> = BUNDLED.lines().skip(500).chain(["biêt", "viêc", "môt"]).collect();
        assert!(read(&file(&part.join("\n"))).unwrap_err().contains("không có gì"));
        let mut data = read(&file(&format!("{BUNDLED}\nkhoẳm\n#x\nTbong\na1\n"))).unwrap();
        assert_eq!((data.words.as_ref().unwrap().join(" ").as_str(), data.skipped), ("khoẳm tbong", 2));
        let mut there = mine();
        restore(&mut there, &mut data, &ABBREVIATIONS).unwrap();
        assert_eq!(words(&there), "khoẳm khum tbong zalo");
        let apart = read("{\"dictionary\":\"khoẳm\",\"dictionary_added\":[\"tbong\",\"khoai\",\"biêt\"]}").unwrap();
        assert_eq!(apart.words.unwrap(), ["tbong"]);
        let mut again = read("{\"dictionary_added\":[\"tbong\"]}").unwrap();
        assert!(restore(&mut there, &mut again, &ABBREVIATIONS).unwrap().is_empty());

        let letters = |mut n: usize| {
            "z".chars()
                .chain((0..4).map(|_| {
                    let c = (b'a' + (n % 26) as u8) as char;
                    n /= 26;
                    c
                }))
                .collect::<String>()
        };
        let many: Vec<String> = (0..MAX_DICTIONARY_WORDS - 1).map(letters).collect();
        there.list("DictionaryWords", &many.iter().map(String::as_str).collect::<Vec<_>>());
        let mut two = read("{\"dictionary_added\":[\"tbong\",\"tbonga\"]}").unwrap();
        restore(&mut there, &mut two, &ABBREVIATIONS).unwrap();
        assert_eq!((there.lines("DictionaryWords").len(), two.added, two.skipped), (MAX_DICTIONARY_WORDS, 1, 1));
    }

    #[test]
    fn settings_under_their_linux_names() {
        let data = config(
            "\"InputMethod\":\"Custom\",\"OutputCharset\":\"VIQR\",\"LockWordModifier\":\"Alt\",\"TrayIconKind\":\"vi / en\",\"ConvertCase\":\"0\",\"EmojiSuggestions\":\"True\",\"ModernStyle\":\"maybe\",\"EnableMacro\":false,\"ChatShorthand\":\"1\"",
        );
        assert_eq!(
            (data.skipped, data.settings.as_ref().unwrap().len(), setting(&data, "Macros")),
            (6, 2, Some(Some("0")))
        );
        assert_eq!(setting(&config("\"LockWordModifier\":\"Disabled\""), "LockWordKey"), Some(Some("off")));
        for (key, want) in [
            ("{}", None),
            ("\"\"", None),
            ("{\"0\":\"Control+Alt+F9\"}", Some("ctrl+alt+f9")),
            ("\"Control+Shift+F9\"", Some("ctrl+shift+f9")),
        ] {
            let d = config(&format!("\"ConvertKey\":{key}"));
            assert_eq!((d.skipped, setting(&d, "ConvertHotkey")), (0, Some(want)), "{key}");
        }
        for key in
            ["{\"0\":\"Control+Shift+F6\"}", "{\"0\":\"Control+Shift+F9\",\"1\":\"Control+Alt+F9\"}", "{\"0\":{}}"]
        {
            let d = config(&format!("\"W2U\":\"Disabled\",\"ConvertKey\":{key}"));
            assert_eq!((d.skipped, setting(&d, "ConvertHotkey")), (1, None), "{key}");
        }
        let old = config(
            "\"GuessDiacritics\":\"False\",\"CapitalizeStartOfText\":\"True\",\"AutoCapitalizeAfterPunctuation\":\"False\"",
        );
        assert_eq!(
            (setting(&old, "FixTypos"), setting(&old, "GuessDiacritics")),
            (Some(Some("0")), Some(None))
        );
        assert_eq!(
            setting(&config("\"GuessDiacritics\":\"True\",\"FixTypos\":\"False\""), "GuessDiacritics"),
            Some(Some("1"))
        );
        for (times, want) in [("Three times", Some("3")), ("Two times", None), ("Never", Some("3"))] {
            assert_eq!(setting(&config(&format!("\"KeepAfter\":\"{times}\"")), "KeepAfter"), Some(want));
        }
        assert_eq!(setting(&config("\"MacroSkipTriggerModifier\":\"Shift\""), "LockWordKey"), Some(Some("shift")));
        assert_eq!(
            setting(&config("\"MacroSkipTriggerModifier\":\"Disabled\",\"W2U\":\"Disabled\""), "LockWordKey"),
            None
        );
        assert_eq!(
            setting(&config("\"MacroSkipTriggerModifier\":\"Shift\",\"LockWordModifier\":\"Ctrl\""), "LockWordKey"),
            Some(None)
        );
    }

    #[test]
    fn the_capital_switches_are_read_as_their_version_had_them() {
        let read_as = |edition: &str, version: &str, sentences: &str, lines: &str| {
            let one = |name: &str, v: &str| if v.is_empty() { String::new() } else { format!("\"{name}\":\"{v}\",") };
            let d = read(&format!(
                "{{\"meta\":{{\"version\":1,\"edition\":\"{edition}\"}},\"config\":{{{}{}{}\"ModernStyle\":\"False\"}}}}",
                one("SettingsVersion", version),
                one(CAPITALS, sentences),
                one("CapitalizeStartOfText", lines)
            ))
            .unwrap();
            // Over an account that had both on under the one switch.
            let mut there = Fake::installed();
            there.number(OLD_LINE_START, 1);
            restore(&mut there, &mut { d }, &ABBREVIATIONS).unwrap();
            (crate::store::get(&there, CAPITALS), crate::store::get(&there, LINE_START))
        };
        let fcitx5 = |version: &str, sentences: &str, lines: &str| read_as("fcitx5", version, sentences, lines);
        // Two switches, then one for both, then two again.
        assert_eq!(fcitx5("5", "False", "True"), ("0", "1"));
        assert_eq!(fcitx5("9", "True", "False"), ("1", "1"));
        assert_eq!(fcitx5("14", "False", "True"), ("0", "0"));
        assert_eq!(fcitx5("15", "True", "False"), ("1", "0"));
        assert_eq!(fcitx5("15", "False", "True"), ("0", "1"));
        // From before the second switch: lines stay as they are here, on.
        assert_eq!(fcitx5("", "False", ""), ("0", "1"));
        // IBus files hold no version.
        assert_eq!(read_as("ibus", "", "True", ""), ("1", "1"));
        assert_eq!(read_as("ibus", "", "False", ""), ("0", "0"));
        // One of no use leaves lines as they are here, on.
        assert_eq!(read_as("ibus", "", "False", "Maybe"), ("0", "1"));
        assert_eq!(read_as("ibus", "", "True", "False"), ("1", "0"));
    }

    #[test]
    fn words_that_were_in_use_stay_so() {
        let own = |config: &str, words: &str| {
            read(&format!("{{\"config\":{{{config}}},\"dictionary_added\":[\"khoẳm\"],\"learned\":{{\"my_words\":\"ngosen-my-words 1\\n{words}\"}}}}")).unwrap()
        };
        let off = "\"EnableDictionary\":\"False\"";
        for data in [own(off, "tbong\\n"), own("", "tbong\\n"), own(off, "khoai\\n")] {
            assert_eq!(setting(&data, "EnableDictionary"), Some(Some("1")));
        }
        assert_eq!(setting(&own(off, "Ngó Sen\\n"), "EnableDictionary"), Some(None));
        assert!(own("", "").settings.is_none());
    }

    #[test]
    fn abbreviations_kept_there() {
        let kept = |list: &str| read(&format!("{{\"kept_shorthand\":{list}}}"));
        let mut data = kept("[\"dc\",\"KO\",\"zzq\"]").unwrap();
        assert_eq!((data.kept.as_ref().unwrap().join(","), data.skipped), ("dc,ko".into(), 1));
        let mut there = mine();
        restore(&mut there, &mut data, &ABBREVIATIONS).unwrap();
        assert_eq!(there.kept, ["dc".to_string(), "ko".into()].into());
        assert!(kept("[]").unwrap().kept.unwrap().is_empty());
        assert!(kept("[\"zzq\"]").is_err());
        assert_eq!(kept("\"ko\"").unwrap_err(), DAMAGED);
    }

    #[test]
    fn files_that_are_not_one_to_restore() {
        let data = read("{\"config\":{\"W2U\":\"Disabled\"},\"macros\":[{\"Key\":\"t k\",\"Value\":\"x\"}],\"learned\":{\"dictionary\":\"\",\"my_words\":\"ngosen-my-words 1\\n\"}}").unwrap();
        assert!(data.macros.is_none() && data.words.is_none() && data.learned.is_none() && data.skipped == 1);
        assert!(
            !read("{\"meta\":{\"version\":1},\"config\":{\"W2U\":\"Disabled\"},\"windows\":{\"settings\":{}}}")
                .unwrap()
                .from_linux
        );
        let refused = |text: &str| read(text).err().unwrap_or_default();
        assert!(refused("{\"meta\":{\"version\":1,\"kind\":\"ngosen-learned\"},\"learned\":{\"dictionary\":\"timsen-personal 1\\n\"}}").contains("không phải"));
        for (version, why) in [
            ("2", "mới hơn"),
            ("\"2.0\"", "hỏng"),
            ("2.5", "hỏng"),
            ("0", "hỏng"),
            ("\"x\"", "hỏng"),
            ("null", "hỏng"),
            ("{}", "hỏng"),
        ] {
            assert!(
                refused(&format!("{{\"meta\":{{\"version\":{version}}},\"config\":{{\"W2U\":\"Disabled\"}}}}"))
                    .contains(why),
                "{version}"
            );
        }
        assert!(
            refused("{\"rules\":[]}").contains("Linux") && refused("{\"dictionary\":\"\"}").contains("không có gì")
        );
        for bad in [
            "\"config\":[]",
            "\"macros\":{}",
            "\"macros\":[1]",
            "\"macros\":[{\"Key\":\"a\"}]",
            "\"dictionary\":[\"a\"]",
            "\"dictionary_added\":\"a\"",
            "\"dictionary_added\":[{}]",
            "\"learned\":\"timsen-personal 1\\n\"",
            "\"learned\":{\"dictionary\":\"hello\"}",
            "\"learned\":{\"my_words\":\"hello\"}",
            "\"meta\":1,\"config\":{}",
        ] {
            assert!(refused(&format!("{{{bad}}}")).contains("hỏng"), "{bad}");
        }
    }

    #[test]
    fn a_backups_tab_becomes_a_space() {
        let data = read(r#"{"meta":{"version":1},"macros":[{"Key":"gia","Value":"Áo\t150.000\nQuần\t200.000"}]}"#).unwrap();
        assert_eq!(data.macros, Some(vec![("gia".into(), "Áo 150.000\nQuần 200.000".into())]));
        assert_eq!(data.skipped, 0);
    }

    #[test]
    fn macros_for_typing_english_are_left_out() {
        let text = r#"{"meta":{"version":1},"macros":[{"Key":"who","Value":"World","Scope":"English"},
            {"Key":"ko","Value":"không","Scope":"Vietnamese"},{"Key":"hn","Value":"Hà Nội"}]}"#;
        let data = Backup::read(text.as_bytes(), &ABBREVIATIONS, BUNDLED).unwrap();
        let keys: Vec<_> = data.macros.as_ref().unwrap().iter().map(|m| m.0.as_str()).collect();
        assert_eq!((keys, data.english_macros, data.skipped), (vec!["ko", "hn"], 1, 0));
        assert!(read(&text.replace("\"Value\":\"World\",", "")).is_err());
        assert!(read(&text.replace("\"English\"", "\"Englsh\"")).is_err());
        assert!(read(&text.replace("\"English\"", "\"Both\"")).is_ok());
        let only = r#"{"meta":{"version":1},"macros":[{"Key":"who","Value":"World","Scope":"English"}]}"#;
        assert!(read(only).unwrap_err().contains("Bỏ qua 1 gõ tắt chỉ dùng khi gõ tiếng Anh"));
    }
}
