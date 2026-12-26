//! The UniKey style's own Vietnamese and English: Windows keeps one keyboard, and Ngó Sen passes
//! every key while the mode is English.

/// The SwitchTapTaken setting while ngosen-tray holds Ctrl+Shift, turned off in Windows.
pub const CTRL_SHIFT_TAKEN: &str = "ctrl-shift";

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
    /// This app runs in a container, which may not see the program's window.
    pub sandboxed: bool,
    /// Windows' own Ctrl+Shift is off, held by the program.
    pub taken: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TapGoes {
    /// The program sees the tap itself, or Windows switches.
    Nowhere,
    ToTray,
    /// The program ended without giving the key back: the mode is switched from here.
    ToMode,
}

pub fn tap_goes(t: Tapped) -> TapGoes {
    if t.tray {
        return if t.tray_asks && t.elevated { TapGoes::ToTray } else { TapGoes::Nowhere };
    }
    if t.taken && !t.sandboxed { TapGoes::ToMode } else { TapGoes::Nowhere }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_container_never_takes_an_unseen_program_for_a_missing_one() {
        assert_eq!(tap_goes(Tapped { taken: true, sandboxed: true, ..Default::default() }), TapGoes::Nowhere);
    }
}
