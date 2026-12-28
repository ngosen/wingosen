//! The macro table (gõ tắt) and its files: Unikey's text file, which Ngó Sen on Linux reads too, one
//! `key:text` per line under a header Unikey reads; and one `key<TAB>text` per line, which keeps every row.
//! EVKey's own file is read too, `key||text` per line under its header. What a key and a text may be are
//! the input method's own rules.

use std::collections::HashMap;
use wingosen_typing::{
    MAX_ENTRIES, MAX_TEXT_CHARS, MAX_WORD_CHARS, Macro, Scope, parse_table, split_table, symbol_key, valid_abbreviation,
    valid_text,
};

pub const NAME: &str = "Table";
/// The macros of several lines or a long one, see `split_table`.
pub const TEMPLATES: &str = "Templates";
/// The macros for typing English only, and the abbreviations of those for typing Vietnamese only.
pub const ENGLISH: &str = "English";
pub const VIETNAMESE: &str = "VietnameseOnly";
pub type Pair = Macro;

/// The table as the values it is stored in, in the order to write them.
pub fn parts(table: &[Pair]) -> [(&'static str, Vec<String>); 4] {
    let s = split_table(table);
    [(TEMPLATES, s.apart), (ENGLISH, s.english), (VIETNAMESE, s.vietnamese), (NAME, s.lines)]
}

// Unikey reads the version from this line; 1 means UTF-8 text.
const HEADER: &str = ";DO NOT DELETE THIS LINE*** version=1 ***";
pub const FILE_NAME: &str = "ngosen-macros.txt";
// EVKey reads Unikey's files but saves its own (evkmacro.txt), whose first line starts with this.
const EVKEY_HEADER: &str = "\u{4}<<";
// Ngó Sen on Linux names the keys that expand in one kind of typing only: `;ngosen english who usa`.
const SCOPE_LINE: &str = ";ngosen";
/// A full table at its longest lines, with room: a larger file is not a macro table.
pub const MAX_IMPORT_BYTES: u64 = (MAX_ENTRIES * (4 * (MAX_WORD_CHARS + MAX_TEXT_CHARS) + 3) + 64 * 1024) as u64;

pub fn same_key(a: &str, b: &str) -> bool {
    a.to_lowercase() == b.to_lowercase()
}
pub fn find(table: &[Pair], key: &str) -> Option<usize> {
    table.iter().position(|p| same_key(&p.0, key))
}
/// The usable lines, as the input method reads them.
pub fn from_lines(lines: &[String]) -> Vec<Pair> {
    parse_table(lines).into_iter().map(Pair::from).collect()
}

/// Files hold a macro on one line: a line break in a text is written as EVKey does.
const FILE_BREAK: char = '\u{fffe}';
fn to_file(text: &str) -> String {
    text.replace('\n', "\u{fffe}")
}
pub fn from_file(text: &str) -> String {
    text.replace(FILE_BREAK, "\n")
}

/// A tab in a text from outside becomes a space, as when pasting on the settings page: refused, the
/// macro would be lost.
pub fn no_tabs(text: &str) -> String {
    text.replace('\t', " ")
}

/// How many lines a text has.
pub fn line_count(text: &str) -> usize {
    text.split('\n').count()
}
/// The first line with something on it, for a row of a list.
pub fn first_line(text: &str) -> &str {
    text.split('\n').find(|l| !l.trim().is_empty()).unwrap_or("")
}
/// A text in a table: a long one cut short, one of several lines by its first line and their number.
pub fn in_row(text: &str) -> String {
    let lines = line_count(text);
    let line = first_line(text);
    let most = if lines > 1 { 45 } else { 300 };
    let cut = line.char_indices().nth(most).map_or(line.to_string(), |(i, _)| format!("{}…", line[..i].trim_end()));
    if lines > 1 { format!("{cut} ({lines}\u{a0}dòng)") } else { cut }
}

/// The macro of several lines that the two fields over the table would replace: the one of the typed
/// abbreviation, or the one being changed, which may have been given lines on its own page since.
pub fn template(table: &[Pair], editing: Option<&str>, key: &str) -> Option<usize> {
    [Some(key), editing].into_iter().flatten().filter_map(|k| find(table, k)).find(|&i| table[i].1.contains('\n'))
}

/// The two fields over the table: what their button does, and the line under them.
pub struct Edit {
    pub button: &'static str,
    pub usable: bool,
    pub hint: String,
}

pub fn edit(table: &[Pair], editing: Option<&str>, key: &str, text: &str) -> Edit {
    const RULE: &str = "Chữ tắt chỉ gồm chữ cái, hoặc gồm số và ký hiệu như h2o, >=, có thể trộn chữ không dấu. Không dùng dấu cách hay dấu hai chấm.";
    let other = find(table, key);
    let replaces = other.filter(|_| editing.is_none_or(|e| !same_key(e, key)));
    // One line must not take the place of several: these are changed on their own page.
    let template = template(table, editing, key);
    let button = if template.is_some() {
        "Sửa mẫu…"
    } else if editing.is_some() {
        "Lưu"
    } else if replaces.is_some() {
        "Thay"
    } else {
        "Thêm"
    };
    // A full table still takes a change to a line it has.
    let room = editing.is_some() || other.is_some() || table.len() < MAX_ENTRIES;
    let long = text.chars().count();
    let hint = if !key.is_empty() && !valid_abbreviation(key) {
        RULE.into()
    } else if let Some(i) = template {
        format!("“{}” là mẫu {} dòng. Bấm {button} để mở.", table[i].0, line_count(&table[i].1))
    } else if text.chars().any(|c| c.is_control() || matches!(c, '\u{2028}' | '\u{2029}')) {
        "Chữ thay chỉ được một dòng.".into()
    } else if long > MAX_TEXT_CHARS {
        format!("Chữ thay dài {long} ký tự, tối đa {MAX_TEXT_CHARS}.")
    } else if let Some(i) = replaces {
        format!("“{}” đã có, thay bằng “{}”. Bấm {button} để đổi.", table[i].0, in_row(&table[i].1))
    } else if !room {
        format!("Bảng đã đủ {MAX_ENTRIES} gõ tắt.")
    } else if symbol_key(key) {
        // After a symbol, punctuation may go on with the key.
        let ends = if key.ends_with(|c: char| c.is_ascii_alphanumeric()) {
            "dấu cách, dấu câu hoặc Enter"
        } else {
            "dấu cách hoặc Enter"
        };
        format!(
            "Chữ tắt có số hoặc ký hiệu đổi khi gõ ở đầu một từ rồi gõ {ends}. Trong terminal chỉ dấu cách mới đổi."
        )
    } else {
        "Chữ tắt gồm chữ cái, số hoặc ký hiệu như >= hay g.h, tối đa 32. Trong chữ thay, $DATE ra ngày hôm nay, $TIME ra giờ.".into()
    };
    Edit { button, usable: template.is_some() || valid_abbreviation(key) && valid_text(text) && room, hint }
}

/// The table with the edited line, and what to say of it. A changed key renames its line; one that
/// matches another line takes its place.
pub fn put(table: &[Pair], editing: Option<&str>, key: &str, text: &str, scope: Scope) -> (Vec<Pair>, String) {
    let mut next = table.to_vec();
    let done = match editing {
        Some(_) => format!("Đã lưu gõ tắt “{key}”."),
        None if find(table, key).is_some() => format!("Đã thay gõ tắt “{key}”."),
        None => format!("Đã thêm gõ tắt “{key}”."),
    };
    let place = editing.unwrap_or(key);
    next.retain(|p| !same_key(&p.0, key) || same_key(&p.0, place));
    let line = Macro(key.to_string(), text.to_string(), scope);
    match find(&next, place) {
        Some(i) => next[i] = line,
        None => next.push(line),
    }
    (next, done)
}

/// Which rows a search shows. An exact abbreviation comes first, so a long list never hides it.
pub fn search(table: &[Pair], wanted: &str) -> Vec<usize> {
    let wanted = wanted.trim().to_lowercase();
    let holds = |s: &str| s.to_lowercase().contains(&wanted);
    let mut found: Vec<usize> = (0..table.len()).filter(|&i| holds(&table[i].0) || holds(&table[i].1)).collect();
    if !wanted.is_empty() {
        found.sort_by_key(|&i| !same_key(&table[i].0, &wanted));
    }
    found
}

/// The file's text; None when it is not Unicode, as a file Unikey saved in an older Vietnamese
/// encoding. Unikey may save UTF-16, which only a byte order mark tells apart.
pub fn decode(bytes: &[u8]) -> Option<String> {
    let units = |bytes: &[u8], unit: fn([u8; 2]) -> u16| {
        let (pairs, rest) = bytes.as_chunks::<2>();
        let units: Vec<u16> = pairs.iter().map(|p| unit(*p)).collect();
        String::from_utf16(&units).ok().filter(|_| rest.is_empty())
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => units(rest, u16::from_le_bytes),
        [0xFE, 0xFF, rest @ ..] => units(rest, u16::from_be_bytes),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8(rest.to_vec()).ok(),
        _ => String::from_utf8(bytes.to_vec()).ok(),
    }
}

/// What a macro file holds.
#[derive(Default)]
pub struct Parsed {
    /// The usable macros, one per key: the later line wins, in the earlier one's place.
    pub found: Vec<Pair>,
    /// The numbers of the lines that hold none. Blank lines, comments and headers are not counted.
    pub skipped: Vec<usize>,
    /// EVKey's own file, whose lines hold `||` and not a colon.
    pub evkey: bool,
}

/// The keys a scope line names, and their scope.
fn scope_line(line: &str) -> Option<(Scope, impl Iterator<Item = &str>)> {
    // With a colon in it, it is no scope line there either.
    let mut words =
        line.strip_prefix(SCOPE_LINE).filter(|_| !line.contains(':'))?.strip_prefix(' ')?.split_whitespace();
    match words.next()? {
        "english" => Some((Scope::English, words)),
        "vietnamese" => Some((Scope::Vietnamese, words)),
        _ => None,
    }
}

pub fn parse_file(text: &str) -> Parsed {
    let (mut found, mut skipped) = (Vec::<Pair>::new(), vec![]);
    let mut at = HashMap::new();
    let mut scopes = HashMap::new();
    let evkey = text.trim_start_matches('\u{feff}').starts_with(EVKEY_HEADER);
    // ibus-bamboo's file, unlike Unikey's, has comments: its template lists macros turned off with `#`.
    let has_comments = text.trim_start_matches('\u{feff}').starts_with("# DO NOT DELETE THIS LINE");
    // Lines break at CR and LF only: a text may hold U+2028, which the rules then refuse.
    let text = text.replace("\r\n", "\n");
    for (i, line) in text.split(['\n', '\r']).enumerate() {
        // Files joined together keep each one's byte order mark.
        let line = line.trim_start_matches('\u{feff}');
        let trimmed = line.trim();
        if i == 0 && evkey {
            continue;
        }
        if let Some((scope, keys)) = scope_line(trimmed) {
            scopes.extend(keys.map(|k| (k.to_lowercase(), scope)));
            continue;
        }
        if trimmed.is_empty() || (has_comments && trimmed.starts_with([';', '#'])) {
            continue;
        }
        // fcitx5-unikey writes the header without its semicolon.
        if i == 0 && trimmed.starts_with(HEADER[1..].split(" version").next().unwrap_or("")) {
            continue;
        }
        // No key holds a tab or a colon, so the first of them ends the key. The text stays as written:
        // spaces in it are the user's.
        let parts = if evkey { line.split_once("||") } else { line.split_once(['\t', ':']) };
        let (key, value) = parts.unwrap_or(("", ""));
        let (key, value) = (key.trim(), no_tabs(&from_file(value)));
        let macro_key = valid_abbreviation(key);
        if !macro_key || !valid_text(&value) {
            // Unikey has no comments: `#dc:text` is a macro there too. With no macro on it, such a line
            // is a note or Unikey's header.
            if !trimmed.starts_with([';', '#']) || (macro_key && !value.is_empty()) {
                skipped.push(i + 1);
            }
            continue;
        }
        let pair = Pair::from((key.to_string(), value));
        match at.get(&key.to_lowercase()) {
            Some(&n) => found[n] = pair,
            None => {
                at.insert(key.to_lowercase(), found.len());
                found.push(pair);
            }
        }
    }
    for p in &mut found {
        p.2 = scopes.get(&p.0.to_lowercase()).copied().unwrap_or_default();
    }
    Parsed { found, skipped, evkey }
}

/// What adding a file's macros to the user's gives.
#[derive(Default)]
pub struct Merged {
    pub table: Vec<Pair>,
    pub added: usize,
    /// The file's macros for keys the user has with another text.
    pub differing: Vec<Pair>,
    /// Keys left out because the table is full.
    pub no_room: usize,
}

/// Adds the file's macros to the user's. A key the user already has keeps the user's text.
pub fn merge(own: &[Pair], found: &[Pair]) -> Merged {
    let mut m = Merged { table: own.to_vec(), ..Merged::default() };
    let mut have: HashMap<String, usize> = own.iter().enumerate().map(|(i, p)| (p.0.to_lowercase(), i)).collect();
    for pair in found {
        if let Some(&i) = have.get(&pair.0.to_lowercase()) {
            if m.table[i].1 != pair.1 {
                m.differing.push(pair.clone());
            }
        } else if m.table.len() >= MAX_ENTRIES {
            m.no_room += 1;
        } else {
            have.insert(pair.0.to_lowercase(), m.table.len());
            m.table.push(pair.clone());
            m.added += 1;
        }
    }
    m
}

/// The user's macros with the file's text for the keys that differed.
pub fn take_from_file(own: &[Pair], differing: &[Pair]) -> Vec<Pair> {
    let text = |p: &Pair| find(differing, &p.0).map_or(&p.1, |i| &differing[i].1).clone();
    own.iter().map(|p| Macro(p.0.clone(), text(p), p.2)).collect()
}

/// What to say of a file that holds nothing to add.
pub fn nothing_in(name: &str, file: &Parsed) -> String {
    if !file.evkey || file.skipped.is_empty() {
        return format!(
            "Không thấy gõ tắt nào trong “{name}”. Mỗi dòng cần chữ tắt, dấu hai chấm rồi chữ thay, ví dụ hn:Hà Nội."
        );
    }
    format!("Không thêm gõ tắt nào từ “{name}”. Bỏ qua dòng không dùng được: {}.", some(&file.skipped))
}

/// What to say of a file that was read: its name, what came of it and the lines it had nothing on.
pub fn imported(name: &str, m: &Merged, skipped: &[usize]) -> String {
    let mut said = if m.added > 0 {
        format!("Đã thêm {} gõ tắt từ “{name}”.", m.added)
    } else if m.differing.is_empty() && m.no_room == 0 {
        format!("Không có gì để thêm từ “{name}”: bạn đã có mọi gõ tắt trong tệp.")
    } else {
        format!("Không thêm gõ tắt nào từ “{name}”.")
    };
    if !m.differing.is_empty() {
        said += &format!(" Giữ chữ của bạn ở chỗ tệp ghi khác: {}.", some(&keys(&m.differing)));
    }
    if m.no_room > 0 {
        said += &format!(" Bảng đã đủ {MAX_ENTRIES} gõ tắt: {} gõ tắt trong tệp chưa thêm được.", m.no_room);
    }
    if !skipped.is_empty() {
        said += &format!(" Bỏ qua dòng không dùng được: {}.", some(skipped));
    }
    said
}

pub fn keys(pairs: &[Pair]) -> Vec<&str> {
    pairs.iter().map(|p| p.0.as_str()).collect()
}

/// The first few, then how many more there are.
pub fn some<T: ToString>(items: &[T]) -> String {
    const NAMED: usize = 5;
    let shown = items.iter().take(NAMED).map(T::to_string).collect::<Vec<_>>().join(", ");
    if items.len() > NAMED { format!("{shown} và {} chỗ nữa", items.len() - NAMED) } else { shown }
}

// Unikey's reader (unikey/keycons.h and mactab.cpp, as fcitx5-unikey ships it) cuts a key to 15 bytes
// and reads a line of 1039 bytes with its line break, the rest as a row of its own.
pub const UNIKEY_MAX_KEY: usize = 15;
const UNIKEY_MAX_LINE: usize = 1024 + 16 - 1;
// Unikey for Windows holds 8192 rows and 512 KB of keys and texts as 4-byte characters, each ended by a
// zero (said of 4.6 RC2, not checked here); past them it drops rows.
const UNIKEY_MAX_ROWS: usize = 8192;
const UNIKEY_MEMORY: usize = 512 * 1024;

/// The rows Unikey reads as they are, in order. A longer line or key could make a macro the user never
/// had, and its decoder drops characters beyond the Basic Multilingual Plane (emoji).
pub fn unikey_rows(table: &[Pair]) -> Vec<&Pair> {
    let mut memory = 0;
    let mut kept = vec![];
    for p in table {
        let fits = p.0.len() <= UNIKEY_MAX_KEY
            && p.0.len() + 1 + to_file(&p.1).len() + 2 <= UNIKEY_MAX_LINE
            && !p.0.chars().chain(p.1.chars()).any(|c| c > '\u{ffff}');
        let size = 4 * (p.0.chars().count() + 1 + p.1.chars().count() + 1);
        if fits && kept.len() < UNIKEY_MAX_ROWS && memory + size <= UNIKEY_MEMORY {
            memory += size;
            kept.push(p);
        }
    }
    kept
}

/// The lines that tell when macros expand, for those that do not always. Without a colon, they are nothing
/// to Unikey. One is kept shorter than the longest line it reads.
fn scope_lines<'a>(table: impl Iterator<Item = &'a Pair> + Clone) -> String {
    let mut out = String::new();
    for (scope, word) in [(Scope::Vietnamese, "vietnamese"), (Scope::English, "english")] {
        let mut line = String::new();
        for p in table.clone().filter(|p| p.2 == scope) {
            if line.len() + 1 + p.0.len() + 2 > UNIKEY_MAX_LINE {
                out += &format!("{}\r\n", std::mem::take(&mut line));
            }
            if line.is_empty() {
                line = format!("{SCOPE_LINE} {word}");
            }
            line += &format!(" {}", p.0);
        }
        if !line.is_empty() {
            out += &format!("{line}\r\n");
        }
    }
    out
}

/// The file Unikey reads, in UTF-8 as the header says.
pub fn unikey_file(table: &[Pair]) -> String {
    let kept = unikey_rows(table);
    let rows: String = kept.iter().map(|p| format!("{}:{}\r\n", p.0, to_file(&p.1))).collect();
    format!("{HEADER}\r\n{}{rows}", scope_lines(kept.iter().copied()))
}

/// A copy that keeps every row.
pub fn tabs_file(table: &[Pair]) -> String {
    let rows: String = table.iter().map(|p| format!("{}\t{}\r\n", p.0, to_file(&p.1))).collect();
    scope_lines(table.iter()) + &rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> Vec<Pair> {
        parse_file(text).found
    }
    fn lines(text: &str) -> (Vec<Pair>, Vec<usize>) {
        let file = parse_file(text);
        (file.found, file.skipped)
    }

    #[test]
    fn a_file_evkey_saved_is_read() {
        let head = "\u{feff}\u{4}<<Đây là dòng làm dấu Unicode, không được sửa hoặc xoá dòng này>>\u{4}\r\n";
        let (found, skipped) = lines(&format!(
            "{head}>=||≥\r\nweb||https://a.b/c||d\r\nsig||một\u{fffe}\u{fffe}hai\r\nko||không\r\nhn:Hà Nội\r\n"
        ));
        assert_eq!(pairs(&found), ">==≥|web=https://a.b/c||d|sig=một\n\nhai|ko=không");
        // A line of another kind of file.
        assert_eq!(skipped, [6]);
        let none = parse_file(&format!("{head}hn:Hà Nội\r\n"));
        assert_eq!(nothing_in("e.txt", &none), "Không thêm gõ tắt nào từ “e.txt”. Bỏ qua dòng không dùng được: 2.");
        assert!(nothing_in("e.txt", &parse_file("hello\n")).contains("hn:Hà Nội"));
    }

    #[test]
    fn the_scopes_of_a_file_are_read_and_written() {
        let file = parse_file(&unikey(
            ";ngosen vietnamese ko\n;ngosen english\tUSA >=\n;ngosen other hn\nusa:United States\nko:không\n>=:≥\nhn:Hà Nội\n",
        ));
        assert_eq!((pairs(&file.found).as_str(), file.skipped.len()), ("usa=United States|ko=không|>==≥|hn=Hà Nội", 0));
        let scopes = |t: &[Pair]| t.iter().map(|p| p.2).collect::<Vec<_>>();
        let want = [Scope::English, Scope::Vietnamese, Scope::English, Scope::Both];
        assert_eq!(scopes(&file.found), want);
        assert!(unikey_file(&file.found).contains("\r\n;ngosen vietnamese ko\r\n;ngosen english usa >=\r\nusa:"));
        for saved in [unikey_file(&file.found), tabs_file(&file.found)] {
            assert_eq!(parse(&saved), file.found);
        }
        // The user's scope stays with the file's text; a line changed by hand takes the one picked.
        let mut own = file.found.clone();
        own[0].2 = Scope::Both;
        assert_eq!(scopes(&take_from_file(&own, &file.found))[0], Scope::Both);
        assert_eq!(scopes(&put(&file.found, Some("usa"), "us", "x", file.found[0].2).0), want);
        assert_eq!(put(&file.found, None, "usa", "x", Scope::Vietnamese).0[0].2, Scope::Vietnamese);
        let many: Vec<Pair> =
            (0..500).map(|i| Macro(format!("k{}", letters(i)), "x".into(), Scope::English)).collect();
        assert!(unikey_file(&many).lines().all(|l| l.len() + 2 <= UNIKEY_MAX_LINE));
        assert_eq!(parse(&unikey_file(&many)), many);
    }

    #[test]
    fn the_longest_table_can_be_read_back() {
        let letters = ['ẩ', 'ẫ', 'ậ', 'ẳ', 'ẵ', 'ặ', 'ể', 'ễ', 'ệ', 'ổ'];
        let key = |n: usize| -> String {
            (0..MAX_WORD_CHARS as u32).map(|i| letters[n / 10usize.pow(i.min(3)) % 10]).collect()
        };
        let table: Vec<Pair> = (0..MAX_ENTRIES).map(|n| (key(n), "😀".repeat(MAX_TEXT_CHARS)).into()).collect();
        let file = tabs_file(&table);
        assert!(file.len() > 4 * 1024 * 1024 && file.len() as u64 <= MAX_IMPORT_BYTES);
        assert_eq!(parse(&file), table);
    }

    fn pairs(list: &[Pair]) -> String {
        list.iter().map(|p| format!("{}={}", p.0, p.1)).collect::<Vec<_>>().join("|")
    }
    fn table(list: &[(&str, &str)]) -> Vec<Pair> {
        list.iter().map(|p| (p.0.to_string(), p.1.to_string()).into()).collect()
    }
    fn letters(mut n: usize) -> String {
        let mut s = String::new();
        loop {
            s.push((b'a' + (n % 26) as u8) as char);
            n /= 26;
            if n == 0 {
                return s;
            }
        }
    }
    fn unikey(rows: &str) -> String {
        format!("{HEADER}\r\n{rows}")
    }

    #[test]
    fn a_file_is_read_in_its_encoding_or_refused() {
        let text = unikey("hn:Hà Nội\r\n");
        let utf16 = |bom: &[u8], unit: fn(u16) -> [u8; 2]| {
            [bom, &text.encode_utf16().flat_map(unit).collect::<Vec<_>>()].concat()
        };
        assert_eq!(decode(&utf16(&[0xFF, 0xFE], u16::to_le_bytes)).as_deref(), Some(&*text));
        assert_eq!(decode(&utf16(&[0xFE, 0xFF], u16::to_be_bytes)).as_deref(), Some(&*text));
        assert_eq!(decode(&[&[0xEF, 0xBB, 0xBF], text.as_bytes()].concat()).as_deref(), Some(&*text));
        assert_eq!(decode(text.as_bytes()).as_deref(), Some(&*text));
        // TCVN3 "Hµ Néi" bytes are not UTF-8; neither is UTF-16 without its mark, nor half a unit.
        assert_eq!(decode(&[0x68, 0x6E, 0x3A, 0x48, 0xB5, 0x20, 0x4E, 0xE9, 0x69]), None);
        assert_eq!(decode(&utf16(&[], u16::to_le_bytes)), None);
        assert_eq!(decode(&[0xFF, 0xFE, 0x61]), None);
    }

    #[test]
    fn lines_that_hold_no_macro_are_counted() {
        let (found, skipped) =
            lines(&unikey("hn:Hà Nội\r\n; note\n# note: more\n\nbad line\nkg:\nđ.t:điện thoại\n>=:≥\ng.h:GitHub\n"));
        assert_eq!(pairs(&found), "hn=Hà Nội|>==≥|g.h=GitHub");
        assert_eq!(skipped, [6, 7, 8]);
        assert_eq!(pairs(&parse("warn\tDO NOT DELETE THIS LINE\n")), "warn=DO NOT DELETE THIS LINE");
        assert_eq!(pairs(&parse("DO NOT DELETE THIS LINE*** version=1 ***\nhn:Hà Nội\n")), "hn=Hà Nội");
    }

    #[test]
    fn macros_turned_off_in_an_ibus_bamboo_file_stay_out() {
        let (found, skipped) =
            lines("# DO NOT DELETE THIS LINE*** version=1 ***\n#\n#vn:Việt Nam\n;kg:khô gà\nko:không\n");
        assert_eq!((pairs(&found).as_str(), skipped.len()), ("ko=không", 0));
    }

    #[test]
    fn a_line_after_a_mark_is_a_macro_or_a_comment() {
        let (found, skipped) = lines(
            "#dc:Địa chỉ\n;ngosen\tenglish hn\nhn\tHà Nội\n;tk\tSố: 1\n#!/bin/sh\n#\n;\n# Hà Nội: hn\n;to do\n#x:\n#đc:y\n",
        );
        assert_eq!(pairs(&found), "#dc=Địa chỉ|;ngosen=english hn|hn=Hà Nội|;tk=Số: 1");
        assert!(skipped.is_empty(), "{skipped:?}");
        let long = "a".repeat(3000);
        let (found, skipped) = lines(&format!("#dc\t{long}\n;tk\tx\n# dc\t{long}\n"));
        assert_eq!((pairs(&found).as_str(), skipped), (";tk=x", vec![1]), "a macro whose text is refused is told");
    }

    #[test]
    fn a_tab_in_a_text_becomes_a_space() {
        // A price list copied from a spreadsheet, as Ngó Sen on Linux writes it.
        let (found, skipped) = lines("gia:Áo\t150.000\u{fffe}Quần\t200.000\nk\ta\tb\n");
        assert_eq!(pairs(&found), "gia=Áo 150.000\nQuần 200.000|k=a b");
        assert!(skipped.is_empty());
    }

    #[test]
    fn rows_are_cut_at_the_first_tab_or_colon() {
        assert_eq!(pairs(&parse("vn\tViệt Nam\n\u{feff}hn\tHà Nội\n")), "vn=Việt Nam|hn=Hà Nội");
        assert_eq!(pairs(&parse("a||b:Example\n")), "a||b=Example");
        assert_eq!(pairs(&parse("1iqweb:https://a.vn/\n")), "1iqweb=https://a.vn/");
        assert_eq!(pairs(&parse("url\thttps://a.vn\n")), "url=https://a.vn");
        assert_eq!(pairs(&parse("k:a b:c\n")), "k=a b:c");
        assert_eq!(pairs(&parse(" vn :  Việt Nam \n")), "vn=  Việt Nam ");
        assert_eq!(pairs(&parse("vn:a\nhn:b\nVN:c\n")), "VN=c|hn=b");
    }

    #[test]
    fn a_file_adds_to_the_users_table() {
        let own = table(&[("vn", "Việt Nam"), ("hn", "Hà Nội")]);
        let m = merge(&own, &parse("VN:Viet Nam\nhn:Hà Nội\nsg:Sài Gòn\n"));
        assert_eq!((m.added, pairs(&m.table).as_str()), (1, "vn=Việt Nam|hn=Hà Nội|sg=Sài Gòn"));
        assert_eq!(pairs(&m.differing), "VN=Viet Nam");
        assert_eq!(pairs(&take_from_file(&m.table, &m.differing)), "vn=Viet Nam|hn=Hà Nội|sg=Sài Gòn");
        assert_eq!(
            imported("a.txt", &m, &[3, 4, 5, 6, 7, 8]),
            "Đã thêm 1 gõ tắt từ “a.txt”. Giữ chữ của bạn ở chỗ tệp ghi khác: VN. Bỏ qua dòng không dùng được: 3, 4, 5, 6, 7 và 1 chỗ nữa."
        );
        assert!(imported("a.txt", &merge(&own, &own), &[]).contains("bạn đã có mọi gõ tắt"));

        let full: Vec<Pair> = (0..MAX_ENTRIES).map(|i| (format!("k{}", letters(i)), "x".to_string()).into()).collect();
        let over = merge(&full, &parse("vn:a\nhn:b\nka:y\n"));
        assert_eq!((over.added, over.no_room, over.differing.len()), (0, 2, 1));
        let many: String = (0..40000).map(|i| format!("k{}:x\n", letters(i))).collect();
        assert_eq!(parse(&many).len(), 40000);
        assert_eq!(merge(&full, &parse(&many)).no_room, 40000 - MAX_ENTRIES);
    }

    #[test]
    fn a_saved_file_reads_back() {
        let all = table(&[
            ("vn", "Việt Nam"),
            ("g.h", "GitHub"),
            ("url", "https://a.vn"),
            (">=", "≥"),
            ("sp", " hai  khoảng "),
            ("mau", "Dạ em chào: anh\n\nCảm ơn\n"),
            ("#dc", "Địa chỉ: 1"),
            (";;", "hết"),
            (";ngosen", "x"),
            ("emo", "😀"),
        ]);
        assert!(unikey_file(&all).contains("mau:Dạ em chào: anh\u{fffe}\u{fffe}Cảm ơn\u{fffe}\r\n"));
        assert_eq!(pairs(&parse(&tabs_file(&all))), pairs(&all));
        assert!(unikey_file(&all).starts_with(&unikey("vn:Việt Nam\r\n")));
        assert_eq!(pairs(&parse(&unikey_file(&all))), pairs(&all[..9]), "the emoji row is left out");
        let heavy: Vec<Pair> = (0..300).map(|i| (format!("k{}", letters(i)), "a".repeat(500)).into()).collect();
        assert_eq!(unikey_rows(&heavy).len(), 259);
        // Left out, a long key cannot shadow the short one it starts with, nor a long row become two.
        let long = table(&[
            (&"a".repeat(15), "short"),
            (&"a".repeat(16), "x"),
            ("đđđđđđđđ", "y"),
            ("x", &("ệ".repeat(345) + "vn:oops")),
        ]);
        assert_eq!(pairs(&parse(&unikey_file(&long))), "aaaaaaaaaaaaaaa=short");
    }

    #[test]
    fn the_fields_say_what_their_button_does() {
        let own = table(&[("vn", "Việt Nam"), ("hn", "Hà Nội")]);
        let long = "x".repeat(2001);
        let e = |editing, key, text| edit(&own, editing, key, text);
        assert!(!e(None, "", "").usable);
        assert_eq!((e(None, "sg", "Sài Gòn").button, e(None, "sg", "Sài Gòn").usable), ("Thêm", true));
        assert_eq!((e(None, "VN", "x").button, e(None, "VN", "x").hint.contains("“vn” đã có")), ("Thay", true));
        assert_eq!((e(Some("vn"), "vn", "x").button, e(Some("vn"), "vn", "x").hint.contains("đã có")), ("Lưu", false));
        assert!(e(Some("vn"), "hn", "x").hint.contains("Bấm Lưu"));
        assert!(e(None, "h 2", "x").hint.starts_with("Chữ tắt chỉ gồm") && !e(None, "h 2", "x").usable);
        assert!(e(None, "1iqios", "x").usable);
        let more = [&own[..], &table(&[("mau", "\nDạ em chào\nanh")])].concat();
        let e2 = |editing, text| edit(&more, editing, "MAU", text);
        assert!(e2(None, "").usable && e2(None, "").hint.contains("mẫu 3 dòng"));
        assert_eq!((e2(None, "x").button, e2(Some("vn"), "x").button), ("Sửa mẫu…", "Sửa mẫu…"));
        assert_eq!(edit(&more, Some("mau"), "mau2", "x").button, "Sửa mẫu…", "given lines since");
        assert_eq!(in_row(&more[2].1), "Dạ em chào (3\u{a0}dòng)");
        assert_eq!((in_row("Hà Nội"), in_row(&long).chars().count()), ("Hà Nội".into(), 301));
        assert!(e(None, "a", &long).hint.contains("2001"));
        assert!(e(None, ">=", "≥").hint.contains("rồi gõ dấu cách hoặc Enter."));
        assert!(e(None, "h2o", "x").hint.contains("rồi gõ dấu cách, dấu câu hoặc Enter."));
        let full: Vec<Pair> = (0..MAX_ENTRIES).map(|i| (format!("k{}", letters(i)), "x".to_string()).into()).collect();
        assert!(!edit(&full, None, "vn", "x").usable && edit(&full, None, "ka", "y").usable);

        assert_eq!(pairs(&put(&own, None, "VN", "x", Scope::Both).0), "VN=x|hn=Hà Nội");
        assert_eq!(pairs(&put(&own, Some("vn"), "sg", "x", Scope::Both).0), "sg=x|hn=Hà Nội");
        assert_eq!(pairs(&put(&own, Some("vn"), "HN", "x", Scope::Both).0), "HN=x");
        assert_eq!(put(&own, None, "VN", "x", Scope::Both).1, "Đã thay gõ tắt “VN”.");
    }

    #[test]
    fn an_exact_abbreviation_is_found_first() {
        let own = table(&[("vnm", "Vinamilk"), ("vn", "Việt Nam"), ("hn", "Hà Nội")]);
        assert_eq!(search(&own, " VN "), [1, 0]);
        assert_eq!(search(&own, "hà"), [2]);
        assert_eq!(search(&own, ""), [0, 1, 2]);
    }
}
