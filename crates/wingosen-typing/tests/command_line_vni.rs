//! Typo fixing on a shell's command line in VNI. In a file of its own: the method is set for the
//! whole process.

mod console_line;

use console_line::{store, typed};
use wingosen_typing::{TypingSettings, set_settings};

#[test]
fn letters_swapped_around_a_digit_are_put_right() {
    let s = store("vni");
    set_settings(TypingSettings { input_method: "VNI".into(), ..TypingSettings::default() });
    for (keys, text) in [
        ("quy1 khahc1 ", "quý khách "),
        ("vui lnog2 ", "vui lòng "),
        ("quy1 khahc1 <", "quý khahc1"),
        ("quy1 khahc1 < ", "quý khahc1 "),
        ("quy1 khahc1 <<", "quý khahc"),
        ("quy1 khahc1 <<1 ", "quý khách "),
        ("quy1 khahc1 xin", "quý khách xin"),
        // Names and numbers stay.
        ("vui box3 ", "vui box3 "),
        ("xin ob3 ", "xin ob3 "),
        ("xin lich52 ", "xin lich52 "),
        ("xin 5lich ", "xin 5lich "),
        ("xin foo.ko ", "xin foo.ko "),
        ("cat file12 ", "cat file12 "),
        ("cat file1a2b ", "cat file1a2b "),
        ("tie6ng1 vie6t5 ", "tiếng việt "),
    ] {
        assert_eq!(typed(Some(&s), keys), text, "{keys}");
    }
    assert_eq!(typed(None, "quy1 khahc1 "), "quý khahc1 ");
}
