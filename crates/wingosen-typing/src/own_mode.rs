//! The UniKey style's own Vietnamese and English: Windows keeps one keyboard, and Ngó Sen passes
//! every key while the mode is English.

use crate::MAX_TAP_MS;

/// The SwitchTapTaken setting while ngosen-tray holds Ctrl+Shift, turned off in Windows.
pub const CTRL_SHIFT_TAKEN: &str = "ctrl-shift";
const ALT_SHIFT_TAKEN: &str = "alt-shift";

/// Windows' value for no key.
pub const NO_KEY: &str = "3";

/// A key of Windows that ngosen-tray takes over.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitchKey {
    CtrlShift,
    AltShift,
}

impl SwitchKey {
    /// As SwitchTapTaken keeps it.
    pub fn saved(self) -> &'static str {
        match self {
            SwitchKey::CtrlShift => CTRL_SHIFT_TAKEN,
            SwitchKey::AltShift => ALT_SHIFT_TAKEN,
        }
    }

    /// As Windows keeps it under Keyboard Layout\Toggle.
    pub fn windows(self) -> &'static str {
        match self {
            SwitchKey::AltShift => "1",
            SwitchKey::CtrlShift => "2",
        }
    }
}

/// The key the user chose, from Windows' value and SwitchTapTaken. While Windows has a key, that one
/// was chosen since, and what was taken before no longer counts.
pub fn users_key(windows: &str, taken: Option<&str>) -> Option<SwitchKey> {
    let all = [SwitchKey::CtrlShift, SwitchKey::AltShift];
    if windows == NO_KEY {
        all.into_iter().find(|k| taken == Some(k.saved()))
    } else {
        all.into_iter().find(|k| k.windows() == windows)
    }
}

/// Whether Ctrl+Shift is the input method's while the program is gone: a key is still taken from
/// Windows, and Windows has not been given Ctrl+Shift since, between languages or keyboards. For a taken
/// Alt+Shift too, as Alt is not seen in the app.
pub fn stands_in(language: Option<&str>, layout: Option<&str>, taken: Option<&str>) -> bool {
    language != Some(SwitchKey::CtrlShift.windows()) && layout == Some(NO_KEY) && users_key(NO_KEY, taken).is_some()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Held {
    Ctrl,
    Alt,
    Shift,
    Win,
}

/// Recognizes a tap of a `SwitchKey` from every key pressed in the session. Ctrl+Shift is one as
/// soon as either key comes up, so that key tapped again with the other held switches again.
/// Alt+Shift waits for both: Alt let go opens menus.
#[derive(Debug)]
pub struct SwitchTap {
    key: SwitchKey,
    held: [bool; 4],
    /// Both keys were down at once, since the last tap.
    both: bool,
    /// When they were.
    both_ms: u64,
    spoiled: bool,
    started_ms: u64,
    /// The last press of one of these keys, repeats included.
    pressed_ms: u64,
}

impl SwitchTap {
    pub fn new(key: SwitchKey) -> Self {
        Self { key, held: [false; 4], both: false, both_ms: 0, spoiled: false, started_ms: 0, pressed_ms: 0 }
    }

    /// A gesture that may still become a tap: any click ends it.
    pub fn open(&self) -> bool {
        self.held != [false; 4] && !self.spoiled
    }

    /// The two keys are held and nothing else was pressed yet.
    pub fn armed(&self) -> bool {
        self.both && !self.spoiled
    }

    /// Lets go of keys that Windows says are up: a release over an administrator's window is not
    /// seen here. Only of a gesture too old for a tap: this program may be behind the keyboard, and
    /// then a quick tap is up already while its presses are read.
    pub fn check(&mut self, now_ms: u64, down: impl Fn(Held) -> bool) {
        if now_ms.saturating_sub(self.started_ms) <= MAX_TAP_MS {
            return;
        }
        for key in [Held::Ctrl, Held::Alt, Held::Shift, Held::Win] {
            self.held[key as usize] &= down(key);
        }
    }

    pub fn down(&mut self, key: Held, now_ms: u64) {
        // A held key repeats sooner than this: its release was not seen, and this is a new press.
        if self.held[key as usize] && now_ms.saturating_sub(self.pressed_ms) > MAX_TAP_MS {
            self.held = [false; 4];
        }
        self.pressed_ms = now_ms;
        if self.held == [false; 4] {
            self.both = false;
            self.spoiled = false;
            self.started_ms = now_ms;
        }
        self.held[key as usize] = true;
        let first = if self.key == SwitchKey::CtrlShift { Held::Ctrl } else { Held::Alt };
        if key != first && key != Held::Shift {
            self.spoiled = true;
        }
        if !self.both && self.held[first as usize] && self.held[Held::Shift as usize] {
            self.both = true;
            self.both_ms = now_ms;
        }
    }

    /// Another key, or a mouse click.
    pub fn other(&mut self) {
        self.spoiled = true;
    }

    /// Whether this release completes a tap.
    pub fn up(&mut self, key: Held, now_ms: u64) -> bool {
        if !std::mem::take(&mut self.held[key as usize]) {
            return false;
        }
        let since = if self.key == SwitchKey::CtrlShift {
            self.both_ms
        } else if self.held == [false; 4] {
            self.started_ms
        } else {
            return false;
        };
        std::mem::take(&mut self.both) && !self.spoiled && now_ms.saturating_sub(since) <= MAX_TAP_MS
    }
}

/// How long a window must have been in front for its report to tell of a switch made in it: one that
/// just came forward catches up with the session's keyboard and reports too.
const IN_FRONT_MS: u64 = 500;

/// Whether an app's report that Ngó Sen is on means the user came back to it with Win+Space, which
/// asks for Vietnamese: from another keyboard, in the window in front. `was_on` is the app's last
/// report; when it has made none, the session's keyboard, or true where each window has its own.
pub fn back_from_other_keyboard(was_on: bool, on: bool, in_front_ms: u64, own_switch: bool) -> bool {
    on && !was_on && in_front_ms >= IN_FRONT_MS && !own_switch
}

/// What the input method knows when Ctrl+Shift was tapped in an app.
#[derive(Clone, Copy, Debug, Default)]
pub struct Tapped {
    /// ngosen-tray's window was found.
    pub tray: bool,
    /// The program asks for taps in apps with higher rights: Windows hides their keys from it. It
    /// does not ask when it has those rights itself, or each tap would switch twice.
    pub tray_asks: bool,
    /// This app runs as administrator.
    pub elevated: bool,
    /// This app runs in a container that sees no window of others: the program may well be there.
    pub blind: bool,
    /// `stands_in`.
    pub taken: bool,
    /// No plain keyboard is on in the same language, and Ctrl+Shift does not switch languages: Windows does
    /// nothing with it.
    pub alone: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapGoes {
    /// The program sees the tap itself, or Windows switches.
    Nowhere,
    ToTray,
    /// The program is gone and Windows does not switch: the mode is switched from here.
    ToMode,
}

pub fn tap_goes(t: Tapped) -> TapGoes {
    if t.tray {
        return if t.tray_asks && t.elevated { TapGoes::ToTray } else { TapGoes::Nowhere };
    }
    if (t.taken || t.alone) && !t.blind { TapGoes::ToMode } else { TapGoes::Nowhere }
}

#[cfg(test)]
mod tests {
    use super::Held::{Alt, Ctrl, Shift, Win};
    use super::*;

    fn tap(key: SwitchKey, steps: &[(&str, Held, u64)]) -> bool {
        let mut t = SwitchTap::new(key);
        let mut done = false;
        for &(what, key, ms) in steps {
            match what {
                "down" => t.down(key, ms),
                "up" => done |= t.up(key, ms),
                _ => t.other(),
            }
        }
        done
    }

    #[test]
    fn either_key_may_go_first() {
        for (a, b) in [(Ctrl, Shift), (Shift, Ctrl)] {
            assert!(tap(SwitchKey::CtrlShift, &[("down", a, 0), ("down", b, 20), ("up", a, 60), ("up", b, 80)]));
        }
        assert!(tap(SwitchKey::AltShift, &[("down", Alt, 0), ("down", Shift, 20), ("up", Shift, 60), ("up", Alt, 80)]));
    }

    #[test]
    fn a_shortcut_a_click_or_a_long_hold_is_no_tap() {
        let down = [("down", Ctrl, 0), ("down", Shift, 20)];
        assert!(!tap(SwitchKey::CtrlShift, &[&down[..], &[("other", Ctrl, 30), ("up", Shift, 60), ("up", Ctrl, 80)]].concat()));
        assert!(!tap(SwitchKey::CtrlShift, &[&down[..], &[("down", Alt, 30), ("up", Alt, 40), ("up", Shift, 60), ("up", Ctrl, 80)]].concat()));
        assert!(!tap(SwitchKey::CtrlShift, &[&down[..], &[("up", Shift, MAX_TAP_MS + 21), ("up", Ctrl, MAX_TAP_MS + 30)]].concat()));
        let alt = [("down", Alt, 0), ("down", Shift, 20), ("up", Shift, 60), ("up", Alt, MAX_TAP_MS + 1)];
        assert!(!tap(SwitchKey::AltShift, &alt));
        assert!(!tap(SwitchKey::AltShift, &[&down[..], &[("up", Shift, 60), ("up", Ctrl, 80)]].concat()));
        assert!(!tap(SwitchKey::CtrlShift, &[("down", Ctrl, 0), ("up", Ctrl, 60), ("down", Shift, 70), ("up", Shift, 90)]));
    }

    /// The steps, by number, whose release completed a tap.
    fn taps(key: SwitchKey, steps: &[(&str, Held, u64)]) -> Vec<usize> {
        let mut t = SwitchTap::new(key);
        let mut done = vec![];
        for (i, &(what, key, ms)) in steps.iter().enumerate() {
            match what {
                "down" => t.down(key, ms),
                "up" if t.up(key, ms) => done.push(i),
                "up" => {}
                _ => t.other(),
            }
        }
        done
    }

    #[test]
    fn one_key_held_the_other_taps_again_and_again() {
        for (a, b) in [(Ctrl, Shift), (Shift, Ctrl)] {
            let steps = [
                ("down", a, 0), ("down", b, 20), ("up", b, 60),
                ("down", b, 200), ("up", b, 260),
                ("down", b, 5000), ("down", b, 5030), ("up", b, 5060),
                ("up", a, 5100),
            ];
            assert_eq!(taps(SwitchKey::CtrlShift, &steps), [2, 4, 7], "{a:?} held");
        }
    }

    #[test]
    fn the_first_key_up_switches_and_the_second_does_not() {
        for up in [[Ctrl, Shift], [Shift, Ctrl]] {
            let steps = [("down", Ctrl, 0), ("down", Shift, 20), ("up", up[0], 60), ("up", up[1], 80)];
            assert_eq!(taps(SwitchKey::CtrlShift, &steps), [2]);
        }
        // Alt let go last, as before.
        let steps = [("down", Alt, 0), ("down", Shift, 20), ("up", Shift, 60), ("down", Shift, 90), ("up", Shift, 120), ("up", Alt, 150)];
        assert_eq!(taps(SwitchKey::AltShift, &steps), [5]);
    }

    #[test]
    fn a_shortcut_after_a_tap_does_not_switch_again() {
        let steps = [
            ("down", Ctrl, 0), ("down", Shift, 20), ("up", Shift, 60),
            ("down", Shift, 200), ("other", Ctrl, 220), ("up", Shift, 260),
            ("down", Shift, 400), ("up", Shift, 440), ("up", Ctrl, 480),
        ];
        assert_eq!(taps(SwitchKey::CtrlShift, &steps), [2]);
    }

    #[test]
    fn a_release_that_was_not_seen_does_not_stick() {
        let mut t = SwitchTap::new(SwitchKey::CtrlShift);
        t.down(Alt, 0);
        t.check(5000, |_| false);
        t.down(Ctrl, 5000);
        t.check(5020, |_| false);
        t.down(Shift, 5020);
        assert!(t.up(Shift, 5060));
        assert!(!t.up(Ctrl, 5080));
    }

    #[test]
    fn the_same_key_pressed_again_after_a_missed_release_starts_anew() {
        let steps = [("down", Ctrl, 0), ("down", Ctrl, 5000), ("down", Shift, 5020), ("up", Shift, 5060), ("up", Ctrl, 5080)];
        assert!(tap(SwitchKey::CtrlShift, &steps));
        // Ctrl held and repeating all along: only the time with both down counts.
        let mut held: Vec<_> = (0..60).map(|i| ("down", Ctrl, i * 33)).collect();
        held.extend([("down", Shift, 2000), ("up", Shift, 2040), ("up", Ctrl, 2060)]);
        assert!(tap(SwitchKey::CtrlShift, &held));
    }

    #[test]
    fn with_the_windows_key_held_it_is_another_shortcut() {
        let steps = [("down", Win, 0), ("down", Ctrl, 10), ("down", Shift, 20), ("up", Shift, 60), ("up", Ctrl, 80), ("up", Win, 90)];
        assert!(!tap(SwitchKey::CtrlShift, &steps));
    }

    #[test]
    fn the_users_key_is_windows_own_unless_it_was_taken() {
        assert_eq!(users_key("2", None), Some(SwitchKey::CtrlShift));
        assert_eq!(users_key("3", Some("alt-shift")), Some(SwitchKey::AltShift));
        assert_eq!(users_key("3", None), None);
        assert_eq!(users_key("1", Some("ctrl-shift")), Some(SwitchKey::AltShift));
        assert_eq!(users_key("4", Some("ctrl-shift")), None);
    }

    #[test]
    fn win_space_back_to_ngosen_asks_for_vietnamese() {
        assert!(back_from_other_keyboard(false, true, 2000, false));
        // An app just opened on Ngó Sen, one just brought forward, and this program's own switch.
        assert!(!back_from_other_keyboard(true, true, 2000, false));
        assert!(!back_from_other_keyboard(false, true, 100, false));
        assert!(!back_from_other_keyboard(false, true, 2000, true));
    }

    #[test]
    fn an_app_the_program_can_hear_says_nothing() {
        let t = Tapped { tray: true, tray_asks: true, taken: true, ..Default::default() };
        assert_eq!(tap_goes(t), TapGoes::Nowhere);
    }

    #[test]
    fn an_administrator_app_tells_only_a_program_that_asks() {
        let t = Tapped { tray: true, tray_asks: true, elevated: true, taken: true, ..Default::default() };
        assert_eq!(tap_goes(t), TapGoes::ToTray);
        assert_eq!(tap_goes(Tapped { tray_asks: false, ..t }), TapGoes::Nowhere);
    }

    #[test]
    fn a_program_that_crashed_leaves_the_switch_to_the_app() {
        let t = Tapped { taken: true, ..Default::default() };
        assert_eq!(tap_goes(t), TapGoes::ToMode);
        assert_eq!(tap_goes(Tapped { elevated: true, ..t }), TapGoes::ToMode);
    }

    #[test]
    fn without_the_program_windows_keeps_its_key() {
        assert_eq!(tap_goes(Tapped::default()), TapGoes::Nowhere);
        assert_eq!(tap_goes(Tapped { elevated: true, ..Default::default() }), TapGoes::Nowhere);
    }

    #[test]
    fn alone_the_app_switches_without_the_program() {
        let t = Tapped { alone: true, ..Default::default() };
        assert_eq!(tap_goes(t), TapGoes::ToMode);
        assert_eq!(tap_goes(Tapped { tray: true, ..t }), TapGoes::Nowhere);
        assert_eq!(tap_goes(Tapped { blind: true, ..t }), TapGoes::Nowhere);
    }

    #[test]
    fn ctrl_shift_stands_in_only_while_windows_does_nothing_with_it() {
        for taken in ["ctrl-shift", "alt-shift"] {
            assert!(stands_in(Some("1"), Some("3"), Some(taken)));
            assert!(stands_in(None, Some("3"), Some(taken)));
            assert!(!stands_in(Some("2"), Some("3"), Some(taken)));
            assert!(!stands_in(Some("1"), Some("2"), Some(taken)));
            assert!(!stands_in(Some("1"), None, Some(taken)));
        }
        assert!(!stands_in(Some("1"), Some("3"), None));
        assert!(!stands_in(Some("1"), Some("3"), Some("")));
    }

    #[test]
    fn a_container_never_takes_an_unseen_program_for_a_missing_one() {
        assert_eq!(tap_goes(Tapped { taken: true, blind: true, ..Default::default() }), TapGoes::Nowhere);
    }
}
