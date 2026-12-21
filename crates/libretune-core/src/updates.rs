//! Is there a newer LibreTune? Main's updater reads a `latest.json` from the
//! newest GitHub release (the Tauri updater's format); this reads the same
//! file. Fetching it is the backend's (`check_for_update`); here is what the
//! answer means, testable without the network.

use serde::Deserialize;

/// The newest release's description, as main's updater publishes it.
pub const FEED: &str = "https://github.com/RallyPat/LibreTune/releases/latest/download/latest.json";

/// Where a person downloads the newest release.
pub const RELEASES: &str = "https://github.com/RallyPat/LibreTune/releases/latest";

/// The newest release.
#[derive(Debug, Clone, PartialEq)]
pub struct Release {
    /// Without a leading "v".
    pub version: String,
    /// What changed, as written for the release.
    pub notes: Option<String>,
    /// When it was published (RFC 3339, as written).
    pub date: Option<String>,
}

/// What the check found.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateCheck {
    UpToDate { version: String },
    Available(Release),
}

#[derive(Deserialize)]
struct Feed {
    version: String,
    #[serde(default)]
    notes: Option<String>,
    #[serde(default)]
    pub_date: Option<String>,
}

/// Read a `latest.json`.
pub fn parse_feed(json: &str) -> Result<Release, String> {
    let feed: Feed =
        serde_json::from_str(json).map_err(|e| format!("The release feed didn't read: {e}"))?;
    let version = feed.version.trim().trim_start_matches('v').to_string();
    if version.is_empty() {
        return Err("The release feed names no version".into());
    }
    Ok(Release {
        version,
        notes: feed
            .notes
            .map(|n| n.trim().to_string())
            .filter(|n| !n.is_empty()),
        date: feed.pub_date,
    })
}

/// What `release` means for a copy at version `current`.
pub fn outcome(current: &str, release: Release) -> UpdateCheck {
    if is_newer(current, &release.version) {
        UpdateCheck::Available(release)
    } else {
        UpdateCheck::UpToDate {
            version: current.trim_start_matches('v').to_string(),
        }
    }
}

/// Whether `candidate` is a later version than `current` ("1.2.10" after
/// "1.2.9"; "1.3.0" after "1.3.0-beta.2"; a leading "v" ignored).
pub fn is_newer(current: &str, candidate: &str) -> bool {
    let parse = |v: &str| {
        let v = v.trim().trim_start_matches('v');
        let (core, pre) = match v.split_once('-') {
            Some((c, p)) => (c, Some(p.to_string())),
            None => (v, None),
        };
        let mut nums = core
            .split('.')
            .map(|n| n.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>();
        nums.resize(3, 0);
        (nums, pre)
    };
    let (a, a_pre) = parse(current);
    let (b, b_pre) = parse(candidate);
    match b.cmp(&a) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        // Same numbers: a release beats its pre-releases.
        std::cmp::Ordering::Equal => match (a_pre, b_pre) {
            (Some(_), None) => true,
            (Some(x), Some(y)) => y > x,
            _ => false,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::{is_newer, outcome, parse_feed, Release, UpdateCheck};

    #[test]
    fn versions_compare_as_numbers() {
        assert!(is_newer("1.2.9", "1.2.10"));
        assert!(is_newer("0.1.0", "v0.2.0"));
        assert!(!is_newer("1.2.10", "1.2.9"));
        assert!(!is_newer("1.0.0", "1.0.0"));
        assert!(is_newer("1.3.0-beta.2", "1.3.0"));
        assert!(!is_newer("1.3.0", "1.3.0-beta.2"));
        assert!(is_newer("1.3.0-beta.1", "1.3.0-beta.2"));
        assert!(is_newer("1.2", "1.2.1"));
    }

    #[test]
    fn the_feed_reads_and_says_whether_to_update() {
        let json = r#"{"version":"v0.3.0","notes":" Faster sync.\n","pub_date":"2026-12-01T10:00:00Z",
            "platforms":{"darwin-aarch64":{"signature":"x","url":"https://example.invalid/a.tar.gz"}}}"#;
        let release = parse_feed(json).unwrap();
        assert_eq!(
            release,
            Release {
                version: "0.3.0".into(),
                notes: Some("Faster sync.".into()),
                date: Some("2026-12-01T10:00:00Z".into()),
            }
        );
        assert_eq!(
            outcome("0.2.1", release.clone()),
            UpdateCheck::Available(release.clone())
        );
        assert_eq!(
            outcome("0.3.0", release),
            UpdateCheck::UpToDate {
                version: "0.3.0".into()
            }
        );
        assert!(parse_feed("{}").is_err());
        assert!(parse_feed(r#"{"version":" "}"#).is_err());
        assert_eq!(
            parse_feed(r#"{"version":"1.0.0","notes":""}"#)
                .unwrap()
                .notes,
            None
        );
    }
}
