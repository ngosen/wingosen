//! The typing log kept in memory: the last log lines of this process, kept
//! whatever the Log setting is, so a mistake can be saved after it happened
//! ("Lưu nhật ký gõ"). Lines are the same events the log file gets, never
//! typed text. Also the pieces of a saved file: merging the parts sent by
//! each process, its name and its header, and the size check of ime.log.

use std::collections::VecDeque;
use std::sync::{Mutex, PoisonError};

/// Lines kept per process: about half a minute of fast typing with every
/// key decision logged.
pub const RING_LINES: usize = 2000;
/// Bytes of text kept per process, whatever the line count.
pub const RING_BYTES: usize = 256 * 1024;
/// ime.log is set aside as ime.old.log once it reaches this size.
pub const LOG_CAP_BYTES: u64 = 5 * 1024 * 1024;
/// How much one process writes to ime.log between two looks at its size.
pub const CAP_CHECK_BYTES: u64 = 64 * 1024;

/// The last lines, oldest first, each with its time in milliseconds.
pub struct Ring {
    lines: VecDeque<(u64, String)>,
    bytes: usize,
    max_lines: usize,
    max_bytes: usize,
}

impl Ring {
    /// Empty and unallocated: a process that logs nothing pays nothing.
    pub const fn new(max_lines: usize, max_bytes: usize) -> Self {
        Ring { lines: VecDeque::new(), bytes: 0, max_lines, max_bytes }
    }

    pub fn push(&mut self, ms: u64, line: String) {
        let mut line = if line.contains(['\n', '\r', '\t']) { line.replace(['\n', '\r', '\t'], " ") } else { line };
        if line.len() > self.max_bytes {
            let mut end = self.max_bytes;
            while !line.is_char_boundary(end) {
                end -= 1;
            }
            line.truncate(end);
        }
        self.bytes += line.len();
        self.lines.push_back((ms, line));
        while self.lines.len() > self.max_lines || self.bytes > self.max_bytes {
            let Some((_, old)) = self.lines.pop_front() else { break };
            self.bytes -= old.len();
        }
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    /// The lines as one part to send to the saver: "ms<TAB>line\n" each.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.bytes + self.lines.len() * 16);
        for (ms, line) in &self.lines {
            out.extend_from_slice(ms.to_string().as_bytes());
            out.push(b'\t');
            out.extend_from_slice(line.as_bytes());
            out.push(b'\n');
        }
        out
    }
}

/// The lines of a part made by `Ring::encode`; malformed lines are left out.
pub fn decode(part: &[u8]) -> Vec<(u64, String)> {
    part.split(|&b| b == b'\n')
        .filter_map(|line| {
            let tab = line.iter().position(|&b| b == b'\t')?;
            let ms = std::str::from_utf8(&line[..tab]).ok()?.parse().ok()?;
            Some((ms, String::from_utf8_lossy(&line[tab + 1..]).into_owned()))
        })
        .collect()
}

/// Every part's lines in time order; lines of the same millisecond keep the
/// order of their parts.
pub fn merge(parts: Vec<Vec<(u64, String)>>) -> Vec<(u64, String)> {
    let mut all: Vec<_> = parts.into_iter().flatten().collect();
    // Stable: equal times keep their order.
    all.sort_by_key(|(ms, _)| *ms);
    all
}

/// Year, month, day of a day count since 1970 (Howard Hinnant's
/// civil_from_days).
fn civil(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// Date and time parts of local milliseconds: (y, mo, d, h, mi, s, ms).
fn parts(local_ms: i64) -> (i64, u32, u32, u32, u32, u32, u32) {
    let days = local_ms.div_euclid(86_400_000);
    let in_day = local_ms.rem_euclid(86_400_000);
    let (y, mo, d) = civil(days);
    let s = in_day / 1000;
    (y, mo, d, (s / 3600) as u32, (s / 60 % 60) as u32, (s % 60) as u32, (in_day % 1000) as u32)
}

/// Local time of day, "HH:MM:SS.mmm", from milliseconds since 1970 in local time.
pub fn clock(local_ms: i64) -> String {
    let (_, _, _, h, mi, s, ms) = parts(local_ms);
    format!("{h:02}:{mi:02}:{s:02}.{ms:03}")
}

/// "typing-YYYYMMDD-HHMMSS.log" for the local time given.
pub fn file_name(local_ms: i64) -> String {
    let (y, mo, d, h, mi, s, _) = parts(local_ms);
    format!("typing-{y:04}{mo:02}{d:02}-{h:02}{mi:02}{s:02}.log")
}

/// What a saved file starts with.
pub struct Header<'a> {
    pub version: &'a str,
    pub windows: &'a str,
    pub saved_local_ms: i64,
    /// Processes whose lines are in the file.
    pub answered: usize,
    /// Processes that did not answer: "exe:pid" each.
    pub missed: &'a [String],
}

/// The whole file: the header, then each line with its local time.
pub fn render(header: &Header, lines: &[(u64, String)], offset_ms: i64) -> String {
    let (y, mo, d, h, mi, s, _) = parts(header.saved_local_ms);
    let mut out = format!(
        "# Ngó Sen {} typing log\n# {}\n# Saved {y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02} local time\n\
         # Events only, no typed text: the same lines ime.log gets with logging on.\n# Processes: {} answered",
        header.version, header.windows, header.answered
    );
    if !header.missed.is_empty() {
        out.push_str("; no answer from ");
        out.push_str(&header.missed.join(", "));
    }
    out.push_str("\n\n");
    for (ms, line) in lines {
        out.push_str(&clock(*ms as i64 + offset_ms));
        out.push(' ');
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Counts what one process wrote to ime.log, to look at the file's size
/// only now and then rather than at every line.
#[derive(Default)]
pub struct CapCheck {
    since: u64,
}

impl CapCheck {
    pub const fn new() -> Self {
        CapCheck { since: 0 }
    }

    /// Whether to look at the size now, after writing `n` more bytes.
    pub fn wrote(&mut self, n: u64) -> bool {
        self.since += n;
        if self.since < CAP_CHECK_BYTES {
            return false;
        }
        self.since = 0;
        true
    }
}

/// Appends `line` (with its line break) to ime.log in `dir`, first setting
/// the file aside as ime.old.log, replacing an older one, when `check` says
/// to look and the file reached `cap` bytes. Failures are ignored: a log
/// must never stop typing.
pub fn append_line<G>(
    dir: &std::path::Path,
    line: &str,
    check: &mut CapCheck,
    cap: u64,
    rotate_lock: impl FnOnce() -> Option<G>,
) {
    use std::io::Write;
    let _ = std::fs::create_dir_all(dir);
    let file = dir.join("ime.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&file) {
        let _ = f.write_all(line.as_bytes());
    }
    let over = || std::fs::metadata(&file).is_ok_and(|m| m.len() >= cap);
    if !check.wrote(line.len() as u64) || !over() {
        return;
    }
    // Writers in other processes rotate too: under the lock the size is
    // looked at again, so a file another one just made is not set aside
    // over its archive. Not taken in time: the next look tries again.
    let Some(_held) = rotate_lock() else { return };
    if over() {
        let _ = std::fs::rename(&file, dir.join("ime.old.log"));
    }
}

/// A part larger than any ring is not taken.
pub const MAX_PART: usize = 2 * RING_BYTES + RING_LINES * 24;
/// Bytes taken from all apps in one save.
pub const MAX_SAVE_BYTES: usize = 32 * 1024 * 1024;
/// Saved typing logs kept; older ones go after a save.
pub const KEEP_SAVED: usize = 20;

/// The replies of one save. Each app is asked with its own token; while it
/// is asked, one reply with that token is taken, and none at other times.
pub struct Collector {
    asking: Option<(usize, Option<Vec<u8>>)>,
    parts: Vec<Vec<u8>>,
    total: usize,
    max_total: usize,
}

impl Collector {
    pub fn new(max_total: usize) -> Self {
        Collector { asking: None, parts: Vec::new(), total: 0, max_total }
    }

    /// Starts asking one app with `token`.
    pub fn ask(&mut self, token: usize) {
        self.asking = Some((token, None));
    }

    /// A reply; whether it was taken.
    pub fn offer(&mut self, token: usize, part: &[u8]) -> bool {
        let Some((asked, slot @ None)) = self.asking.as_mut() else { return false };
        if *asked != token || part.len() > MAX_PART || self.total + part.len() > self.max_total {
            return false;
        }
        self.total += part.len();
        *slot = Some(part.to_vec());
        true
    }

    /// Stops asking; whether the app answered.
    pub fn done(&mut self) -> bool {
        match self.asking.take() {
            Some((_, Some(part))) => {
                self.parts.push(part);
                true
            }
            _ => false,
        }
    }

    pub fn into_parts(self) -> Vec<Vec<u8>> {
        self.parts
    }
}

/// The saved typing logs among `names` to delete so that `keep` newest stay.
/// `written`, the file just saved, always stays and counts as one of them,
/// whatever its time says.
pub fn old_saved_logs(names: &[String], keep: usize, written: &str) -> Vec<String> {
    // "typing-YYYYMMDD-HHMMSS.log" or "...-N.log": ordered by time, then N.
    let key = |name: &str| -> Option<(u64, u32)> {
        let rest = name.strip_prefix("typing-")?.strip_suffix(".log")?;
        let (stamp, n) = match rest.get(15..) {
            Some("") => (rest, 1),
            Some(tail) => (&rest[..15], tail.strip_prefix('-')?.parse().ok()?),
            None => return None,
        };
        let (date, time) = stamp.split_once('-')?;
        if date.len() != 8 || time.len() != 6 || !(date.bytes().chain(time.bytes())).all(|b| b.is_ascii_digit()) {
            return None;
        }
        Some((format!("{date}{time}").parse().ok()?, n))
    };
    let mut saved: Vec<_> = names.iter().filter(|n| *n != written).filter_map(|n| key(n).map(|k| (k, n))).collect();
    saved.sort();
    let extra = saved.len().saturating_sub(keep.saturating_sub(1));
    saved.into_iter().take(extra).map(|(_, n)| n.clone()).collect()
}

/// Writes a saved typing log as `name` in `dir`, or "-2", "-3"... when that
/// name is taken, through a temporary file renamed only once complete; the
/// temporary file goes on failure. Returns the file written.
pub fn write_capture(dir: &std::path::Path, name: &str, bytes: &[u8]) -> std::io::Result<std::path::PathBuf> {
    use std::io::Write;
    // Not a saved log's name, so retention and the uninstaller leave it alone.
    let temp = dir.join(format!(".{name}.{}.part", std::process::id()));
    let written = (|| {
        let mut f = std::fs::File::create(&temp)?;
        f.write_all(bytes)?;
        drop(f);
        let stem = name.trim_end_matches(".log");
        for n in 1..100 {
            let file = if n == 1 { dir.join(name) } else { dir.join(format!("{stem}-{n}.log")) };
            if file.exists() {
                continue;
            }
            std::fs::rename(&temp, &file)?;
            return Ok(file);
        }
        Err(std::io::Error::from(std::io::ErrorKind::AlreadyExists))
    })();
    if written.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    written
}

/// Deletes the saved typing logs in `dir` beyond the newest `KEEP_SAVED`,
/// never `written`.
pub fn prune_captures(dir: &std::path::Path, written: &std::path::Path) -> Vec<std::io::Error> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let names: Vec<String> = entries
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    let written = written.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    old_saved_logs(&names, KEEP_SAVED, written).iter().filter_map(|n| std::fs::remove_file(dir.join(n)).err()).collect()
}

static RING: Mutex<Ring> = Mutex::new(Ring::new(RING_LINES, RING_BYTES));

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// Keeps a line in this process's ring. The lock is held only for the push.
pub fn record(line: String) {
    let ms = now_ms();
    RING.lock().unwrap_or_else(PoisonError::into_inner).push(ms, line);
}

/// This process's ring as a part (`Ring::encode`); empty when nothing was logged.
pub fn snapshot() -> Vec<u8> {
    RING.lock().unwrap_or_else(PoisonError::into_inner).encode()
}

/// `snapshot` with one more line behind it. Not kept in the ring, where it
/// would push out the oldest.
pub fn snapshot_with(line: &str) -> Vec<u8> {
    let mut part = snapshot();
    let mut last = Ring::new(1, RING_BYTES);
    last.push(now_ms(), line.to_owned());
    part.extend(last.encode());
    part
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_added_to_the_part_is_not_kept() {
        record("an event".into());
        let kept = snapshot();
        let sent = decode(&snapshot_with("this app runs\tx.dll"));
        assert_eq!(sent.last().map(|(_, line)| line.as_str()), Some("this app runs x.dll"));
        assert!(sent.len() > decode(&kept).len());
        assert!(!decode(&snapshot()).iter().any(|(_, line)| line.contains("x.dll")));
    }

    fn texts(r: &Ring) -> Vec<String> {
        decode(&r.encode()).into_iter().map(|(_, t)| t).collect()
    }

    #[test]
    fn keeps_the_newest_lines_up_to_the_count() {
        let mut r = Ring::new(3, 1000);
        for i in 0..5u64 {
            r.push(i, format!("l{i}"));
        }
        assert_eq!(r.len(), 3);
        assert_eq!(texts(&r), ["l2", "l3", "l4"]);
    }

    #[test]
    fn keeps_the_newest_lines_up_to_the_bytes() {
        let mut r = Ring::new(100, 10);
        r.push(1, "aaaa".into());
        r.push(2, "bbbb".into());
        r.push(3, "cccc".into());
        assert!(r.bytes() <= 10);
        assert_eq!(texts(&r), ["bbbb", "cccc"]);
    }

    #[test]
    fn a_line_longer_than_the_ring_is_cut() {
        let mut r = Ring::new(100, 8);
        r.push(1, "a".into());
        r.push(2, "ạbcdefghijk".into());
        assert!(r.bytes() <= 8);
        let t = texts(&r);
        assert_eq!(t.len(), 1);
        // Cut on a character boundary.
        assert!("ạbcdefghijk".starts_with(&t[0]) && !t[0].is_empty());
    }

    #[test]
    fn empty_until_used() {
        let r = Ring::new(RING_LINES, RING_BYTES);
        assert!(r.is_empty());
        assert!(r.encode().is_empty());
        assert_eq!(r.lines.capacity(), 0);
    }

    #[test]
    fn line_breaks_and_tabs_stay_inside_one_line() {
        let mut r = Ring::new(10, 1000);
        r.push(5, "a\nb\r\tc".into());
        assert_eq!(decode(&r.encode()), [(5, "a b  c".to_string())]);
    }

    #[test]
    fn encode_and_decode_keep_times_and_text() {
        let mut r = Ring::new(10, 1000);
        r.push(1_700_000_000_123, "[notepad.exe:42] focus: document yes".into());
        r.push(1_700_000_000_124, "[notepad.exe:42] key: passed".into());
        assert_eq!(
            decode(&r.encode()),
            [
                (1_700_000_000_123, "[notepad.exe:42] focus: document yes".to_string()),
                (1_700_000_000_124, "[notepad.exe:42] key: passed".to_string()),
            ]
        );
    }

    #[test]
    fn decode_skips_malformed_lines() {
        let part = b"12\tok\nnot a line\nx\tbad time\n13\t\xff\xfe\n14\tlast";
        let lines = decode(part);
        assert_eq!(lines.len(), 3);
        assert_eq!(lines[0], (12, "ok".to_string()));
        assert_eq!(lines[1].0, 13);
        assert_eq!(lines[2], (14, "last".to_string()));
    }

    #[test]
    fn merge_sorts_by_time_and_keeps_order_within_a_millisecond() {
        let a = vec![(10, "a1".to_string()), (30, "a2".to_string()), (30, "a3".to_string())];
        let b = vec![(5, "b1".to_string()), (30, "b2".to_string()), (40, "b3".to_string())];
        let merged: Vec<_> = merge(vec![a, b]).into_iter().map(|(_, t)| t).collect();
        assert_eq!(merged, ["b1", "a1", "a2", "a3", "b2", "b3"]);
    }

    // 2026-12-16 09:05:07.042 UTC.
    const T: i64 = 1_797_411_907_042;

    #[test]
    fn clock_and_file_name_from_local_time() {
        assert_eq!(clock(T), "09:05:07.042");
        assert_eq!(file_name(T), "typing-20261216-090507.log");
        // Seven hours ahead (Vietnam).
        assert_eq!(clock(T + 7 * 3_600_000), "16:05:07.042");
        assert_eq!(file_name(0), "typing-19700101-000000.log");
        // A leap day.
        assert_eq!(file_name(951_782_400_000), "typing-20000229-000000.log");
    }

    #[test]
    fn rendered_file_has_header_then_lines_in_local_time() {
        let missed = vec!["word.exe:7".to_string()];
        let header =
            Header { version: "0.1.0", windows: "Windows build 22631.4602", saved_local_ms: T, answered: 2, missed: &missed };
        let lines = vec![(T as u64, "[a.exe:1] one".to_string()), (T as u64 + 1, "[b.exe:2] two".to_string())];
        let text = render(&header, &lines, 3_600_000);
        let mut it = text.lines();
        assert_eq!(it.next(), Some("# Ngó Sen 0.1.0 typing log"));
        assert!(text.contains("# Windows build 22631.4602\n"));
        assert!(text.contains("no typed text"));
        assert!(text.contains("2026-12-16 09:05:07"));
        assert!(text.contains("# Processes: 2 answered; no answer from word.exe:7\n"));
        assert!(text.ends_with("10:05:07.042 [a.exe:1] one\n10:05:07.043 [b.exe:2] two\n"));
    }

    #[test]
    fn size_is_looked_at_every_so_many_bytes() {
        let mut c = CapCheck::new();
        assert!(!c.wrote(CAP_CHECK_BYTES - 1));
        assert!(c.wrote(1));
        assert!(!c.wrote(10));
        assert!(c.wrote(CAP_CHECK_BYTES * 3));
    }

    fn no_lock() -> Option<()> {
        Some(())
    }

    #[test]
    fn a_reply_is_taken_only_while_its_app_is_asked() {
        let mut c = Collector::new(1000);
        // Before any question.
        assert!(!c.offer(1, b"1\tearly\n"));
        c.ask(7);
        assert!(!c.offer(8, b"1\twrong token\n"));
        assert!(c.offer(7, b"1\tfirst\n"));
        // One reply per question.
        assert!(!c.offer(7, b"1\tsecond\n"));
        assert!(c.done());
        // Late, after the question.
        assert!(!c.offer(7, b"1\tlate\n"));
        c.ask(9);
        assert!(!c.done());
        assert_eq!(c.into_parts(), [b"1\tfirst\n".to_vec()]);
    }

    #[test]
    fn replies_are_capped_in_size_per_part_and_per_save() {
        let mut c = Collector::new(10);
        c.ask(1);
        assert!(c.offer(1, b"123456"));
        c.done();
        c.ask(2);
        // Would pass the save's total.
        assert!(!c.offer(2, b"123456"));
        assert!(!c.done());
        let mut c = Collector::new(MAX_SAVE_BYTES);
        c.ask(3);
        assert!(!c.offer(3, &vec![b'x'; MAX_PART + 1]));
        // An empty ring still answers.
        assert!(c.offer(3, b""));
        assert!(c.done());
    }

    #[test]
    fn only_the_newest_saved_logs_stay() {
        let names: Vec<String> = [
            "typing-20261216-090507.log",
            "ime.log",
            "typing-20261216-090507-2.log",
            "typing-20261215-235959.log",
            "typing-notes.log",
            "typing-20261216-100000.log",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let mut old = old_saved_logs(&names, 2, "typing-20261216-100000.log");
        old.sort();
        assert_eq!(old, ["typing-20261215-235959.log", "typing-20261216-090507.log"]);
        assert!(old_saved_logs(&names, 20, "typing-20261216-100000.log").is_empty());
    }

    #[test]
    fn the_file_just_written_stays_whatever_the_clock_did() {
        let names: Vec<String> = [
            "typing-20261216-090507.log",
            "typing-20261216-100000.log",
            // Written last, with the clock set back.
            "typing-20200101-000000.log",
            // A save still being written is not a saved log.
            ".typing-20261216-110000.log.part",
            "typing-20261216-110000.log.part",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let old = old_saved_logs(&names, 2, "typing-20200101-000000.log");
        assert_eq!(old, ["typing-20261216-090507.log"]);
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("wingosen-typing-log-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn listing(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        names
    }

    #[test]
    fn a_capture_is_written_whole_under_a_free_name() {
        let dir = scratch("capture");
        let name = "typing-20261216-090507.log";
        let first = write_capture(&dir, name, b"one").unwrap();
        let second = write_capture(&dir, name, b"two").unwrap();
        assert_eq!(first, dir.join(name));
        assert_eq!(second, dir.join("typing-20261216-090507-2.log"));
        assert_eq!(std::fs::read(&first).unwrap(), b"one");
        assert_eq!(std::fs::read(&second).unwrap(), b"two");
        // No temporary file is left (sorted: "-" before ".").
        assert_eq!(listing(&dir), ["typing-20261216-090507-2.log", name]);
        std::fs::remove_dir_all(&dir).unwrap();
        // A folder that cannot be written: an error and nothing left.
        assert!(write_capture(&dir.join("missing"), name, b"x").is_err());
    }

    #[test]
    fn pruning_keeps_the_newest_and_the_one_just_written() {
        let dir = scratch("prune");
        for i in 0..(KEEP_SAVED + 3) {
            std::fs::write(dir.join(format!("typing-20261216-1000{i:02}.log")), "x").unwrap();
        }
        std::fs::write(dir.join("ime.log"), "x").unwrap();
        std::fs::write(dir.join("typing-notes.log"), "x").unwrap();
        // Written last with the clock set back.
        let written = write_capture(&dir, "typing-20200101-000000.log", b"x").unwrap();
        assert!(prune_captures(&dir, &written).is_empty());
        let left = listing(&dir);
        assert!(left.contains(&"typing-20200101-000000.log".to_string()));
        assert!(left.contains(&"ime.log".to_string()) && left.contains(&"typing-notes.log".to_string()));
        assert_eq!(left.iter().filter(|n| n.starts_with("typing-2")).count(), KEEP_SAVED);
        // The oldest by name went.
        assert!(!left.contains(&"typing-20261216-100000.log".to_string()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_header_alone_names_the_apps_that_did_not_answer() {
        let missed = vec!["cmd.exe:9".to_string()];
        let header = Header { version: "0.1.0", windows: "W", saved_local_ms: T, answered: 0, missed: &missed };
        let text = render(&header, &[], 0);
        assert!(text.contains("# Processes: 0 answered; no answer from cmd.exe:9\n"));
        assert!(text.ends_with("\n\n"));
    }

    #[test]
    fn rotation_waits_for_the_lock_and_looks_again_under_it() {
        let dir = std::env::temp_dir().join(format!("wingosen-typing-log-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let line = "y".repeat(CAP_CHECK_BYTES as usize) + "\n";
        let cap = line.len() as u64;
        // The lock not taken in time: no rotation.
        append_line(&dir, &line, &mut CapCheck::new(), cap, || None::<()>);
        assert!(!dir.join("ime.old.log").exists());
        // Another process set the file aside while this one waited: the
        // small new file must not replace its archive.
        append_line(&dir, &line, &mut CapCheck::new(), cap, || {
            std::fs::rename(dir.join("ime.log"), dir.join("ime.old.log")).unwrap();
            std::fs::write(dir.join("ime.log"), "z\n").unwrap();
            Some(())
        });
        assert_eq!(std::fs::metadata(dir.join("ime.old.log")).unwrap().len(), 2 * line.len() as u64);
        assert_eq!(std::fs::metadata(dir.join("ime.log")).unwrap().len(), 2);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn ime_log_is_set_aside_once_it_reaches_the_cap() {
        let dir = std::env::temp_dir().join(format!("wingosen-typing-log-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let line = "x".repeat(CAP_CHECK_BYTES as usize / 4 - 1) + "\n";
        let mut check = CapCheck::new();
        let cap = 2 * line.len() as u64;
        // The cap is two lines, but the size is only looked at after the
        // fourth: it is past the cap by then.
        for _ in 0..3 {
            append_line(&dir, &line, &mut check, cap, no_lock);
        }
        assert_eq!(std::fs::metadata(dir.join("ime.log")).unwrap().len(), 3 * line.len() as u64);
        assert!(!dir.join("ime.old.log").exists());
        append_line(&dir, &line, &mut check, cap, no_lock);
        assert_eq!(std::fs::metadata(dir.join("ime.old.log")).unwrap().len(), 4 * line.len() as u64);
        assert!(!dir.join("ime.log").exists());
        append_line(&dir, &line, &mut check, cap, no_lock);
        assert_eq!(std::fs::metadata(dir.join("ime.log")).unwrap().len(), line.len() as u64);
        // A second rollover replaces the older file.
        for _ in 0..3 {
            append_line(&dir, &line, &mut check, cap, no_lock);
        }
        assert_eq!(std::fs::metadata(dir.join("ime.old.log")).unwrap().len(), 4 * line.len() as u64);
        assert!(!dir.join("ime.log").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
