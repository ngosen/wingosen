//! `KeptLine` in VNI. In a file of its own: the method is set for the whole process.

use wingosen_typing::{KeptLine, TypingSettings, Word, set_settings};

#[test]
fn vni_digits_left_in_a_word_are_given_back() {
    set_settings(TypingSettings { input_method: "VNI".into(), ..TypingSettings::default() });
    let (mut w, mut line, mut screen) = (Word::new(), KeptLine::default(), String::new());
    w.set_gives_back(true);
    for ch in "d9uoc752".chars() {
        let word = screen.clone();
        line.follow(&mut w, &word);
        if w.would_change(ch) {
            screen = w.type_key(ch, &word).to_owned();
            line.wrote(&word, &screen);
        } else {
            line.typed(ch);
            screen.push(ch);
        }
    }
    assert_eq!(screen, "d9uoc752");
    w.backspace();
    assert!(w.can_take_back() && line.shown_in(&screen));
    assert_eq!(line.take_back(&mut w), Some((8, "được".to_owned())));
    assert_eq!(line.word(), "được");
}

#[test]
fn a_rewrite_of_a_word_with_digits_is_followed() {
    let (mut w, mut line) = (Word::new(), KeptLine::default());
    line.follow(&mut w, "d9uoc752");
    line.wrote("d9uoc752", "được ");
    assert!(line.shown_in("xin được "));
    line.follow(&mut w, "");
    assert!(!line.shown_in("xin "));
}
