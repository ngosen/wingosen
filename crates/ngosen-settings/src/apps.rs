//! Settings of single apps (AppRules): what an app's boxes hold and what the page says.

use crate::words::count;
use wingosen_typing::{
    AppRule, MAX_APP_RULES, app_rule, offered_input_methods, with_app_rule, without_app_rule,
};

pub const NAME: &str = "AppRules";

/// The list to add an app from and the boxes of the open one: not settings of their own, but picked the same way.
pub const APP: &str = "AppPick";
pub const VIETNAMESE: &str = "AppVietnamese";
pub const METHOD: &str = "AppMethod";
pub const CHARSET: &str = "AppCharset";
pub const TYPOS: &str = "AppTypos";

/// The row of an app, which opens and closes it.
pub const ROW: &str = "app";

pub fn is_box(id: &str) -> bool {
    [APP, VIETNAMESE, METHOD, CHARSET, TYPOS].contains(&id)
}

/// A program and what people call it.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct App {
    pub exe: String,
    pub name: String,
}

impl App {
    /// "Notepad (notepad.exe)": two programs may go by one name.
    pub fn label(&self) -> String {
        if self.name == self.exe { self.exe.clone() } else { format!("{} ({})", self.name, self.exe) }
    }
}

fn charsets() -> &'static [&'static str] {
    crate::keys::spec("OutputCharset").map_or(&[], |s| &s.values)
}

/// The place of a rule's value in one of its boxes; 0 is "Như chung".
pub fn picked(rule: &AppRule, id: &str) -> usize {
    let place = |at: Option<usize>| at.map_or(0, |n| n + 1);
    match id {
        VIETNAMESE => rule.off as usize,
        TYPOS => rule.fixes_typos.map_or(0, |on| if on { 1 } else { 2 }),
        METHOD => place(rule.method.and_then(|m| offered_input_methods(m).position(|x| x == m))),
        _ => place(rule.charset.and_then(|c| charsets().iter().position(|x| *x == c))),
    }
}

/// What the box says. A locked one tells what the app gets, not the value kept for later.
pub fn shown(rule: &AppRule, id: &str, console: bool) -> Option<&'static str> {
    match id {
        METHOD | CHARSET | TYPOS if rule.off => Some("–"),
        CHARSET if console => Some("Unicode"),
        _ => None,
    }
}

/// The saved lines after a pick in one of an app's boxes. A rule that changes nothing is not kept.
pub fn with_pick(lines: &[String], app: &App, id: &str, place: usize) -> Vec<String> {
    let old = app_rule(lines, &app.exe);
    let mut rule = old.clone().unwrap_or(AppRule { exe: app.exe.clone(), ..AppRule::default() }.named(&app.name));
    match id {
        VIETNAMESE => rule.off = place == 1,
        TYPOS => rule.fixes_typos = [None, Some(true), Some(false)].get(place).copied().flatten(),
        METHOD => {
            let now = rule.method.unwrap_or("");
            rule.method = place.checked_sub(1).and_then(|n| offered_input_methods(now).nth(n));
        }
        _ => rule.charset = place.checked_sub(1).and_then(|n| charsets().get(n).copied()),
    }
    if old.as_ref() == Some(&rule) {
        lines.to_vec()
    } else if rule.is_empty() {
        without_app_rule(lines, &rule.exe)
    } else {
        with_app_rule(lines, &rule)
    }
}

/// Why no other app can be added.
pub fn full(rules: &[AppRule]) -> Option<String> {
    (rules.len() >= MAX_APP_RULES)
        .then(|| format!("Danh sách đã đủ {} app: hãy xoá bớt trước.", count(MAX_APP_RULES)))
}

/// The saved lines as the page lists them: each program once, by name.
pub fn rules(lines: &[String]) -> Vec<AppRule> {
    let mut all: Vec<AppRule> = vec![];
    for rule in lines.iter().filter_map(|l| AppRule::read(l)) {
        if !all.iter().any(|r| r.exe == rule.exe) {
            all.push(rule);
        }
    }
    all.sort_by_cached_key(|r| (r.name.to_lowercase(), r.exe.clone()));
    all
}

/// What an app has of its own, in one line.
pub fn summary(rule: &AppRule, console: bool) -> String {
    if rule.off {
        return "Luôn tắt tiếng Việt".into();
    }
    let charset = rule.charset.filter(|_| !console);
    let typos = rule.fixes_typos.map(|on| if on { "Sửa trượt phím" } else { "Không sửa trượt phím" });
    let all: Vec<&str> = [rule.method, charset, typos].into_iter().flatten().collect();
    if all.is_empty() { "Như chung".into() } else { all.join(" · ") }
}

/// The first text that names the program: some, as Notepad on Windows 11, give only their file's name.
pub fn own_name(file: &str, texts: [Option<String>; 2]) -> Option<String> {
    let named = |s: &String| !s.is_empty() && !s.eq_ignore_ascii_case(file);
    texts.into_iter().flatten().map(|s| s.trim().to_string()).find(named)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::choices;

    #[test]
    fn the_boxes_offer_what_the_settings_do() {
        assert_eq!((choices(METHOD)[0], choices(CHARSET)[0]), ("Như chung", "Như chung"));
        assert_eq!(choices(METHOD)[1..], offered_input_methods("").collect::<Vec<_>>());
        assert_eq!(choices(CHARSET)[1..], crate::keys::spec("OutputCharset").unwrap().values);
    }

    fn app(exe: &str) -> App {
        App { exe: exe.into(), name: "App".into() }
    }

    #[test]
    fn a_pick_changes_one_value_and_keeps_the_rest() {
        let mut lines = with_pick(&["x.exe\toff\t\t\tX".into()], &app("a.exe"), METHOD, 2);
        assert_eq!(lines, ["x.exe\toff\t\t\tX", "a.exe\t\tVNI\t\tApp"]);
        lines = with_pick(&lines, &app("a.exe"), CHARSET, 2);
        lines = with_pick(&lines, &app("a.exe"), VIETNAMESE, 1);
        assert_eq!(lines[1], "a.exe\toff\tVNI\tTCVN3 (ABC)\tApp");
        // Off keeps the others for when it is on again.
        assert_eq!(with_pick(&lines, &app("a.exe"), VIETNAMESE, 0)[1], "a.exe\t\tVNI\tTCVN3 (ABC)\tApp");
        assert_eq!(with_pick(&lines, &app("a.exe"), TYPOS, 1)[1], "a.exe\toff\tVNI\tTCVN3 (ABC)\tApp\tfix");
        assert_eq!(with_pick(&[], &app("a.exe"), TYPOS, 2), ["a.exe\t\t\t\tApp\tkeep"]);
        // The same again is no change, not even of the order.
        assert_eq!(with_pick(&lines, &app("x.exe"), VIETNAMESE, 1), lines);
    }

    #[test]
    fn a_rule_that_changes_nothing_is_not_kept() {
        let lines = vec!["a.exe\t\tVNI\t\tApp".to_string()];
        assert!(with_pick(&lines, &app("a.exe"), METHOD, 0).is_empty());
        assert!(with_pick(&[], &app("a.exe"), METHOD, 0).is_empty());
        assert!(with_pick(&["a.exe\t\t\t\tApp\tfix".into()], &app("a.exe"), TYPOS, 0).is_empty());
    }

    #[test]
    fn the_boxes_show_what_the_app_gets() {
        let rule = |line: &str| AppRule::read(line).unwrap();
        let r = rule("a.exe\t\tVIQR\tVNI Windows\tA");
        assert_eq!([VIETNAMESE, METHOD, CHARSET].map(|id| picked(&r, id)), [0, 4, 3]);
        assert_eq!([METHOD, CHARSET].map(|id| shown(&r, id, false)), [None, None]);
        let off = rule("a.exe\toff\tVNI\t\tA");
        assert_eq!([VIETNAMESE, METHOD, CHARSET].map(|id| shown(&off, id, false)), [None, Some("–"), Some("–")]);
        let console = rule("conhost.exe\t\tVNI\tTCVN3 (ABC)\tA");
        assert_eq!([METHOD, CHARSET].map(|id| shown(&console, id, true)), [None, Some("Unicode")]);
        assert_eq!(summary(&console, true), "VNI");
        let fixes = |line: &str| (picked(&rule(line), TYPOS), shown(&rule(line), TYPOS, false));
        assert_eq!(fixes("a.exe\t\t\t\tA"), (0, None));
        assert_eq!(fixes("conhost.exe\t\t\t\tA\tfix"), (1, None));
        assert_eq!(fixes("a.exe\toff\t\t\tA\tkeep"), (2, Some("–")));
    }

    #[test]
    fn each_program_is_listed_once_by_name() {
        let saved = rules(&["b.exe\toff\t\t\tb".into(), "a.exe\toff\t\t\tZ".into(), "B.exe\t\tVNI\t\tb".into()]);
        assert_eq!(saved.iter().map(|r| r.exe.as_str()).collect::<Vec<_>>(), ["b.exe", "a.exe"]);
        assert!(saved[0].off, "the first line of a program counts, as for the input method");
        assert!(full(&saved).is_none());
        assert!(full(&vec![saved[0].clone(); MAX_APP_RULES]).unwrap().contains("đã đủ 500"));
    }

    #[test]
    fn a_row_in_one_line() {
        let one = |line: &str| summary(&AppRule::read(line).unwrap(), line.starts_with("conhost"));
        assert_eq!(one("a.exe\toff\tVNI"), "Luôn tắt tiếng Việt");
        assert_eq!(one("a.exe\t\tVNI\tUnicode"), "VNI · Unicode");
        assert_eq!(one("a.exe\t\tVNI\t\tA\tfix"), "VNI · Sửa trượt phím");
        assert_eq!(one("a.exe\t\t\t\tA\tkeep"), "Không sửa trượt phím");
        assert_eq!(one("a.exe\t\tnew kind"), "Như chung");
    }

    #[test]
    fn a_program_is_called_by_its_name_not_its_file() {
        let name = |file, a: Option<&str>, b: Option<&str>| own_name(file, [a, b].map(|s| s.map(String::from)));
        assert_eq!(name("Notepad.exe", Some("Notepad.exe"), Some("Notepad")).as_deref(), Some("Notepad"));
        assert_eq!(name("ms-teams.exe", Some("Microsoft Teams"), Some("Teams")).as_deref(), Some("Microsoft Teams"));
        assert_eq!(name("a.exe", Some(" "), Some("A.EXE")), None);
        assert_eq!(name("Time.exe", None, None), None);
    }
}
