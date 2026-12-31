//! What the window says: page names, choices, examples and the names messages use.

use crate::macros::UNIKEY_MAX_KEY;
use crate::{apps, keys};

pub const TITLE: &str = "Ngó Sen – Cài đặt";
pub const PAGES: [&str; 8] =
    ["Gõ chữ", "Gõ nhanh", "Nâng cao", "Theo từng app", "Chuyển mã", "Sao lưu", "Kiểm tra máy", "Giới thiệu"];
/// Each page's icon in Segoe MDL2 Assets, which Windows 10 and 11 both have:
/// keyboard, speed, sliders, list of apps, two arrows, disk, heartbeat, information.
pub const PAGE_ICONS: [&str; 8] =
    ["\u{E765}", "\u{EC4A}", "\u{E9E9}", "\u{E71D}", "\u{E8AB}", "\u{E74E}", "\u{E9D9}", "\u{E946}"];

/// Added to a message when running apps could not be told.
pub const REOPEN: &str = " App đang mở cần mở lại mới dùng cài đặt mới.";

/// The boxes' items, in the order of the setting's values in keys.tsv.
pub fn choices(id: &str) -> &'static [&'static str] {
    match id {
        "KeepAfter" => &["Một lần", "Hai lần", "Ba lần"],
        "LockWordKey" => &["Ctrl", "Shift", "Tắt"],
        "ModernStyle" => &["Kiểu mới: hoà, thuý", "Kiểu cũ: hòa, thúy"],
        "TrayIcon" => &["Biểu tượng màu", "Chữ một màu", "Không hiện"],
        "W2U" => &["Không: nhw → nhw", "Trừ đầu chữ: nhw → như", "Cả đầu chữ: w → ư"],
        "BracketTransform" => &["Không", "Trừ đầu chữ: ch]a → chưa", "Cả đầu chữ: [ → ơ"],
        "ConvertCase" => &["Giữ nguyên", "CHỮ HOA", "chữ thường", "Hoa đầu câu", "Hoa Mỗi Chữ"],
        "ConvertHotkey" => &["Không dùng", "Ctrl+Shift+F9", "Ctrl+Alt+F9"],
        crate::pages::SWITCH_KEY => &["Ctrl+Shift", "Alt+Shift", "Chỉ Win+Space"],
        crate::pages::MACRO_SCOPE | crate::pages::TEMPLATE_SCOPE => &["Cả hai", "Gõ tiếng Việt", "Gõ tiếng Anh"],
        apps::VIETNAMESE => &["Như chung", "Luôn tắt"],
        apps::METHOD => &["Như chung", "Telex", "VNI", "Telex + VNI"],
        apps::TYPOS => &["Như chung", "Bật", "Tắt"],
        apps::CHARSET => &["Như chung", "Unicode", "TCVN3 (ABC)", "VNI Windows"],
        _ => keys::spec(id).map_or(&[], |s| s.values.as_slice()),
    }
}

/// What messages call a setting ("Đã lưu “…”.").
pub fn label(name: &str) -> &str {
    match name {
        "InputMethod" => "Kiểu gõ",
        "OutputCharset" => "Bảng mã",
        "ModernStyle" => "Cách bỏ dấu",
        "FixTypos" => "Sửa lỗi trượt phím",
        "FixMisspellings" => "Sửa lỗi hỏi, ngã",
        "LearnDiacritics" => "Học từ chữ bạn gõ",
        "GuessDiacritics" => "Đoán dấu",
        "KeepAfter" => "Giữ chữ như đã gõ khi trả về",
        "AutoNonVnRestore" => "Giữ nguyên từ không phải tiếng Việt",
        "PreferEnglish" => "Ưu tiên từ tiếng Anh trùng phím",
        "DropExtraKeys" => "Tự bỏ phím thừa và thêm dấu cách",
        "LockWordKey" => "Phím chốt chữ",
        "EnableDictionary" => "Chữ của tôi",
        "DoubleHyphenToEmDash" => "Hai gạch nối ra gạch dài",
        "TrayIcon" => "Biểu tượng trên thanh tác vụ",
        "ConvertFrom" | "ConvertTo" => "Bảng mã",
        "ConvertCase" => "Chữ hoa, chữ thường",
        "ConvertStripDiacritics" => "Bỏ dấu",
        "ConvertHotkey" => "Phím chuyển mã",
        "UpdateCheck" => "Báo khi có bản mới",
        "Log" => "Ghi nhật ký",
        "Macros" => "Gõ tắt",
        "CapitalizeMacros" => "Viết hoa theo chữ tắt",
        "MacrosInEnglish" => "Dùng cả khi gõ tiếng Anh",
        CAPITALS_COMMAND | ONE_CAPITALS_COMMAND => "Tự viết hoa",
        keys::CAPITALS => "Viết hoa sau dấu câu",
        keys::LINE_START | keys::OLD_LINE_START => "Viết hoa đầu dòng",
        _ => name,
    }
}

/// The menu command for both capital switches. The two setting names are the commands of an input
/// method from before the merge, still loaded in apps opened before an upgrade: its menu shows two
/// items, so each flips its own value.
pub const CAPITALS_COMMAND: &str = "BothCapitals";
/// The same from an input method of up to 1.7, whose menu knows nothing of the second switch.
pub const ONE_CAPITALS_COMMAND: &str = "Capitals";

/// What each input method's keys look like for "việt".
pub fn method_example(method: &str) -> &'static str {
    match method {
        "Telex" => "vieetj → việt",
        "VNI" => "vie6t5 → việt",
        "Telex + VNI" => "vieetj, vie6t5 → việt",
        "Telex + VNI + VIQR" => "vieetj, vie6t5, vie^.t → việt",
        "VIQR" => "vie^.t → việt",
        "Microsoft layout" => "vi3t9 → việt",
        _ => "",
    }
}

/// Per input method: the first key, the key after the tap of the lock key, and what they stay as.
/// Without the tap they combine (đ, á). crates/wingosen-typing/tests/lock_examples.rs types each one.
pub const LOCK_EXAMPLES: [(&str, &str, &str, &str); 6] = [
    ("Telex", "d", "d", "dd"),
    ("VNI", "d", "9", "d9"),
    ("Telex + VNI", "d", "d", "dd"),
    ("Telex + VNI + VIQR", "d", "d", "dd"),
    ("VIQR", "d", "d", "dd"),
    ("Microsoft layout", "a", "8", "a8"),
];

/// Two keys the lock key keeps apart under the chosen input method; empty while it is off.
pub fn lock_example(method: &str, lock: &str) -> String {
    let key = match lock {
        "ctrl" => "Ctrl",
        "shift" => "Shift",
        _ => return String::new(),
    };
    LOCK_EXAMPLES
        .iter()
        .find(|e| e.0 == method)
        .map_or(String::new(), |e| format!("{}, nhấp {key}, {} → {}", e.1, e.2, e.3))
}

/// The buttons a row of a list has: id, what it shows, whether that is an icon.
pub fn row_buttons(list: &str) -> &'static [(&'static str, &'static str, bool)] {
    match list {
        "macros" => &[("macro-edit", "\u{E70F}", true), ("macro-delete", "\u{E74D}", true)],
        "learned" => &[("word-forget", "Quên", false)],
        "mine" => &[("mine-delete", "Xoá", false)],
        // The whole row.
        "templates" => &[("template-open", "", false)],
        "chat" => &[("chat-keep", "Để nguyên", false)],
        _ => &[],
    }
}
pub fn list_of(button: &str) -> Option<&'static str> {
    ["macros", "templates", "learned", "mine", "chat"]
        .into_iter()
        .find(|l| row_buttons(l).iter().any(|b| b.0 == button))
}
pub fn list_name(list: &str) -> &'static str {
    match list {
        "macros" => "Bảng gõ tắt",
        "templates" => "Gõ tắt của bạn",
        "learned" => "Chữ mới đã học",
        "mine" => "Chữ của tôi",
        _ => "Chữ viết tắt khi chat",
    }
}
/// The button of a chat abbreviation: what it changes to.
pub fn keep_button(kept: bool) -> &'static str {
    if kept { "Bung lại" } else { "Để nguyên" }
}
/// What a row's button says to a screen reader.
pub fn button_name(id: &str, key: &str, kept: bool) -> String {
    match id {
        "macro-edit" => format!("Sửa gõ tắt {key}"),
        "macro-delete" => format!("Xoá gõ tắt {key}"),
        "template-open" => format!("Mở gõ tắt {key}"),
        "word-forget" => format!("Quên “{key}”"),
        "mine-delete" => format!("Xoá “{key}”"),
        _ => format!("{} “{key}”", keep_button(kept)),
    }
}
/// A question asked before something is done.
pub struct Question {
    pub title: &'static str,
    pub text: String,
    /// The button that goes ahead, and another way to go ahead.
    pub ok: &'static str,
    pub second: Option<&'static str>,
}
/// `left_out`: the macros a file for Unikey cannot hold.
pub fn question(id: &str, left_out: usize) -> Question {
    match id {
        "export" => Question {
            title: "UniKey không đọc đủ bảng này",
            text: format!(
                "{left_out} gõ tắt không vào được tệp UniKey: chữ tắt quá {UNIKEY_MAX_KEY} ký tự, dòng quá dài, có biểu tượng cảm xúc, hoặc bảng quá lớn. Lưu dạng Tab (*.tsv) thì giữ đủ."
            ),
            ok: "Lưu dạng Tab",
            second: Some("Vẫn lưu cho UniKey"),
        },
        "restore-file" => Question {
            title: "Thêm cả chữ đã học trong tệp?",
            text: "Chữ đã học được thêm vào những gì máy này đã học. Phần này không hoàn tác được; cài đặt và các bảng thì hoàn tác được.".into(),
            ok: "Cả chữ đã học",
            second: Some("Chỉ cài đặt"),
        },
        "template-close" => Question {
            title: "Đóng mà bỏ mẫu chưa lưu?",
            text: "Mẫu đang soạn chưa lưu được. Đóng bây giờ thì phần đang soạn mất.".into(),
            ok: "Đóng",
            second: None,
        },
        _ => Question {
            title: "Quên những gì Đoán dấu đã học?",
            text: "Đoán dấu sẽ chỉ đoán theo bảng, như trên máy mới cài. “Chữ của tôi” ở trang Nâng cao vẫn giữ. Việc này không hoàn tác được.".into(),
            ok: "Quên hết",
            second: None,
        },
    }
}

/// A field's name and its hint.
pub fn field_name(id: &str) -> (&'static str, &'static str) {
    match id {
        "try" => ("Gõ thử", "Gõ thử ở đây"),
        "macro-key" => ("Chữ tắt", "Chữ tắt, ví dụ vn"),
        "macro-text" => ("Thay bằng", "Thay bằng, ví dụ Việt Nam"),
        "template-key" => ("Chữ tắt", "Ví dụ: camon"),
        "template-text" => ("Thay bằng", "Nội dung mẫu, Enter để xuống dòng"),
        "template-find" => ("Tìm chữ tắt hoặc nội dung", "Tìm chữ tắt hoặc nội dung"),
        "macro-find" => ("Tìm gõ tắt", "Tìm gõ tắt"),
        "find-word" => ("Tìm chữ đã học", "Tìm chữ"),
        "source" => ("Chữ gốc", "Dán hoặc gõ chữ cần chuyển"),
        "result" => ("Kết quả", ""),
        "mine-word" => ("Chữ cần thêm vào Chữ của tôi", "Chữ cần thêm, vd. tbong, roé"),
        _ => ("", ""),
    }
}

/// The icon a choice shows beside its name: the
/// taskbar's own. The one-colour letter follows the text's colour.
pub fn choice_icon(id: &str, row: usize) -> Option<Icon> {
    match (id, row) {
        ("TrayIcon", 0) => Some(Icon::Colour),
        ("TrayIcon", 1) => Some(Icon::Letter),
        _ => None,
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Icon {
    Colour,
    Letter,
}

/// 12345 as "12.345".
pub fn count(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

/// The letters of a text, one with its marks apart counted once, and a line's end once.
pub fn letters(s: &str) -> usize {
    s.chars().filter(|c| !matches!(c, '\r' | '\u{300}'..='\u{36f}')).count()
}

/// The title of a list opened from a page.
pub fn sub_title(sub: &str) -> &'static str {
    match sub {
        "learned" => "Chữ đã học",
        "templates" => "Gõ tắt của bạn",
        _ => "Chữ của tôi",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_value_has_its_item() {
        for s in keys::ALL.iter() {
            assert_eq!(choices(s.name).len(), s.values.len(), "{}", s.name);
        }
        let at = |name: &str, value: &str| {
            choices(name)[keys::spec(name).unwrap().values.iter().position(|v| *v == value).unwrap()]
        };
        assert!(at("ModernStyle", "1").starts_with("Kiểu mới"));
        assert_eq!(at("TrayIcon", "hidden"), "Không hiện");
        assert_eq!(at("LockWordKey", "off"), "Tắt");
        assert!(at("W2U", "disabled").starts_with("Không"));
        assert!(at("BracketTransform", "everywhere").starts_with("Cả đầu chữ"));
    }

    #[test]
    fn counts_have_their_dots() {
        assert_eq!(letters("Tiê\u{301}ng\r\nViệt"), 10);
        assert_eq!([0, 999, 1000, 1234567].map(count), ["0", "999", "1.000", "1.234.567"]);
    }

    #[test]
    fn every_input_method_has_its_examples() {
        for m in &keys::spec("InputMethod").unwrap().values {
            assert_ne!(method_example(m), "", "{m}");
            assert_ne!(lock_example(m, "ctrl"), "", "{m}");
        }
        assert_eq!(lock_example("VNI", "shift"), "d, nhấp Shift, 9 → d9");
        assert_eq!(lock_example("Telex", "off"), "");
    }
}
