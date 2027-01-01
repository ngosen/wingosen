//! What each page holds, from top to bottom, for the settings as they are. ui::layout draws it;
//! here it can be checked without Windows.

use crate::machine::{self, Check};
use crate::switching::{Key, Style};
use crate::update::{self, Version};
use crate::words::{choices, count, lock_example, method_example};
use crate::{apps, chat, keys, macros, mine, savings, templates};
use std::collections::{BTreeMap, BTreeSet};
use wingosen_typing::hotkey::{ALT_Z, Clash, Hotkey, Refused};
use wingosen_typing::{AppRule, Scope, is_console_exe, offered_input_methods};

pub type Id = &'static str;

/// Places of the pages in `words::PAGES` that more than their own code asks for.
pub const APPS: usize = 3;
pub const CONVERT: usize = 4;
pub const BACKUP: usize = 5;
pub const CHECK: usize = 6;
pub const ABOUT: usize = 7;

/// The settings as shown, and what is open.
#[derive(Default)]
pub struct State {
    pub values: BTreeMap<Id, &'static str>,
    pub open: BTreeSet<Id>,
    /// None while the tray program, which does the switching, is not there.
    pub vietnamese: Option<bool>,
    pub windows10: bool,
    /// Windows is displayed in Vietnamese, and keeps a keyboard of its own for it.
    pub vietnamese_windows: bool,
    /// The tray program starts at sign-in.
    pub starts: bool,
    /// Where the keyboard is listed, None when in no language, and the key of Windows that switches.
    pub style: Option<Style>,
    pub switch_key: Key,
    /// The user's own switch key, which the tray program holds, and whether it
    /// runs but could not get the chord from Windows.
    pub own_key: Option<Hotkey>,
    pub own_key_lost: bool,
    /// The box that waits for a chord is open.
    pub capture: Option<Capture>,
    /// What is typed in the fields.
    pub texts: BTreeMap<Id, String>,
    /// The entries of the lists, and which of them the search shows.
    pub entries: BTreeMap<Id, Vec<macros::Pair>>,
    pub shown: BTreeMap<Id, Vec<usize>>,
    /// Why the learned words are not there; empty while they are being read.
    pub learned_problem: Option<&'static str>,
    /// Everything learned is being forgotten.
    pub forgetting: bool,
    /// The box to put what was learned in a backup; never saved.
    pub with_learned: bool,
    /// A backup is waiting for the learned words.
    pub busy: bool,
    /// The machine as last looked at; Windows is changing its keyboard list.
    pub checks: Vec<Check>,
    pub fixing: bool,
    /// The line on the log folder, and whether there is one.
    pub log_folder: String,
    pub has_log_folder: bool,
    /// How the last conversion went.
    pub convert_status: String,
    /// The installed version as the page says it, a newer release, and whether an administrator turned
    /// the check for one off.
    pub version: String,
    pub update: Option<Version>,
    pub update_off: bool,
    /// The macro whose line is being changed, and when what is in the two fields expands.
    pub editing: Option<String>,
    pub scope: Scope,
    /// The saved macros could not be read: nothing may be written over them.
    pub macros_unread: bool,
    /// What is open on the page for macros of several lines.
    pub template: templates::Draft,
    /// A file's macros for keys the user has with another text, offered until the table changes.
    pub offer: Vec<macros::Pair>,
    /// The chat abbreviations kept as typed; None when that cannot be read.
    pub kept: Option<BTreeSet<String>>,
    /// Why what was pasted for a word was refused.
    pub refused_paste: Option<&'static str>,
    /// The rules of single apps, with one just added that has nothing of its own yet; the apps open
    /// now; and the program whose row is open.
    pub rules: Vec<AppRule>,
    pub apps: Vec<apps::App>,
    /// ConsoleProcs, which has no box: the programs typed into as consoles.
    pub consoles: Option<String>,
    pub open_app: Option<String>,
    pub added_app: Option<apps::App>,
}

/// The switch of the keyboard in use: not a saved setting.
pub const VIETNAMESE: Id = "vietnamese";
/// The switch of the start at sign-in: kept by Windows, not a saved setting.
pub const STARTUP: Id = "startup";
/// Windows' key that switches, and where the keyboard is listed: Windows' settings, not saved ones.
pub const SWITCH_KEY: Id = "switch-key";
pub const SWITCH_STYLE: Id = "switch-style";
/// When a macro expands: kept in the table with it, not a setting.
pub const MACRO_SCOPE: Id = "macro-scope";
pub const TEMPLATE_SCOPE: Id = "template-scope";
pub const SCOPES: [Scope; 3] = [Scope::Both, Scope::Vietnamese, Scope::English];

/// What a list says of a macro that does not always expand.
pub fn scope_note(scope: Scope) -> &'static str {
    SCOPES.iter().position(|s| *s == scope).filter(|n| *n > 0).map_or("", |n| choices(MACRO_SCOPE)[n])
}

impl State {
    pub fn is_console(&self, exe: &str) -> bool {
        is_console_exe(exe, self.consoles.as_deref())
    }
    pub fn value(&self, id: &str) -> &'static str {
        self.values.get(id).copied().unwrap_or("")
    }
    pub fn is_on(&self, id: &str) -> bool {
        match id {
            VIETNAMESE => self.vietnamese == Some(true),
            STARTUP => self.starts,
            "with-learned" => self.with_learned,
            "UpdateCheck" => !self.update_off && self.value(id) == "1",
            // 1, set by hand, logs events only.
            "Log" => self.value(id) != "0",
            _ => self.value(id) == "1",
        }
    }
    /// Which of its choices a setting is at.
    pub fn picked(&self, id: &str) -> usize {
        match id {
            apps::VIETNAMESE | apps::METHOD | apps::CHARSET | apps::TYPOS => self.open_rule().map_or(0, |r| apps::picked(r, id)),
            SWITCH_KEY => match self.own_key {
                Some(ALT_Z) => Key::ALL.len(),
                Some(_) => Key::ALL.len() + 1,
                None => Key::ALL.iter().position(|k| *k == self.switch_key).unwrap_or(0),
            },
            MACRO_SCOPE => SCOPES.iter().position(|s| *s == self.scope).unwrap_or(0),
            TEMPLATE_SCOPE => SCOPES.iter().position(|s| *s == self.template.scope).unwrap_or(0),
            SWITCH_STYLE => Style::offered(self.style).iter().position(|s| Some(*s) == self.style).unwrap_or(0),
            _ => self.values_of(id).iter().position(|v| *v == self.value(id)).unwrap_or(0),
        }
    }
    /// The values of a setting's choices, in their order.
    pub fn values_of(&self, id: &str) -> Vec<&'static str> {
        match id {
            "InputMethod" => offered_input_methods(self.value(id)).collect(),
            _ => keys::spec(id).map_or(vec![], |s| s.values.clone()),
        }
    }
    /// A box's items.
    pub fn choices(&self, id: &str) -> Vec<String> {
        if id == apps::APP {
            let there = |a: &apps::App| self.rules.iter().any(|r| r.exe == a.exe);
            let open = self.apps.iter().map(|a| a.label() + if there(a) { ": đã đặt riêng" } else { "" });
            return open.chain(["Chọn tệp…".to_string()]).collect();
        }
        if id == SWITCH_STYLE {
            return Style::offered(self.style).into_iter().map(|s| s.name().to_string()).collect();
        }
        if id == SWITCH_KEY {
            let mut all: Vec<String> = choices(id).iter().map(|s| s.to_string()).collect();
            if self.style == Some(Style::Alone) {
                all[Key::ALL.len() - 1] = "Chỉ bấm biểu tượng V / E".into();
            }
            all.push("Alt+Z (như UniKey)".into());
            all.extend(self.own_key.filter(|k| *k != ALT_Z).map(|k| k.label()));
            all.push("Phím khác…".into());
            return all;
        }
        let shown = match id {
            "InputMethod" => self.values_of(id),
            apps::METHOD => {
                let now = self.open_rule().and_then(|r| r.method).unwrap_or("");
                ["Như chung"].into_iter().chain(offered_input_methods(now)).collect()
            }
            _ => choices(id).to_vec(),
        };
        shown.into_iter().map(String::from).collect()
    }
    /// The item a box is at.
    pub fn choice(&self, id: &str) -> String {
        if id == apps::APP {
            return String::new();
        }
        if let Some(s) = self.open_rule().filter(|_| apps::is_box(id)).and_then(|r| apps::shown(r, id, self.is_console(&r.exe))) {
            return s.into();
        }
        self.choices(id).into_iter().nth(self.picked(id)).unwrap_or_default()
    }
    pub fn open_rule(&self) -> Option<&AppRule> {
        self.rules.iter().find(|r| Some(&r.exe) == self.open_app.as_ref())
    }
    pub fn enabled(&self, id: &str) -> bool {
        match id {
            VIETNAMESE => self.vietnamese.is_some(),
            // Nothing learns while nothing guesses, and the count matters only while something learns.
            "LearnDiacritics" => self.guesses(),
            "KeepAfter" => self.guesses() && self.is_on("LearnDiacritics"),
            "mine-add" => self.candidate().is_ok(),
            "forget" => !self.forgetting,
            "keyboard-add" | "keyboard-remove" => !self.fixing,
            // Off the keyboard list there is nothing to switch: the check page puts it back.
            SWITCH_KEY | SWITCH_STYLE => !self.fixing && self.style.is_some(),
            "hotkey-use" => !self.fixing && self.capture.as_ref().is_some_and(|c| c.says().1),
            "UpdateCheck" => !self.update_off,
            "copy-result" => !self.text("result").is_empty(),
            "open-folder" => self.has_log_folder,
            "backup-file" | "restore-file" | "with-learned" => !self.busy,
            // The Microsoft layout types ư ơ on [ ] whatever the setting says.
            "BracketTransform" => self.value("InputMethod") != "Microsoft layout",
            // Only Telex types a mark with a letter that also spells an English word.
            "PreferEnglish" => self.is_on("AutoNonVnRestore") && self.value("InputMethod").starts_with("Telex"),
            // Without restoring, the core has no word to go back to.
            "DropExtraKeys" => self.is_on("AutoNonVnRestore"),
            "ShortFinals" | "ShortOnsets" => savings::has_short_typing(self.value("InputMethod")),
            "MacrosInEnglish" => self.is_on("Macros") && self.types_english(),
            "macro-add" => !self.macros_unread && self.edit().usable,
            "import" | "templates" | "macro-edit" | "macro-delete" => !self.macros_unread,
            "template-delete" => self.template.saved.is_some(),
            "export" => !self.macros_unread && !self.entries("macros").is_empty(),
            apps::METHOD | apps::CHARSET | apps::TYPOS => self.open_rule().is_some_and(|r| apps::shown(r, id, self.is_console(&r.exe)).is_none()),
            _ => true,
        }
    }
    pub fn text(&self, id: &str) -> &str {
        self.texts.get(id).map_or("", String::as_str)
    }
    pub fn entries(&self, list: &str) -> &[macros::Pair] {
        // One table on two pages.
        let list = if list == "templates" { "macros" } else { list };
        self.entries.get(list).map_or(&[], Vec::as_slice)
    }
    /// The entries a list shows, by their places.
    pub fn shown(&self, list: &str) -> &[usize] {
        self.shown.get(list).map_or(&[], Vec::as_slice)
    }
    pub fn mine(&self) -> Vec<String> {
        self.entries("mine").iter().map(|e| e.0.clone()).collect()
    }
    /// What the two fields over the macro table hold now.
    pub fn edit(&self) -> macros::Edit {
        macros::edit(self.entries("macros"), self.editing.as_deref(), self.text("macro-key"), self.text("macro-text"))
    }
    /// The abbreviation and the text on the page for macros of several lines.
    pub fn typed_template(&self) -> (String, String) {
        (self.text("template-key").trim().to_string(), self.text("template-text").to_string())
    }
    pub fn template_problem(&self) -> Option<templates::Problem> {
        let (key, text) = self.typed_template();
        self.template.problem(self.entries("macros"), &key, &text)
    }
    pub fn is_kept(&self, key: &str) -> bool {
        self.kept.as_ref().is_some_and(|k| k.contains(&key.to_lowercase()))
    }
    /// The macros a file for Unikey cannot hold.
    pub fn left_out(&self) -> usize {
        self.entries("macros").len() - macros::unikey_rows(self.entries("macros")).len()
    }
    pub fn candidate(&self) -> Result<String, String> {
        mine::candidate(self.text("mine-word"), &self.mine())
    }
    /// Gives a list its entries.
    pub fn fill(&mut self, list: Id, entries: Vec<impl Into<macros::Pair>>) {
        let entries: Vec<macros::Pair> = entries.into_iter().map(Into::into).collect();
        let (was, now) = (self.entries(list).len(), entries.len());
        self.entries.insert(list, entries);
        self.search(list);
        // An edited entry stays in sight and the rows in their places, whatever is searched for.
        if list == "macros" && was != now {
            self.search("templates");
        }
    }
    /// Finds again what the list shows, after a change of it or of what is looked for.
    pub fn search(&mut self, list: Id) {
        if list == "macros" || list == "templates" {
            let field = if list == "macros" { "macro-find" } else { "template-find" };
            let found = macros::search(self.entries(list), self.text(field));
            self.shown.insert(list, found);
            return;
        }
        let wanted = if list == "learned" { mine::fold(self.text("find-word")) } else { String::new() };
        let all = self.entries(list);
        let found = (0..all.len()).filter(|&i| wanted.is_empty() || mine::fold(&all[i].0).contains(&wanted)).collect();
        self.shown.insert(list, found);
    }
    /// Whether Ngó Sen still gets the keys while English is typed.
    fn types_english(&self) -> bool {
        self.style.is_some_and(Style::own_mode)
    }
    /// Why a macro for English does nothing now; empty when it works.
    pub fn scope_problem(&self, scope: Scope) -> &'static str {
        if scope != Scope::English || self.types_english() {
            return "";
        }
        "Chưa chạy được khi gõ tiếng Anh: ở trang Gõ chữ, đổi Cách chuyển Anh/Việt sang Chỉ Ngó Sen."
    }
    fn guesses(&self) -> bool {
        let app = |r: &AppRule| !r.off && r.fixes_typos == Some(true);
        self.is_on("FixTypos") || self.is_on("GuessDiacritics") || self.rules.iter().any(app)
    }
}

/// What stands on the right of a row.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Side {
    None,
    Toggle(Id),
    Choice(Id),
    /// Keys to press, each drawn as a key. No page has one now.
    #[allow(dead_code)]
    Keys(&'static str),
    Push(Id, &'static str),
    /// The page's main button.
    Main(Id, &'static str),
    /// A button, then a switch.
    Both(Id, &'static str, Id),
    /// Two buttons; the second is the main one.
    Two((Id, &'static str), (Id, &'static str)),
}

pub enum Block {
    Row {
        label: &'static str,
        help: String,
        example: String,
        side: Side,
        boxed: bool,
        line: bool,
    },
    Group {
        id: Id,
        label: &'static str,
        help: String,
        open: bool,
    },
    Field(Id),
    /// The field to try typing in, under its name and what it is for.
    Try(&'static str, &'static str),
    /// A field and the button that takes what is in it.
    Entry(Id, Id, &'static str),
    List(Id),
    /// A box to tick, its label and a line under it.
    Check(Id, &'static str, &'static str),
    /// A tinted box: a line made up here, what it means, and its button.
    Card(String, String, Side),
    /// One check of the machine.
    Machine {
        ok: bool,
        title: String,
        detail: String,
        side: Side,
        line: bool,
    },
    /// Two choices with a button between that swaps them.
    Swap([(Id, &'static str); 2]),
    /// A name over a list, and the button that opens what can be added to it.
    Add(&'static str, Id, &'static str),
    /// The row of an app with settings of its own, which opens to them: its place, name, and what they are.
    App {
        row: u32,
        name: String,
        summary: String,
        open: bool,
    },
    /// Starts the frame of the open app's settings, right under its row, and ends it.
    Frame(bool),
    /// Two tall fields side by side, each under its name.
    Pair(Id, Id),
    /// Buttons in a row, the main one named: at the left edge, or at the right beside a line of text.
    Buttons {
        all: Vec<(Id, &'static str)>,
        main: Option<Id>,
        beside: Option<String>,
    },
    /// The icon beside the name, the version and what this is.
    Mark(String),
    Heading(&'static str),
    /// The two fields of a macro, their button, and one to stop changing a line.
    Macro {
        title: String,
        button: &'static str,
        cancel: bool,
    },
    /// The search over the macro table, with the buttons for files.
    MacroFind,
    /// All of the page that edits macros of several lines.
    Templates,
    /// A line and the button it offers.
    Offer(String, Id, &'static str),
    /// A line in the weight of a label.
    Line(String),
    Note(String),
    Gap(i32),
    /// A thin line across the page.
    Rule,
}

fn row(label: &'static str, help: &str, example: &str, side: Side) -> Block {
    Block::Row { label, help: help.into(), example: example.into(), side, boxed: false, line: true }
}

impl Block {
    /// The last row before a gap has no line under it.
    fn last(mut self) -> Block {
        if let Block::Row { line, .. } = &mut self {
            *line = false;
        }
        self
    }
    fn boxed(mut self) -> Block {
        if let Block::Row { boxed, line, .. } = &mut self {
            (*boxed, *line) = (true, false);
        }
        self
    }
}

/// The page, or the list opened from it.
pub fn page(s: &State, page: usize, sub: Option<Id>) -> Vec<Block> {
    match (sub, page) {
        (None, 0) => typing(s),
        (None, 1) => quick(s),
        (None, 2) => advanced(s),
        (None, APPS) => by_app(s),
        (None, CONVERT) => convert(s),
        (None, BACKUP) => backup(),
        (None, CHECK) => check(s),
        (Some("learned"), _) => learned(s),
        (Some("templates"), _) => vec![Block::Templates],
        (Some(_), _) => my_words(s),
        _ => about(s),
    }
}

/// The page's stops for Tab, in order.
#[cfg(test)]
fn stops(s: &State, blocks: &[Block]) -> Vec<Id> {
    let all = blocks.iter().flat_map(|b| match b {
        Block::Row { side, .. } | Block::Card(_, _, side) | Block::Machine { side, .. } => match side {
            Side::Toggle(id) | Side::Choice(id) | Side::Push(id, _) | Side::Main(id, _) => vec![*id],
            Side::Both(id, _, toggle) => vec![*id, *toggle],
            Side::Two((a, _), (b, _)) => vec![*a, *b],
            Side::None | Side::Keys(_) => vec![],
        },
        Block::Group { id, .. } | Block::Field(id) => vec![*id],
        Block::Try(..) => vec!["try"],
        Block::List(id) if !s.shown(id).is_empty() => vec![*id],
        Block::Entry(field, button, _) => vec![*field, *button],
        Block::Macro { cancel, .. } => {
            let all = ["macro-key", "macro-text", MACRO_SCOPE, "macro-add", "macro-cancel"];
            all[..if *cancel { 5 } else { 4 }].to_vec()
        }
        Block::Swap([(from, _), (to, _)]) => vec![*from, "swap", *to],
        Block::Add(_, id, _) => vec![*id],
        Block::App { .. } => vec![apps::ROW],
        Block::Pair(a, b) => vec![*a, *b],
        Block::Buttons { all, .. } => all.iter().map(|b| b.0).collect(),
        Block::MacroFind => vec!["macro-find", "import", "export"],
        Block::Templates => vec!["template-find", "template-add", "template-key", TEMPLATE_SCOPE, "template-text", "template-delete"],
        Block::Offer(_, id, _) | Block::Check(id, ..) => vec![*id],
        _ => vec![],
    });
    all.filter(|id| s.enabled(id)).collect()
}

const NOT_LISTED: &str = "Ngó Sen đang không có trong danh sách bàn phím của Windows. Thêm lại ở trang Kiểm tra máy.";

fn typing(s: &State) -> Vec<Block> {
    let on = if s.vietnamese.is_some() {
        "Đổi như khi bấm biểu tượng V / E cạnh đồng hồ."
    } else {
        "Chương trình nền của Ngó Sen chưa chạy nên chưa đổi được ở đây. Đóng cửa sổ này rồi mở lại Ngó Sen từ menu Start."
    };
    // Windows has these two without anyone choosing: say so, or the box
    // reads as something a new user must set.
    let switch_key = match s.own_key {
        _ if s.style.is_none() => NOT_LISTED.to_string(),
        Some(key) if s.own_key_lost => {
            format!(
                "{} đang bị một chương trình khác giữ nên chưa chạy. Chọn tổ hợp khác, hoặc {}.",
                key.label(),
                if s.style == Some(Style::Alone) { "bấm biểu tượng V / E" } else { "dùng Win+Space" }
            )
        }
        Some(key) if !s.starts => {
            format!(
                "{} sẽ không chạy sau khi mở máy, vì biểu tượng Ngó Sen không tự bật. Bật lại ở dòng Khởi động cùng Windows, hoặc dùng {}.",
                key.label(),
                if s.style == Some(Style::Alone) { "Ctrl+Shift" } else { "Win+Space" }
            )
        }
        // Win+Space has no other keyboard to go to.
        Some(_) if s.style == Some(Style::Alone) => {
            "Cần biểu tượng Ngó Sen đang chạy. Khi không có thì dùng Ctrl+Shift.".to_string()
        }
        Some(_) => "Cần biểu tượng Ngó Sen đang chạy. Win+Space lúc nào cũng được.".to_string(),
        None if s.style == Some(Style::Alone) => match s.switch_key {
            Key::CtrlShift => "Bấm biểu tượng V / E cạnh đồng hồ cũng đổi được.",
            _ => "Bấm biểu tượng V / E cạnh đồng hồ cũng đổi được. Khi biểu tượng không chạy thì dùng Ctrl+Shift.",
        }
        .to_string(),
        None if s.style != Some(Style::English) && s.switch_key == Key::AltShift => {
            "Windows có sẵn Win+Space và Alt+Shift. Quen phím khác thì chọn ở đây.".to_string()
        }
        None => "Win+Space lúc nào cũng dùng được.".to_string(),
    };
    let learn = if s.enabled("LearnDiacritics") {
        "Để đoán và sửa đúng hơn, Ngó Sen lưu những chữ có dấu bạn gõ, ngay trên máy này. Không gửi đi đâu."
    } else {
        "Chỉ học khi bật Sửa lỗi trượt phím (ở trên hoặc riêng cho một app), hoặc Đoán dấu ở trang Nâng cao."
    };
    // On, which is how it is installed, one line is enough: what turning
    // it off costs is told once it is off, and the page fits the window.
    let mut startup = "Tự bật biểu tượng Ngó Sen cạnh đồng hồ khi mở máy.".to_string();
    if !s.starts {
        startup = "Biểu tượng Ngó Sen cạnh đồng hồ không tự bật khi mở máy. Vẫn gõ tiếng Việt được, nhưng không còn biểu tượng, không báo bản mới và không báo khi bộ gõ khác (UniKey, EVKey…) cùng chạy.".to_string();
        if s.windows10 {
            startup += "\nTrên Windows 10, Win+Space có thể dừng ở mục không có Ngó Sen.";
        }
    }
    let mut all = vec![
        row("Gõ tiếng Việt", on, "", Side::Toggle(VIETNAMESE)).boxed(),
        Block::Gap(16),
        row("Kiểu gõ", "", method_example(s.value("InputMethod")), Side::Choice("InputMethod")),
        row("Phím chuyển Anh/Việt", &switch_key, "", Side::Choice(SWITCH_KEY)),
    ];
    if let Some(capture) = &s.capture {
        let title = capture.pressed.map_or("Bấm tổ hợp phím muốn dùng".to_string(), |k| k.label());
        let buttons = Side::Two(("hotkey-cancel", "Huỷ"), ("hotkey-use", "Dùng phím này"));
        all.extend([Block::Gap(8), Block::Card(title, capture.says().0, buttons), Block::Gap(8), Block::Rule]);
    }
    let switch_style = match s.style {
        None => NOT_LISTED,
        Some(_) if s.fixing => "Windows đang đổi danh sách bàn phím…",
        Some(Style::English) => {
            "Bàn phím tiếng Anh của Windows còn trong danh sách, nên cạnh đồng hồ có thêm ENG và một ô trống. Chọn Chỉ Ngó Sen để còn một chữ V / E."
        }
        Some(Style::Alone) if s.vietnamese_windows => {
            "Ngó Sen gõ cả tiếng Việt và tiếng Anh, đổi bằng phím chuyển hoặc bấm chữ V / E. Bàn phím Anh của Windows được cất đi. Windows đang hiển thị tiếng Việt nên giữ lại bàn phím Việt của nó: Win+Space vẫn chuyển sang đó được."
        }
        Some(Style::Alone) => {
            "Ngó Sen gõ cả tiếng Việt và tiếng Anh, đổi bằng phím chuyển hoặc bấm chữ V / E. Bàn phím Anh, Việt của Windows được cất đi; chọn Theo Windows thì bàn phím tiếng Anh trở lại."
        }
        Some(Style::Windows) => "Đổi giữa hai bàn phím VIE và ENG của Windows.",
    };
    all.extend([
        row("Cách chuyển Anh/Việt", switch_style, "", Side::Choice(SWITCH_STYLE)),
        row("Khởi động cùng Windows", &startup, "", Side::Toggle(STARTUP)),
        row(
            "Sửa lỗi trượt phím",
            "Sửa chữ gõ trượt phím. Đôi khi đổi nhầm chữ vốn đúng: bấm Backspace ngay sau dấu cách để trả lại. Chưa chạy trong Excel, LibreOffice, Telegram và vài app khác. Terminal bật riêng ở trang Theo từng app.",
            "xem phmi → xem phim",
            Side::Toggle("FixTypos"),
        ),
        row("Học từ chữ bạn gõ", learn, "", Side::Both("learned", "Xem chữ đã học", "LearnDiacritics")),
        Block::Try("Gõ thử", "Ô này gõ bằng chính Ngó Sen đang chạy, với cài đặt đang chọn."),
    ]);
    all
}

/// The box that waits for the chord of the user's own switch key.
#[derive(Default, Clone, Copy)]
pub struct Capture {
    /// What was pressed last; None while waiting.
    pub pressed: Option<Hotkey>,
    /// Another program holds that chord: Windows refused it when asked.
    pub taken: bool,
}

impl Capture {
    /// What the box says of the chord, and whether it may be used.
    pub fn says(&self) -> (String, bool) {
        let Some(key) = self.pressed else {
            // A chord another program holds never reaches this window.
            return ("Giữ Ctrl hoặc Alt rồi bấm thêm một phím. Bấm mà không thấy hiện gì thì tổ hợp đó đang bị chương trình khác giữ. Esc để huỷ.".into(), false);
        };
        let l = key.label();
        let other = "Hãy chọn tổ hợp khác.";
        if let Some(why) = key.refused() {
            let said = match why {
                Refused::NoModifier => "Cần giữ Ctrl hoặc Alt cùng một phím khác.".to_string(),
                Refused::WindowsKey => {
                    "Windows giữ các tổ hợp có phím Windows cho riêng nó. Hãy dùng Ctrl hoặc Alt.".to_string()
                }
                Refused::Universal(does) => format!("{l} là phím {does} ở mọi app. {other}"),
                Refused::Ours => format!("{l} là phím chuyển mã của Ngó Sen. {other}"),
                Refused::Unknown => {
                    "Ngó Sen chưa dùng được phím này. Hãy thử chữ cái, chữ số, phím F hoặc dấu.".to_string()
                }
            };
            return (said, false);
        }
        if self.taken {
            return (format!("{l} đang bị một chương trình khác giữ. {other}"), false);
        }
        let lost = "Dùng ở đây thì các app đó không nhận được nữa.";
        let said = match key.clash() {
            Some(Clash::Nvidia) => {
                format!("{l} cũng là phím mở bảng NVIDIA khi chơi game. Máy có card NVIDIA thì nên chọn tổ hợp khác.")
            }
            Some(Clash::Suggestions) => format!(
                "{l} đang là phím gợi ý trong VS Code và các trình viết mã, chọn cả cột trong Excel, xoá định dạng trong Word. {lost}"
            ),
            Some(Clash::EditorTerminal) => format!("{l} đang là phím mở cửa sổ dòng lệnh trong VS Code. {lost}"),
            Some(Clash::QuickFix) => format!("{l} đang là phím sửa nhanh trong VS Code và Visual Studio. {lost}"),
            Some(Clash::Comment) => format!("{l} đang là phím ghi chú dòng trong các trình viết mã. {lost}"),
            Some(Clash::ExcelDate) => format!("{l} đang là phím điền ngày hôm nay trong Excel. {lost}"),
            Some(Clash::Menu) => format!(
                "Alt và một chữ cái mở menu trong nhiều app, như Alt+F mở File. Dùng ở đây thì các app đó không nhận được {l} nữa."
            ),
            None => format!(
                "Từ giờ {l} chỉ còn dùng để chuyển Anh/Việt; app nào đang dùng tổ hợp này sẽ không nhận được nó nữa."
            ),
        };
        (said, true)
    }
}

/// The groups of Nâng cao; the first is open when the window opens.
pub const FIRST_GROUP: Id = "group-fix";

fn advanced(s: &State) -> Vec<Block> {
    let mut all = vec![];
    let mut group = |id: Id, label, help: &str, rows: Vec<Block>| {
        let open = s.open.contains(id);
        all.push(Block::Group { id, label, help: help.into(), open });
        if open {
            all.extend(rows);
            all.push(Block::Gap(8));
        }
    };
    let keep = if s.enabled("KeepAfter") {
        "Chữ Đoán dấu đã đổi mà bạn bấm Backspace trả lại đủ số lần này thì từ đó về sau giữ nguyên như gõ."
    } else {
        "Chỉ dùng khi bật Đoán dấu, và Học từ chữ bạn gõ ở trang Gõ chữ."
    };
    let prefer_english = if s.enabled("PreferEnglish") {
        "is, of giữ tiếng Anh. Tắt thì ra í, ò trước."
    } else {
        "Chỉ dùng khi gõ Telex và bật “Giữ nguyên từ không phải tiếng Việt”."
    };
    let drop_keys = if s.enabled("DropExtraKeys") {
        "Khi bạn bấm dấu cách. Bấm Backspace ngay sau đó để lấy lại chữ đã gõ. Tắt thì chỉ Sửa lỗi trượt phím (nếu bật) còn bỏ phím thừa."
    } else {
        "Chỉ dùng khi bật “Giữ nguyên từ không phải tiếng Việt”."
    };
    group(
        FIRST_GROUP,
        "Sửa chữ",
        "Sửa lỗi hỏi ngã, đoán dấu, giữ nguyên từ không phải tiếng Việt, phím chốt chữ",
        vec![
            row(
                "Sửa lỗi hỏi, ngã",
                "Sửa dấu hỏi, dấu ngã gõ nhầm khi bạn bấm dấu cách. Bấm Backspace ngay sau đó để lấy lại chữ đã gõ. Chữ bạn thêm vào Chữ của tôi được giữ nguyên.",
                "chổ → chỗ    cũa → của",
                Side::Toggle("FixMisspellings"),
            ),
            row(
                "Đoán dấu",
                "Thêm dấu cho chữ gõ không dấu. Đổi cả chữ bạn cố ý gõ không dấu, như mac: bấm Backspace ngay sau dấu cách để trả lại. Chưa chạy trong Excel, LibreOffice, Telegram, Terminal và vài app khác.",
                "toi di hoc → toi đi học",
                Side::Toggle("GuessDiacritics"),
            ),
            row("Giữ chữ như đã gõ khi trả về", keep, "", Side::Choice("KeepAfter")),
            row(
                "Giữ nguyên từ không phải tiếng Việt",
                "Chữ không phải tiếng Việt trả về đúng các phím đã gõ. Khi bật Đoán dấu, chữ tiếng Anh vẫn có thể được giữ theo câu dù tắt mục này.",
                "windows → windows    rose → rose",
                Side::Toggle("AutoNonVnRestore"),
            ),
            row(
                "Ưu tiên từ tiếng Anh trùng phím",
                prefer_english,
                "is → is    em is → em í",
                Side::Toggle("PreferEnglish"),
            ),
            row(
                "Tự bỏ phím thừa và thêm dấu cách",
                drop_keys,
                "đượcd → được    côngty → công ty",
                Side::Toggle("DropExtraKeys"),
            ),
            row(
                "Phím chốt chữ",
                "Nhấp riêng phím này: chữ đang gõ giữ y như đang thấy.",
                &lock_example(s.value("InputMethod"), s.value("LockWordKey")),
                Side::Choice("LockWordKey"),
            )
            .last(),
        ],
    );
    // In the group's own line, so a legacy charset left on is seen while it is closed.
    let style = if s.is_on("ModernStyle") { "mới" } else { "cũ" };
    group(
        "group-charset",
        "Bảng mã và cách bỏ dấu",
        &format!("Đang dùng {}, bỏ dấu kiểu {style}", s.value("OutputCharset")),
        vec![
            row(
                "Bảng mã",
                "Để Unicode. Chỉ đổi sang TCVN3 (ABC) hay VNI Windows khi soạn văn bản bằng font cũ như .VnTime, VNI-Times: ở nơi khác chữ sẽ ra ký tự lạ. Cửa sổ dòng lệnh luôn gõ Unicode.",
                "",
                Side::Choice("OutputCharset"),
            ),
            row("Cách bỏ dấu", "Dấu nằm ở đâu khi chữ có hai nguyên âm.", "", Side::Choice("ModernStyle")).last(),
        ],
    );
    let icon = if s.value("TrayIcon") == "hidden" && s.style == Some(Style::Alone) {
        "Vẫn hiện: chỉ biểu tượng V / E này cho biết đang gõ tiếng gì."
    } else if s.value("TrayIcon") == "hidden" && s.style == Some(Style::English) {
        "Vẫn hiện: ở Chỉ Ngó Sen, chỉ biểu tượng V / E này cho biết đang gõ tiếng gì."
    } else if s.value("TrayIcon") == "hidden" {
        "Xem ENG/VIE của Windows để biết đang gõ tiếng gì. Mở cài đặt từ menu Start."
    } else {
        "Nằm cạnh đồng hồ, cho biết đang gõ tiếng Việt (V) hay tiếng Anh (E)."
    };
    all.extend([
        Block::Heading("Khác"),
        row(
            "Dùng Chữ của tôi",
            "Những chữ Ngó Sen luôn coi là đúng: không sửa thành chữ khác, cũng không trả chữ có dấu về phím đã gõ.",
            "",
            Side::Both("mine", "Xem và thêm chữ", "EnableDictionary"),
        ),
        row(
            "Hai gạch nối ra gạch dài",
            "Trong cửa sổ dòng lệnh và ô địa chỉ, -- giữ nguyên.",
            "a--b → a—b",
            Side::Toggle("DoubleHyphenToEmDash"),
        ),
        row("Biểu tượng trên thanh tác vụ", icon, "", Side::Choice("TrayIcon")).last(),
    ]);
    all
}

fn note(s: &str) -> Block {
    Block::Note(s.into())
}

fn quick(s: &State) -> Vec<Block> {
    let mut all = vec![];
    let method = s.value("InputMethod");
    let works = savings::has_short_typing(method);
    if works {
        let on = |name: &str| s.value(name) != "disabled";
        let percent =
            savings::percent(on("W2U"), on("BracketTransform"), s.is_on("ShortFinals"), s.is_on("ShortOnsets"));
        all.push(Block::Note(format!("Đang bớt khoảng {percent}% số phím so với gõ đủ chữ.")));
    }
    let table = s.entries("macros");
    let edit = s.edit();
    let hint = [s.scope_problem(s.scope), &edit.hint].join(" ").trim_start().to_string();
    let in_english = if !s.types_english() {
        "Cần Chỉ Ngó Sen, chọn ở dòng Cách chuyển Anh/Việt trong trang Gõ chữ. Theo Windows thì khi gõ tiếng Anh, Ngó Sen không nhận phím nào."
    } else if s.is_on("MacrosInEnglish") {
        "Bung cả khi biểu tượng đang là E. Không bung trong ô mật khẩu, cửa sổ dòng lệnh, trình viết mã và Excel."
    } else {
        "Khi biểu tượng đang là E, chỉ bung những chữ tắt chọn riêng “Gõ tiếng Anh”."
    };
    all.extend([
        Block::Heading("Gõ tắt"),
        row("Dùng gõ tắt", "Gõ chữ tắt rồi dấu cách hoặc dấu câu: ra cả cụm.", "", Side::Toggle("Macros")),
        row("Dùng cả khi gõ tiếng Anh", in_english, "", Side::Toggle("MacrosInEnglish")),
        Block::Gap(16),
        Block::Macro {
            title: s.editing.as_ref().map_or("Thêm gõ tắt".into(), |key| format!("Sửa gõ tắt “{key}”")),
            button: edit.button,
            cancel: s.editing.is_some(),
        },
        Block::Note(hint),
        Block::Offer(
            "Tin nhắn mẫu, địa chỉ, chữ ký có xuống dòng thì soạn ở trang riêng.".into(),
            "templates",
            "Soạn mẫu nhiều dòng…",
        ),
        Block::Gap(12),
        Block::MacroFind,
    ]);
    if !s.offer.is_empty() {
        let keys = macros::some(&macros::keys(&s.offer));
        all.push(Block::Offer(format!("Tệp ghi khác ở: {keys}."), "take-file", "Dùng chữ của tệp"));
    }
    all.push(if s.macros_unread {
        note("Không đọc được bảng gõ tắt đã lưu, nên tạm không cho sửa để khỏi ghi đè. Đóng rồi mở lại cửa sổ này; vẫn vậy thì khôi phục từ bản sao lưu.")
    } else if table.is_empty() {
        note("Chưa có gõ tắt nào. Thêm ở trên, hoặc nhập từ tệp. Đang dùng UniKey hay EVKey? Nhập tệp gõ tắt của nó (ukmacro.txt, evkmacro.txt).")
    } else if s.shown("macros").is_empty() {
        Block::Note(format!("Không có gõ tắt nào khớp “{}”.", s.text("macro-find").trim()))
    } else {
        Block::List("macros")
    });
    let open = s.open.contains("chat-list");
    all.extend([
        Block::Gap(12),
        note("Gõ tắt không chạy trong ô tìm kiếm của Start và các app chạy cách ly. Đừng lưu mật khẩu vào đây."),
        Block::Gap(8),
        Block::Rule,
        row(
            "Bung chữ viết tắt khi chat",
            "Bung theo danh sách có sẵn. Bung bằng dấu cách rồi xoá ngay thì ra lại chữ vừa gõ; chữ muốn luôn để nguyên thì chọn trong danh sách. Không bung trong Terminal, kể cả terminal trong VS Code.",
            "ko → không    dc → được",
            Side::Both("chat-view", if open { "Ẩn danh sách" } else { "Xem danh sách" }, "ChatShorthand"),
        ),
        Block::Gap(12),
        Block::Note(kept_line(s)),
    ]);
    if open {
        all.push(Block::List("chat"));
    }
    let layout = method == "Microsoft layout";
    let brackets = if layout {
        "Kiểu Microsoft tự gõ [ ] ra ư ơ."
    } else {
        "{ } ra Ơ Ư. Cần gõ dấu ngoặc thì chọn Không."
    };
    let vni = method == "VNI";
    let short = |help: String| {
        if works {
            help
        } else {
            "Chưa có tác dụng: chọn Telex hoặc VNI trong Kiểu gõ ở trang Gõ chữ.".into()
        }
    };
    let finals = short(format!(
        "Cuối chữ, g thay ng, h thay nh, k thay ch. Gõ đủ chữ vẫn ra đúng. {}",
        if vni {
            "Vài từ tiếng Anh và mã cũng đổi theo: log ra long, log2 ra lòng."
        } else {
            "Vài từ tiếng Anh cũng đổi theo: log ra long."
        }
    ));
    let onsets = short(format!(
        "Đầu chữ, z thay đ, f thay ph, j thay gi, q thay qu. zalo, facebook vẫn giữ nguyên, nhưng {}",
        if vni { "fan1 ra phán." } else { "fair ra phải." }
    ));
    all.extend([
        Block::Heading("Bớt phím"),
        row("Gõ w ra ư", "Với Telex, uw luôn ra ư dù chọn gì.", "", Side::Choice("W2U")),
        row("Gõ [ ] ra ơ ư", brackets, "", Side::Choice("BracketTransform")),
        row(
            "Âm cuối một phím",
            &finals,
            if vni { "kho6g → không    ah → anh" } else { "khoog → không    ah → anh" },
            Side::Toggle("ShortFinals"),
        ),
        row(
            "Phụ âm đầu một phím",
            &onsets,
            if vni { "zi → đi    fai3 → phải" } else { "zi → đi    jos → gió" },
            Side::Toggle("ShortOnsets"),
        ),
        row("Hai dấu cách ra dấu chấm", "Gõ hai dấu cách liền nhau để kết câu.", "xong␣␣ → xong. ", Side::Toggle("DoubleSpaceToPeriod")),
        row(
            "Tự viết hoa đầu câu",
            "Chữ đầu tiên sau . ! ? và dấu cách hoặc Enter.",
            "xong. roi → xong. Roi",
            Side::Toggle(keys::CAPITALS),
        ),
        row(
            "Tự viết hoa đầu dòng",
            "Chữ đầu tiên sau Enter hoặc ở đầu ô trống. Đầu ô chỉ ở ô cho đọc được chữ. Nên tắt nếu tên đăng nhập bị viết hoa.",
            "xin → Xin",
            Side::Toggle(keys::LINE_START),
        )
        .last(),
    ]);
    all
}

/// Whether `exe` is an editor with a terminal inside, by its name: the rule holds no folder, which
/// tells Ngó Sen of the other editors built from VS Code.
fn has_terminal(exe: &str) -> bool {
    wingosen_typing::is_code_editor(std::path::Path::new(exe), false)
        || ["kiro.exe", "trae.exe"].iter().any(|e| e.eq_ignore_ascii_case(exe))
}

fn by_app(s: &State) -> Vec<Block> {
    let mut all = vec![
        note("App không có ở đây gõ như chung. Đổi là có tác dụng ngay, không cần mở lại app."),
        Block::Gap(12),
        Block::Add("App đặt riêng", apps::APP, "Thêm app…"),
    ];
    if s.rules.is_empty() {
        all.extend([
            Block::Gap(12),
            note("Chưa có app nào. Đặt riêng khi một app cần gõ khác đi, ví dụ tắt tiếng Việt trong game."),
            note("Mở app đó lên trước, rồi bấm “Thêm app…”."),
        ]);
    }
    for (n, rule) in s.rules.iter().enumerate() {
        let open = s.open_app.as_ref() == Some(&rule.exe);
        all.push(Block::App { row: n as u32, name: rule.name.clone(), summary: apps::summary(rule, s.is_console(&rule.exe)), open });
        if !open {
            continue;
        }
        let console = !rule.off && s.is_console(&rule.exe);
        let charset = if console { "Cửa sổ dòng lệnh luôn gõ Unicode." } else { "" };
        let typos = if console {
            "Như chung ở đây là tắt. Khi bật, dấu cách sửa chữ gõ lộn hai phím hoặc thừa một phím, chỉ khi rất chắc; Backspace ngay sau đó trả lại. Mật khẩu gõ ở dòng lệnh cũng có thể bị sửa nếu có dấu cách."
        } else if !rule.off && has_terminal(&rule.exe) {
            "Bật ở đây thì terminal bên trong cũng được sửa, chỉ khi rất chắc; Backspace ngay sau đó trả lại. Mật khẩu gõ ở đó cũng có thể bị sửa nếu có dấu cách. Như chung thì terminal để nguyên."
        } else {
            ""
        };
        all.extend([
            Block::Frame(true),
            row("Tiếng Việt", "", "", Side::Choice(apps::VIETNAMESE)),
            row("Kiểu gõ", "", "", Side::Choice(apps::METHOD)),
            row("Bảng mã", charset, "", Side::Choice(apps::CHARSET)),
            row("Sửa lỗi trượt phím", typos, "", Side::Choice(apps::TYPOS)).last(),
            Block::Offer(format!("Tệp của app: {}", rule.exe), "app-delete", "Xoá cài đặt riêng"),
            Block::Frame(false),
        ]);
    }
    all
}

fn backup() -> Vec<Block> {
    vec![
        row(
            "Sao lưu ra tệp",
            "Mọi cài đặt, cài đặt theo từng app, bảng gõ tắt, Chữ của tôi và chữ viết tắt để nguyên. Ai có tệp cũng đọc được: đừng đưa người khác nếu gõ tắt có địa chỉ hay số tài khoản.",
            "",
            Side::Main("backup-file", "Sao lưu…"),
        )
        .last(),
        Block::Check(
            "with-learned",
            "Kèm chữ đã học",
            "Chữ đã học có thể cho thấy câu bạn từng gõ. Chỉ kèm khi tệp dành cho chính bạn.",
        ),
        row(
            "Khôi phục từ tệp",
            "Cài đặt và các bảng trong tệp thay cho những gì đang dùng; dùng ngay, hoàn tác được. Nhận cả tệp của Ngó Sen trên Linux. Phím chuyển Anh/Việt là của Windows nên không có trong tệp.",
            "",
            Side::Push("restore-file", "Khôi phục…"),
        )
        .last(),
    ]
}

fn convert(s: &State) -> Vec<Block> {
    vec![
        note("Chữ gõ bằng font .VnTime hay VNI-Times dùng bảng mã cũ. Chọn bảng mã gốc của chữ."),
        Block::Gap(8),
        Block::Swap([("ConvertFrom", "Từ bảng mã"), ("ConvertTo", "Sang bảng mã")]),
        row("Chữ hoa, chữ thường", "", "", Side::Choice("ConvertCase")),
        row("Bỏ dấu", "", "Tiếng Việt → Tieng Viet", Side::Toggle("ConvertStripDiacritics")).last(),
        Block::Gap(4),
        Block::Pair("source", "result"),
        Block::Buttons {
            all: vec![("paste", "Dán"), ("clear", "Xoá"), ("copy-result", "Chép kết quả")],
            main: Some("copy-result"),
            beside: Some(s.convert_status.clone()),
        },
        Block::Heading("Chuyển mã ngay trong app"),
        row(
            "Phím chuyển mã",
            "Chọn chữ trong app rồi bấm phím này: Ngó Sen đổi đoạn đó theo bảng mã ở trên. Ctrl+Z trả lại chữ cũ. Thứ bạn đã chép vẫn còn trong clipboard.",
            "",
            Side::Choice("ConvertHotkey"),
        )
        .last(),
        note(
            "Trong Word, chữ đậm, nghiêng, màu vẫn giữ nguyên. Ở app khác, đoạn có nhiều kiểu chữ sẽ thành một kiểu theo chữ đầu đoạn: nên chọn từng đoạn cùng kiểu.",
        ),
    ]
}

fn about(s: &State) -> Vec<Block> {
    let mut all = vec![Block::Mark(s.version.clone())];
    if let Some(v) = s.update.filter(|_| s.is_on("UpdateCheck")) {
        all.extend([
            Block::Card(
                format!("Đã có Ngó Sen {}", update::text(v)),
                "Cài đè lên bản đang dùng, cài đặt của bạn vẫn giữ nguyên.".into(),
                Side::Main("download", "Tải về"),
            ),
            Block::Gap(8),
        ]);
    }
    let check = if s.update_off {
        "Quản trị viên đã tắt việc này cho máy này."
    } else {
        "Mỗi ngày Ngó Sen hỏi GitHub một lần xem có bản mới không. GitHub chỉ thấy địa chỉ IP, như khi bạn mở trang đó bằng trình duyệt. Không gửi chữ bạn gõ."
    };
    all.extend([
        row("Website", "ngosen.github.io: hướng dẫn và bản mới.", "", Side::Push("website", "Mở website")),
        row("Báo khi có bản mới", check, "", Side::Toggle("UpdateCheck")),
        row(
            "Báo lỗi hoặc góp ý",
            "Nhắn Ngó Sen qua Messenger hoặc báo trên GitHub. Chép thông tin máy rồi dán kèm để tìm lỗi nhanh hơn.",
            "",
            Side::None,
        )
        .last(),
        Block::Buttons {
            all: vec![
                ("copy-info", "Chép thông tin máy"),
                ("messenger", "Mở Messenger"),
                ("github", "Báo lỗi trên GitHub"),
            ],
            main: None,
            beside: None,
        },
        Block::Heading("Ghi công"),
        Block::Gap(8),
        note("Lõi gõ ngosen-bamboo của Ngó Sen trên Linux (LGPL-2.1), dựa trên bamboo-core (MIT)."),
        note("Ngó Sen phát hành theo giấy phép GNU GPL phiên bản 3."),
    ]);
    all
}

fn check(s: &State) -> Vec<Block> {
    let (title, help) = machine::summary(&s.checks);
    let mut all = vec![Block::Card(title, help.into(), Side::Push("recheck", "Kiểm tra lại")), Block::Gap(8)];
    all.extend(s.checks.iter().enumerate().map(|(n, c)| Block::Machine {
        ok: c.ok,
        title: c.title.to_string(),
        detail: c.detail.clone(),
        side: match (c.addable, c.removable.is_empty()) {
            (true, _) => Side::Push("keyboard-add", if s.fixing { "Đang thêm…" } else { "Thêm lại" }),
            (_, false) => Side::Push("keyboard-remove", if s.fixing { "Đang gỡ…" } else { "Gỡ giúp tôi" }),
            _ => Side::None,
        },
        line: n + 1 < s.checks.len(),
    }));
    let log = if s.value("Log") == "1" {
        "Đang ghi sự kiện, chưa ghi từng phím. Tắt rồi bật lại để ghi cả từng phím."
    } else {
        "Ghi liên tục việc bộ gõ làm ở từng phím, cho lỗi cần theo dõi lâu; thường chỉ cần Lưu nhật ký gõ ở trên. Không ghi chữ đã gõ. Bật lên là bắt đầu nhật ký mới, gửi xong thì tắt."
    };
    all.extend([
        Block::Heading("Gửi lỗi"),
        row(
            "Lưu nhật ký gõ",
            "Bấm ngay sau khi gõ bị lỗi, rồi gửi tệp đó. Tệp ghi việc bộ gõ làm trong khoảng nửa phút vừa qua, không có chữ đã gõ. Cũng có trong menu Ngó Sen cạnh đồng hồ.",
            "",
            Side::Push("save-log", "Lưu nhật ký gõ"),
        ),
        row("Ghi nhật ký", log, "", Side::Toggle("Log")),
        row("Thư mục nhật ký", &s.log_folder, "", Side::Push("open-folder", "Mở thư mục")),
        row(
            "Thông tin máy",
            "Phiên bản Windows và Ngó Sen, các cài đặt, kết quả kiểm tra ở trên và cách bộ gõ thấy ô gõ của từng app. Không có chữ đã gõ, không có nội dung gõ tắt.",
            "",
            Side::Main("copy-info", "Chép thông tin máy"),
        )
        .last(),
    ]);
    all
}

fn kept_line(s: &State) -> String {
    let Some(kept) = &s.kept else {
        return "Không đọc được chữ nào đang để nguyên: tệp đang bận hoặc không mở được.".into();
    };
    let all: Vec<String> = chat::entries(kept).into_iter().map(|e| e.0).take_while(|k| s.is_kept(k)).collect();
    if all.is_empty() {
        "Chưa có chữ nào để nguyên.".into()
    } else {
        format!("Đang để nguyên: {}.", all.join(", "))
    }
}

fn learned(s: &State) -> Vec<Block> {
    let words = s.entries.get("learned").map(Vec::len);
    let line = match (s.learned_problem, words) {
        (Some(problem), _) => problem.into(),
        (None, None) => "Đang đọc…".into(),
        (None, Some(0)) => "Chưa học chữ mới nào.".into(),
        (None, Some(n)) => format!("Đã học {} chữ mới.", count(n)),
    };
    let mut all = vec![
        note(
            "Chữ không có trong bảng đoán mà bạn hay gõ, như tên riêng. Ngó Sen học nhầm chữ nào thì bấm Quên chữ đó.",
        ),
        Block::Gap(8),
        Block::Line(line),
    ];
    if words.unwrap_or(0) > 0 {
        all.extend([Block::Gap(6), Block::Field("find-word")]);
        all.push(if s.shown("learned").is_empty() {
            note("Không có chữ nào khớp.")
        } else {
            Block::List("learned")
        });
    }
    all.push(row(
        "Những gì Đoán dấu đã học",
        "Quên hết thì Đoán dấu chỉ đoán theo bảng, như trên máy mới cài.",
        "",
        Side::Push("forget", "Quên hết…"),
    ));
    let open = s.open.contains("group-how");
    all.push(Block::Group {
        id: "group-how",
        label: "Học thế nào, lưu ở đâu",
        help: "Học gì, không học ở đâu, và lưu trong tệp nào".into(),
        open,
    });
    if open {
        all.push(Block::Gap(14));
        all.extend([
            "Học những chữ có dấu đã vào ô: chữ bạn tự gõ có dấu, chữ Đoán dấu thêm dấu mà bạn để yên, và chữ bạn bấm Backspace trả lại như đã gõ đủ số lần đã chọn. Chữ bạn hay gõ không dấu và để yên cũng được học, để Đoán dấu thôi thêm dấu vào nó. Không học chữ bung ra từ gõ tắt.",
            "Lưu các cụm 1, 2 và 3 chữ liền nhau kèm số lần gặp, cả chỗ bắt đầu và kết thúc một đoạn gõ. Ghép các cụm lại có thể đọc ra những câu ngắn bạn đã gõ.",
            "Học khi một đoạn gõ kết thúc: bạn rời ô, bấm chuột, nhấn Enter, hoặc gõ một đoạn rất dài. Chữ gõ rồi xoá bằng Backspace vẫn có thể đã được học.",
            "Không học trong ô mật khẩu; trong VS Code và các trình soạn làm từ VS Code (Cursor, Windsurf, Antigravity…), nơi bạn gõ tên biến và lệnh; trong app chạy cách ly như ô tìm kiếm của Start; và ở những app chưa đoán và sửa chữ được. Không học khi tắt cả Đoán dấu lẫn Sửa lỗi trượt phím, hoặc khi tắt học; tắt học có hiệu lực ngay. Tắt học thì những gì đã học vẫn được dùng; muốn bỏ thì bấm Quên hết.",
            r"Lưu ở %LOCALAPPDATA%\NgoSen\learned-diacritics và vài tệp đi kèm, dạng văn bản thường, trong thư mục riêng của tài khoản Windows của bạn. Ghi khi bạn chuyển sang app khác, khi đóng app, và 5 phút một lần khi đang gõ. Không gửi đi đâu. Gỡ Ngó Sen thì các tệp này bị xoá.",
            "Chữ viết tắt khi chat không được học. Những chữ bạn chọn để nguyên ở trang Gõ nhanh vẫn giữ khi bấm Quên hết.",
        ].map(note));
    }
    all
}

fn my_words(s: &State) -> Vec<Block> {
    let mut all = vec![
        note("Ngó Sen coi những chữ này là đúng: không sửa thành chữ khác, cũng không trả chữ có dấu về phím đã gõ."),
        note(
            "Ô thêm chữ cũng gõ bằng Ngó Sen: chữ có dấu bị trả về phím đã gõ thì nhấp phím chốt chữ (mặc định Ctrl) để giữ dấu rồi bấm Thêm, hoặc dán chữ vào.",
        ),
        Block::Gap(8),
        Block::Entry("mine-word", "mine-add", "Thêm"),
    ];
    let hint = s.refused_paste.map(String::from).unwrap_or_else(|| s.candidate().err().unwrap_or_default());
    if !hint.is_empty() {
        all.push(Block::Note(hint));
    }
    // Why the words do less than the page promises, if they do.
    if !s.is_on("EnableDictionary") {
        if !s.entries("mine").is_empty() {
            all.push(note("“Chữ của tôi” đang tắt ở trang Nâng cao nên những chữ bên dưới chưa có tác dụng."));
        }
    } else if !s.is_on("AutoNonVnRestore") {
        all.push(note("“Giữ nguyên từ không phải tiếng Việt” đang tắt: danh sách này chỉ còn dùng khi đoán và sửa chữ."));
    }
    if !s.entries("mine").is_empty() {
        all.extend([Block::Gap(8), Block::List("mine")]);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn defaults() -> State {
        State {
            values: keys::ALL.iter().map(|s| (s.name, s.default)).collect(),
            open: [FIRST_GROUP].into(),
            vietnamese: Some(true),
            ..State::default()
        }
    }
    fn help(blocks: &[Block], name: &str) -> String {
        blocks
            .iter()
            .find_map(|b| match b {
                Block::Row { label, help, .. } | Block::Group { label, help, .. } if *label == name => {
                    Some(help.clone())
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("no {name}"))
    }

    #[test]
    fn tab_goes_down_the_page_past_what_is_off() {
        let mut s = defaults();
        assert_eq!(stops(&s, &page(&s, 0, None)), [VIETNAMESE, "InputMethod", STARTUP, "FixTypos", "learned", "try"]);
        s.values.insert("FixTypos", "1");
        assert_eq!(
            stops(&s, &page(&s, 0, None)),
            [VIETNAMESE, "InputMethod", STARTUP, "FixTypos", "learned", "LearnDiacritics", "try"]
        );
        s.vietnamese = None;
        assert_eq!(stops(&s, &page(&s, 0, None))[0], "InputMethod");
    }

    #[test]
    fn preferring_english_needs_telex_and_restoring() {
        let mut s = defaults();
        let name = "Ưu tiên từ tiếng Anh trùng phím";
        assert!(s.enabled("PreferEnglish"));
        assert!(help(&page(&s, 2, None), name).starts_with("is, of"));
        for (key, value, on) in [
            ("InputMethod", "Telex + VNI", true),
            ("InputMethod", "VNI", false),
            ("InputMethod", "Telex", true),
            ("AutoNonVnRestore", "0", false),
        ] {
            s.values.insert(key, value);
            assert_eq!(s.enabled("PreferEnglish"), on, "{key} {value}");
        }
        assert!(help(&page(&s, 2, None), name).starts_with("Chỉ dùng khi gõ Telex"));
    }

    #[test]
    fn dropping_extra_keys_needs_restoring() {
        let mut s = defaults();
        let name = "Tự bỏ phím thừa và thêm dấu cách";
        assert!(s.enabled("DropExtraKeys") && s.is_on("DropExtraKeys"));
        assert!(help(&page(&s, 2, None), name).starts_with("Khi bạn bấm"));
        s.values.insert("AutoNonVnRestore", "0");
        assert!(!s.enabled("DropExtraKeys"));
        assert!(help(&page(&s, 2, None), name).starts_with("Chỉ dùng khi bật"));
    }

    #[test]
    fn a_closed_group_is_one_stop() {
        let mut s = defaults();
        s.open.clear();
        let below = ["mine", "EnableDictionary", "DoubleHyphenToEmDash", "TrayIcon"];
        assert_eq!(stops(&s, &page(&s, 2, None)), [&[FIRST_GROUP, "group-charset"], &below[..]].concat());
        s.open.extend([FIRST_GROUP, "group-charset"]);
        s.values.insert("GuessDiacritics", "1");
        assert_eq!(
            stops(&s, &page(&s, 2, None)),
            [
                FIRST_GROUP,
                "FixMisspellings",
                "GuessDiacritics",
                "KeepAfter",
                "AutoNonVnRestore",
                "PreferEnglish",
                "DropExtraKeys",
                "LockWordKey",
                "group-charset",
                "OutputCharset",
                "ModernStyle",
                "mine",
                "EnableDictionary",
                "DoubleHyphenToEmDash",
                "TrayIcon",
            ]
        );
    }

    #[test]
    fn the_switch_boxes_follow_where_the_keyboard_is_listed() {
        let mut s = defaults();
        let first = |s: &State| stops(s, &page(s, 0, None));
        // In no language: nothing to set, and the line says where to put it back.
        assert!(!first(&s).contains(&SWITCH_KEY) && !first(&s).contains(&SWITCH_STYLE));
        assert!(help(&page(&s, 0, None), "Cách chuyển Anh/Việt").contains("Kiểm tra máy"));
        assert!(help(&page(&s, 0, None), "Phím chuyển Anh/Việt").contains("Kiểm tra máy"));
        s.style = Some(Style::Windows);
        assert_eq!(first(&s)[..5], [VIETNAMESE, "InputMethod", SWITCH_KEY, SWITCH_STYLE, STARTUP]);
        assert_eq!(
            (s.choice(SWITCH_KEY).as_str(), s.choice(SWITCH_STYLE).as_str()),
            ("Ctrl+Shift", "Theo Windows")
        );
        assert!(help(&page(&s, 0, None), "Cách chuyển Anh/Việt").contains("VIE và ENG"));
        assert_eq!(help(&page(&s, 0, None), "Phím chuyển Anh/Việt"), "Win+Space lúc nào cũng dùng được.");
        s.switch_key = Key::AltShift;
        assert!(help(&page(&s, 0, None), "Phím chuyển Anh/Việt").contains("Windows có sẵn"));
        (s.style, s.switch_key) = (Some(Style::English), Key::None);
        assert_eq!(
            (s.choice(SWITCH_KEY).as_str(), s.choice(SWITCH_STYLE).as_str()),
            ("Chỉ Win+Space", "Kiểu UniKey")
        );
        s.style = Some(Style::Alone);
        assert_eq!(
            (s.choice(SWITCH_KEY).as_str(), s.choice(SWITCH_STYLE).as_str()),
            ("Chỉ bấm biểu tượng V / E", "Chỉ Ngó Sen")
        );
        assert!(!help(&page(&s, 0, None), "Phím chuyển Anh/Việt").contains("Win+Space"));
        assert!(help(&page(&s, 0, None), "Cách chuyển Anh/Việt").contains("Bàn phím Anh, Việt của Windows được cất đi"));
        assert_eq!(s.choices(SWITCH_STYLE), ["Theo Windows", "Chỉ Ngó Sen"], "beside Windows' keyboard is not offered");
        s.vietnamese_windows = true;
        assert!(help(&page(&s, 0, None), "Cách chuyển Anh/Việt").contains("giữ lại bàn phím Việt"));
        s.style = Some(Style::English);
        assert!(help(&page(&s, 0, None), "Cách chuyển Anh/Việt").contains("Chọn Chỉ Ngó Sen"));
        assert_eq!(s.choices(SWITCH_STYLE), ["Theo Windows", "Kiểu UniKey", "Chỉ Ngó Sen"], "listed while it is chosen");
        // While Windows changes its list, neither box answers.
        s.fixing = true;
        assert!(!first(&s).contains(&SWITCH_KEY) && !first(&s).contains(&SWITCH_STYLE));
    }

    #[test]
    fn a_hidden_icon_stays_where_the_taskbar_says_nothing() {
        let mut s = defaults();
        s.values.insert("TrayIcon", "hidden");
        s.style = Some(Style::Windows);
        assert!(help(&page(&s, 2, None), "Biểu tượng trên thanh tác vụ").starts_with("Xem ENG/VIE"));
        s.style = Some(Style::English);
        assert!(help(&page(&s, 2, None), "Biểu tượng trên thanh tác vụ").starts_with("Vẫn hiện"));
    }

    #[test]
    fn lines_say_why_a_setting_is_off() {
        let mut s = defaults();
        assert!(help(&page(&s, 0, None), "Học từ chữ bạn gõ").starts_with("Chỉ học khi"));
        assert!(help(&page(&s, 2, None), "Giữ chữ như đã gõ khi trả về").starts_with("Chỉ dùng khi"));
        s.values.insert("GuessDiacritics", "1");
        assert!(help(&page(&s, 0, None), "Học từ chữ bạn gõ").starts_with("Để đoán"));
        assert!(help(&page(&s, 2, None), "Giữ chữ như đã gõ khi trả về").starts_with("Chữ Đoán dấu"));
        s.values.insert("LearnDiacritics", "0");
        assert!(help(&page(&s, 2, None), "Giữ chữ như đã gõ khi trả về").starts_with("Chỉ dùng khi"));
        s.vietnamese = None;
        assert!(help(&page(&s, 0, None), "Gõ tiếng Việt").contains("chưa chạy"));
        // One app that fixes typos learns too.
        let mut s = defaults();
        s.rules = apps::rules(&["a.exe\t\t\t\tA\tfix".into()]);
        assert!(help(&page(&s, 0, None), "Học từ chữ bạn gõ").starts_with("Để đoán"));
        s.rules = apps::rules(&["a.exe\toff\t\t\tA\tfix".into(), "b.exe\t\t\t\tB\tkeep".into()]);
        assert!(help(&page(&s, 0, None), "Học từ chữ bạn gõ").starts_with("Chỉ học khi"));
    }

    #[test]
    fn the_users_own_switch_key_is_a_choice_of_the_same_box() {
        let mut s = State { style: Some(Style::Windows), switch_key: Key::AltShift, starts: true, ..State::default() };
        assert_eq!(
            s.choices(SWITCH_KEY),
            ["Ctrl+Shift", "Alt+Shift", "Chỉ Win+Space", "Alt+Z (như UniKey)", "Phím khác…"]
        );
        assert_eq!(s.choice(SWITCH_KEY), "Alt+Shift");
        (s.own_key, s.switch_key) = (Some(ALT_Z), Key::None);
        assert_eq!(s.choice(SWITCH_KEY), "Alt+Z (như UniKey)");
        assert_eq!(s.choices(SWITCH_KEY).len(), 5);
        // One pressed by the user is listed while it is the one in use.
        s.own_key = Hotkey::parse("ctrl+`");
        assert_eq!(s.choice(SWITCH_KEY), "Ctrl+`");
        assert_eq!(s.choices(SWITCH_KEY)[4..], ["Ctrl+`", "Phím khác…"]);
        let help = |s: &State| match &typing(s)[3] {
            Block::Row { help, .. } => help.clone(),
            _ => panic!("not the switch key's row"),
        };
        assert!(help(&s).starts_with("Cần biểu tượng Ngó Sen đang chạy."));
        s.starts = false;
        assert!(help(&s).starts_with("Ctrl+` sẽ không chạy sau khi mở máy"));
        s.own_key_lost = true;
        assert!(help(&s).starts_with("Ctrl+` đang bị một chương trình khác giữ"));
    }

    #[test]
    fn the_box_for_a_chord_says_what_it_costs_before_it_is_used() {
        let mut s = State { style: Some(Style::Windows), ..State::default() };
        let first = |s: &State| stops(s, &page(s, 0, None));
        assert!(!first(&s).contains(&"hotkey-use"));
        s.capture = Some(Capture::default());
        // Tab skips the button that cannot be used yet.
        assert_eq!(first(&s)[1..4], [SWITCH_KEY, "hotkey-cancel", SWITCH_STYLE]);
        assert!(!s.enabled("hotkey-use"), "nothing pressed yet");
        let says = |text: &str, taken| {
            let pressed = Hotkey::parse(text).unwrap();
            Capture { pressed: Some(pressed), taken }.says()
        };
        // Known to be used elsewhere: said by name, and still allowed.
        for (chord, word) in [("alt+z", "NVIDIA"), ("ctrl+space", "Excel"), ("ctrl+`", "VS Code"), ("alt+q", "menu")] {
            let (said, ok) = says(chord, false);
            assert!(ok && said.contains(word), "{chord}: {said}");
        }
        let (said, ok) = says("ctrl+alt+z", false);
        assert!(ok && said.starts_with("Từ giờ Ctrl+Alt+Z chỉ còn dùng để chuyển Anh/Việt"));
        // Held by another program: Windows said no.
        let (said, ok) = says("ctrl+alt+z", true);
        assert!(!ok && said.starts_with("Ctrl+Alt+Z đang bị một chương trình khác giữ"));
        // Refused outright.
        let refused = |ctrl, alt, win, key| {
            Capture { pressed: Some(Hotkey { ctrl, alt, shift: false, win, key }), taken: false }.says()
        };
        assert_eq!(
            refused(true, false, false, 0x43),
            ("Ctrl+C là phím sao chép ở mọi app. Hãy chọn tổ hợp khác.".to_string(), false)
        );
        assert!(!refused(false, false, false, 0x5A).1 && !refused(true, false, true, 0x5A).1);
        s.capture = Some(Capture { pressed: Hotkey::parse("ctrl+`"), taken: false });
        assert!(s.enabled("hotkey-use"));
        assert_eq!(first(&s)[1..4], [SWITCH_KEY, "hotkey-cancel", "hotkey-use"]);
        s.fixing = true;
        assert!(!s.enabled("hotkey-use"));
    }

    #[test]
    fn the_start_at_sign_in_follows_windows() {
        let mut s = defaults();
        assert!(!s.is_on(STARTUP));
        // Off: what it costs, and on Windows 10 one thing more.
        assert!(help(&page(&s, 0, None), "Khởi động cùng Windows").contains("không báo bản mới"));
        assert!(!help(&page(&s, 0, None), "Khởi động cùng Windows").contains("Windows 10"));
        s.windows10 = true;
        assert!(help(&page(&s, 0, None), "Khởi động cùng Windows").contains("Windows 10"));
        // On, as installed: one line.
        s.starts = true;
        assert!(s.is_on(STARTUP));
        assert_eq!(
            help(&page(&s, 0, None), "Khởi động cùng Windows"),
            "Tự bật biểu tượng Ngó Sen cạnh đồng hồ khi mở máy."
        );
    }

    fn words(list: &[&str]) -> Vec<(String, String)> {
        list.iter().map(|w| (w.to_string(), String::new())).collect()
    }
    fn texts(blocks: &[Block]) -> String {
        blocks
            .iter()
            .filter_map(|b| if let Block::Note(t) | Block::Line(t) = b { Some(t.as_str()) } else { None })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn learned_words_come_with_their_search() {
        let mut s = defaults();
        let page_ = |s: &State| page(s, 0, Some("learned"));
        assert!(texts(&page_(&s)).contains("Đang đọc…"));
        s.learned_problem = Some("Chưa đọc được.");
        assert!(texts(&page_(&s)).contains("Chưa đọc được."));
        s.learned_problem = None;
        s.fill("learned", words(&[]));
        assert_eq!(stops(&s, &page_(&s)), ["forget", "group-how"]);
        s.fill("learned", words(&["Đắk", "tuỷ", "roé"]));
        assert_eq!(stops(&s, &page_(&s)), ["find-word", "learned", "forget", "group-how"]);
        s.texts.insert("find-word", "tủy".into());
        s.search("learned");
        assert_eq!(s.shown("learned"), [1]);
        s.texts.insert("find-word", "xyz".into());
        s.search("learned");
        assert!(texts(&page_(&s)).contains("Không có chữ nào khớp."));
        s.forgetting = true;
        assert_eq!(stops(&s, &page_(&s)), ["find-word", "group-how"]);
    }

    #[test]
    fn the_quick_page_follows_the_input_method_and_the_table() {
        let mut s = defaults();
        s.kept = Some(BTreeSet::new());
        let page_ = |s: &State| page(s, 1, None);
        assert!(texts(&page_(&s)).contains("Đang bớt khoảng") && texts(&page_(&s)).contains("Chưa có gõ tắt nào"));
        let first =
            ["Macros", "macro-key", "macro-text", MACRO_SCOPE, "templates", "macro-find", "import", "chat-view"];
        assert_eq!(stops(&s, &page_(&s))[..8], first);
        s.fill("macros", vec![("vn".to_string(), "Việt Nam".to_string())]);
        s.texts.extend([("macro-key", "hn".to_string()), ("macro-text", "Hà Nội".into())]);
        s.offer = vec![("vn".to_string(), "Viet Nam".to_string()).into()];
        s.editing = Some("vn".into());
        assert_eq!(stops(&s, &page_(&s))[1..6], ["macro-key", "macro-text", MACRO_SCOPE, "macro-add", "macro-cancel"]);
        assert_eq!(stops(&s, &page_(&s))[6..10], ["templates", "macro-find", "import", "export"]);
        s.macros_unread = true;
        assert!(texts(&page_(&s)).contains("Không đọc được bảng gõ tắt"));
        assert!(!["macro-add", "templates", "import", "export"].iter().any(|id| s.enabled(id)));
        s.macros_unread = false;
        s.texts.insert("macro-find", "xyz".into());
        s.search("macros");
        assert!(texts(&page_(&s)).contains("khớp “xyz”"));
        s.values.insert("InputMethod", "Microsoft layout");
        let off = stops(&s, &page_(&s));
        assert!(!["BracketTransform", "ShortFinals", "ShortOnsets"].iter().any(|id| off.contains(id)));
        assert!(
            help(&page_(&s), "Âm cuối một phím").starts_with("Chưa có tác dụng")
                && !texts(&page_(&s)).contains("Đang bớt")
        );
        s.values.insert("InputMethod", "VNI");
        assert!(help(&page_(&s), "Phụ âm đầu một phím").contains("fan1"));
    }

    #[test]
    fn macros_in_english_need_ngo_sen_to_get_the_keys() {
        let mut s = defaults();
        let name = "Dùng cả khi gõ tiếng Anh";
        for style in [None, Some(Style::Windows)] {
            s.style = style;
            assert!(!s.enabled("MacrosInEnglish"));
            assert!(help(&page(&s, 1, None), name).contains("Cách chuyển Anh/Việt"));
            assert!(!s.scope_problem(Scope::English).is_empty());
            assert!(s.scope_problem(Scope::Both).is_empty() && s.scope_problem(Scope::Vietnamese).is_empty());
        }
        for style in [Style::English, Style::Alone] {
            s.style = Some(style);
            assert!(s.enabled("MacrosInEnglish") && s.scope_problem(Scope::English).is_empty());
            assert!(help(&page(&s, 1, None), name).contains("chọn riêng"));
        }
        s.values.insert("MacrosInEnglish", "1");
        assert!(help(&page(&s, 1, None), name).contains("ô mật khẩu"));
        s.values.insert("Macros", "0");
        assert!(!s.enabled("MacrosInEnglish"));
        s.scope = Scope::English;
        assert_eq!(s.choice(MACRO_SCOPE), "Gõ tiếng Anh");
        assert_eq!((scope_note(Scope::Both), scope_note(Scope::Vietnamese)), ("", "Gõ tiếng Việt"));
    }

    #[test]
    fn the_page_for_several_lines_keeps_its_rows_while_an_entry_changes() {
        let pair = |k: &str, t: &str| macros::Pair::from((k.to_string(), t.to_string()));
        let mut s = defaults();
        s.fill("macros", vec![pair("bg", "Báo giá"), pair("stk", "123"), pair("gia", "9k")]);
        assert_eq!(stops(&s, &page(&s, 1, Some("templates")))[..2], ["template-find", "template-add"]);
        s.texts.insert("template-find", "giá".into());
        s.search("templates");
        assert_eq!((s.shown("templates"), s.shown("macros").len()), (&[0][..], 3));
        s.template = templates::Draft::of(&pair("bg", "Báo giá"));
        assert!(s.template_problem().is_some_and(|p| p.unfinished) && s.enabled("template-delete"));
        s.texts.extend([("template-key", " STK ".to_string()), ("template-text", "x".into())]);
        assert!(s.template_problem().unwrap().text.contains("“stk” đã dùng"));
        s.fill("macros", vec![pair("bg", "khác"), pair("stk", "123"), pair("gia", "9k")]);
        assert_eq!(s.shown("templates"), [0], "still there, though it no longer matches");
        s.fill("macros", vec![pair("gia", "giá")]);
        assert_eq!(s.shown("templates"), [0]);
    }

    #[test]
    fn the_backup_page_waits_for_the_learned_words() {
        let mut s = defaults();
        assert_eq!(stops(&s, &page(&s, BACKUP, None)), ["backup-file", "with-learned", "restore-file"]);
        assert!(!s.is_on("with-learned"));
        s.with_learned = true;
        assert!(s.is_on("with-learned"));
        s.busy = true;
        assert!(stops(&s, &page(&s, BACKUP, None)).is_empty());
    }

    #[test]
    fn a_check_has_the_button_that_mends_it() {
        let mut s = defaults();
        let below = ["save-log", "Log", "copy-info"];
        s.checks = vec![Check { ok: true, ..Check::default() }];
        assert_eq!(stops(&s, &page(&s, CHECK, None)), [&["recheck"], &below[..]].concat());
        s.checks.push(Check { by_hand: true, removable: vec![machine::PLAIN.into()], ..Check::default() });
        s.checks.push(Check { by_hand: true, addable: true, ..Check::default() });
        let all = [&["recheck", "keyboard-remove", "keyboard-add"], &below[..]].concat();
        assert_eq!(stops(&s, &page(&s, CHECK, None)), all);
        s.fixing = true;
        assert_eq!(stops(&s, &page(&s, CHECK, None)), [&["recheck"], &below[..]].concat());
        for (value, on) in [("0", false), ("1", true), ("2", true)] {
            s.values.insert("Log", value);
            assert_eq!(s.is_on("Log"), on);
        }
    }

    #[test]
    fn the_convert_page_in_order() {
        let mut s = defaults();
        let before =
            ["ConvertFrom", "swap", "ConvertTo", "ConvertCase", "ConvertStripDiacritics", "source", "result", "paste"];
        assert_eq!(stops(&s, &page(&s, CONVERT, None)), [&before[..], &["clear", "ConvertHotkey"]].concat());
        s.texts.insert("result", "x".into());
        assert_eq!(
            stops(&s, &page(&s, CONVERT, None)),
            [&before[..], &["clear", "copy-result", "ConvertHotkey"]].concat()
        );
    }

    #[test]
    fn an_app_opens_to_its_boxes() {
        let mut s = defaults();
        let page_ = |s: &State| page(s, APPS, None);
        assert_eq!(stops(&s, &page_(&s)), ["AppPick"]);
        assert!(texts(&page_(&s)).contains("Chưa có app nào"));
        s.rules = apps::rules(&["b.exe\toff\tVNI\t\tMột".into(), "conhost.exe\t\tVNI\t\tHai".into()]);
        assert_eq!(stops(&s, &page_(&s)), ["AppPick", "app", "app"]);
        s.open_app = Some("conhost.exe".into());
        assert_eq!(stops(&s, &page_(&s)), ["AppPick", "app", "AppVietnamese", "AppMethod", "AppTypos", "app-delete", "app"]);
        assert_eq!((s.choice("AppMethod").as_str(), s.choice("AppCharset").as_str()), ("VNI", "Unicode"));
        s.open_app = Some("b.exe".into());
        assert_eq!(stops(&s, &page_(&s)), ["AppPick", "app", "app", "AppVietnamese", "app-delete"]);
        assert_eq!((s.choice("AppVietnamese").as_str(), s.choice("AppMethod").as_str()), ("Luôn tắt", "–"));
        s.apps = ["a.exe", "b.exe"].map(|e| apps::App { exe: e.into(), name: "Một".into() }).into();
        assert_eq!(s.choices("AppPick"), ["Một (a.exe)", "Một (b.exe): đã đặt riêng", "Chọn tệp…"]);
        // A terminal known by its name alone is one here too, unless ConsoleProcs leaves it out.
        s.rules = apps::rules(&["putty.exe\t\tVNI\t\tPuTTY".into()]);
        s.open_app = Some("putty.exe".into());
        assert_eq!(s.choice("AppCharset"), "Unicode");
        assert!(help(&page_(&s), "Sửa lỗi trượt phím").contains("Mật khẩu"));
        s.consoles = Some("other.exe".into());
        assert_eq!(s.choice("AppCharset"), "Như chung");
        assert_eq!(help(&page_(&s), "Sửa lỗi trượt phím"), "");
        s.rules = apps::rules(&["code.exe\t\tVNI\t\tVS Code".into()]);
        s.open_app = Some("code.exe".into());
        assert!(help(&page_(&s), "Sửa lỗi trượt phím").contains("terminal bên trong"));
    }

    #[test]
    fn a_newer_release_is_offered_while_the_check_is_on() {
        let mut s = defaults();
        let rest = ["website", "UpdateCheck", "copy-info", "messenger", "github"];
        assert_eq!(stops(&s, &page(&s, ABOUT, None)), rest);
        s.update = Some([1, 5, 0]);
        assert_eq!(stops(&s, &page(&s, ABOUT, None)), [&["download"], &rest[..]].concat());
        s.values.insert("UpdateCheck", "0");
        assert_eq!(stops(&s, &page(&s, ABOUT, None)), rest);
        s.values.insert("UpdateCheck", "1");
        s.update_off = true;
        assert_eq!(stops(&s, &page(&s, ABOUT, None)), ["website", "copy-info", "messenger", "github"]);
        assert!(help(&page(&s, ABOUT, None), "Báo khi có bản mới").starts_with("Quản trị viên"));
    }

    #[test]
    fn every_setting_has_its_place() {
        let mut s = defaults();
        // Everything that can be turned off or folded away is not.
        s.style = Some(Style::English);
        s.open = ["group-fix", "group-charset"].into();
        s.values.extend([("FixTypos", "1"), ("LearnDiacritics", "1"), ("InputMethod", "Telex")]);
        let shown: Vec<Id> = (0..crate::words::PAGES.len()).flat_map(|n| stops(&s, &page(&s, n, None))).collect();
        for spec in keys::ALL.iter() {
            // The first two are kept for backups and the input method; Linux has no switch for them either.
            let hidden = ["RawWordAfterSlash", "CapitalizeMacros"].contains(&spec.name);
            let times = shown.iter().filter(|id| **id == spec.name).count();
            assert_eq!(times, !hidden as usize, "{}", spec.name);
        }
    }

    #[test]
    fn what_is_kept_as_typed_is_named() {
        let mut s = defaults();
        assert!(kept_line(&s).starts_with("Không đọc được"));
        s.kept = Some(["ko".to_string(), "dc".into()].into());
        assert_eq!(kept_line(&s), "Đang để nguyên: dc, ko.");
    }

    #[test]
    fn my_words_say_why_one_is_refused_and_why_they_do_less() {
        let mut s = defaults();
        let page_ = |s: &State| page(s, 2, Some("mine"));
        assert_eq!(stops(&s, &page_(&s)), ["mine-word"]);
        s.fill("mine", words(&["tbong"]));
        assert!(texts(&page_(&s)).contains("đang tắt ở trang Nâng cao"));
        s.values.insert("EnableDictionary", "1");
        assert!(!texts(&page_(&s)).contains("đang tắt"));
        s.values.insert("AutoNonVnRestore", "0");
        assert!(texts(&page_(&s)).contains("chỉ còn dùng khi đoán"));
        s.texts.insert("mine-word", "Tbong".into());
        assert!(texts(&page_(&s)).contains("đã có trong danh sách"));
        s.texts.insert("mine-word", "roé".into());
        assert_eq!(stops(&s, &page_(&s)), ["mine-word", "mine-add", "mine"]);
    }

    #[test]
    fn a_closed_group_names_the_charset_in_use() {
        let mut s = defaults();
        s.values.extend([("OutputCharset", "TCVN3 (ABC)"), ("ModernStyle", "0")]);
        assert_eq!(help(&page(&s, 2, None), "Bảng mã và cách bỏ dấu"), "Đang dùng TCVN3 (ABC), bỏ dấu kiểu cũ");
    }

    #[test]
    fn a_retired_input_method_stays_while_chosen() {
        let mut s = defaults();
        assert_eq!(s.choices("InputMethod"), ["Telex", "VNI", "Telex + VNI"]);
        s.values.insert("InputMethod", "VIQR");
        assert_eq!((s.choice("InputMethod").as_str(), s.values_of("InputMethod")[3]), ("VIQR", "VIQR"));
        assert_eq!(s.choices("AppMethod").len(), 4);
        s.rules = apps::rules(&["a.exe\t\tMicrosoft layout\t\tA".into()]);
        s.open_app = Some("a.exe".into());
        assert_eq!((s.choice("AppMethod").as_str(), s.choices("AppMethod").len()), ("Microsoft layout", 5));
    }

    #[test]
    fn every_choice_has_items() {
        let mut s = defaults();
        s.open.extend(["group-charset", "group-mine", "group-dash", "group-look"]);
        for p in 0..crate::words::PAGES.len() {
            for b in page(&s, p, None) {
                if let Block::Row { side: Side::Choice(id), .. } = b {
                    assert!(s.picked(id) < s.choices(id).len(), "{id}");
                }
            }
        }
    }
}
