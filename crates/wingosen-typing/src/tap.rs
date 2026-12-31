//! Recognizes a tap of Ctrl or Shift alone, for the lock key, and tells it
//! from Ctrl+Shift tapped together, which is Windows' switch between its
//! keyboards. Ctrl+Shift+T, Ctrl+C and Shift+A stay shortcuts and capitals.

/// A held chord let go after this long was not meant as a switch.
pub const MAX_TAP_MS: u64 = 1000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapKey {
    Ctrl,
    Shift,
    /// Any other key, or a mouse click.
    Other,
}

/// The key the LockWordKey setting names: ctrl (also when unset), shift or
/// off (`Some(None)`). None when the value is not one of them. Case is
/// ignored, as the settings window ignores it.
pub fn lock_word_key(value: Option<&str>) -> Option<Option<TapKey>> {
    let Some(value) = value else { return Some(Some(TapKey::Ctrl)) };
    match value.to_ascii_lowercase().as_str() {
        "ctrl" => Some(Some(TapKey::Ctrl)),
        "shift" => Some(Some(TapKey::Shift)),
        "off" => Some(None),
        _ => None,
    }
}

/// TrayIcon=letters shows a plain V instead of the colour logo.
pub fn tray_letters(value: Option<&str>) -> bool {
    value.is_some_and(|v| v.eq_ignore_ascii_case("letters"))
}

/// TrayIcon=hidden shows no icon beside the clock. Not with the keyboard
/// listed under English (`english`): Windows shows ENG for both there, and
/// only Ngó Sen's own V / E tells.
pub fn tray_hidden(value: Option<&str>, english: bool) -> bool {
    !english && value.is_some_and(|v| v.eq_ignore_ascii_case("hidden"))
}

/// Whether the V button stands beside Windows' ENG/VIE, so that the taskbar
/// shows one V and not two. `placed`: the background program once put its icon
/// on the Windows 11 taskbar; `shown`: it runs and Windows has the icon, on the
/// taskbar or behind the arrow; `english`: the keyboard is listed under English,
/// where Windows keeps the last picture in a place left empty: a V that never
/// turns to E. Never with an icon the user hid.
pub fn mode_button_wanted(windows_10: bool, english: bool, hidden: bool, placed: bool, shown: bool) -> bool {
    !hidden && (english || !(shown && (windows_10 || placed)))
}

/// Whether that button is drawn empty: it only keeps the last picture out, and
/// the icon already tells V from E.
pub fn mode_button_blank(windows_10: bool, english: bool, placed: bool, shown: bool) -> bool {
    english && shown && (windows_10 || placed)
}

/// Whether that button is the one V / E, with no icon of the background program.
/// `alone`: Ngó Sen is the only keyboard of an English language, so it is on
/// wherever that language is; `there`: an app in front has had the button since the taskbar started
/// (right after a sign-in none has, and Windows draws an X in the place); `indicator`: the taskbar has
/// the place for it.
pub fn button_only(alone: bool, there: bool, removed: bool, indicator: bool) -> bool {
    alone && there && !removed && indicator
}

/// A version in the 32 bits a window property carries between 64-bit and 32-bit
/// programs; None when it does not fit. Never 0.
pub fn pack_version(major: u16, minor: u16, patch: u16) -> Option<usize> {
    let packed = (major as usize) << 24 | (minor as usize) << 16 | patch as usize;
    (major < 0x80 && minor < 0x100 && packed != 0).then_some(packed)
}

pub fn unpack_version(packed: usize) -> String {
    format!("{}.{}.{}", packed >> 24 & 0x7F, packed >> 16 & 0xFF, packed & 0xFFFF)
}

/// What a release completed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tap {
    None,
    /// Ctrl and Shift together, as the first of them comes up: a switch, never a lock tap. That key
    /// tapped again with the other held is another one.
    CtrlShift,
    /// Ctrl or Shift alone.
    Single(TapKey),
}

#[derive(Default, Debug)]
pub struct ModifierTap {
    ctrl: bool,
    shift: bool,
    /// Both are down.
    both: bool,
    /// When they came to be.
    both_ms: u64,
    /// Both were down since the first one went down: neither is tapped alone.
    paired: bool,
    /// Another key or a click came while a modifier was down.
    spoiled: bool,
    /// The modifier that went down first.
    first: Option<TapKey>,
    started_ms: u64,
}

impl ModifierTap {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether Ctrl or Shift is held as far as this tracker knows.
    pub fn held(&self) -> bool {
        self.ctrl || self.shift
    }

    /// Forgets a chord in progress, e.g. when the keys go to another window
    /// and their releases will not be seen here.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// A key this tracker cannot see was pressed with the held modifier:
    /// a key the input method keeps for itself (the conversion hotkey), or
    /// one held with Alt, of which only Alt's release reaches the input
    /// method.
    pub fn spoil(&mut self) {
        if self.held() {
            self.spoiled = true;
        }
    }

    /// The mode was switched, maybe with Ctrl or Shift still held: by Ctrl+Shift, which may be
    /// tapped on, or by a key this tracker does not see (Ctrl+E), after which Ctrl is no lock tap.
    pub fn mode_changed(&mut self) {
        if !self.paired {
            self.spoil();
        }
    }

    pub fn down(&mut self, key: TapKey, now_ms: u64) {
        match key {
            TapKey::Ctrl | TapKey::Shift => {
                if !self.held() {
                    self.both = false;
                    self.paired = false;
                    self.spoiled = false;
                    self.first = Some(key);
                    self.started_ms = now_ms;
                }
                if key == TapKey::Ctrl {
                    self.ctrl = true;
                } else {
                    self.shift = true;
                }
                if self.ctrl && self.shift && !self.both {
                    self.both = true;
                    self.paired = true;
                    self.both_ms = now_ms;
                }
            }
            TapKey::Other => {
                if self.held() {
                    self.spoiled = true;
                }
            }
        }
    }

    /// What this release completes, if anything.
    pub fn up(&mut self, key: TapKey, now_ms: u64) -> Tap {
        match key {
            TapKey::Ctrl if self.ctrl => self.ctrl = false,
            TapKey::Shift if self.shift => self.shift = false,
            // A release whose press was not seen here (focus came in between).
            _ => return Tap::None,
        }
        let within = |since: u64| now_ms.saturating_sub(since) <= MAX_TAP_MS;
        if std::mem::take(&mut self.both) {
            return if !self.spoiled && within(self.both_ms) { Tap::CtrlShift } else { Tap::None };
        }
        match self.first {
            Some(first) if !self.paired && !self.spoiled && within(self.started_ms) => Tap::Single(first),
            _ => Tap::None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Tap::{CtrlShift, Single};
    use super::TapKey::{Ctrl, Other, Shift};
    use super::*;

    const NO: Tap = Tap::None;

    fn run(events: &[(&str, TapKey, u64)]) -> Vec<Tap> {
        let mut t = ModifierTap::new();
        events
            .iter()
            .filter_map(|&(dir, key, ms)| {
                if dir == "down" {
                    t.down(key, ms);
                    None
                } else {
                    Some(t.up(key, ms))
                }
            })
            .collect()
    }

    #[test]
    fn ctrl_then_shift_released_in_either_order() {
        assert_eq!(run(&[("down", Ctrl, 0), ("down", Shift, 20), ("up", Shift, 80), ("up", Ctrl, 90)]), [CtrlShift, NO]);
        assert_eq!(run(&[("down", Shift, 0), ("down", Ctrl, 20), ("up", Shift, 80), ("up", Ctrl, 90)]), [CtrlShift, NO]);
    }

    #[test]
    fn one_key_held_the_other_taps_again_and_again() {
        for (a, b) in [(Ctrl, Shift), (Shift, Ctrl)] {
            let events = [
                ("down", a, 0), ("down", b, 20), ("up", b, 60),
                ("down", b, 200), ("up", b, 260),
                ("down", b, 5000), ("up", b, 5060), ("up", a, 5100),
            ];
            assert_eq!(run(&events), [CtrlShift, CtrlShift, CtrlShift, NO], "{a:?} held");
        }
    }

    #[test]
    fn a_shortcut_after_a_switch_does_not_switch_again() {
        let events = [
            ("down", Ctrl, 0), ("down", Shift, 20), ("up", Shift, 60),
            ("down", Shift, 200), ("down", Other, 220), ("up", Shift, 260), ("up", Ctrl, 300),
        ];
        assert_eq!(run(&events), [CtrlShift, NO, NO]);
    }

    #[test]
    fn the_mode_changing_under_held_keys_keeps_only_a_ctrl_shift() {
        // Its own switch, told before or after the release is read here.
        for told_first in [true, false] {
            let mut t = ModifierTap::new();
            t.down(Ctrl, 0);
            t.down(Shift, 20);
            if told_first {
                t.mode_changed();
            }
            assert_eq!(t.up(Shift, 60), CtrlShift);
            t.mode_changed();
            t.down(Shift, 200);
            assert_eq!(t.up(Shift, 240), CtrlShift);
            assert_eq!(t.up(Ctrl, 280), NO);
        }
        // Ctrl+E, of which only Ctrl comes here.
        let mut t = ModifierTap::new();
        t.down(Ctrl, 0);
        t.mode_changed();
        assert_eq!(t.up(Ctrl, 60), NO);
        t.mode_changed();
        t.down(Ctrl, 200);
        assert_eq!(t.up(Ctrl, 240), Single(Ctrl));
    }

    #[test]
    fn a_third_key_makes_it_a_shortcut() {
        let events = [("down", Ctrl, 0), ("down", Shift, 10), ("down", Other, 30), ("up", Shift, 60), ("up", Ctrl, 70)];
        assert_eq!(run(&events), [NO, NO]);
    }

    #[test]
    fn one_modifier_alone_taps_on_its_own() {
        assert_eq!(run(&[("down", Shift, 0), ("up", Shift, 50)]), [Single(Shift)]);
        assert_eq!(run(&[("down", Ctrl, 0), ("up", Ctrl, 50)]), [Single(Ctrl)]);
    }

    #[test]
    fn a_shortcut_or_a_capital_is_not_a_single_tap() {
        assert_eq!(run(&[("down", Ctrl, 0), ("down", Other, 20), ("up", Ctrl, 60)]), [NO]);
        assert_eq!(run(&[("down", Shift, 0), ("down", Other, 20), ("up", Shift, 60)]), [NO]);
        assert_eq!(run(&[("down", Ctrl, 0), ("up", Ctrl, MAX_TAP_MS + 1)]), [NO]);
    }

    #[test]
    fn modifiers_pressed_one_after_the_other_do_not_tap() {
        assert_eq!(run(&[("down", Ctrl, 0), ("up", Ctrl, 40), ("down", Shift, 60), ("up", Shift, 90)]), [Single(Ctrl), Single(Shift)]);
    }

    #[test]
    fn held_too_long_does_not_tap() {
        let late = 10 + MAX_TAP_MS + 1;
        let events = [("down", Ctrl, 0), ("down", Shift, 10), ("up", Shift, late), ("up", Ctrl, late)];
        assert_eq!(run(&events), [NO, NO]);
    }

    #[test]
    fn key_repeat_while_held_still_taps() {
        let events = [
            ("down", Ctrl, 0),
            ("down", Ctrl, 30),
            ("down", Shift, 40),
            ("down", Shift, 70),
            ("up", Ctrl, 100),
            ("up", Shift, 110),
        ];
        assert_eq!(run(&events), [CtrlShift, NO]);
    }

    #[test]
    fn a_shortcut_does_not_spoil_the_next_tap() {
        let events = [
            ("down", Ctrl, 0),
            ("down", Shift, 10),
            ("down", Other, 20),
            ("up", Shift, 40),
            ("up", Ctrl, 50),
            ("down", Ctrl, 200),
            ("down", Shift, 210),
            ("up", Ctrl, 260),
            ("up", Shift, 270),
        ];
        assert_eq!(run(&events), [NO, NO, CtrlShift, NO]);
    }

    #[test]
    fn letters_typed_before_the_chord_do_not_spoil_it() {
        let events =
            [("down", Other, 0), ("down", Ctrl, 100), ("down", Shift, 110), ("up", Ctrl, 150), ("up", Shift, 160)];
        assert_eq!(run(&events), [CtrlShift, NO]);
    }

    #[test]
    fn reset_forgets_a_held_modifier() {
        let mut t = ModifierTap::new();
        t.down(Ctrl, 0);
        t.reset();
        // The Ctrl release went elsewhere: Shift now taps alone, not with it.
        t.down(Shift, 100);
        assert_eq!(t.up(Shift, 150), Single(Shift));
        // A release whose press went elsewhere taps nothing.
        assert_eq!(t.up(Ctrl, 200), NO);
    }

    #[test]
    fn a_key_kept_from_the_sink_spoils_the_tap() {
        // A preserved hotkey, or Ctrl+Alt+Z: Ctrl goes up alone as far as
        // the sink knows.
        let mut t = ModifierTap::new();
        t.down(Ctrl, 0);
        t.spoil();
        assert_eq!(t.up(Ctrl, 80), NO);
        // The next tap is clean again.
        t.down(Ctrl, 200);
        assert_eq!(t.up(Ctrl, 260), Single(Ctrl));
    }

    #[test]
    fn spoil_with_nothing_held_changes_nothing() {
        let mut t = ModifierTap::new();
        t.spoil();
        t.down(Ctrl, 100);
        assert_eq!(t.up(Ctrl, 150), Single(Ctrl));
    }
}
