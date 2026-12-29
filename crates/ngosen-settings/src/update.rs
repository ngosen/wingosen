//! What the tray program's update check found (crates/ngosen-tray/src/update.rs).

pub type Version = [u16; 3];

/// Three dot-separated numbers and nothing else, as the tray reads them.
pub fn parse(s: &str) -> Option<Version> {
    let digits = |p: &str| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    let parts: Option<Vec<u16>> = s.split('.').map(|p| if digits(p) { p.parse().ok() } else { None }).collect();
    parts?.try_into().ok()
}

/// The release to offer: `latest` when it is newer than `running`.
pub fn newer(latest: &str, running: &str) -> Option<Version> {
    parse(latest).filter(|l| parse(running).is_some_and(|r| *l > r))
}

pub fn text(v: Version) -> String {
    format!("{}.{}.{}", v[0], v[1], v[2])
}

/// The release page, built from the numbers alone: any program can write HKCU.
pub fn page(v: Version) -> String {
    format!("https://github.com/ngosen/wingosen/releases/tag/v{}", text(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_three_numbers() {
        assert_eq!(parse("1.0.1"), Some([1, 0, 1]));
        for bad in [
            "",
            "1.0",
            "1.0.1.2",
            "v1.0.1",
            "1.0.1-rc1",
            " 1.0.1",
            "1.0.+1",
            "1.0.99999",
            "1.0.000001",
            "-1.0.1",
            "1..1",
        ] {
            assert_eq!(parse(bad), None, "{bad}");
        }
        assert_eq!(newer("1.0.10", "1.0.9"), Some([1, 0, 10]));
        // The same, one left from before an upgrade, and junk.
        for latest in ["1.0.1", "1.0.0", "junk"] {
            assert_eq!(newer(latest, "1.0.1"), None, "{latest}");
        }
        assert_eq!(page([1, 0, 2]), "https://github.com/ngosen/wingosen/releases/tag/v1.0.2");
    }
}
