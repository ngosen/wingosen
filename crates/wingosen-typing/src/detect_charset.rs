//! Which charset a Vietnamese text was written in: the one it reads as Vietnamese syllables in.

use crate::convert::{convert_plain, join_shapes, never_written};
use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};

/// The charsets old documents and drawings are mostly in.
const COMMON: [&str; 3] = ["Unicode", "TCVN3 (ABC)", "VNI Windows"];

/// Letters are enough to tell long before this.
const MOST_CHARS: usize = 1 << 16;

/// The charset `text` is surely in, "Unicode tổ hợp" when it writes marks apart from their letters, among the common ones and `chosen`; `None` when it could be in two,
/// or is no Vietnamese text.
pub fn detect_charset(text: &str, chosen: &str) -> Option<String> {
    let mut names = COMMON.to_vec();
    if !names.contains(&chosen) {
        names.push(chosen);
    }
    let mut words: HashMap<&str, usize> = HashMap::new();
    let end = text.char_indices().nth(MOST_CHARS).map_or(text.len(), |(i, _)| i);
    // One sign alone is no word, though "×" and "÷" are letters in TCVN3.
    let telling = |w: &&str| !w.is_ascii() && w.chars().nth(1).is_some();
    for word in text[..end].split(|c: char| !in_word(c)).filter(telling) {
        *words.entry(word).or_default() += 1;
    }
    // A word counts for its letters beyond ASCII: one alone reads well in many charsets.
    let weights: HashMap<&str, usize> =
        words.iter().map(|(w, n)| (*w, n * w.chars().filter(|c| !c.is_ascii()).count())).collect();
    let all: usize = weights.values().sum();
    let mut read: Vec<(usize, &str, HashSet<&str>)> = names
        .iter()
        .map(|name| {
            let never = never_written(name);
            let well: HashSet<&str> =
                weights.keys().copied().filter(|w| !w.contains(&never[..]) && reads_well(w, name)).collect();
            (well.iter().map(|w| weights[w]).sum(), *name, well)
        })
        .collect();
    read.sort_by_key(|(n, ..)| Reverse(*n));
    let ((best, name, well), (second, _, also)) = (&read[0], &read[1]);
    // The same one again and again, as Swedish "på", is no more evidence than once. Unicode has letters no
    // old charset has.
    let telling = letters(well.difference(also));
    // Words that read well only in the other charset: a text pasted together from two.
    let mixed = letters(also.difference(well)).len() >= 2;
    let enough = match (*name, chosen) {
        ("Unicode", _) => 1,
        // Swedish "än så": text the user takes for Unicode needs more to be taken for anything else.
        (_, "Unicode") => 3,
        _ => 2,
    };
    // Names and foreign words read badly in every charset.
    let sure = best * 4 >= all * 3 && *best >= second + 2 && second * 5 <= best * 3 && telling.len() >= enough && !mixed;
    let apart = *name == "Unicode" && text.contains(is_mark);
    sure.then(|| if apart { "Unicode tổ hợp" } else { *name }.to_owned())
}

/// The different letters beyond ASCII in `words`.
fn letters<'a>(words: impl Iterator<Item = &'a &'a str>) -> HashSet<char> {
    words.flat_map(|w| w.chars()).filter(|c| !c.is_ascii()).collect()
}

/// The old charsets put letters on signs such as "µ", "¸" and the soft hyphen.
fn in_word(c: char) -> bool {
    c.is_ascii_alphabetic() || ('\u{A1}'..='\u{FF}').contains(&c) || c.is_alphabetic() || is_mark(c)
}

fn is_mark(c: char) -> bool {
    ('\u{300}'..='\u{36F}').contains(&c)
}

fn reads_well(word: &str, charset: &str) -> bool {
    let read = if charset == "Unicode" {
        // Letters followed by marks are Unicode too.
        convert_plain(&join_shapes(word), "Unicode tổ hợp", "Unicode")
    } else {
        convert_plain(word, charset, "Unicode")
    };
    read.is_some_and(|w| is_syllable(&w.to_lowercase()))
}

const TONED: [(&str, char); 12] = [
    ("àáảãạ", 'a'),
    ("ằắẳẵặ", 'ă'),
    ("ầấẩẫậ", 'â'),
    ("èéẻẽẹ", 'e'),
    ("ềếểễệ", 'ê'),
    ("ìíỉĩị", 'i'),
    ("òóỏõọ", 'o'),
    ("ồốổỗộ", 'ô'),
    ("ờớởỡợ", 'ơ'),
    ("ùúủũụ", 'u'),
    ("ừứửữự", 'ư'),
    ("ỳýỷỹỵ", 'y'),
];

const ONSETS: [&str; 28] = [
    "", "b", "c", "ch", "d", "đ", "g", "gh", "gi", "h", "k", "kh", "l", "m", "n", "ng", "ngh", "nh", "p", "ph", "qu",
    "r", "s", "t", "th", "tr", "v", "x",
];

const RHYMES: &str = " a ac ach ai am an ang anh ao ap at au ay ăc ăm ăn ăng ăp ăt âc âm ân âng âp ât âu ây \
    e ec em en eng eo ep et ê êch êm ên ênh êp êt êu i ia ich iêc iêm iên iêng iêp iêt iêu im in inh ip it iu \
    o oa oac oach oai oam oan oang oanh oao oap oat oay oăc oăm oăn oăng oăt oc oe oen oeo oet oi om on ong ooc oong op ot \
    ô ôc ôi ôm ôn ông ôp ôt ơ ơi ơm ơn ơp ơt u ua uân uâng uât uây uc uê uêch uênh ui um un ung uơ uôc uôi uôm uôn uông uôt \
    up ut uy uya uych uyên uyêt uynh uyp uyt uyu ư ưa ưc ưi ưm ưng ươc ươi ươm ươn ương ươp ươt ươu ưt ưu y yêm yên yêng yêt yêu ";

const RHYMES_AFTER_QU: &str = " ych ynh yt yn yp ";

/// Whether `word`, in lower case, is one correctly spelled syllable with its tone on the right letter.
/// Stricter than the core's check, which lets "cuả" and "c¾c" pass: those tell a wrong charset.
fn is_syllable(word: &str) -> bool {
    let mut plain = String::with_capacity(word.len());
    // Where the tone is, in letters, and whether it is one a syllable ending in c, ch, p, t can have.
    let mut tone = None;
    for (i, c) in word.chars().enumerate() {
        match TONED.iter().find_map(|(toned, base)| toned.chars().position(|t| t == c).map(|n| (*base, n))) {
            Some(_) if tone.is_some() => return false,
            Some((base, n)) => {
                tone = Some((i, n == 1 || n == 4));
                plain.push(base);
            }
            None => plain.push(c),
        }
    }
    ONSETS.iter().any(|onset| {
        plain.strip_prefix(onset).is_some_and(|rhyme| {
            let listed = |all: &str| !rhyme.is_empty() && !rhyme.contains(' ') && all.contains(&format!(" {rhyme} "));
            if !(listed(RHYMES) || *onset == "qu" && listed(RHYMES_AFTER_QU)) || !go_together(onset, rhyme) {
                return false;
            }
            let stopped = rhyme.ends_with(['c', 'p', 't']) || rhyme.ends_with("ch");
            match tone {
                None => !stopped,
                Some((at, sharp)) => {
                    (sharp || !stopped)
                        && at.checked_sub(onset.chars().count()).is_some_and(|at| tone_places(rhyme).contains(&at))
                }
            }
        })
    })
}

fn go_together(onset: &str, rhyme: &str) -> bool {
    let front = rhyme.starts_with(['e', 'ê', 'i', 'y']);
    match onset {
        "c" | "ng" => !front,
        // "gì", "gìn", "giếng".
        "g" => !rhyme.starts_with(['e', 'ê', 'y']),
        "k" | "gh" | "ngh" => front,
        "qu" => !rhyme.starts_with(['o', 'u', 'ư']),
        _ => true,
    }
}

/// The letters of `rhyme` its tone may be written on: two for "hòa" and "hoà".
fn tone_places(rhyme: &str) -> Vec<usize> {
    let letters: Vec<char> = rhyme.chars().collect();
    if let Some(at) = letters.iter().rposition(|c| "ăâêôơư".contains(*c)) {
        return vec![at];
    }
    let vowels = letters.iter().take_while(|c| "aeiouy".contains(**c)).count();
    match (vowels, letters.len() - vowels) {
        (1, _) => vec![0],
        (2, 0) if matches!(rhyme, "oa" | "oe" | "uy") => vec![0, 1],
        (2, 0) => vec![0],
        _ => vec![1],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LINES: [&str; 4] = [
        "Cộng hoà xã hội chủ nghĩa Việt Nam",
        "Mặt bằng tầng 1, tỷ lệ 1:100",
        "Bản vẽ kết cấu móng và cột",
        "đường ống nước thải",
    ];

    #[test]
    fn tells_the_common_charsets_apart() {
        for line in LINES {
            for name in COMMON {
                let text = convert_plain(line, "Unicode", name).unwrap();
                assert_eq!(detect_charset(&text, "TCVN3 (ABC)").as_deref(), Some(name), "{line}");
            }
        }
    }

    #[test]
    fn tells_letters_followed_by_marks() {
        let text = convert_plain(LINES[0], "Unicode", "Unicode tổ hợp").unwrap();
        assert_eq!(detect_charset(&text, "TCVN3 (ABC)").as_deref(), Some("Unicode tổ hợp"));
    }

    #[test]
    fn finds_the_chosen_charset_too() {
        let text = convert_plain(LINES[0], "Unicode", "VISCII").unwrap();
        assert_eq!(detect_charset(&text, "VISCII").as_deref(), Some("VISCII"));
    }

    #[test]
    fn is_not_sure_of_little_or_foreign_text() {
        for text in ["", "plan A-101", "có", "chó ý", "déjà vu", "Größe", "naïve café", "25 °C ± 2", "© 2026", "så er det på på på", "4 · 2 × 6 ÷ 3 = 16"] {
            assert_eq!(detect_charset(text, "TCVN3 (ABC)"), None, "{text}");
        }
    }

    #[test]
    fn is_not_sure_of_a_text_in_two_charsets() {
        assert_eq!(detect_charset("Độc lập tự do hạnh phúc — TiÕng ViÖt", "TCVN3 (ABC)"), None);
    }

    #[test]
    fn text_chosen_as_unicode_needs_more() {
        assert_eq!(detect_charset("Viktigare än så", "Unicode"), None);
        let text = convert_plain(LINES[1], "Unicode", "TCVN3 (ABC)").unwrap();
        assert_eq!(detect_charset(&text, "Unicode").as_deref(), Some("TCVN3 (ABC)"));
    }

    #[test]
    fn knows_syllables() {
        for word in "gì giếng quý quyết quốc khuỷu ngoằn nghiêng hoà hòa thuỷ của mùa người yêu huỵch boong tuýp".split(' ') {
            assert!(is_syllable(word), "{word}");
        }
        for word in "maù toaí cên ngi kặn hoc bàt qúy đ thêể".split(' ') {
            assert!(!is_syllable(word), "{word}");
        }
    }
}
