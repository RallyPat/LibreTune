//! Is there a newer LibreTune, and which of its files is for this copy? Each
//! GitHub release carries a `latest.json` that says so (written by
//! `.github/workflows/release.yml`, in the format the 0.1 releases' updater
//! reads too). Fetching and installing are the backend's (`check_for_update`,
//! `download_update`); here is what the file means, testable without the
//! network.

use std::collections::BTreeMap;

use serde::Deserialize;

/// The newest release's description. A build made with `LIBRETUNE_UPDATE_FEED`
/// set reads that instead, to try updating from a local server.
pub const FEED: &str = match option_env!("LIBRETUNE_UPDATE_FEED") {
    Some(feed) => feed,
    None => "https://github.com/RallyPat/LibreTune/releases/latest/download/latest.json",
};

/// The key the release's files are signed with; nothing else is installed.
/// (`LIBRETUNE_UPDATE_KEY` at build time, as for [`FEED`].)
pub const PUBLIC_KEY: &str = match option_env!("LIBRETUNE_UPDATE_KEY") {
    Some(key) => key,
    None => include_str!("../../../packaging/updater.pub"),
};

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
    /// The files that install it, by "<system>-<arch>[-<installer>]".
    pub packages: BTreeMap<String, Package>,
}

/// A file that installs a release.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Package {
    pub url: String,
    pub signature: String,
}

/// How a copy of LibreTune was installed, where it can be replaced in place.
/// (A .deb belongs to the package manager and a portable .exe to nobody:
/// those are downloaded.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installer {
    /// macOS: the app bundle.
    App,
    AppImage,
    /// Windows' setup .exe.
    Nsis,
    Msi,
}

impl Installer {
    /// Its name in the feed's keys, and how its files' names end.
    fn names(self) -> (&'static str, &'static str) {
        match self {
            Installer::App => ("app", ".app.tar.gz"),
            Installer::AppImage => ("appimage", ".AppImage"),
            Installer::Nsis => ("nsis", ".exe"),
            Installer::Msi => ("msi", ".msi"),
        }
    }
}

impl Release {
    /// The file that updates a copy installed with `installer` on `system`
    /// ("linux", "darwin", "windows") and `arch` ("x86_64", "aarch64"). The
    /// general "<system>-<arch>" file counts only when it is of that kind.
    pub fn package(&self, system: &str, arch: &str, installer: Installer) -> Option<&Package> {
        let (name, ending) = installer.names();
        let general = format!("{system}-{arch}");
        self.packages
            .get(&format!("{general}-{name}"))
            .or_else(|| self.packages.get(&general))
            .filter(|p| p.url.ends_with(ending))
    }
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
    #[serde(default)]
    platforms: BTreeMap<String, Package>,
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
        packages: feed.platforms,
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
    use super::{
        is_newer, outcome, parse_feed, Installer, Package, Release, UpdateCheck, PUBLIC_KEY,
    };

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
                packages: [(
                    "darwin-aarch64".to_string(),
                    Package {
                        url: "https://example.invalid/a.tar.gz".into(),
                        signature: "x".into(),
                    }
                )]
                .into(),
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

    #[test]
    fn each_kind_of_install_gets_its_own_file() {
        let json = r#"{"version":"0.3.0","platforms":{
            "linux-x86_64":{"signature":"s","url":"https://e.invalid/LibreTune_0.3.0_amd64.AppImage"},
            "linux-x86_64-appimage":{"signature":"s","url":"https://e.invalid/LibreTune_0.3.0_amd64.AppImage"},
            "linux-x86_64-deb":{"signature":"s","url":"https://e.invalid/LibreTune_0.3.0_amd64.deb"},
            "windows-x86_64":{"signature":"s","url":"https://e.invalid/LibreTune_0.3.0_x64-setup.exe"},
            "darwin-aarch64":{"signature":"s","url":"https://e.invalid/LibreTune_aarch64-apple-darwin.app.tar.gz"}}}"#;
        let release = parse_feed(json).unwrap();
        let url = |system, arch, installer| {
            release
                .package(system, arch, installer)
                .and_then(|p| p.url.rsplit('/').next())
        };
        assert_eq!(
            url("linux", "x86_64", Installer::AppImage),
            Some("LibreTune_0.3.0_amd64.AppImage")
        );
        // Only the general keys: right for the setup .exe and the Mac app…
        assert_eq!(
            url("windows", "x86_64", Installer::Nsis),
            Some("LibreTune_0.3.0_x64-setup.exe")
        );
        assert_eq!(
            url("darwin", "aarch64", Installer::App),
            Some("LibreTune_aarch64-apple-darwin.app.tar.gz")
        );
        // …but an .msi install isn't given the setup .exe.
        assert_eq!(url("windows", "x86_64", Installer::Msi), None);
        assert_eq!(url("darwin", "x86_64", Installer::App), None);
    }

    #[test]
    fn the_key_is_one_line_of_base64() {
        // The updater decodes it as it stands: no newline may slip in.
        assert!(PUBLIC_KEY
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "+/=".contains(c)));
    }
}
