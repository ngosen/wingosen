//! Backspace over the Space after a word, then more keys: the word goes on
//! as if the Space was never typed. Typed the way the in-place route does.
//! Its own process: the settings are global, so the tests take turns.

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use ngosen_bamboo::typing::{Key, Settings, Typing};
use wingosen_typing::{Store, TypingSettings, Word, set_macros, set_settings, trailing_word};

static TURN: Mutex<()> = Mutex::new(());

fn turn(method: &str) -> MutexGuard<'static, ()> {
    let turn = TURN.lock().unwrap_or_else(PoisonError::into_inner);
    set_settings(TypingSettings { input_method: method.into(), ..TypingSettings::default() });
    set_macros(false, false, vec![]);
    turn
}

/// Telex with English first: `days` then shows a word read from its letters, `đấy` one from its keys.
fn turn_preferring_english() -> MutexGuard<'static, ()> {
    let turn = turn("Telex");
    set_settings(TypingSettings { prefers_english: true, ..TypingSettings::default() });
    turn
}

/// Types `keys` after `doc`; `<` is Backspace, offered to the word first.
fn type_in(w: &mut Word, doc: &mut String, keys: &str) {
    for ch in keys.chars() {
        w.sync_text(doc);
        if ch == '<' {
            if let Some((del, insert)) = w.can_take_back().then(|| w.take_back(doc)).flatten() {
                let keep: String = doc.chars().take(doc.chars().count() - del).collect();
                *doc = keep + &insert;
            } else {
                w.backspace();
                doc.pop();
            }
            w.sync_text(doc);
            continue;
        }
        w.expire_take_back();
        let before = trailing_word(doc).unwrap_or("").to_string();
        let end = w.is_word_end(ch);
        w.set_drop_tail(end);
        w.set_gives_back(end);
        if if end { w.end_changes(ch) && !before.is_empty() } else { w.would_change(ch) } {
            let new = w.type_key(ch, &before).to_string();
            doc.truncate(doc.len() - before.len());
            doc.push_str(&new);
        } else {
            doc.push(ch);
        }
        w.sync_text(doc);
    }
}

fn typed_with(store: Option<&Store>, keys: &str) -> String {
    let mut w = Word::new();
    w.set_guess(store);
    let mut doc = String::new();
    type_in(&mut w, &mut doc, keys);
    doc
}

fn typed(keys: &str) -> String {
    typed_with(None, keys)
}

fn store(name: &str) -> Store {
    let dir = std::env::temp_dir().join(format!("wingosen-reopened-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    Store::open_shared(Arc::new(include_bytes!("data/tiny.timsen").to_vec()), &[], dir.join("learned")).unwrap()
}

#[test]
fn a_word_goes_on_from_its_keys() {
    let _turn = turn("Telex");
    let store = store("keys");
    for (keys, text) in [
        ("ddaay <s", "đấy"),
        ("vieet <j", "việt"),
        ("ddaay.<s", "đấy"),
        ("tooi ddaay <s ", "tôi đấy "),
        // Twice, and over a letter typed in between.
        ("ddaay < <s", "đấy"),
        ("ddaay x<<s", "đấy"),
        // Backspace goes on into the word.
        ("ddaay <<", "đâ"),
        ("ddaay <s<", "đấ"),
        // English words take letters.
        ("down <s", "downs"),
        ("issue <s", "issues"),
        // The horn taken back gives the word as typed.
        ("coongj <w", "cựng"),
        ("coongj <ww", "coongjw"),
    ] {
        assert_eq!(typed(keys), text, "{keys}");
        assert_eq!(typed_with(Some(&store), keys), text, "{keys}, with a store");
    }
    // Nothing was fixed at Space, so no Backspace is spent on taking that back.
    assert_eq!(typed("nguoif <w"), "người");
}

#[test]
fn backspace_over_a_wrong_tone_brings_the_word_back() {
    let _turn = turn("Telex");
    let store = store("wrong-tone");
    for (keys, text) in [
        ("dduowcj <f", "duơcf"),
        ("dduowcj <f<", "được"),
        ("nguowif <s<", "người"),
        ("tooi nguowif <s< ", "tôi người "),
        // Again, and on into the word.
        ("dduowcj <f<f<", "được"),
        ("nguowif <s<<", "ngườ"),
        ("nguowif <s<s<<", "ngườ"),
        // A tone the word takes replaces the old one: Backspace erases a letter.
        ("tieengf <s<", "tiến"),
        ("vieetj <s<", "viế"),
    ] {
        assert_eq!(typed(keys), text, "{keys}");
        assert_eq!(typed_with(Some(&store), keys), text, "{keys}, with a store");
    }
}

#[test]
fn backspace_over_a_stray_tone_brings_the_word_back() {
    let telex = [
        ("dduowcjf<", "được"),
        ("tooi hocjf<", "tôi học"),
        ("uwowcsf<<", "ướ"),
        ("chucsr< ", "chúc "),
        // The core itself gives the keys back here.
        ("nguowifs<", "người"),
        ("nguowifs<<", "ngườ"),
        ("tooi nguowifS< ddi ", "tôi người đi "),
        // The first letter is no tone.
        ("xuaatsx<", "xuất"),
        // The same tone again was typed to undo it, next to it or not.
        ("vieetjj<", "vieetj"),
        ("tasts<", "tat"),
        ("aass<", "aas"),
        // A tone that replaces the old one, and English words.
        ("tieengfs<", "tiến"),
        ("rose<", "ros"),
        ("first<", "firs"),
        ("boxers<", "boxer"),
        ("laser<", "lase"),
        ("beefy<s ", "beefs "),
        ("major<", "majo"),
        ("Major<", "Majo"),
        ("offers<", "ofer"),
    ];
    let vni = [("d9uoc752<", "được"), ("viet652<", "việt"), ("nguoi721<", "người"), ("viet655<", "viet65"), ("A60<", "A6"), ("A60<2", "A62"), ("AT12<<", "AT"), ("D9UOC752<", "D9UOC75")];
    // The same tone by its other key.
    let both = [("tieengs1<", "tieengs"), ("viet65j<", "viet65"), ("tieengs2<", "tiền"), ("dduowcj2<", "được")];
    for (method, cases) in [("Telex", &telex[..]), ("VNI", &vni[..]), ("Telex + VNI", &both[..]), ("Microsoft layout", &[("A55<", "A")][..])] {
        let _turn = turn(method);
        let store = store(&format!("stray-{}", method.len()));
        for &(keys, text) in cases {
            assert_eq!(typed(keys), text, "{keys}");
            assert_eq!(typed_with(Some(&store), keys), text, "{keys}, with a store");
        }
    }
}

#[test]
fn other_text_is_read_from_its_letters() {
    let _turn = turn_preferring_english();
    // A caret moved to the end of the same word elsewhere.
    let mut w = Word::new();
    let mut doc = "nói ".to_string();
    type_in(&mut w, &mut doc, "ddaay ");
    let mut elsewhere = "xin đây".to_string();
    type_in(&mut w, &mut elsewhere, "s");
    assert_eq!(elsewhere, "xin days");
    // The caret moved and came back.
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "ddaay ");
    w.moved();
    type_in(&mut w, &mut doc, "<s");
    assert_eq!(doc, "days");
    // A private field keeps no keys.
    let mut w = Word::new();
    w.set_private(true);
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "ddaay <s");
    assert_eq!(doc, "days");
}

#[test]
fn a_macro_text_goes_on_as_a_word() {
    let _turn = turn("Telex");
    set_macros(true, true, vec!["dc\tđược".into()]);
    let got = [typed("dc "), typed("dc < "), typed("dc <<"), typed("dc < dc ")];
    set_macros(false, false, vec![]);
    assert_eq!(got, ["được ", "được ", "đượ", "được được "]);
}

const VOWELS: [(&str, &str); 6] =
    [("aăâeêioôơuưy", ""), ("áắấéếíóốớúứý", "s1"), ("àằầèềìòồờùừỳ", "f2"), ("ảẳẩẻểỉỏổởủửỷ", "r3"), ("ãẵẫẽễĩõỗỡũữỹ", "x4"), ("ạặậẹệịọộợụựỵ", "j5")];

/// The keys for `word`, its tone last, and those less one mark key.
fn keys_of(word: &str, vni: bool) -> Vec<String> {
    let (mut keys, mut tone) = (String::new(), String::new());
    for c in word.chars() {
        let mut base = c;
        for (row, marks) in VOWELS {
            if let Some(at) = row.chars().position(|v| v == c) {
                base = VOWELS[0].0.chars().nth(at).unwrap();
                tone.extend(marks.chars().nth(usize::from(vni)));
            }
        }
        let (letter, telex, digit) = match base {
            'ă' => ('a', "w", "8"),
            'â' => ('a', "a", "6"),
            'ê' => ('e', "e", "6"),
            'ô' => ('o', "o", "6"),
            'ơ' => ('o', "w", "7"),
            'ư' => ('u', "w", "7"),
            'đ' => ('d', "d", "9"),
            plain => (plain, "", ""),
        };
        keys.push(letter);
        keys.push_str(if vni { digit } else { telex });
    }
    let whole = keys + &tone;
    let marks = if vni { "123456789" } else { "wasfrxjeod" };
    let less = whole.char_indices().skip(1).filter(|(_, k)| marks.contains(*k)).map(|(at, _)| whole[..at].to_string() + &whole[at + 1..]);
    less.chain([whole.clone()]).collect()
}

/// What the core gives for `keys`, a Space, a Backspace and `next`, as Linux types it.
fn core(method: &str, keys: &str, next: char) -> String {
    let settings = Settings { input_method: method.into(), ..Settings::default() };
    let mut t = Typing::new(&settings, &wingosen_typing::lists());
    t.set_drop_kept_tail(true);
    let mut commit = String::new();
    for key in keys.chars().chain([' ']) {
        t.key(Key::Char(key));
        commit.push_str(&t.take_commit());
    }
    let shown = commit.trim_end().to_owned();
    t.reopen_committed(&shown);
    t.key(Key::Char(next));
    t.take_commit() + t.preedit()
}

/// Types listed words, whole and less one mark key, then a Space, a Backspace and one more key.
/// One word in `SWEEP_STEP` (40 when unset).
#[test]
fn listed_words_go_on_as_on_linux() {
    let step = std::env::var("SWEEP_STEP").ok().and_then(|s| s.parse().ok()).unwrap_or(40);
    let listed: BTreeSet<&str> = include_str!("../data/vietnamese.cm.dict").lines().map(str::trim).filter(|w| !w.is_empty() && !w.contains(' ')).collect();
    for (method, vni) in [("Telex", false), ("VNI", true)] {
        let _turn = turn(method);
        let sources: BTreeSet<String> = listed.iter().flat_map(|w| keys_of(w, vni)).collect();
        let (mut tried, mut unlike_one_go, mut wrong) = (0, 0, vec![]);
        for keys in sources.iter().step_by(step) {
            // A digit ends the word this side reads from the field (`la6p`), so nothing is reopened.
            if typed(&format!("{keys} ")).contains(|c: char| c.is_ascii_digit()) {
                continue;
            }
            for next in if vni { "123456789" } else { "waeodsfrxj" }.chars() {
                let at_once = typed(&format!("{keys}{next}"));
                if !listed.contains(at_once.as_str()) {
                    continue;
                }
                tried += 1;
                let (got, want) = (typed(&format!("{keys} <{next}")), core(method, keys, next));
                unlike_one_go += usize::from(got != at_once);
                if got != want {
                    wrong.push(format!("{keys}, Space, Backspace, {next}: {got}, not {want}"));
                }
            }
        }
        println!("{method}: {tried} tried, {unlike_one_go} unlike typing in one go, {} unlike the core", wrong.len());
        assert!(tried > 100, "{method}: only {tried} tried");
        assert!(wrong.is_empty(), "{method}: {} {wrong:#?}", wrong.len());
    }
}

#[test]
fn a_macro_text_is_no_macro_of_its_own() {
    let _turn = turn("Telex");
    set_macros(true, true, vec!["sig\tRegards".into(), "regards\tBest regards".into()]);
    assert_eq!(typed("sig < "), "Regards ");
    set_macros(false, false, vec![]);
}

#[test]
fn the_same_word_elsewhere_is_read_from_its_letters() {
    let _turn = turn_preferring_english();
    let mut w = Word::new();
    let mut doc = "first abcdefghijklmnopqrstuvwxyz ".to_string();
    type_in(&mut w, &mut doc, "ddaay ");
    // The caret moved with no key.
    let mut other = "other abcdefghijklmnopqrstuvwxyz đây".to_string();
    type_in(&mut w, &mut other, "s");
    assert_eq!(other, "other abcdefghijklmnopqrstuvwxyz days");
    type_in(&mut w, &mut doc, "<s");
    assert_eq!(doc, "first abcdefghijklmnopqrstuvwxyz days");
}

#[test]
fn a_space_chromium_shows_as_a_no_break_space_is_one() {
    let _turn = turn("Telex");
    let mut w = Word::new();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "ddaay ");
    for _ in 0..2 {
        w.sync_text("đây\u{a0}");
    }
    type_in(&mut w, &mut doc, "<s");
    assert_eq!(doc, "đấy");
}

#[test]
fn a_word_goes_on_after_the_app_corrects_text_before_it() {
    let _turn = turn("Telex");
    let mut w = Word::new();
    let mut doc = "test xin ".to_string();
    type_in(&mut w, &mut doc, "ddaay ");
    let mut doc = doc.replace("test", "Test");
    w.set_caret_stayed(true);
    w.sync_text(&doc);
    type_in(&mut w, &mut doc, "<s");
    assert_eq!(doc, "Test xin đấy");
}

#[test]
fn an_english_word_ended_again_is_still_english() {
    let _turn = turn("Telex");
    assert_eq!(typed("issue this "), "issue this ");
    assert_eq!(typed("issue < this "), "issue this ");
}

#[test]
fn a_reopened_word_is_told_from_one_read_from_the_text() {
    let _turn = turn("Telex");
    let mut w = Word::new();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "ddaay ");
    assert!(!w.erase_unread());
    w.backspace();
    // The field is yet to show the Backspace.
    w.sync_text("đây ");
    assert!(w.erase_unread());
    doc.pop();
    w.sync_text("đây");
    assert!(w.has_reopened("đây") && !w.has_reopened("đâ") && !w.erase_unread());
    type_in(&mut w, &mut doc, "s");
    assert!(!w.has_reopened("đấy"));
    w.moved();
    w.sync_text("đây");
    assert!(!w.has_reopened("đây"));
}

#[test]
fn a_space_the_app_types_after_a_reopened_word_ends_it() {
    let _turn = turn("Telex");
    let mut w = Word::new();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "issue <");
    // A composition field: the Space goes to the app, and the text is read after it.
    w.app_typed_end(' ');
    // VS Code shows the Space a read later.
    w.sync_text("issue");
    w.sync_text("issue ");
    let mut doc = "issue ".to_string();
    type_in(&mut w, &mut doc, "this ");
    assert_eq!(doc, "issue this ");
}

#[test]
fn a_reopened_word_the_app_replaced_is_no_context() {
    let _turn = turn("Telex");
    let mut w = Word::new();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "issue <");
    w.app_typed_end(' ');
    // The Space accepted a suggestion.
    let mut doc = "tôi ".to_string();
    type_in(&mut w, &mut doc, "this ");
    assert_eq!(doc, "tôi thí ");
}

#[test]
fn a_reopened_word_ended_by_the_app_reopens_again() {
    let _turn = turn("Telex");
    let mut w = Word::new();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "ddaay <");
    w.app_typed_end(' ');
    w.sync_text("đây ");
    let mut doc = "đây ".to_string();
    type_in(&mut w, &mut doc, "<s");
    assert_eq!(doc, "đấy");
}

#[test]
fn only_a_backspace_reopens_a_word() {
    let _turn = turn_preferring_english();
    let mut w = Word::new();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "ddaay ");
    // Read before the app shows the Space, then with the caret moved there by the app.
    w.sync_text("đây");
    assert!(!w.has_reopened("đây"));
    let mut doc = "đây".to_string();
    type_in(&mut w, &mut doc, "s");
    assert_eq!(doc, "days");
}

#[test]
fn a_word_ended_twice_reopens_before_the_second_end_shows() {
    let _turn = turn("Telex");
    let mut w = Word::new();
    let mut doc = String::new();
    type_in(&mut w, &mut doc, "ddaay <");
    w.app_typed_end(' ');
    w.backspace();
    type_in(&mut w, &mut doc, "s");
    assert_eq!(doc, "đấy");
}

/// Browsers write a word taken up again outside the composition: only its letters are left once
/// Backspace brought it back.
#[test]
fn a_word_brought_back_is_broken_again_by_a_stray_key() {
    let _turn = turn("Telex");
    for (keys, stray) in [("dduowcj ", 'f'), ("nguowif ", 's'), ("hocj ", 'f')] {
        let mut w = Word::new();
        let mut doc = String::new();
        type_in(&mut w, &mut doc, keys);
        type_in(&mut w, &mut doc, "<");
        let word = doc.clone();
        type_in(&mut w, &mut doc, &stray.to_string());
        assert_eq!(w.broken_word(), Some(word.as_str()));
        w.reset();
        w.sync(&word);
        w.restored();
        w.type_key(stray, &word);
        assert_eq!(w.broken_word(), Some(word.as_str()), "{doc}");
    }
}

#[test]
fn a_broken_word_is_mended_only_right_behind_it() {
    use wingosen_typing::behind_broken_word as behind;
    assert!(behind("xin duơcf", "duơcf", None) && behind("duơcf", "duơcf", None));
    assert!(behind("(hoc?", "hoc?", None));
    for elsewhere in ["", "xin duơcf ", "xduơcf", "xin", "xin được"] {
        assert!(!behind(elsewhere, "duơcf", None), "{elsewhere}");
    }
    assert!(behind("xin được", "duơcf", Some("được")));
    // The rewrite on its way erases "được" and types "duơcf".
    for part in ["được", "đượ", "đ", "", "d", "duơ", "duơcf"] {
        assert!(behind(&format!("xin {part}"), "duơcf", Some("được")), "{part}");
    }
    assert!(!behind("xin duơ", "duơcf", None));
    // It leaves the start both words share.
    assert!(behind("h", "hocf", Some("học")) && !behind("", "hocf", Some("học")));
    for elsewhere in ["xin", "xin duơx", "được không", "xduơ"] {
        assert!(!behind(elsewhere, "duơcf", Some("được")), "{elsewhere}");
    }
}
