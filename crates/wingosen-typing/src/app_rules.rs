//! Settings of single apps (AppRules): one line per app, shared by the input method, which looks up
//! the app it runs in, and the settings window, which edits the lines.
//!
//! A line is `exe<TAB>off<TAB>input method<TAB>charset<TAB>name to show<TAB>fixes typos`; an empty
//! field follows the settings for all apps. The last one may be missing: it came after 1.10, which
//! shows it as part of the name.

use crate::{input_method, output_charset};

pub const MAX_APP_RULES: usize = 500;
/// The longest file name Windows allows.
const MAX_EXE: usize = 255;
const MAX_NAME: usize = 100;

#[derive(Clone, PartialEq, Eq, Debug, Default)]
pub struct AppRule {
    /// The program's file name in lower case, as `notepad.exe`.
    pub exe: String,
    /// What people call the app; only shown.
    pub name: String,
    /// Keys reach the app as typed.
    pub off: bool,
    /// None follows the settings for all apps.
    pub method: Option<&'static str>,
    pub charset: Option<&'static str>,
    /// Whether typos are fixed (FixTypos). None follows the setting for all apps, or leaves words
    /// as typed in a console.
    pub fixes_typos: Option<bool>,
}

/// A program's file name as the rules hold it; None when it cannot be one.
pub fn app_exe(name: &str) -> Option<String> {
    let name = name.trim().to_lowercase();
    let bad = |c: char| c.is_control() || r#"\/:*?"<>|"#.contains(c);
    (!name.is_empty() && name.chars().count() <= MAX_EXE && !name.contains(bad)).then_some(name)
}

/// Terminals that do not say they are consoles: Alacritty drops committed
/// text, Git Bash (mintty) shows a composition in the corner of the screen,
/// PuTTY and its kin KiTTY in a box of Windows' own.
const CONSOLE_PROCS: &str = "alacritty.exe mintty.exe putty.exe kitty.exe";

/// The ConsoleProcs in use, a space-separated list of programs to treat as consoles. Early test
/// installs wrote the default of their time, which nobody chose.
pub fn console_procs(saved: Option<&str>) -> &str {
    saved.filter(|l| !l.eq_ignore_ascii_case("alacritty.exe")).unwrap_or(CONSOLE_PROCS)
}

/// Consoles hand text to programs that read Unicode, so they always get it. `saved` is ConsoleProcs.
pub fn is_console_exe(exe: &str, saved: Option<&str>) -> bool {
    let own = ["conhost.exe", "openconsole.exe", "windowsterminal.exe"];
    own.into_iter().chain(console_procs(saved).split_whitespace()).any(|n| exe.eq_ignore_ascii_case(n))
}

impl AppRule {
    /// None for a line without a usable program name. A value this version does not know follows the
    /// settings for all apps.
    pub fn read(line: &str) -> Option<AppRule> {
        let mut f = line.splitn(6, '\t');
        let mut next = || f.next().unwrap_or("");
        let exe = app_exe(next())?;
        let off = next() == "off";
        let (method, charset) = (input_method(next()), output_charset(next()));
        let name = next();
        let fixes_typos = match next() {
            "fix" => Some(true),
            "keep" => Some(false),
            _ => None,
        };
        Some(AppRule { exe, off, method, charset, fixes_typos, name: String::new() }.named(name))
    }

    /// With the name to show, made safe for a line; the file name when there is none.
    pub fn named(mut self, name: &str) -> AppRule {
        let name: String = name.replace(char::is_control, " ").trim().chars().take(MAX_NAME).collect();
        self.name = if name.is_empty() { self.exe.clone() } else { name };
        self
    }

    pub fn line(&self) -> String {
        let off = if self.off { "off" } else { "" };
        let mut line = [&self.exe, off, self.method.unwrap_or(""), self.charset.unwrap_or(""), &self.name].join("\t");
        if let Some(fixes) = self.fixes_typos {
            line.push_str(if fixes { "\tfix" } else { "\tkeep" });
        }
        line
    }

    /// Whether it changes nothing.
    pub fn is_empty(&self) -> bool {
        !self.off && self.method.is_none() && self.charset.is_none() && self.fixes_typos.is_none()
    }
}

/// The rule of one program, compared without case; the first one when there are several.
pub fn app_rule<S: AsRef<str>>(lines: &[S], exe: &str) -> Option<AppRule> {
    let exe = app_exe(exe)?;
    lines.iter().filter_map(|l| AppRule::read(l.as_ref())).find(|r| r.exe == exe)
}

/// The lines with this rule in place of the program's earlier ones; lines that cannot be read stay.
pub fn with_app_rule(lines: &[String], rule: &AppRule) -> Vec<String> {
    let mut all = without_app_rule(lines, &rule.exe);
    all.push(rule.line());
    all
}

pub fn without_app_rule(lines: &[String], exe: &str) -> Vec<String> {
    let of = |l: &str| AppRule::read(l).is_some_and(|r| r.exe.eq_ignore_ascii_case(exe));
    lines.iter().filter(|l| !of(l)).cloned().collect()
}

/// The app a WebView2 process shows pages for, from its command line: the process itself is the same
/// msedgewebview2.exe for every app.
pub fn webview_host<S: AsRef<str>>(exe: &str, args: impl IntoIterator<Item = S>) -> Option<String> {
    if !exe.eq_ignore_ascii_case("msedgewebview2.exe") {
        return None;
    }
    args.into_iter().find_map(|a| app_exe(a.as_ref().strip_prefix("--webview-exe-name=")?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_reads_back() {
        let rule = AppRule { exe: "winword.exe".into(), charset: Some("TCVN3 (ABC)"), ..AppRule::default() }.named("Word");
        assert_eq!(rule.line(), "winword.exe\t\t\tTCVN3 (ABC)\tWord");
        assert_eq!(AppRule::read(&rule.line()), Some(rule));
        let off = AppRule { exe: "game.exe".into(), off: true, ..AppRule::default() }.named(" A\tgame\n");
        assert_eq!(off.line(), "game.exe\toff\t\t\tA game");
        assert_eq!(AppRule::read(&off.line()), Some(off));
        for (fixes, line) in [(true, "a.exe\t\t\t\tA\tfix"), (false, "a.exe\t\t\t\tA\tkeep")] {
            let rule = AppRule { exe: "a.exe".into(), fixes_typos: Some(fixes), ..AppRule::default() }.named("A");
            assert_eq!((rule.line().as_str(), rule.is_empty()), (line, false));
            assert_eq!(AppRule::read(line), Some(rule));
        }
        assert_eq!(AppRule::read("a.exe\toff\t\t\tA\tnewer").unwrap().fixes_typos, None);
    }

    #[test]
    fn what_is_not_known_follows_all_apps() {
        let r = AppRule::read("A.EXE\ton\tklingon\tBIG5").unwrap();
        assert_eq!((r.exe.as_str(), r.name.as_str(), r.is_empty()), ("a.exe", "a.exe", true));
        assert_eq!(AppRule::read("a.exe\t\tvni\tvni windows\t").unwrap().method, Some("VNI"));
        // Types é è ç à on the number row, which the profile's US layout never gives.
        assert_eq!(AppRule::read("a.exe\t\tVNI Bàn phím tiếng Pháp\t\t").unwrap().method, None);
        for bad in ["", "\toff\t\t\tx", r"c:\a.exe", "a/b"] {
            assert_eq!(AppRule::read(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_program_is_found_without_case_and_has_one_rule() {
        let lines = vec!["Notepad.exe\toff\t\t\tNotepad".to_string(), "?\tnewer".into(), "b.exe\t\tVNI\t\tB".into()];
        assert!(app_rule(&lines, "NOTEPAD.EXE").unwrap().off);
        assert_eq!(app_rule(&lines, "notepad"), None);
        let vni = AppRule { exe: "notepad.exe".into(), method: Some("VNI"), ..AppRule::default() }.named("Notepad");
        let next = with_app_rule(&lines, &vni);
        assert_eq!(next, ["?\tnewer", "b.exe\t\tVNI\t\tB", "notepad.exe\t\tVNI\t\tNotepad"]);
        assert_eq!(without_app_rule(&next, "B.exe").len(), 2);
    }

    #[test]
    fn a_webview_counts_as_its_app() {
        let args = ["x", "--embedded-browser-webview=1", "--webview-exe-name=ms-Teams.exe", "--lang=vi"];
        assert_eq!(webview_host("msedgewebview2.exe", args).as_deref(), Some("ms-teams.exe"));
        assert_eq!(webview_host("msedge.exe", args), None);
        assert_eq!(webview_host("msedgewebview2.exe", ["--lang=vi"]), None);
    }
}
