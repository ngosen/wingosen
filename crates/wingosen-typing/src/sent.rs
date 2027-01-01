//! Keeps typed keys behind the ones this input method queued. A rewrite sent
//! with SendInput lands behind keys already waiting for the app: with "vieet"
//! typed fast, `t` would reach the app before the Backspace that makes room
//! for `ê`. While a rewrite is on its way, later keys are queued behind it.

/// Keys not seen by then are taken as arrived: an app may keep them from
/// input methods. Long, as an app may be busy redrawing; until then keys only
/// take the longer way.
const ARRIVE_MS: u64 = 1000;

#[derive(Default, Debug)]
pub struct SentKeys {
    /// Key presses sent and not seen yet.
    left: usize,
    at: u64,
}

impl SentKeys {
    /// `presses` more were queued at `now` ms.
    pub fn sent(&mut self, presses: usize, now: u64) {
        if !self.on_the_way(now) {
            self.left = 0;
        }
        self.left += presses;
        self.at = now;
    }

    /// One of them reached the app.
    pub fn arrived(&mut self) {
        self.left = self.left.saturating_sub(1);
    }

    /// Whether a key handled at `now` must be queued to stay in order.
    pub fn on_the_way(&self, now: u64) -> bool {
        self.left > 0 && now.saturating_sub(self.at) <= ARRIVE_MS
    }
}

/// Who a key comes from, for `KeysInOrder`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyFrom {
    Us,
    User,
    /// The user's, queued again by `KeyGoes::Behind`.
    SentAgain,
}

/// What to do with a key, see `KeysInOrder`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeyGoes {
    ToApp,
    /// Handled as any key typed.
    Here,
    /// Queued again, behind the keys on their way.
    Behind,
}

/// Keeps the user's keys behind a rewrite queued as keys, where they still have to be handled once
/// it is done: a word typed there is composed.
#[derive(Default)]
pub struct KeysInOrder {
    ours: SentKeys,
    again: SentKeys,
}

impl KeysInOrder {
    /// A rewrite of `presses` keys that will be seen again was queued.
    pub fn sent(&mut self, presses: usize, now: u64) {
        self.ours.sent(presses, now);
    }

    /// A key was queued again after `KeyGoes::Behind`.
    pub fn sent_again(&mut self, now: u64) {
        self.again.sent(1, now);
    }

    /// Where a key goes. `counts` is false when the same key was asked about before.
    pub fn key(&mut self, from: KeyFrom, counts: bool, now: u64) -> KeyGoes {
        let rewriting = self.ours.on_the_way(now);
        match from {
            KeyFrom::Us => {
                if counts {
                    self.ours.arrived();
                }
                KeyGoes::ToApp
            }
            KeyFrom::SentAgain => {
                if counts {
                    self.again.arrived();
                }
                // Queued before a second rewrite was: it goes behind that one too.
                if rewriting { KeyGoes::Behind } else { KeyGoes::Here }
            }
            KeyFrom::User if rewriting || self.again.on_the_way(now) => KeyGoes::Behind,
            KeyFrom::User => KeyGoes::Here,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_wait_until_every_sent_key_arrived() {
        let mut s = SentKeys::default();
        assert!(!s.on_the_way(0));
        s.sent(2, 10);
        s.arrived();
        assert!(s.on_the_way(12));
        s.arrived();
        assert!(!s.on_the_way(13));
    }

    #[test]
    fn a_second_rewrite_adds_to_the_first() {
        let mut s = SentKeys::default();
        s.sent(2, 10);
        s.arrived();
        s.sent(1, 12);
        s.arrived();
        assert!(s.on_the_way(13));
        s.arrived();
        assert!(!s.on_the_way(14));
    }

    #[test]
    fn keys_never_seen_stop_holding_others() {
        let mut s = SentKeys::default();
        s.sent(3, 10);
        assert!(s.on_the_way(10 + ARRIVE_MS));
        assert!(!s.on_the_way(11 + ARRIVE_MS));
        // Nor do they count towards a later rewrite.
        s.sent(1, 5000);
        s.arrived();
        assert!(!s.on_the_way(5001));
    }

    #[test]
    fn a_key_from_another_program_does_not_underflow() {
        let mut s = SentKeys::default();
        s.arrived();
        s.sent(1, 10);
        assert!(s.on_the_way(11));
    }

    /// Runs `keys`, all waiting at once, through a queue where `<` rewrites: two Backspaces that
    /// are seen and a letter that is not. Gives what is handled or reaches the app, in order.
    fn run(keys: &str) -> String {
        let mut order = KeysInOrder::default();
        let mut queue: std::collections::VecDeque<_> = keys.chars().map(|c| (c, KeyFrom::User)).collect();
        let mut out = String::new();
        while let Some((c, from)) = queue.pop_front() {
            if c == '+' {
                out.push(c);
                continue;
            }
            match order.key(from, true, 0) {
                KeyGoes::ToApp => out.push(c),
                KeyGoes::Behind => {
                    order.sent_again(0);
                    queue.push_back((c, KeyFrom::SentAgain));
                }
                KeyGoes::Here if c == '<' => {
                    order.sent(2, 0);
                    queue.extend([('-', KeyFrom::Us), ('-', KeyFrom::Us), ('+', KeyFrom::Us)]);
                }
                KeyGoes::Here => out.push(c),
            }
        }
        out
    }

    #[test]
    fn keys_typed_meanwhile_stay_behind_each_rewrite() {
        assert_eq!(run("a<xong"), "a--+xong");
        // The keys sent again for the first one wait for the second as well.
        assert_eq!(run("a<xo<ng"), "a--+xo--+ng");
        assert_eq!(run("<<x"), "--+--+x");
    }

    #[test]
    fn a_rewrite_never_seen_again_does_not_hold_keys_for_good() {
        let mut order = KeysInOrder::default();
        order.sent(2, 10);
        assert_eq!(order.key(KeyFrom::User, true, 20), KeyGoes::Behind);
        assert_eq!(order.key(KeyFrom::User, true, 10 + ARRIVE_MS + 1), KeyGoes::Here);
    }
}
