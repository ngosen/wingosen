//! Whether Ngó Sen's tray program starts at sign-in. The installer writes its entry in the user's Run
//! key; the switch is the record Windows keeps beside it, the one Task Manager's Startup list changes.
//! Off leaves the entry in place, so a later install does not turn it on again.

/// Same as $RunKey and $RunValue in installer/common.ps1.
pub const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const NAME: &str = "NgoSen";
/// Windows' record of the Run entries the user switched.
pub const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

/// The entry as Start-Tray in installer/common.ps1 writes it. The argument tells the tray program that
/// Windows started it at sign-in; it must match SIGN_IN in ngosen-tray/src/app.rs.
pub fn command(tray: &str) -> String {
    format!("\"{tray}\" --sign-in")
}

/// On, as Task Manager writes it.
pub const ON: [u8; 12] = [2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

/// The entry is there and Windows runs it: no record, or one with an even first byte.
pub fn starts(entry: bool, record: Option<&[u8]>) -> bool {
    entry && record.and_then(|r| r.first()).is_none_or(|b| b.is_multiple_of(2))
}

/// Off since `time`, a FILETIME, as Task Manager writes it.
pub fn off(time: u64) -> [u8; 12] {
    let mut record = [0; 12];
    record[0] = 3;
    record[4..].copy_from_slice(&time.to_le_bytes());
    record
}

#[cfg(windows)]
mod windows {
    use super::*;
    use crate::registry::{set_user_value, user_value};
    use crate::store::Value;
    use crate::sys;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::System::Registry::REG_BINARY;
    use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;

    pub fn read() -> bool {
        let record = user_value(APPROVED, NAME);
        starts(user_value(RUN, NAME).is_some(), record.as_ref().map(|r| r.data.as_slice()))
    }

    pub fn write(on: bool) -> std::io::Result<()> {
        let record = if on {
            // The entry may be gone: removed by hand, or by a cleaning program.
            if user_value(RUN, NAME).is_none() {
                let tray = sys::beside("ngosen-tray.exe").ok_or(std::io::ErrorKind::NotFound)?;
                set_user_value(RUN, NAME, &Value::text(&command(&tray.display().to_string())))?;
            }
            ON
        } else {
            let mut now = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
            unsafe { GetSystemTimeAsFileTime(&mut now) };
            off(u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime))
        };
        set_user_value(APPROVED, NAME, &Value { kind: REG_BINARY, data: record.to_vec() })
    }
}
#[cfg(windows)]
pub use windows::{read, write};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_unless_the_entry_is_gone_or_switched_off() {
        assert!(starts(true, None));
        assert!(starts(true, Some(&ON)));
        // Windows also writes 6 for on and 7 for off.
        assert!(starts(true, Some(&[6, 0, 0, 0])));
        assert!(!starts(true, Some(&[7, 0, 0, 0])));
        assert!(!starts(true, Some(&off(0x01DC_0000_0000_0000))));
        assert!(starts(true, Some(&[])));
        assert!(!starts(false, None));
        assert!(!starts(false, Some(&ON)));
    }

    #[test]
    fn the_entry_is_the_installers_with_the_trays_argument() {
        assert_eq!(
            command(r"C:\Program Files\NgoSen\ngosen-tray.exe"),
            r#""C:\Program Files\NgoSen\ngosen-tray.exe" --sign-in"#
        );
        let installer = include_str!("../../../installer/common.ps1");
        assert!(installer.contains(r#"Set-ItemProperty $RunKey $RunValue "`"$exe`" --sign-in" -Type String"#));
        assert!(include_str!("../../ngosen-tray/src/app.rs").contains(r#"const SIGN_IN: &str = "--sign-in";"#));
    }

    #[test]
    fn off_holds_the_time_after_the_flag() {
        assert_eq!(off(0x0102_0304_0506_0708), [3, 0, 0, 0, 8, 7, 6, 5, 4, 3, 2, 1]);
    }
}
