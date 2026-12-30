//! Which of Windows' own keys switches between English and Ngó Sen, in each of the two places the
//! keyboard can be listed. Windows keeps two keys, one between languages and one between the keyboards
//! of a language (`Keyboard Layout\Toggle`): "1" is Alt+Shift, "2" Ctrl+Shift, "3" none.

use wingosen_typing::own_mode::SwitchKey;

/// Where the keyboard is listed.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    /// Under Vietnamese: the taskbar shows VIE and ENG, and the key between languages switches.
    Windows,
    /// Under an English language, as UniKey users expect: the taskbar keeps showing ENG, and the key
    /// between the keyboards of a language switches.
    English,
    /// As `English`, with Windows' plain keyboards of that language taken off: Ngó Sen types both.
    Alone,
}

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Key {
    #[default]
    CtrlShift,
    AltShift,
    /// Win+Space only.
    None,
}

impl Style {
    /// In the order of the box's items.
    pub const ALL: [Style; 3] = [Style::Windows, Style::English, Style::Alone];

    /// The box's items. Beside Windows' own keyboard is no longer offered: the taskbar shows ENG and an
    /// empty place next to V / E there. It stays in the list while it is how the keyboards are.
    pub fn offered(now: Option<Style>) -> Vec<Style> {
        Style::ALL.into_iter().filter(|s| *s != Style::English || now == Some(Style::English)).collect()
    }

    pub fn name(self) -> &'static str {
        match self {
            Style::Windows => "Theo Windows",
            Style::English => "Kiểu UniKey",
            Style::Alone => "Chỉ Ngó Sen",
        }
    }

    /// Whether Ngó Sen switches V / E itself instead of Windows switching keyboards.
    pub fn own_mode(self) -> bool {
        self != Style::Windows
    }
}

/// A plain keyboard, such as 0409:00000409.
fn plain(tip: &str) -> bool {
    let hex = |s: &str, len| s.len() == len && u32::from_str_radix(s, 16).is_ok();
    tip.split_once(':').is_some_and(|(language, layout)| hex(language, 4) && hex(layout, 8))
}

/// The end of Ngó Sen's entry in a language's keyboards, after the four digits of the language.
pub const TIP_SUFFIX: &str = ":{FEF335C1-45C7-4881-BD3F-EFF4DE739B68}{4C471A3C-972C-4DA5-AB01-CC2F39195DF6}";

/// Ngó Sen's entry among `tips`, the keyboards of one language.
pub fn our_tip(tips: &[String]) -> Option<&str> {
    let ours = |t: &&String| t.len() == 4 + TIP_SUFFIX.len() && t[4..].eq_ignore_ascii_case(TIP_SUFFIX);
    tips.iter().find(ours).map(String::as_str)
}

/// Where the keyboard is listed, from each language's keyboards; None when it is in no language.
/// Vietnamese counts first: an entry left under English beside it does not switch anything.
pub fn style(languages: &[(String, Vec<String>)]) -> Option<Style> {
    let ours: Vec<&str> = languages.iter().filter_map(|l| our_tip(&l.1)).collect();
    if ours.iter().any(|t| t[..4].eq_ignore_ascii_case("042A")) {
        Some(Style::Windows)
    } else if ours.is_empty() {
        None
    } else if languages.iter().any(|l| our_tip(&l.1).is_some() && l.1.iter().any(|t| plain(t))) {
        Some(Style::English)
    } else {
        Some(Style::Alone)
    }
}

/// Windows' own Vietnamese input methods (Telex, VNI).
const WINDOWS_VIETNAMESE: &str = "{C2CB2CF0-AF47-413E-9780-8BC3A3C16068}";
/// Its Vietnamese layout, and the US one it adds beside an input method.
const STOCK_VIETNAMESE: [&str; 2] = ["042A:0000042A", "042A:00000409"];

/// Whether a list in the style no longer offered moves to Ngó Sen alone by itself: only where that
/// takes nothing the user types with or switches to. One English language, with Ngó Sen and nothing
/// but the US keyboard, which Ngó Sen types on anyway; beside it at most Vietnamese with keyboards
/// of Windows' own, which Ngó Sen replaces. Another layout, a third language or someone else's
/// Vietnamese input method stay as they are. `languages` holds other names among the keyboards.
pub fn merges(languages: &[(String, Vec<String>)]) -> bool {
    let id = |t: &str| t.get(..4).filter(|_| t.as_bytes().get(4) == Some(&b':')).and_then(|h| u16::from_str_radix(h, 16).ok());
    let mut english = 0;
    for (_, names) in languages {
        let tips: Vec<&String> = names.iter().filter(|t| id(t).is_some()).collect();
        let Some(first) = tips.first().and_then(|t| id(t)) else { continue };
        if wingosen_typing::ENGLISH_PROFILE_LANGUAGES.contains(&first) {
            english += 1;
            let beside: Vec<&&String> = tips.iter().filter(|t| plain(t)).collect();
            let rest = tips.iter().all(|t| plain(t) || our_tip(&[(**t).clone()]).is_some());
            let us = !beside.is_empty() && beside.iter().all(|t| t[4..].eq_ignore_ascii_case(":00000409"));
            if !(our_tip(names).is_some() && us && rest) {
                return false;
            }
        } else if !tips.iter().all(|t| STOCK_VIETNAMESE.iter().any(|s| t.eq_ignore_ascii_case(s)) || t.to_ascii_uppercase().starts_with(&format!("042A:{WINDOWS_VIETNAMESE}"))) {
            return false;
        }
    }
    english == 1
}

/// Whether, besides Ngó Sen's own entry, the list is the US keyboard of an English that Ngó Sen can be
/// listed under: Ngó Sen types on that layout, and another one would change what the keys type. `languages` holds other names among the keyboards.
pub fn english_only(languages: &[(String, Vec<String>)]) -> bool {
    let is_tip = |t: &&String| t.as_bytes().get(4) == Some(&b':');
    let others: Vec<&String> = languages
        .iter()
        .flat_map(|l| l.1.iter().filter(is_tip))
        .filter(|t| our_tip(&[(*t).clone()]).is_none())
        .collect();
    let used = languages.iter().filter(|l| our_tip(&l.1).is_none()).count();
    let english = |t: &str| {
        u16::from_str_radix(&t[..4], 16).is_ok_and(|id| wingosen_typing::ENGLISH_PROFILE_LANGUAGES.contains(&id))
    };
    used == 1 && matches!(others[..], [t] if t[4..] == *":00000409" && english(t))
}

impl Key {
    /// As SwitchTapTaken keeps it: alone, the key is Ngó Sen's from the start, not Windows'.
    pub fn taken(self) -> &'static str {
        match self {
            Key::AltShift => SwitchKey::AltShift.saved(),
            Key::CtrlShift => SwitchKey::CtrlShift.saved(),
            Key::None => "",
        }
    }

    /// In the order of the box's items.
    pub const ALL: [Key; 3] = [Key::CtrlShift, Key::AltShift, Key::None];

    pub fn name(self) -> &'static str {
        match self {
            Key::CtrlShift => "Ctrl+Shift",
            Key::AltShift => "Alt+Shift",
            Key::None => "Win+Space",
        }
    }

    fn value(self) -> &'static str {
        match self {
            Key::AltShift => "1",
            Key::CtrlShift => "2",
            Key::None => "3",
        }
    }

    /// Any other value, such as the grave accent Windows offers for some languages, is no key here.
    fn from(value: &str) -> Key {
        match value {
            "1" => Key::AltShift,
            "2" => Key::CtrlShift,
            _ => Key::None,
        }
    }
}

/// The key that switches now, from the two values in effect.
pub fn key(style: Style, language: &str, layout: &str) -> Key {
    match style {
        Style::Windows => Key::from(language),
        Style::English | Style::Alone => Key::from(layout),
    }
}

/// The key to switch with once the style moves from `now` to `to`. UniKey users press Ctrl+Shift, and
/// the key between languages is often Alt+Shift only because Windows starts with it. `own` is a key
/// of the user's own beside it: then nothing needs to change.
pub fn key_after(now: Style, to: Style, key: Key, own: bool) -> Key {
    let first = now == Style::Windows && to.own_mode();
    // Win+Space alone would leave no key: there is no other keyboard to go to.
    let none = to == Style::Alone && key == Key::None;
    if !own && (first || none) { Key::CtrlShift } else { key }
}

/// The two values to write, language then layout, for `key` to switch. The other of the two keeps the
/// user's value unless it is the same key: then, between languages it moves to the other of the two
/// keys, as someone with a third language still needs one, and between keyboards it goes off.
pub fn values<'a>(style: Style, key: Key, language: &'a str, layout: &'a str) -> (&'a str, &'a str) {
    let clash = |v: &str| key != Key::None && Key::from(v) == key;
    match style {
        Style::Windows => (key.value(), if clash(layout) { "3" } else { layout }),
        // Ctrl+Shift is what the input method falls back to: never Windows' key between languages.
        Style::Alone => (if clash(language) || Key::from(language) == Key::CtrlShift { "3" } else { language }, key.value()),
        Style::English => {
            let other = if key == Key::CtrlShift { Key::AltShift } else { Key::CtrlShift };
            (if clash(language) { other.value() } else { language }, key.value())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_box_offers_two_styles_and_keeps_the_old_one_while_chosen() {
        assert_eq!(Style::offered(Some(Style::Alone)), [Style::Windows, Style::Alone]);
        assert_eq!(Style::offered(Some(Style::Windows)), [Style::Windows, Style::Alone]);
        assert_eq!(Style::offered(None), [Style::Windows, Style::Alone]);
        assert_eq!(Style::offered(Some(Style::English)), Style::ALL);
    }

    #[test]
    fn a_list_moves_by_itself_only_where_nothing_of_the_users_goes() {
        let ours = |id: &str| format!("{id}{TIP_SUFFIX}");
        let lang = |tag: &str, tips: &[&str]| (tag.to_string(), tips.iter().map(|t| t.to_string()).collect::<Vec<_>>());
        let telex = "042A:{C2CB2CF0-AF47-413E-9780-8BC3A3C16068}{5FB02EC5-0A77-4684-B4FA-DEF8A2195628}";
        let us = lang("en-US", &["CachedLanguageName", "0409:00000409", &ours("0409")]);
        assert!(merges(&[us.clone()]), "names that are no keyboards are passed over");
        assert!(merges(&[us.clone(), lang("vi", &[telex])]), "Windows' Telex goes with it");
        assert!(merges(&[us.clone(), lang("vi", &["042A:0000042A"])]));
        assert!(!merges(&[us.clone(), lang("vi", &["042A:A000042A"])]), "a layout someone made");
        assert!(!merges(&[lang("en-US", &["0409:00000409", "0409:00010409", &ours("0409")])]), "Dvorak is typed with");
        assert!(!merges(&[lang("en-GB", &["0809:00000809", &ours("0809")])]), "the UK layout is typed with");
        assert!(!merges(&[lang("en-US", &[&ours("0409")])]), "alone already");
        assert!(!merges(&[lang("en-GB", &["0809:00000809"]), us.clone()]), "a second English is switched to");
        assert!(!merges(&[us.clone(), lang("fr-FR", &["040C:0000040C"])]), "a third language needs Windows' key");
        assert!(!merges(&[us.clone(), lang("vi", &["042A:{11111111-2222-3333-4444-555555555555}{5FB02EC5-0A77-4684-B4FA-DEF8A2195628}"])]), "someone else's Vietnamese input method");
        assert!(!merges(&[lang("vi", &[&ours("042A")]), lang("en-US", &["0409:00000409"])]), "the Windows style");
    }

    #[test]
    fn alone_is_offered_first_only_beside_one_plain_english_keyboard() {
        let ours = format!("042A{TIP_SUFFIX}");
        let with = |all: &[(&str, &[&str])]| {
            let mut list: Vec<(String, Vec<String>)> =
                all.iter().map(|l| (l.0.to_string(), l.1.iter().map(|t| t.to_string()).collect())).collect();
            list.push(("vi".into(), vec!["CachedLanguageName".into(), ours.clone()]));
            english_only(&list)
        };
        assert!(with(&[("en-US", &["CachedLanguageName", "0409:00000409"])]));
        assert!(with(&[("en-AU", &["0C09:00000409"])]));
        // Other layouts, which the user would lose.
        assert!(!with(&[("en-GB", &["0809:00000809"])]));
        assert!(!with(&[("en-US", &["0409:00010409"])]));
        assert!(!with(&[("en-US", &["0409:00000409", "0409:00010409"])]));
        assert!(!with(&[("en-US", &["0409:00000409"]), ("en-GB", &["0809:00000809"])]));
        // No place for Ngó Sen there: en-US would be added beside it.
        assert!(!with(&[("en-IN", &["4009:00004009"])]));
        let japanese = "0411:{03B5835F-F03C-411B-9CE2-AA23E1171E36}{A76C93D9-5523-4E90-AAFA-4DB112F9AC76}";
        assert!(!with(&[("en-US", &["0409:00000409"]), ("ja", &[japanese])]));
        assert!(!with(&[("en-US", &["0409:00000409"]), ("fr-FR", &["CachedLanguageName"])]));
        assert!(!with(&[]));
    }

    #[test]
    fn the_style_follows_the_language_that_holds_the_keyboard() {
        let list = |all: &[(&str, &[&str])]| -> Vec<(String, Vec<String>)> {
            all.iter().map(|l| (l.0.to_string(), l.1.iter().map(|t| t.to_string()).collect())).collect()
        };
        let (vi, en) = (format!("042A{TIP_SUFFIX}"), format!("0809{}", TIP_SUFFIX.to_lowercase()));
        assert_eq!(style(&list(&[("en-US", &["0409:00000409"]), ("vi", &[&vi])])), Some(Style::Windows));
        assert_eq!(style(&list(&[("en-GB", &["0809:00000809", &en])])), Some(Style::English));
        assert_eq!(style(&list(&[("en-GB", &[&en]), ("vi", &[&vi])])), Some(Style::Windows));
        assert_eq!(style(&list(&[("en-US", &["0409:00000409"]), ("vi", &["042A:0000042A"])])), None);
        // Without a plain keyboard beside it; those of other languages do not count.
        assert_eq!(style(&list(&[("en-GB", &[&en]), ("en-US", &["0409:00000409"])])), Some(Style::Alone));
        assert_eq!(style(&list(&[("en-GB", &["0809:00000452", &en])])), Some(Style::English));
        assert_eq!(style(&list(&[("en-GB", &[]), ("vi", &[&vi])])), Some(Style::Windows));
        // Another input method's entry is as long but not ours.
        let other = "042A:{C2CB2CF0-AF47-413E-9780-8BC3A3C16068}{5FB02EC5-0A77-4684-B4FA-DEF8A2195628}";
        assert_eq!(style(&list(&[("vi", &[other])])), None);
    }

    #[test]
    fn the_key_is_read_from_the_switch_of_its_style() {
        assert_eq!(key(Style::Windows, "2", "3"), Key::CtrlShift);
        assert_eq!(key(Style::Windows, "1", "2"), Key::AltShift);
        assert_eq!(key(Style::English, "1", "2"), Key::CtrlShift);
        assert_eq!(key(Style::English, "2", "3"), Key::None);
        assert_eq!(key(Style::Windows, "4", "2"), Key::None);
    }

    #[test]
    fn leaving_the_windows_style_brings_ctrl_shift() {
        for key in Key::ALL {
            for to in [Style::English, Style::Alone] {
                assert_eq!(key_after(Style::Windows, to, key, false), Key::CtrlShift, "{to:?} {key:?}");
                assert_eq!(key_after(Style::Windows, to, key, true), key);
            }
            assert_eq!(key_after(Style::English, Style::Windows, key, false), key);
            assert_eq!(key_after(Style::Alone, Style::English, key, false), key);
        }
        // Chosen in one of the two, it stays in the other.
        assert_eq!(key_after(Style::English, Style::Alone, Key::AltShift, false), Key::AltShift);
        assert_eq!(key_after(Style::English, Style::Alone, Key::None, false), Key::CtrlShift);
    }

    #[test]
    fn the_windows_style_takes_the_key_from_the_layout_switch() {
        // Windows' defaults: Alt+Shift between languages, Ctrl+Shift between keyboards.
        assert_eq!(values(Style::Windows, Key::CtrlShift, "1", "2"), ("2", "3"));
        assert_eq!(values(Style::Windows, Key::AltShift, "2", "3"), ("1", "3"));
        assert_eq!(values(Style::Windows, Key::AltShift, "2", "2"), ("1", "2"));
        assert_eq!(values(Style::Windows, Key::None, "2", "3"), ("3", "3"));
    }

    #[test]
    fn the_english_style_leaves_a_key_between_languages() {
        assert_eq!(values(Style::English, Key::CtrlShift, "2", "3"), ("1", "2"));
        assert_eq!(values(Style::English, Key::CtrlShift, "1", "2"), ("1", "2"));
        assert_eq!(values(Style::English, Key::AltShift, "1", "2"), ("2", "1"));
        assert_eq!(values(Style::English, Key::None, "2", "2"), ("2", "3"));
        // Alone, Ctrl+Shift stays free for the input method whatever the key.
        assert_eq!(values(Style::Alone, Key::AltShift, "1", "2"), ("3", "1"));
        assert_eq!(values(Style::Alone, Key::AltShift, "2", "2"), ("3", "1"));
        assert_eq!(values(Style::Alone, Key::CtrlShift, "1", "2"), ("1", "2"));
        // The grave accent, which Windows offers for some languages, stays where the user put it.
        assert_eq!(values(Style::English, Key::AltShift, "4", "2"), ("4", "1"));
        assert_eq!(values(Style::Windows, Key::CtrlShift, "1", "4"), ("2", "4"));
    }

    #[test]
    fn what_is_written_reads_back_as_the_key() {
        for style in Style::ALL {
            for k in [Key::CtrlShift, Key::AltShift, Key::None] {
                for (language, layout) in [("1", "2"), ("2", "3"), ("3", "3"), ("2", "2"), ("1", "1")] {
                    let (a, b) = values(style, k, language, layout);
                    assert_eq!(key(style, a, b), k, "{style:?} {k:?} from {language} {layout}");
                    assert!(a != b || a == "3", "{style:?} {k:?} from {language} {layout}: both {a}");
                }
            }
        }
    }
}
