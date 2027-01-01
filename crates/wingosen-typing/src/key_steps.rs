//! A word rewritten with keys sent to the app: the caret steps over the unchanged end of the word,
//! the changed letters are erased and typed, and the caret steps back. The app tells its text
//! after each of those keys, maybe only once the next key is typed.

pub struct KeySteps {
    /// How many UTF-16 units the caret steps over, left and then right.
    pub skip: usize,
    /// How many UTF-16 units are erased.
    pub delete: usize,
    pub insert: String,
    /// The word as the app may tell it after each key.
    pub seen: Vec<String>,
}

pub fn key_steps(old: &str, new: &str) -> KeySteps {
    let (old, new): (Vec<char>, Vec<char>) = (old.chars().collect(), new.chars().collect());
    let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let tail = old[head..].iter().rev().zip(new[head..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (gone, end) = old[head..].split_at(old.len() - head - tail);
    let insert = &new[head..new.len() - tail];
    let units = |chars: &[char]| chars.iter().map(|c| c.len_utf16()).sum();

    let mut seen = Vec::new();
    // Read up to the caret, which is inside the word while it steps; or whole.
    let mut see = |caret: &[char], whole: bool| {
        // A word split in two reads from its last Space.
        let word = |c: &[char]| c.rsplit(|c| *c == ' ').next().unwrap_or_default().iter().collect::<String>();
        seen.push(word(caret));
        if whole && !end.is_empty() {
            seen.push(word(&[caret, end].concat()));
        }
    };
    (head + gone.len()..old.len()).rev().for_each(|n| see(&old[..n], false));
    (head..head + gone.len()).rev().for_each(|n| see(&old[..n], true));
    (head + 1..=head + insert.len()).for_each(|n| see(&new[..n], true));
    (head + insert.len() + 1..=new.len()).for_each(|n| see(&new[..n], false));
    KeySteps { skip: units(end), delete: units(gone), insert: insert.iter().collect(), seen }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_word_is_told_with_the_caret_inside_it() {
        let steps = key_steps("hàng", "hãng");
        assert_eq!((steps.skip, steps.delete, steps.insert.as_str()), (2, 1, "ã"));
        assert_eq!(steps.seen, ["hàn", "hà", "h", "hng", "hã", "hãng", "hãn", "hãng"]);
    }

    #[test]
    fn a_change_at_the_end_steps_over_nothing() {
        let steps = key_steps("viê", "việt ");
        assert_eq!((steps.skip, steps.delete, steps.insert.as_str()), (0, 1, "ệt "));
        assert_eq!(steps.seen, ["vi", "việ", "việt", ""]);
        let steps = key_steps("côngty", "công ty ");
        assert_eq!(steps.seen, ["côngt", "công", "", "t", "ty", ""]);
    }

    #[test]
    fn letters_of_two_units_are_counted_as_the_app_counts_them() {
        let steps = key_steps("a😀", "b😀");
        assert_eq!((steps.skip, steps.delete), (2, 1));
    }

    #[test]
    fn letters_only_erased_or_only_added() {
        let steps = key_steps("aab", "ab");
        assert_eq!((steps.skip, steps.delete, steps.insert.as_str()), (1, 1, ""));
        assert_eq!(steps.seen, ["aa", "a", "ab", "ab"]);
        assert_eq!(key_steps("a", "ab").seen, ["ab"]);
    }
}
