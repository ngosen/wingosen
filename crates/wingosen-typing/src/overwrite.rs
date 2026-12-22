//! Tells when another program rewrites the word being typed, as UniKey, EVKey
//! and OpenKey do from their keyboard hooks: right after a letter come
//! Backspaces, then text no key types. Chrome keeps that text from input
//! methods, so Backspaces pressed faster than a hand can also count.

/// The letter before may be this old: the program acts on the next key, which
/// it keeps for itself.
const LETTER_MS: u64 = 2000;
/// Its text follows its Backspaces at once.
const DELETE_MS: u64 = 500;
/// Two presses of Backspace this close are a program's: OpenKey's come 3 ms
/// apart, and a held key repeats every 30 ms at most, without a release.
const HAND_MS: u64 = 15;
/// The same by the clock of Windows' key messages, which moves in steps of up
/// to 16 ms. An app that hung handles keys at once that a hand pressed apart.
const HAND_PRESSED_MS: u64 = 40;
/// One rewrite is told of, not each character or word of a run.
const QUIET_MS: u64 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverwriteKey {
    Letter,
    Backspace,
    BackspaceUp,
    /// A character another program sent.
    Foreign,
    Other,
}

#[derive(Default, Debug)]
pub struct Overwrite {
    letter: Option<u64>,
    /// A Backspace since that letter.
    deleted: Option<u64>,
    /// When its key was pressed, by the message's clock.
    pressed: u32,
    /// That Backspace was released.
    released: bool,
    told: Option<u64>,
}

impl Overwrite {
    /// Takes a key handled at `now` ms and pressed at `pressed`, the time of its
    /// message; true when it shows a rewrite to tell of.
    pub fn key(&mut self, key: OverwriteKey, now: u64, pressed: u32) -> bool {
        let within = |at: Option<u64>, ms| at.is_some_and(|t| now.saturating_sub(t) <= ms);
        let rewrote = match key {
            OverwriteKey::Letter => {
                (self.letter, self.deleted) = (Some(now), None);
                false
            }
            // The same press may be seen twice: only a release tells two apart.
            OverwriteKey::Backspace if within(self.letter, LETTER_MS) => {
                let together = pressed.wrapping_sub(self.pressed) as u64 <= HAND_PRESSED_MS;
                let again = self.released && within(self.deleted, HAND_MS) && together;
                (self.deleted, self.pressed, self.released) = (Some(now), pressed, false);
                again
            }
            OverwriteKey::BackspaceUp => {
                self.released = true;
                false
            }
            // OpenKey sends an empty character before its Backspaces.
            OverwriteKey::Foreign if self.deleted.is_none() => false,
            OverwriteKey::Foreign => {
                let rewrote = within(self.deleted, DELETE_MS);
                (self.letter, self.deleted) = (None, None);
                rewrote
            }
            _ => {
                (self.letter, self.deleted) = (None, None);
                false
            }
        };
        let tell = rewrote && !within(self.told, QUIET_MS);
        if tell {
            self.told = Some(now);
        }
        tell
    }
}

#[cfg(test)]
mod tests {
    use super::OverwriteKey::*;
    use super::*;

    fn told(keys: &[(OverwriteKey, u64)]) -> usize {
        let mut o = Overwrite::default();
        keys.iter().filter(|&&(k, at)| o.key(k, at, at as u32)).count()
    }

    #[test]
    fn keys_an_app_was_late_to_handle_are_not_a_program_s() {
        let told = |keys: &[(OverwriteKey, u64, u32)]| {
            let mut o = Overwrite::default();
            keys.iter().filter(|&&(k, now, pressed)| o.key(k, now, pressed)).count()
        };
        // Pressed 90 ms apart, handled together once the app woke up.
        let late = [(Letter, 900, 0), (Backspace, 901, 100), (BackspaceUp, 901, 150), (Backspace, 902, 190)];
        assert_eq!(told(&late), 0);
        // A program's, with the clock's step between them, also as it wraps round.
        let hook = |t: u32| [(Letter, 0, t), (Backspace, 97, t), (BackspaceUp, 98, t), (Backspace, 100, t.wrapping_add(16))];
        assert_eq!((told(&hook(5000)), told(&hook(u32::MAX - 3))), (1, 1));
    }

    #[test]
    fn a_rewrite_from_a_hook_is_told() {
        // UniKey: Backspaces, then the new letters.
        assert_eq!(told(&[(Letter, 0), (Letter, 100), (Backspace, 250), (Foreign, 252), (Foreign, 253)]), 1);
        // OpenKey: an empty character first.
        assert_eq!(told(&[(Letter, 0), (Foreign, 150), (Backspace, 152), (Backspace, 153), (Foreign, 160)]), 1);
    }

    #[test]
    fn backspaces_too_fast_for_a_hand_are_told() {
        // Chrome, OpenKey: the text itself is never seen.
        assert_eq!(told(&[(Letter, 0), (Backspace, 97), (BackspaceUp, 98), (Backspace, 100), (BackspaceUp, 101)]), 1);
        // One press seen twice, a held key, and quick taps.
        assert_eq!(told(&[(Letter, 0), (Backspace, 97), (Backspace, 97), (BackspaceUp, 98)]), 0);
        assert_eq!(told(&[(Letter, 0), (Backspace, 97), (Backspace, 105), (Backspace, 113)]), 0);
        assert_eq!(told(&[(Letter, 0), (Backspace, 97), (BackspaceUp, 140), (Backspace, 180)]), 0);
    }

    #[test]
    fn typing_and_inserted_text_are_not() {
        assert_eq!(told(&[(Letter, 0), (Backspace, 200), (Letter, 400), (Backspace, 500)]), 0);
        // An emoji picker or a touch keyboard: text with nothing deleted.
        assert_eq!(told(&[(Letter, 0), (Foreign, 100), (Foreign, 101)]), 0);
        // Deleted by hand, text put in later.
        assert_eq!(told(&[(Letter, 0), (Backspace, 200), (Foreign, 900)]), 0);
        // Nothing typed before, or another key since.
        assert_eq!(told(&[(Backspace, 0), (Foreign, 1)]), 0);
        assert_eq!(told(&[(Letter, 0), (Other, 100), (Backspace, 200), (Foreign, 201)]), 0);
        assert_eq!(told(&[(Letter, 0), (Backspace, 3000), (Foreign, 3001)]), 0);
    }

    #[test]
    fn a_run_is_told_once_until_quiet_time_is_over() {
        let word = |at| [(Letter, at), (Backspace, at + 100), (Foreign, at + 101)];
        assert_eq!(told(&[word(0), word(1000), word(20_000)].concat()), 1);
        assert_eq!(told(&[word(0), word(40_000)].concat()), 2);
    }
}
