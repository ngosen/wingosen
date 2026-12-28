//! Whether a newer Ngo Sen is out. GitHub answers a request for the latest
//! release with a redirect to its tag page; the version is read from that
//! address and from nothing else.

use std::fmt;

/// The tray program beside this one looks for it by this name.
pub const PROGRAM: &str = "ngosen-update.exe";
/// The tray program's hidden window.
pub const TRAY_CLASS: &str = "NgoSenTray";
/// To that window (WM_APP + 3), packed by `to_message`.
pub const MSG_UPDATE: u32 = 0x8000 + 3;

/// A version: major << 16 | minor, then patch + 1. A failure: its code, then 0.
pub fn to_message(found: Result<Version, u32>) -> (usize, isize) {
    match found {
        Ok(v) => (((v.0 as usize) << 16) | v.1 as usize, v.2 as isize + 1),
        Err(code) => (code as usize, 0),
    }
}

pub fn from_message(w: usize, l: isize) -> Result<Version, u32> {
    if l == 0 { Err(w as u32) } else { Ok(Version((w >> 16) as u16, w as u16, (l - 1) as u16)) }
}

/// The latest published release; drafts and pre-releases are never it.
pub const HOST: &str = "github.com";
pub const LATEST_PATH: &str = "/ngosen/wingosen/releases/latest";
/// Where the redirect must point. A repository with no release redirects to
/// its release list, a renamed one elsewhere: both read as "unknown".
const TAG_PAGE: &str = "https://github.com/ngosen/wingosen/releases/tag/v";

/// Checked at most this often (seconds), counted from the last answer.
pub const CHECK_EVERY_SECS: u32 = 24 * 60 * 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u16, pub u16, pub u16);

impl Version {
    /// Three dot-separated numbers, as `tools/version.sh` allows: nothing
    /// before, after or between them.
    pub fn parse(s: &str) -> Option<Version> {
        let mut parts = s.split('.');
        let mut next = || {
            let p = parts.next()?;
            if p.is_empty() || p.len() > 5 || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            p.parse::<u16>().ok()
        };
        let v = Version(next()?, next()?, next()?);
        parts.next().is_none().then_some(v)
    }

    /// The release page, built from the numbers alone.
    pub fn release_page(self) -> String {
        format!("{TAG_PAGE}{self}")
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

/// The version a redirect to the latest release names, if it is one.
pub fn from_location(location: &str) -> Option<Version> {
    if location.len() > 80 {
        return None;
    }
    Version::parse(location.strip_prefix(TAG_PAGE)?)
}

/// Whether a check is due. `last` is when the last answer came, in seconds
/// since 1970; a time ahead of `now` means the clock was set back.
pub fn due(now: u32, last: Option<u32>) -> bool {
    match last {
        None => true,
        Some(t) => t > now || now - t >= CHECK_EVERY_SECS,
    }
}

/// The release to offer, when it is newer than the one running.
pub fn newer(running: Version, latest: Option<Version>) -> Option<Version> {
    latest.filter(|&l| l > running)
}

/// Whether to show the notice for `latest`: once per release, and only
/// for one newer than any announced before.
pub fn announce(running: Version, latest: Version, announced: Option<Version>) -> bool {
    latest > running && announced.is_none_or(|a| latest > a)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_takes_three_numbers_only() {
        assert_eq!(Version::parse("1.0.1"), Some(Version(1, 0, 1)));
        assert_eq!(Version::parse("1.10.0"), Some(Version(1, 10, 0)));
        for bad in ["", "1", "1.0", "1.0.1.2", "1.0.", ".1.0", "1.0.1-rc1", "v1.0.1", " 1.0.1", "1.0.+1", "1.0.99999", "1.0.123456"] {
            assert_eq!(Version::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn answers_survive_the_message() {
        for answer in [Ok(Version(0, 0, 0)), Ok(Version(1, 8, 4)), Ok(Version(65535, 65535, 65535)), Err(0), Err(404), Err(12007)] {
            let (w, l) = to_message(answer);
            assert_eq!(from_message(w, l), answer);
        }
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(Version(1, 0, 10) > Version(1, 0, 9));
        assert!(Version(1, 1, 0) > Version(1, 0, 99));
        assert!(Version(2, 0, 0) > Version(1, 9, 9));
    }

    #[test]
    fn location_must_be_a_tag_page_of_this_repository() {
        let v = from_location("https://github.com/ngosen/wingosen/releases/tag/v1.0.2");
        assert_eq!(v, Some(Version(1, 0, 2)));
        for bad in [
            // No release published yet.
            "https://github.com/ngosen/wingosen/releases",
            // Renamed or moved.
            "https://github.com/ngosen/wingosen2/releases/tag/v1.0.2",
            "https://github.com/other/wingosen/releases/tag/v1.0.2",
            "http://github.com/ngosen/wingosen/releases/tag/v1.0.2",
            "https://github.com/ngosen/wingosen/releases/tag/1.0.2",
            "https://github.com/ngosen/wingosen/releases/tag/v1.0.2?x=1",
            "https://github.com/ngosen/wingosen/releases/tag/v1.0.2/../../evil",
            "https://github.com/ngosen/wingosen/releases/tag/v1.0.2-beta",
        ] {
            assert_eq!(from_location(bad), None, "{bad}");
        }
        assert_eq!(from_location(&format!("{TAG_PAGE}{}", "1".repeat(100))), None);
    }

    #[test]
    fn page_is_built_from_the_numbers() {
        assert_eq!(Version(1, 0, 2).release_page(), "https://github.com/ngosen/wingosen/releases/tag/v1.0.2");
    }

    #[test]
    fn due_once_a_day() {
        let day = CHECK_EVERY_SECS;
        assert!(due(1_000_000, None));
        assert!(!due(1_000_000, Some(1_000_000 - day + 1)));
        assert!(due(1_000_000, Some(1_000_000 - day)));
        // The clock went back: checked again rather than never.
        assert!(due(1_000_000, Some(1_000_001)));
    }

    #[test]
    fn newer_only_above_the_running_version() {
        let running = Version(1, 0, 1);
        assert_eq!(newer(running, Some(Version(1, 0, 2))), Some(Version(1, 0, 2)));
        assert_eq!(newer(running, Some(Version(1, 0, 1))), None);
        // Left over from before an upgrade.
        assert_eq!(newer(running, Some(Version(1, 0, 0))), None);
        assert_eq!(newer(running, None), None);
    }

    #[test]
    fn each_release_announced_once() {
        let running = Version(1, 0, 1);
        assert!(announce(running, Version(1, 0, 2), None));
        assert!(!announce(running, Version(1, 0, 2), Some(Version(1, 0, 2))));
        assert!(announce(running, Version(1, 0, 3), Some(Version(1, 0, 2))));
        assert!(!announce(running, Version(1, 0, 1), None));
        // Latest moved back (a release withdrawn): nothing new to tell.
        assert!(!announce(running, Version(1, 0, 2), Some(Version(1, 0, 3))));
    }
}
