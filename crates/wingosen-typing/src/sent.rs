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
}
