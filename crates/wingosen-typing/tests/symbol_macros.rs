//! Macro keys with symbols, looked up as the service does when Space ends
//! one. Its own test binary: the macro table is shared by the process.

use std::sync::Mutex;

use wingosen_typing::{
    RunKey, SymbolRun, TypingSettings, at_word_start, set_macros, set_settings, symbol_key_starts, symbol_keys_on, symbol_match, symbol_run_forms, symbol_text, with_capital,
};

static TURN: Mutex<()> = Mutex::new(());

fn table() {
    let lines = ["vn\tViệt Nam", ">=\t\u{2265}", "g.h\tGitHub", "(c)\t\u{a9}", "w.x\tX", "#dc\tĐịa chỉ", ";;\tHết"].map(String::from).to_vec();
    set_macros(true, true, lines);
}

/// Types `keys` into `doc` the way the service follows them; Space looks the
/// run up and writes the text when the field shows the run at a word start.
fn typed(keys: &str) -> String {
    let mut run = SymbolRun::default();
    let mut doc = String::new();
    for ch in keys.chars() {
        let key = if ch == ' ' { RunKey::Space } else { RunKey::Typed(ch) };
        if let Some(r) = run.key(key, true)
            && at_word_start(&doc, &r)
            && let Some(m) = symbol_match(&r, symbol_text)
        {
            doc.truncate(doc.len() - r.len() + m.lead);
            doc.push_str(&m.text);
        }
        doc.push(ch);
    }
    doc
}

#[test]
fn space_after_a_symbol_key_gives_its_text() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    table();
    assert!(symbol_keys_on());
    assert_eq!(typed(">= "), "\u{2265} ");
    assert_eq!(typed("a >= b "), "a \u{2265} b ");
    assert_eq!(typed("(>= "), "(\u{2265} ");
    assert_eq!(typed("g.h "), "GitHub ");
    assert_eq!(typed("(c) "), "\u{a9} ");
    assert_eq!(typed("a #dc ;; "), "a Địa chỉ Hết ");
    assert_eq!(typed("a#dc #dcx "), "a#dc #dcx ");
    // Capitalized as typed, as the table says.
    assert_eq!(typed("G.H "), "GITHUB ");
    // Controls: not at a word start, no such key, letters only.
    assert_eq!(typed("x>= "), "x>= ");
    assert_eq!(typed(">=x "), ">=x ");
    assert_eq!(symbol_text("vn"), None);
    // In the same test: the table is shared by the tests' threads.
    set_macros(false, true, vec![">=\t\u{2265}".to_string()]);
    assert!(!symbol_keys_on());
    assert_eq!(symbol_text(">="), None);
}

#[test]
fn a_key_with_digits_gives_its_text() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_settings(TypingSettings::default());
    set_macros(true, true, ["1iqios\thttps://a.vn", "h2o\tNước", "123\tMột hai ba", "aa1\tx"].map(String::from).to_vec());
    assert_eq!(symbol_text("1iqios").as_deref(), Some("https://a.vn"));
    assert_eq!(symbol_text("h2o").as_deref(), Some("Nước"));
    assert_eq!(symbol_text("H2O").as_deref(), Some("NƯỚC"));
    assert_eq!(symbol_text("123").as_deref(), Some("Một hai ba"));
    assert_eq!(symbol_text("2026"), None);
    assert!(symbol_key_starts("H2") && !symbol_key_starts("h2o."));
    set_macros(false, true, vec!["h2o\tNước".into()]);
    assert_eq!(symbol_text("h2o"), None);
    assert!(!symbol_key_starts("h2o"));
}

#[test]
fn a_run_shows_as_the_field_shows_it() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let forms = |method: &str, run: &str| {
        set_settings(TypingSettings { input_method: method.into(), ..TypingSettings::default() });
        symbol_run_forms(run)
    };
    for key in ["1iqios", "1iqref", "1iqweb", "h2o", "g.h", ">=", "(c)", "123"] {
        assert_eq!(forms("Telex", key), [key]);
    }
    assert_eq!(forms("Telex", "aa1"), ["â1", "aa1"]);
    assert_eq!(forms("Telex", "(dd2"), ["(đ2", "(dd2"]);
    // A digit does not bring the keys of a Telex word back.
    assert_eq!(forms("Telex", "nguoif1"), ["nguòi1", "nguoif1"]);
    assert_eq!(forms("VNI", "a1"), ["á", "a1"]);
    assert_eq!(forms("VNI", "vn1"), ["vn1"]);
    // The digit before it is in a composition's word, not in one in place.
    assert!(forms("VNI", "1a2-").contains(&"1a2-".to_string()));
    assert!(forms("VNI", "1a2-").contains(&"1à-".to_string()));
    set_settings(TypingSettings::default());
}

#[test]
fn a_run_shown_never_holds_a_macros_text() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_macros(true, true, ["id\tuserid", "id.\tX", "id.id.\tY"].map(String::from).to_vec());
    // After `user`, `id.` shows `userid.`: taken for the run, it would be
    // replaced with the `user` before it.
    for method in ["Telex", "VNI"] {
        set_settings(TypingSettings { input_method: method.into(), ..TypingSettings::default() });
        for run in ["id.", "id.id."] {
            assert!(symbol_run_forms(run).iter().all(|f| f == run), "{method} {run}");
        }
    }
    set_settings(TypingSettings::default());
}

#[test]
fn a_sentence_start_may_get_a_capital() {
    assert_eq!(with_capital("h2o").as_deref(), Some("H2o"));
    assert_eq!(with_capital("(â1").as_deref(), Some("(Â1"));
    assert_eq!(with_capital("H2o"), None);
    assert_eq!(with_capital(">="), None);
}

/// With words kept as composed, a mark key goes in twice to leave the letter
/// plain: the key the field then shows counts, as the keys do.
#[test]
fn a_key_counts_as_typed_or_as_shown() {
    let _turn = TURN.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    set_settings(TypingSettings { restore_non_vietnamese: false, ..TypingSettings::default() });
    set_macros(true, true, ["#brief\tBrief", "#brief.x\tLonger", "a1\tOne"].map(String::from).to_vec());
    let found = |run: &str| symbol_match(run, symbol_text).map(|m| (m.lead, m.text, m.forms));
    let forms = |all: &[&str]| all.iter().map(|f| f.to_string()).collect::<Vec<_>>();
    assert_eq!(found("#brief"), Some((0, "Brief".into(), forms(&["#brìe", "#brief"]))));
    assert_eq!(found("#brieff"), Some((0, "Brief".into(), forms(&["#brief"]))));
    assert_eq!(found("(#brieff"), Some((1, "Brief".into(), forms(&["(#brief"]))));
    assert_eq!(found("#brie"), None);
    assert_eq!(found("#briefff"), None);
    // Shown with a mark, it is not the key `a1`.
    assert_eq!(found("as1"), None);
    let m = symbol_match("#brieff", symbol_text).unwrap();
    assert!(m.may_go_on('.') && !m.may_go_on(','));
    assert_eq!(wingosen_typing::HeldKey::from_keys("#brieff").text(Some(' ')).as_deref(), Some("Brief"));
    set_settings(TypingSettings::default());
}
