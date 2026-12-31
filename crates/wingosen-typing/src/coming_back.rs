//! Follows keys sent on with SendInput until all of them came back through
//! the input method. Counting them is not enough: an app may ask about one
//! key several times before it takes it.

#[derive(Default, Debug)]
pub struct ComingBack {
    keys: Vec<u16>,
    /// How many went down again.
    down: usize,
    /// The last of those also came up.
    up: bool,
    /// The app tells of keys coming up at all.
    tells_up: bool,
}

impl ComingBack {
    /// These were sent behind those still on their way.
    pub fn sent(&mut self, keys: impl IntoIterator<Item = u16>) {
        self.keys.extend(keys);
    }

    pub fn went_down(&mut self, vk: u16) {
        let last = self.down.checked_sub(1).map(|i| self.keys[i]);
        // The same key again is a new one only after it came up.
        let asked_again = last == Some(vk) && self.tells_up && !self.up;
        if self.keys.get(self.down) == Some(&vk) && !asked_again {
            self.down += 1;
            self.up = false;
        }
    }

    pub fn came_up(&mut self, vk: u16) {
        self.tells_up = true;
        if self.down.checked_sub(1).is_some_and(|i| self.keys[i] == vk) {
            self.up = true;
        }
    }

    /// Whether `vk` going down is the next of them, or the last one asked
    /// about again.
    pub fn expects(&self, vk: u16) -> bool {
        self.keys.get(self.down) == Some(&vk) || (!self.up && self.down.checked_sub(1).is_some_and(|i| self.keys[i] == vk))
    }

    pub fn any(&self) -> bool {
        !self.keys.is_empty()
    }

    pub fn all_in(&self) -> bool {
        self.down == self.keys.len()
    }

    /// Those not seen are taken as arrived.
    pub fn give_up(&mut self) {
        self.down = self.keys.len();
        self.up = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const O: u16 = 0x4F;
    const I: u16 = 0x49;

    #[test]
    fn a_key_asked_about_again_counts_once() {
        let mut keys = ComingBack::default();
        keys.sent([O, I]);
        keys.went_down(O);
        keys.went_down(O);
        keys.went_down(O);
        assert!(!keys.all_in());
        keys.went_down(I);
        assert!(keys.all_in());
    }

    #[test]
    fn a_doubled_key_counts_twice() {
        let mut keys = ComingBack::default();
        keys.came_up(0x56);
        keys.sent([O, O]);
        keys.went_down(O);
        keys.went_down(O);
        assert!(!keys.all_in());
        keys.came_up(O);
        keys.went_down(O);
        assert!(keys.all_in());
        // An app that never tells of keys coming up.
        let mut keys = ComingBack::default();
        keys.sent([O, O]);
        keys.went_down(O);
        keys.went_down(O);
        assert!(keys.all_in());
    }

    #[test]
    fn only_the_next_key_is_expected() {
        let mut keys = ComingBack::default();
        assert!(!keys.expects(O));
        keys.sent([O, I]);
        assert!(keys.expects(O) && !keys.expects(I));
        keys.went_down(O);
        assert!(keys.expects(O) && keys.expects(I), "asked about again, or the next");
        keys.came_up(O);
        assert!(!keys.expects(O) && keys.expects(I));
        keys.went_down(I);
        keys.came_up(I);
        assert!(!keys.expects(O) && !keys.expects(I));
    }

    #[test]
    fn later_keys_wait_for_the_earlier_ones() {
        let mut keys = ComingBack::default();
        assert!(keys.all_in() && !keys.any());
        keys.sent([O]);
        keys.sent([I]);
        keys.went_down(I);
        keys.went_down(O);
        assert!(!keys.all_in() && keys.any());
        keys.give_up();
        assert!(keys.all_in());
        keys.sent([I]);
        assert!(!keys.all_in());
        keys.went_down(I);
        assert!(keys.all_in());
    }
}
