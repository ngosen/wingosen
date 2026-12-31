//! Chuyển mã: text conversion between Vietnamese charsets, with the settings
//! the Linux addon keeps (ConvertFrom, ConvertTo, ConvertCase,
//! ConvertStripDiacritics) and its defaults.

use ngosen_bamboo::typing::{LetterCase, charset_names, convert_text};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConvertSettings {
    pub from: String,
    pub to: String,
    /// ConvertText's letter case: 0 keep, 1 upper, 2 lower, 3 sentence, 4 title.
    pub case: u32,
    pub strip_diacritics: bool,
}

impl ConvertSettings {
    /// Whether more than the charset changes.
    pub(crate) fn changes_letters(&self) -> bool {
        self.case != 0 || self.strip_diacritics
    }
}

impl Default for ConvertSettings {
    fn default() -> Self {
        Self { from: "TCVN3 (ABC)".into(), to: "Unicode".into(), case: 0, strip_diacritics: false }
    }
}

/// The charset names the core takes, "Unicode" first.
pub fn charsets() -> Vec<String> {
    charset_names()
}

/// The core's spelling of a charset name read in any letter case, as the
/// settings window reads it ("Unicode tổ hợp" has letters beyond ASCII),
/// or `None` for one the core does not know.
pub fn charset(name: &str) -> Option<String> {
    let name = name.to_lowercase();
    charset_names().into_iter().find(|c| c.to_lowercase() == name)
}

/// Settings from the stored values; a missing or unknown one keeps its
/// default, so a bad value never stops conversion.
pub fn convert_settings(from: Option<&str>, to: Option<&str>, case: Option<u32>, strip: Option<u32>) -> ConvertSettings {
    let mut s = ConvertSettings::default();
    if let Some(c) = from.and_then(charset) {
        s.from = c;
    }
    if let Some(c) = to.and_then(charset) {
        s.to = c;
    }
    if let Some(c) = case.filter(|&c| c <= 4) {
        s.case = c;
    }
    s.strip_diacritics = strip == Some(1);
    s
}

/// Every precomposed Vietnamese letter, lower and upper case.
fn vietnamese_letters() -> impl Iterator<Item = char> {
    let latin1 = "ÀÁÂÃÈÉÊÌÍÒÓÔÕÙÚÝàáâãèéêìíòóôõùúý".chars();
    let extra = "ĂăĐđĨĩŨũƠơƯư".chars();
    latin1.chain(extra).chain((0x1EA0..=0x1EF9).filter_map(char::from_u32))
}

/// Whether `text` holds a Vietnamese letter that the source charset never
/// writes, so it is not text in that charset: Unicode text converted "from
/// TCVN3" would be broken, as some Unicode letters are TCVN3 codes ("xã"
/// would become "xó"). A combining mark says Unicode too: the 8-bit
/// charsets, Windows 1258 included, read as text never hold one. False for
/// a Unicode source.
pub fn not_in_source(text: &str, settings: &ConvertSettings) -> bool {
    let never = never_written(&settings.from);
    text.chars().any(|c| never.contains(&c))
}

/// The Vietnamese letters and marks that text in `charset` never holds.
pub(crate) fn never_written(charset: &str) -> Vec<char> {
    if charset.starts_with("Unicode") {
        return Vec::new();
    }
    let letters: String = vietnamese_letters().collect();
    let Some(written) = convert_plain(&letters, "Unicode", charset) else { return Vec::new() };
    letters.chars().filter(|c| !written.contains(*c)).chain(MARKS).collect()
}

/// The combining marks of Vietnamese: the five tones (grave and acute also
/// in their old tone-mark forms), circumflex, breve, horn.
const MARKS: [char; 10] =
    ['\u{300}', '\u{301}', '\u{303}', '\u{309}', '\u{323}', '\u{340}', '\u{341}', '\u{302}', '\u{306}', '\u{31B}'];

/// `text` converted with `settings`; `None` only for a charset the core
/// does not know, which `convert_settings` never returns.
pub fn convert(text: &str, settings: &ConvertSettings) -> Option<String> {
    let case = LetterCase::from_index(settings.case as i32)?;
    convert_text(text, &settings.from, &settings.to, case, settings.strip_diacritics)
}

/// `text` with circumflex, breve and horn joined to their letters, before any tone: the core joins only
/// tones, and a file name from a Mac has every mark apart, in either order.
pub(crate) fn join_shapes(text: &str) -> String {
    const SHAPES: [(char, &str, &str); 3] =
        [('\u{302}', "aeoAEO", "âêôÂÊÔ"), ('\u{306}', "aA", "ăĂ"), ('\u{31B}', "ouOU", "ơưƠƯ")];
    let mut out: Vec<char> = Vec::with_capacity(text.len());
    // Where the letter is that the marks being read stand on.
    let mut base = 0;
    for c in text.chars() {
        if let Some((_, from, to)) = SHAPES.iter().find(|(mark, ..)| *mark == c)
            && let Some(at) = out.get(base).and_then(|b| from.chars().position(|f| f == *b))
        {
            out[base] = to.chars().nth(at).unwrap_or(out[base]);
            continue;
        }
        if !MARKS.contains(&c) {
            base = out.len();
        }
        out.push(c);
    }
    out.into_iter().collect()
}

/// `text` in another charset, with its letter case and diacritics kept.
pub(crate) fn convert_plain(text: &str, from: &str, to: &str) -> Option<String> {
    convert_text(text, from, to, LetterCase::Keep, false)
}

/// One change to make in the text, in UTF-16 units from its start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edit {
    pub start: usize,
    pub len: usize,
    pub insert: String,
}

/// `text` converted as a list of small edits, each word on its own, with
/// what it keeps at either end left out: written in place, each letter keeps
/// its own style, where a paste gives the whole text the first one's. When
/// words converted alone do not join up to the text converted whole (title
/// or sentence case looks across words), one edit over the whole text.
/// `None` when nothing changes.
pub fn in_place_edits(text: &str, settings: &ConvertSettings) -> Option<Vec<Edit>> {
    let whole = convert(text, settings)?;
    if whole == text {
        return None;
    }
    let mut edits = Vec::new();
    let mut joined = String::with_capacity(whole.len());
    let mut at = 0;
    for word in words(text) {
        let converted = convert(word, settings)?;
        joined.push_str(&converted);
        if converted != word {
            edits.push(trimmed(at, word, &converted));
        }
        at += word.encode_utf16().count();
    }
    if joined != whole {
        return Some(vec![Edit { start: 0, len: text.encode_utf16().count(), insert: whole }]);
    }
    Some(edits)
}

/// `letter_edits` as one edit, over everything from the first letter that
/// changes to the last; None when nothing does.
pub fn one_edit(old: &str, new: &str) -> Option<Edit> {
    let edits = letter_edits(old, new);
    let (first, last) = (edits.first()?, edits.last()?);
    let (start, end) = (first.start, last.start + last.len);
    let new: Vec<u16> = new.encode_utf16().collect();
    let kept = old.encode_utf16().count() - end;
    Some(Edit { start, len: end - start, insert: String::from_utf16_lossy(&new[start..new.len() - kept]) })
}

/// The edits that turn `old` into `new` keeping the letters both share in
/// place (a longest common run), in UTF-16 units of `old`, in order and
/// apart: written in place, each letter kept keeps its own style. Long
/// texts get one edit over the whole.
pub fn letter_edits(old: &str, new: &str) -> Vec<Edit> {
    let (a, b): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let (n, m) = (a.len(), b.len());
    if old == new {
        return Vec::new();
    }
    if n * m > 40_000 {
        return vec![Edit { start: 0, len: old.encode_utf16().count(), insert: new.to_owned() }];
    }
    // common[i][j]: the longest common run of a[i..] and b[j..].
    let mut common = vec![vec![0u16; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            common[i][j] =
                if a[i] == b[j] { common[i + 1][j + 1] + 1 } else { common[i + 1][j].max(common[i][j + 1]) };
        }
    }
    // Walk the common run, gathering what lies between kept letters.
    let mut edits = Vec::new();
    let (mut gone, mut came): (Vec<(usize, char)>, String) = (Vec::new(), String::new());
    let (mut i, mut j, mut unit) = (0, 0, 0);
    while i < n || j < m {
        if i < n && j < m && a[i] == b[j] && common[i][j] == common[i + 1][j + 1] + 1 {
            between(&mut edits, &mut gone, &mut came, unit);
            unit += a[i].len_utf16();
            i += 1;
            j += 1;
        } else if j < m && (i == n || common[i][j + 1] >= common[i + 1][j]) {
            came.push(b[j]);
            j += 1;
        } else {
            gone.push((unit, a[i]));
            unit += a[i].len_utf16();
            i += 1;
        }
    }
    between(&mut edits, &mut gone, &mut came, unit);
    edits
}

/// The edits for the letters `gone` from between two kept ones and those
/// that `came` in their place, ending at `unit`: each letter replaced on its
/// own, so the new one takes its style; letters left over are deleted
/// together, or written with the last one replaced.
fn between(edits: &mut Vec<Edit>, gone: &mut Vec<(usize, char)>, came: &mut String, unit: usize) {
    let mut new = came.chars();
    let paired = gone.len().min(came.chars().count());
    for &(at, c) in &gone[..paired] {
        edits.push(Edit { start: at, len: c.len_utf16(), insert: new.next().map(String::from).unwrap_or_default() });
    }
    let rest: String = new.collect();
    if let Some(&(at, _)) = gone.get(paired) {
        let len = gone[paired..].iter().map(|(_, c)| c.len_utf16()).sum();
        edits.push(Edit { start: at, len, insert: String::new() });
    } else if !rest.is_empty() {
        match edits.last_mut().filter(|_| paired > 0) {
            Some(last) => last.insert.push_str(&rest),
            None => edits.push(Edit { start: unit, len: 0, insert: rest }),
        }
    }
    gone.clear();
    came.clear();
}

/// The mark an app gives in its text for an embedded object (a picture).
pub const OBJECT: char = '\u{FFFC}';

fn apart(c: char) -> bool {
    c.is_whitespace() || c == OBJECT
}

/// The text cut into words and what lies between them (spaces, embedded
/// objects), all kept.
fn words(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text;
    std::iter::from_fn(move || {
        let first = rest.chars().next()?;
        let space = apart(first);
        let end = rest.find(|c: char| apart(c) != space).unwrap_or(rest.len());
        let (word, after) = rest.split_at(end);
        rest = after;
        Some(word)
    })
}

/// The edit turning `from`, at `at`, into `to`, without the letters both
/// start or end with.
fn trimmed(at: usize, from: &str, to: &str) -> Edit {
    let head: usize = from.chars().zip(to.chars()).take_while(|(a, b)| a == b).map(|(a, _)| a.len_utf8()).sum();
    let (from_rest, to_rest) = (&from[head..], &to[head..]);
    let tail: usize = from_rest
        .chars()
        .rev()
        .zip(to_rest.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum();
    let removed = &from_rest[..from_rest.len() - tail];
    Edit {
        start: at + from[..head].encode_utf16().count(),
        len: removed.encode_utf16().count(),
        insert: to_rest[..to_rest.len() - tail].to_string(),
    }
}

/// `text` with `edits` made, for checking them.
pub fn apply_edits(text: &str, edits: &[Edit]) -> String {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    for e in edits.iter().rev() {
        units.splice(e.start..e.start + e.len, e.insert.encode_utf16());
    }
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_turn_tcvn3_into_unicode() {
        let s = convert_settings(None, None, None, None);
        assert_eq!(convert("Céng hoµ x· héi", &s).as_deref(), Some("Cộng hoà xã hội"));
    }

    #[test]
    fn names_are_read_in_any_case() {
        let s = convert_settings(Some("vni windows"), Some("unicode"), Some(1), Some(1));
        assert_eq!(s.from, "VNI Windows");
        assert_eq!(s.to, "Unicode");
        assert_eq!(convert("Tie\u{e1}ng", &s).as_deref(), Some("TIENG"));
    }

    #[test]
    fn names_beyond_ascii_are_read_in_any_case() {
        assert_eq!(charset("UNICODE TỔ HỢP").as_deref(), Some("Unicode tổ hợp"));
    }

    #[test]
    fn unknown_values_keep_the_defaults() {
        let s = convert_settings(Some("Latin-1"), Some(""), Some(9), Some(2));
        assert_eq!(s, ConvertSettings::default());
    }
}

/// ConvertHotkey: the key that converts the text selected in an app, off
/// unless chosen, as on Linux.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConvertKey {
    /// Ctrl+Shift+F9, UniKey's quick conversion key.
    CtrlShiftF9,
    CtrlAltF9,
}

impl ConvertKey {
    pub fn label(self) -> &'static str {
        match self {
            ConvertKey::CtrlShiftF9 => "Ctrl+Shift+F9",
            ConvertKey::CtrlAltF9 => "Ctrl+Alt+F9",
        }
    }
}

/// The ConvertHotkey setting: off (also when unset or unknown),
/// ctrl+shift+f9 or ctrl+alt+f9. Case is ignored.
pub fn convert_key(value: Option<&str>) -> Option<ConvertKey> {
    match value?.to_ascii_lowercase().as_str() {
        "ctrl+shift+f9" => Some(ConvertKey::CtrlShiftF9),
        "ctrl+alt+f9" => Some(ConvertKey::CtrlAltF9),
        _ => None,
    }
}

/// Why the key converted nothing, as the corner notice says it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConvertMiss {
    /// The keys stayed down too long to send Ctrl+C.
    KeysHeld,
    /// Ctrl+C changed nothing: no selection, or an app that does not copy.
    NothingCopied,
    /// What was copied holds no text.
    NotText,
    /// Converting left the text as it was.
    Unchanged { from: String },
    /// The text has letters the source charset never writes: likely Unicode.
    NotInSource { from: String },
    /// The clipboard stayed busy with another program.
    ClipboardBusy,
    /// The clipboard holds more than can be kept to give back.
    ClipboardTooBig,
    /// The keys could not be sent to the app.
    KeysNotSent,
    /// Another window or field took the keys before the paste.
    FocusMoved,
    /// A picture or object sits where letters must change.
    HasObject,
    /// The selection is in several pieces.
    ManySelections,
    /// The app refused the edit.
    Refused,
}

impl ConvertMiss {
    pub fn message(&self) -> String {
        match self {
            ConvertMiss::KeysHeld => "Thả hết phím ra rồi bấm lại phím chuyển mã.".into(),
            ConvertMiss::NothingCopied => {
                "Chưa chọn chữ nào, hoặc app này không cho chép chữ. Bôi đen đoạn cần chuyển rồi bấm lại phím.".into()
            }
            ConvertMiss::NotText => "Đoạn đã chọn không có chữ.".into(),
            ConvertMiss::Unchanged { from } => format!(
                "Đoạn này không có chữ {from}. Có thể chữ đã đúng bảng mã, hoặc cần chọn bảng mã khác trong Cài đặt › Chuyển mã."
            ),
            ConvertMiss::NotInSource { from } => format!(
                "Đoạn này có vẻ đã là chữ Unicode, không phải {from}, nên Ngó Sen để nguyên. Cần chuyển bảng mã khác thì chọn trong Cài đặt › Chuyển mã."
            ),
            ConvertMiss::ClipboardBusy => "App khác đang giữ clipboard. Thử lại sau giây lát.".into(),
            ConvertMiss::ClipboardTooBig => {
                "Clipboard đang giữ thứ quá lớn, Ngó Sen không cất hộ được nên chưa chuyển. Chép một đoạn chữ nhỏ bất kỳ rồi thử lại.".into()
            }
            ConvertMiss::KeysNotSent => "Windows không cho gửi phím vào app này, thường vì app chạy với quyền quản trị.".into(),
            ConvertMiss::FocusMoved => "Con trỏ đã sang ô khác trước khi kịp dán. Bôi đen lại rồi bấm phím.".into(),
            ConvertMiss::HasObject => {
                "Đoạn đã chọn có hình hoặc đối tượng chen giữa chữ cần đổi. Chọn riêng phần chữ rồi bấm lại phím.".into()
            }
            ConvertMiss::ManySelections => "Đang chọn nhiều đoạn rời nhau. Chọn một đoạn liền rồi bấm lại phím.".into(),
            ConvertMiss::Refused => "App không cho sửa đoạn này, có thể vì đoạn đang bị khoá.".into(),
        }
    }
}

/// Whether an app's custom clipboard data says the copy had no selection:
/// VS Code (and editors built on it) copies the whole line then, which the
/// key would paste back as a second line. `custom` is the clipboard format
/// "Chromium Web Custom MIME Data Format", holding UTF-16 text.
pub fn copied_without_selection(custom: &[u8]) -> bool {
    let units: Vec<u16> = custom.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
    let text = String::from_utf16_lossy(&units);
    text.contains("\"isFromEmptySelection\":true")
}

/// Whether a CF_DIBV5 looks like one Windows made from another picture
/// format: plain sRGB, with no alpha mask. `bytes` starts with its
/// BITMAPV5HEADER.
pub fn made_dibv5(bytes: &[u8]) -> bool {
    let field = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    const SRGB: u32 = 0x7352_4742;
    (field(0), field(52), field(56)) == (Some(124), Some(0), Some(SRGB))
}

#[cfg(test)]
mod key_tests {
    use super::*;

    #[test]
    fn tells_a_picture_windows_made_from_an_apps_own() {
        let header = |alpha: u32, space: &[u8; 4]| {
            let mut b = vec![0; 124];
            b[0] = 124;
            b[52..56].copy_from_slice(&alpha.to_le_bytes());
            b[56..60].copy_from_slice(&u32::from_be_bytes(*space).to_le_bytes());
            b
        };
        assert!(made_dibv5(&header(0, b"sRGB")));
        assert!(!made_dibv5(&header(0xFF00_0000, b"sRGB")), "see-through parts would be lost");
        assert!(!made_dibv5(&header(0, b"MBED")), "a colour profile would be lost");
        assert!(!made_dibv5(&header(0, b"sRGB")[..56]));
        assert!(!made_dibv5(&[]));
    }

    #[test]
    fn convert_key_is_off_unless_chosen() {
        assert_eq!(convert_key(None), None);
        assert_eq!(convert_key(Some("off")), None);
        assert_eq!(convert_key(Some("Ctrl+Shift+F9")), Some(ConvertKey::CtrlShiftF9));
        assert_eq!(convert_key(Some("ctrl+alt+f9")), Some(ConvertKey::CtrlAltF9));
        assert_eq!(convert_key(Some("f9")), None);
    }

    #[test]
    fn unicode_text_is_not_tcvn3() {
        let s = ConvertSettings::default();
        assert!(not_in_source("Cộng hoà xã hội", &s));
        assert!(!not_in_source("Céng hoµ x· héi", &s));
        // Letters both write stay ambiguous: converted as asked.
        assert!(!not_in_source("xã", &s));
        let unicode = convert_settings(Some("Unicode"), Some("TCVN3 (ABC)"), None, None);
        assert!(!not_in_source("Cộng", &unicode));
    }

    #[test]
    fn tone_marks_written_apart_are_not_tcvn3() {
        let s = ConvertSettings::default();
        // "xã hội" with the dot below and circumflex written apart.
        assert!(not_in_source("xã ho\u{323}\u{302}i", &s));
        assert!(not_in_source("xã ho\u{340}a", &s));
        // Windows 1258 writes marks apart as bytes, not as Unicode marks.
        let to_cp1258 = convert_settings(Some("Unicode"), Some("Windows 1258 codepage"), None, None);
        let written = convert("Cộng hoà xã hội", &to_cp1258).unwrap();
        let cp1258 = convert_settings(Some("Windows 1258 codepage"), None, None, None);
        assert!(!not_in_source(&written, &cp1258));
    }

    #[test]
    fn every_8bit_source_writes_its_own_letters() {
        for from in ["TCVN3 (ABC)", "VNI Windows", "VISCII", "VPS", "Windows 1258 codepage"] {
            let s = convert_settings(Some(from), None, None, None);
            let own = convert_text("Cộng hoà xã hội chủ nghĩa", "Unicode", from, LetterCase::Keep, false).unwrap();
            assert!(!not_in_source(&own, &s), "{from}");
        }
    }

    #[test]
    fn vscode_line_copy_is_no_selection() {
        let utf16 = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let mut data = vec![0x20, 0, 0, 0];
        data.extend(utf16(r#"{"version":1,"isFromEmptySelection":true,"multicursorText":null}"#));
        assert!(copied_without_selection(&data));
        let picked = utf16(r#"{"version":1,"isFromEmptySelection":false}"#);
        assert!(!copied_without_selection(&picked));
        assert!(!copied_without_selection(&[]));
    }

    #[test]
    fn unchanged_names_the_charset() {
        let m = ConvertMiss::Unchanged { from: "TCVN3 (ABC)".into() };
        assert!(m.message().contains("TCVN3 (ABC)"));
    }
}

#[cfg(test)]
mod in_place_tests {
    use super::*;

    #[test]
    fn edits_touch_only_changed_letters() {
        let s = ConvertSettings::default();
        let text = "Céng hoµ x· héi";
        let edits = in_place_edits(text, &s).unwrap();
        assert_eq!(apply_edits(text, &edits), "Cộng hoà xã hội");
        // One edit a word, each one letter long: "C", "ng", "ho", "x", "h", "i" stay.
        assert_eq!(edits.len(), 4);
        assert!(edits.iter().all(|e| e.len == 1));
        assert_eq!(edits[0], Edit { start: 1, len: 1, insert: "ộ".into() });
    }

    #[test]
    fn letters_written_in_two_codes_become_one() {
        let s = convert_settings(Some("VNI Windows"), None, None, None);
        let text = "Coäng hoøa";
        let edits = in_place_edits(text, &s).unwrap();
        assert_eq!(apply_edits(text, &edits), convert(text, &s).unwrap());
        assert_eq!(edits[0], Edit { start: 1, len: 2, insert: "ộ".into() });
    }

    #[test]
    fn case_across_words_is_one_edit() {
        let s = convert_settings(None, None, Some(3), None);
        let text = "céng hoµ. x· héi";
        let edits = in_place_edits(text, &s).unwrap();
        assert_eq!(apply_edits(text, &edits), convert(text, &s).unwrap());
    }

    #[test]
    fn objects_are_left_out_of_edits() {
        let s = ConvertSettings::default();
        let text = "Céng\u{FFFC}hoµ";
        let edits = in_place_edits(text, &s).unwrap();
        assert_eq!(apply_edits(text, &edits), "Cộng\u{FFFC}hoà");
        let units: Vec<u16> = text.encode_utf16().collect();
        for e in &edits {
            assert!(!String::from_utf16_lossy(&units[e.start..e.start + e.len]).contains(OBJECT));
        }
    }

    #[test]
    fn unchanged_text_has_no_edits() {
        assert_eq!(in_place_edits("abc def", &ConvertSettings::default()), None);
    }

    #[test]
    fn spaces_and_lines_are_kept() {
        let s = ConvertSettings::default();
        let text = "  Céng\r\n\thoµ  ";
        let edits = in_place_edits(text, &s).unwrap();
        assert_eq!(apply_edits(text, &edits), "  Cộng\r\n\thoà  ");
    }
}
