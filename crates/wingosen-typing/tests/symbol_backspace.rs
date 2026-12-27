//! Backspace in a macro key where typing in place and in a composition differ.
//! In its own file: the input method is a setting of the whole process.

use wingosen_typing::{RunKey, SymbolRun, TypingSettings, set_settings};

fn left_after_backspace(keys: &str, composes: bool) -> Option<String> {
    let mut run = SymbolRun::default();
    run.set_composes(composes);
    for c in keys.chars() {
        run.key(RunKey::Typed(c), true);
    }
    run.key(RunKey::Back, true);
    run.key(RunKey::Space, true)
}

#[test]
fn backspace_goes_by_how_the_run_is_typed() {
    set_settings(TypingSettings { input_method: "VIQR".into(), ..TypingSettings::default() });
    // In place the full stop and the digit stay, and only the `x` goes.
    assert_eq!(left_after_backspace("i.e0x", false).as_deref(), Some("i.e0"));
    // A composition shows `iex`: the keys of `ie`, whatever they are, are not `i.e0x`.
    assert_ne!(left_after_backspace("i.e0x", true).as_deref(), Some("i.e0x"));
}
