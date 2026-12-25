//! The firmware a project publishes for one board: read the project and the
//! board from an ECU's signature, pick that board's builds out of the
//! project's releases (on GitHub, or epicEFI's on its firmware page), and take
//! the needed files out of a downloaded bundle.
//!
//! Firmware for another board can leave an ECU unable to start, so the board
//! is checked twice: a release is listed only if it has a bundle named for
//! it, and a bundle is unpacked only if the definition inside is for it too.
//! The project counts as much as the board: epicEFI uses rusEFI's board
//! names, and FOME most of them.

use crate::ini::EcuType;
use chrono::NaiveDate;
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

/// A firmware project whose releases LibreTune can list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FirmwareProject {
    Fome,
    RusEfi,
    EpicEfi,
}

/// epicEFI's firmware page.
const EPICEFI_PAGE: &str = "https://www.epicefi.com/firmware/";

impl FirmwareProject {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fome => "FOME",
            Self::RusEfi => "rusEFI",
            Self::EpicEfi => "epicEFI",
        }
    }

    /// Its folder and its bundles' names start with this.
    pub fn slug(self) -> &'static str {
        match self {
            Self::Fome => "fome",
            Self::RusEfi => "rusefi",
            Self::EpicEfi => "epicefi",
        }
    }

    /// Its repository on GitHub, when its releases are there.
    pub fn repository(self) -> Option<&'static str> {
        match self {
            Self::Fome => Some("FOME-Tech/fome-fw"),
            Self::RusEfi => Some("rusefi/rusefi"),
            Self::EpicEfi => None,
        }
    }

    /// The page with all its releases, for the browser.
    pub fn page(self) -> String {
        match self.repository() {
            Some(repository) => format!("https://github.com/{repository}/releases"),
            None => EPICEFI_PAGE.into(),
        }
    }

    /// Its bundles have a file for OpenBLT, for most boards.
    pub fn has_openblt_files(self) -> bool {
        self != Self::EpicEfi
    }
}

/// The firmware an ECU or a definition says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirmwareBuild {
    pub project: FirmwareProject,
    /// "master", "release_2612"; FOME leaves it out of some.
    pub branch: String,
    pub date: NaiveDate,
    pub board: String,
}

/// Letters, digits, `-`, `_` and `.`: safe in a file name and a URL.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

impl FirmwareBuild {
    /// Read a signature: "rusEFI (FOME) release_2612.2026.12.20.proteus_f4.3302999433",
    /// "rusEFI master.2026.12.24.mre_f4.1655422473". The error says, for the
    /// user, why there is nothing to list.
    pub fn read(signature: &str) -> Result<Self, String> {
        let project = match EcuType::detect(signature, None) {
            EcuType::FOME => FirmwareProject::Fome,
            EcuType::RusEFI => FirmwareProject::RusEfi,
            EcuType::EpicEFI => FirmwareProject::EpicEfi,
            _ => {
                return Err(
                    "LibreTune can list the firmware for FOME, rusEFI and epicEFI ECUs only. \
                     Choose a file instead."
                        .into(),
                )
            }
        };
        let unknown = || {
            format!(
                "The ECU doesn't say which {} board it is, so LibreTune can't list its \
                 firmware. Choose a file instead.",
                project.name()
            )
        };
        // From the end: what comes before the date differs.
        let parts: Vec<&str> = signature
            .trim_matches(|c: char| c.is_control() || c.is_whitespace())
            .rsplitn(6, '.')
            .collect();
        let [_, board, day, month, year, before] = parts[..] else {
            return Err(unknown());
        };
        let date = match (year.parse(), month.parse(), day.parse()) {
            (Ok(y), Ok(m), Ok(d)) => NaiveDate::from_ymd_opt(y, m, d).ok_or_else(unknown)?,
            _ => return Err(unknown()),
        };
        if !plain(board) {
            return Err(unknown());
        }
        Ok(Self {
            project,
            branch: before.rsplit(' ').next().unwrap_or_default().to_string(),
            date,
            board: board.to_string(),
        })
    }

    /// "FOME proteus_f4".
    pub fn board_name(&self) -> String {
        format!("{} {}", self.project.name(), self.board)
    }

    /// "a FOME proteus_f4", "an epicEFI uaefi".
    pub fn a_board(&self) -> String {
        let article = match self.project {
            FirmwareProject::EpicEfi => "an",
            FirmwareProject::Fome | FirmwareProject::RusEfi => "a",
        };
        format!("{article} {}", self.board_name())
    }

    pub fn same_board(&self, other: &Self) -> bool {
        (self.project, &self.board) == (other.project, &other.board)
    }
}

/// How finished a release is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseKind {
    Stable,
    PreRelease,
    /// Built every night, from work in progress.
    Nightly,
    /// epicEFI's: it publishes a build most days, and calls none stable.
    Daily,
}

/// The bundle of one release for one board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub url: String,
    /// epicEFI's list doesn't say.
    pub size: Option<u64>,
    /// GitHub's SHA-256 of it, in hex; releases before mid-2025 have none.
    pub sha256: Option<String>,
}

/// A release with a build for the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirmwareRelease {
    pub tag: String,
    pub name: String,
    pub date: NaiveDate,
    pub kind: ReleaseKind,
    /// Its page, with the release notes.
    pub page: String,
    pub bundle: Bundle,
    /// The firmware the ECU has now.
    pub current: bool,
}

/// What a project publishes for a board.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BoardReleases {
    /// Newest first, the nightlies after the others: a stable release would
    /// be lost below weeks of them.
    pub releases: Vec<FirmwareRelease>,
    /// The project's newest release, when it has no build for the board.
    pub newest_without: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubAsset {
    name: String,
    size: Option<u64>,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
}

/// A release as GitHub's API gives it, and epicEFI's days made to match.
#[derive(Debug, Clone, Deserialize)]
pub struct PublishedRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    html_url: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    published_at: Option<chrono::DateTime<chrono::Utc>>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

fn sha256(digest: &str) -> Option<String> {
    let hex = digest.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| hex.to_ascii_lowercase())
}

/// How many of epicEFI's days to list; the latest is the one to have.
const EPICEFI_DAYS: usize = 8;

/// epicEFI's newest builds, from the list of files on its firmware page
/// ("2026-12-25/epicefi_bundle_uaefi.zip"), which is served under `base`.
pub fn epicefi_releases(files: &[String], base: &str) -> Vec<PublishedRelease> {
    let mut days: BTreeMap<NaiveDate, Vec<GitHubAsset>> = BTreeMap::new();
    for path in files {
        let Some((folder, name)) = path.split_once('/') else {
            continue;
        };
        // "latest" has the newest of these again.
        let Ok(day) = NaiveDate::parse_from_str(folder, "%Y-%m-%d") else {
            continue;
        };
        let bundle = name.starts_with("epicefi_bundle_") && name.ends_with(".zip");
        if bundle && plain(name) {
            days.entry(day).or_default().push(GitHubAsset {
                name: name.to_string(),
                size: None,
                browser_download_url: format!("{base}/{}/{name}", day.format("%Y-%m-%d")),
                digest: None,
            });
        }
    }
    days.into_iter()
        .rev()
        .take(EPICEFI_DAYS)
        .map(|(day, assets)| PublishedRelease {
            tag_name: day.format("%Y-%m-%d").to_string(),
            name: Some(format!("epicEFI, {}", day.format("%-d %B %Y"))),
            html_url: EPICEFI_PAGE.into(),
            draft: false,
            prerelease: false,
            published_at: Some(day.and_time(chrono::NaiveTime::MIN).and_utc()),
            assets,
        })
        .collect()
}

/// The builds for `build`'s board among a project's `published` releases.
pub fn releases_for(build: &FirmwareBuild, published: &[PublishedRelease]) -> BoardReleases {
    // epicEFI's "uaefi-tcu" bundle is for the board that says "uaefi_tcu".
    let same_name = |a: &str, b: &str| match build.project {
        FirmwareProject::EpicEfi => a.replace('-', "_") == b.replace('-', "_"),
        _ => a == b,
    };
    let bundle = |release: &PublishedRelease| {
        // rusEFI's "autoupdate" bundle has the same firmware in a quarter of
        // the size: it leaves out the drivers.
        let name = format!("{}_bundle_{}", build.project.slug(), build.board);
        [format!("{name}_autoupdate.zip"), format!("{name}.zip")]
            .iter()
            .find_map(|n| release.assets.iter().find(|a| same_name(&a.name, n)))
            .map(|a| Bundle {
                url: a.browser_download_url.clone(),
                size: a.size,
                sha256: a.digest.as_deref().and_then(sha256),
            })
    };
    let mut all: Vec<(NaiveDate, &PublishedRelease)> = published
        .iter()
        .filter(|r| !r.draft && plain(&r.tag_name) && !r.assets.is_empty())
        .filter_map(|r| Some((r.published_at?.date_naive(), r)))
        .collect();
    all.sort_by_key(|(_, r)| std::cmp::Reverse(r.published_at));
    all.dedup_by(|a, b| a.1.tag_name == b.1.tag_name);
    let title = |r: &PublishedRelease| {
        r.name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .unwrap_or(&r.tag_name)
            .to_string()
    };
    let newest_without = all
        .first()
        .filter(|(_, r)| bundle(r).is_none())
        .map(|(_, r)| title(r));
    let mut releases: Vec<FirmwareRelease> = all
        .iter()
        .filter_map(|(date, r)| {
            let night = NaiveDate::parse_from_str(&r.tag_name, "%Y-%m-%d").ok();
            let kind = match (build.project, night, r.prerelease) {
                (FirmwareProject::EpicEfi, ..) => ReleaseKind::Daily,
                (_, Some(_), _) => ReleaseKind::Nightly,
                (_, None, true) => ReleaseKind::PreRelease,
                (_, None, false) => ReleaseKind::Stable,
            };
            // rusEFI's stable builds sign themselves "master" too, so the
            // day tells. FOME publishes the day it builds, or the day after.
            let current = match (build.project, night) {
                (FirmwareProject::RusEfi | FirmwareProject::EpicEfi, night) => {
                    build.date == night.unwrap_or(*date)
                }
                (FirmwareProject::Fome, _) => (0..=1).contains(&(*date - build.date).num_days()),
            };
            Some(FirmwareRelease {
                tag: r.tag_name.clone(),
                name: title(r),
                date: *date,
                kind,
                page: r.html_url.clone(),
                bundle: bundle(r)?,
                current,
            })
        })
        .collect();
    releases.sort_by_key(|r| r.kind == ReleaseKind::Nightly);
    // Two from the same day: it can't be told which one the ECU has.
    if releases.iter().filter(|r| r.current).count() > 1 {
        for r in &mut releases {
            r.current = false;
        }
    }
    BoardReleases {
        releases,
        newest_without,
    }
}

/// The files of a bundle that an update needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirmwareFiles {
    /// The definition that goes with the firmware.
    pub definition: PathBuf,
    /// For OpenBLT: the application alone. Some boards have none.
    pub openblt: Option<PathBuf>,
    /// For DFU: a `.hex`, else a `.bin` with the bootloader and application.
    pub dfu: Option<PathBuf>,
}

/// What a file in a bundle or in its unpacked folder is for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Part {
    Definition,
    OpenBlt,
    Hex,
    Bin,
}

/// `path` as a bundle has it, folders and all.
fn part(path: &str) -> Option<Part> {
    let lower = path.to_ascii_lowercase();
    let name = lower.rsplit(['/', '\\']).next()?;
    // The bootloader on its own is for nobody here.
    if name.contains("openblt") || name.contains("_bl.") || lower.contains("bin/device/") {
        return None;
    }
    match name.rsplit_once('.')?.1 {
        "ini" => Some(Part::Definition),
        "srec" if name.ends_with("_update.srec") => Some(Part::OpenBlt),
        "hex" => Some(Part::Hex),
        "bin" => Some(Part::Bin),
        _ => None,
    }
}

/// Whether an update could need the file at `path` in `project`'s bundle.
fn wanted(project: FirmwareProject, path: &str) -> bool {
    if project != FirmwareProject::EpicEfi {
        return true;
    }
    // epicEFI's bundles hold its source and tools too, in folders of their
    // own, and the definition twice: once more with rusEFI's name in it.
    let mut parts = path.split(['/', '\\']);
    let name = parts.next_back().unwrap_or_default();
    parts.count() <= 1 && !(name.starts_with("rusefi_") && name.ends_with(".ini"))
}

/// The largest file taken from a bundle; the real ones are under 4 MB.
const FILE_MAX: u64 = 32 * 1024 * 1024;

/// The firmware a definition file is for.
fn build_of_definition(ini: &[u8]) -> Option<FirmwareBuild> {
    let text = String::from_utf8_lossy(ini);
    let value = text.lines().find_map(|line| {
        let (key, value) = line.split_once('=')?;
        (key.trim().eq_ignore_ascii_case("signature")).then_some(value)
    })?;
    let signature = value.split('"').nth(1)?;
    FirmwareBuild::read(signature).ok()
}

/// The firmware in an unpacked bundle, by the definition beside `file`.
pub fn build_beside(file: &Path) -> Option<FirmwareBuild> {
    let files = files_in(file.parent()?)?;
    build_of_definition(&std::fs::read(files.definition).ok()?)
}

/// The files of a bundle unpacked into `dir`; `None` if there is none.
pub fn files_in(dir: &Path) -> Option<FirmwareFiles> {
    let mut found: Vec<(Part, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| {
            let path = e.ok()?.path();
            Some((part(path.file_name()?.to_str()?)?, path))
        })
        .collect();
    found.sort();
    let one = |wanted: Part| {
        found
            .iter()
            .find(|(p, _)| *p == wanted)
            .map(|(_, path)| path.clone())
    };
    Some(FirmwareFiles {
        definition: one(Part::Definition)?,
        openblt: one(Part::OpenBlt),
        dfu: one(Part::Hex).or_else(|| one(Part::Bin)),
    })
}

/// Take the files an update needs out of the bundle `zip` into the empty
/// folder `into`. Refused unless the bundle is for `board`.
pub fn unpack(zip: &[u8], into: &Path, board: &FirmwareBuild) -> Result<FirmwareFiles, String> {
    let broken = |e: &dyn std::fmt::Display| format!("The download can't be unpacked: {e}");
    let mut archive = zip::ZipArchive::new(Cursor::new(zip)).map_err(|e| broken(&e))?;
    let mut taken: Vec<(Part, String, Vec<u8>)> = Vec::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i).map_err(|e| broken(&e))?;
        if !entry.is_file() {
            continue;
        }
        let path = entry.name().map_err(|e| broken(&e))?.into_owned();
        let Some(part) = part(&path).filter(|_| wanted(board.project, &path)) else {
            continue;
        };
        // Only the name: a path in the archive never decides where it goes.
        let name = path.rsplit(['/', '\\']).next().unwrap_or_default();
        if !plain(name) || taken.iter().any(|(p, ..)| *p == part) {
            return Err("The download isn't a firmware bundle LibreTune knows.".into());
        }
        let mut bytes = Vec::new();
        entry
            .take(FILE_MAX + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| broken(&e))?;
        if bytes.len() as u64 > FILE_MAX {
            return Err(format!(
                "{name} in the download is too large to be firmware."
            ));
        }
        taken.push((part, name.to_string(), bytes));
    }
    let inside = taken
        .iter()
        .find(|(p, ..)| *p == Part::Definition)
        .and_then(|(_, _, ini)| build_of_definition(ini))
        .ok_or("The download doesn't say which board it is for, so it wasn't kept.")?;
    if !inside.same_board(board) {
        return Err(format!(
            "The download is for {}, not {}, so it wasn't kept.",
            inside.a_board(),
            board.a_board()
        ));
    }
    if taken.iter().all(|(p, ..)| *p == Part::Definition) {
        return Err("The download has no firmware file in it.".into());
    }
    for (_, name, bytes) in &taken {
        std::fs::write(into.join(name), bytes).map_err(|e| format!("Couldn't save {name}: {e}"))?;
    }
    files_in(into).ok_or_else(|| "Couldn't read the unpacked firmware.".into())
}

#[cfg(test)]
mod tests {
    use super::{
        build_beside, epicefi_releases, files_in, releases_for, unpack, FirmwareBuild,
        FirmwareProject, PublishedRelease, ReleaseKind,
    };
    use chrono::NaiveDate;
    use std::io::Write as _;

    const FOME_F4: &str = "rusEFI (FOME) release_2612.2026.12.20.proteus_f4.3302999433";

    fn day(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    fn asset(name: &str, digest: bool) -> serde_json::Value {
        serde_json::json!({
            "name": name,
            "size": 123,
            "browser_download_url": format!("https://github.com/x/{name}"),
            "digest": digest.then(|| format!("sha256:{}", "AB".repeat(32))),
        })
    }

    fn release(tag: &str, pre: bool, at: &str, assets: &[&str]) -> PublishedRelease {
        serde_json::from_value(serde_json::json!({
            "tag_name": tag,
            "name": format!("Release {tag}"),
            "html_url": format!("https://github.com/x/releases/tag/{tag}"),
            "prerelease": pre,
            "published_at": at,
            "assets": assets.iter().map(|a| asset(a, true)).collect::<Vec<_>>(),
        }))
        .unwrap()
    }

    #[test]
    fn a_signature_names_the_project_and_the_board() {
        let read = |s: &str| FirmwareBuild::read(s).unwrap();
        let b = read(FOME_F4);
        assert_eq!(b.project, FirmwareProject::Fome);
        assert_eq!(
            (b.board.as_str(), b.branch.as_str()),
            ("proteus_f4", "release_2612")
        );
        assert_eq!(b.date, day(2026, 12, 20));
        // FOME's May patch left the branch out; an ECU may pad with a NUL.
        let b = read("rusEFI (FOME) .2026.06.03.hellenNA8_96.3616644565\0");
        assert_eq!((b.board.as_str(), b.branch.as_str()), ("hellenNA8_96", ""));
        let b = read("rusEFI master.2026.12.24.alphax-4chan_f7.2460647777");
        assert_eq!(b.project, FirmwareProject::RusEfi);
        assert_eq!(b.board, "alphax-4chan_f7");
    }

    #[test]
    fn other_firmware_gets_no_list_whatever_its_board_is_called() {
        for (signature, says) in [
            ("speeduino 202501.6", "and epicEFI ECUs only"),
            ("MS3 Format 0523.15P", "and epicEFI ECUs only"),
            ("", "and epicEFI ECUs only"),
            ("rusEFI something else", "which rusEFI board"),
            ("rusEFI master.2026.13.40.mre_f4.1", "which rusEFI board"),
            ("rusEFI master.2026.12.24.../x.1", "which rusEFI board"),
        ] {
            let why = FirmwareBuild::read(signature).unwrap_err();
            assert!(why.contains(says), "{signature}: {why}");
        }
    }

    #[test]
    fn only_the_boards_own_bundles_are_listed_newest_first() {
        let build = FirmwareBuild::read(FOME_F4).unwrap();
        let published = [
            release(
                "release_260501_02",
                false,
                "2026-06-04T22:35:27Z",
                &["fome_bundle_proteus_f4.zip", "fome_bundle_mre_f7.zip"],
            ),
            release(
                "release_261210_02",
                true,
                "2026-12-20T02:43:43Z",
                &["fome_bundle_proteus_f7.zip", "fome_bundle_proteus_f4.zip"],
            ),
            release(
                "release_250220_04",
                false,
                "2025-02-20T23:21:14Z",
                &[
                    "fome_bundle_proteus_f4_debug.zip",
                    "fome_bundle_proteus.zip",
                ],
            ),
        ];
        let list = releases_for(&build, &published);
        let tags: Vec<&str> = list.releases.iter().map(|r| r.tag.as_str()).collect();
        assert_eq!(tags, ["release_261210_02", "release_260501_02"]);
        let newest = &list.releases[0];
        assert_eq!(newest.kind, ReleaseKind::PreRelease);
        assert_eq!(newest.name, "Release release_261210_02");
        assert!(newest.bundle.url.ends_with("/fome_bundle_proteus_f4.zip"));
        assert_eq!(
            newest.bundle.sha256.as_deref(),
            Some("ab".repeat(32).as_str())
        );
        assert!(newest.current && !list.releases[1].current);
        assert_eq!(list.newest_without, None);
        // A board the newest release dropped.
        let old = FirmwareBuild::read("rusEFI (FOME) .2026.06.03.mre_f7.1").unwrap();
        let list = releases_for(&old, &published);
        assert_eq!(list.releases.len(), 1);
        assert!(
            list.releases[0].current,
            "published the day after it was built"
        );
        assert_eq!(
            list.newest_without.as_deref(),
            Some("Release release_261210_02")
        );
    }

    #[test]
    fn rusefi_has_nightlies_and_stable_releases() {
        let published = [
            release(
                "2026-12-24",
                true,
                "2026-12-24T00:42:00Z",
                &[
                    "rusefi_bundle_mre_f4.zip",
                    "rusefi_bundle_mre_f4_autoupdate.zip",
                ],
            ),
            release(
                "release_20260812",
                false,
                "2026-08-13T02:51:30Z",
                &["rusefi_bundle_mre_f4.zip"],
            ),
            // The newest stable one is asked for on its own too.
            release(
                "release_20260812",
                false,
                "2026-08-13T02:51:30Z",
                &["rusefi_bundle_mre_f4.zip"],
            ),
        ];
        let now = |s: &str| {
            let list = releases_for(&FirmwareBuild::read(s).unwrap(), &published);
            assert_eq!(list.releases.len(), 2);
            assert_eq!(list.releases[0].kind, ReleaseKind::Stable);
            assert_eq!(list.releases[1].kind, ReleaseKind::Nightly);
            assert!(list.releases[1].bundle.url.ends_with("_autoupdate.zip"));
            [list.releases[0].current, list.releases[1].current]
        };
        assert_eq!(now("rusEFI master.2026.12.24.mre_f4.1"), [false, true]);
        assert_eq!(now("rusEFI master.2026.08.13.mre_f4.1"), [true, false]);
        assert_eq!(now("rusEFI master.2026.12.23.mre_f4.1"), [false, false]);
        // A nightly and a stable release of the same day.
        let same_day = [
            release(
                "2026-08-13",
                true,
                "2026-08-13T00:42:00Z",
                &["rusefi_bundle_mre_f4.zip"],
            ),
            published[1].clone(),
        ];
        let build = FirmwareBuild::read("rusEFI master.2026.08.13.mre_f4.1").unwrap();
        assert!(releases_for(&build, &same_day)
            .releases
            .iter()
            .all(|r| !r.current));
    }

    /// epicEFI's boards have rusEFI's names: neither may get the other's.
    #[test]
    fn epicefi_gets_its_own_builds_and_rusefi_none_of_them() {
        let files = [
            "latest/2026-12-25-epicefi_bundle_uaefi.zip",
            "2026-12-25/BUILD-INFO.txt",
            "2026-12-25/epicefi_bundle_uaefi.zip",
            "2026-12-25/epicefi_bundle_uaefiBIGFUEL.zip",
            "2026-12-25/epicefi_bundle_../../x.zip",
            "2026-12-24/epicefi_bundle_uaefi.zip",
            "2026-12-24/epicefi_bundle_E220.zip",
            "2026-12-24/epicefi_bundle_uaefi-tcu.zip",
            "2026-08-03/rusefi_bundle_uaefi.zip",
            "index.html.bak",
        ]
        .map(str::to_string);
        let published = epicefi_releases(&files, "https://e/firmware");
        let of = |s: &str| releases_for(&FirmwareBuild::read(s).unwrap(), &published);
        let list = of("epicEFI master.2026.12.24.uaefi.1");
        let said: Vec<_> = list
            .releases
            .iter()
            .map(|r| (r.name.as_str(), r.bundle.url.as_str(), r.current))
            .collect();
        assert_eq!(
            said,
            [
                (
                    "epicEFI, 25 December 2026",
                    "https://e/firmware/2026-12-25/epicefi_bundle_uaefi.zip",
                    false
                ),
                (
                    "epicEFI, 24 December 2026",
                    "https://e/firmware/2026-12-24/epicefi_bundle_uaefi.zip",
                    true
                ),
            ]
        );
        assert!(list.releases.iter().all(|r| r.kind == ReleaseKind::Daily));
        let dropped = of("epicEFI master.2026.12.20.E220.1");
        assert_eq!(dropped.releases.len(), 1);
        assert_eq!(
            dropped.newest_without.as_deref(),
            Some("epicEFI, 25 December 2026")
        );
        let spelled = of("epicEFI master.2026.12.24.uaefi_tcu.1");
        assert!(spelled.releases[0].bundle.url.ends_with("_uaefi-tcu.zip"));
        assert!(of("rusEFI master.2026.12.25.uaefi.1").releases.is_empty());

        let many: Vec<String> = (1..=20)
            .map(|d| format!("2026-11-{d:02}/epicefi_bundle_uaefi.zip"))
            .collect();
        let newest = epicefi_releases(&many, "");
        assert_eq!(newest.len(), 8);
        assert_eq!(newest[0].tag_name, "2026-11-20");
    }

    #[test]
    fn epicefis_bundle_gives_its_firmware_and_not_its_source() {
        let board = FirmwareBuild::read("epicEFI master.2026.12.25.uaefi.1").unwrap();
        assert_eq!(board.project, FirmwareProject::EpicEfi);
        let ini = "signature = \"epicEFI master.2026.12.25.uaefi.2\"";
        let as_rusefi = "signature = \"rusEFI master.2026.12.25.uaefi.2\"";
        let files = |first: &'static str| {
            zip(&[
                ("k/rusefi_uaefi.ini", as_rusefi),
                ("k/epicefi_uaefi.ini", first),
                ("k/epicefi.hex", ":00"),
                ("k/epicefi.bin", "all"),
                (
                    "k/firmware/firmware/tunerstudio/tunerstudio.template.ini",
                    "x",
                ),
                ("k/firmware/tools/other.bin", "x"),
            ])
        };
        let dir = tempfile::tempdir().unwrap();
        let taken = unpack(&files(ini), dir.path(), &board).unwrap();
        assert_eq!(taken.definition, dir.path().join("epicefi_uaefi.ini"));
        assert_eq!(taken.dfu, Some(dir.path().join("epicefi.hex")));
        assert_eq!(taken.openblt, None);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);

        let other = "signature = \"epicEFI master.2026.12.25.uaefiBIGFUEL.2\"";
        let dir = tempfile::tempdir().unwrap();
        let why = unpack(&files(other), dir.path(), &board).unwrap_err();
        assert!(why.contains("for an epicEFI uaefiBIGFUEL"), "{why}");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    fn zip(files: &[(&str, &str)]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for (name, text) in files {
            out.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    const INI: &str = "[MegaTune]\n\tsignature\t= \"rusEFI (FOME) release_2612.2026.12.20.proteus_f4.3302999433\"\n";

    #[test]
    fn a_bundle_gives_the_files_for_each_method() {
        let board = FirmwareBuild::read(FOME_F4).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let bundle = zip(&[
            ("fome.release_2612.proteus_f4/fome_proteus_f4.ini", INI),
            ("fome.release_2612.proteus_f4/fome_update.srec", "S0"),
            ("fome.release_2612.proteus_f4/fome_bl.srec", "bootloader"),
            ("fome.release_2612.proteus_f4/fome.bin", "all"),
            ("fome.release_2612.proteus_f4/console.jar", "java"),
        ]);
        let files = unpack(&bundle, dir.path(), &board).unwrap();
        assert_eq!(files.openblt, Some(dir.path().join("fome_update.srec")));
        assert_eq!(files.dfu, Some(dir.path().join("fome.bin")));
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 3);
        assert_eq!(files_in(dir.path()), Some(files.clone()));
        assert!(build_beside(&files.dfu.unwrap())
            .unwrap()
            .same_board(&board));

        // rusEFI's, for a board with no OpenBLT update: the .hex goes first.
        let board = FirmwareBuild::read("rusEFI master.2026.12.24.mre_f7.1").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let bundle = zip(&[
            ("rusefi.hex", ":00"),
            ("rusefi_development_2026-12-24_mre_f7_1_91393b.bin", "all"),
            ("bin/device/openblt_development_mre_f7.bin", "bootloader"),
            (
                "rusefi_mre_f7.ini",
                "signature= \"rusEFI master.2026.12.24.mre_f7.1\" ; x",
            ),
        ]);
        let files = unpack(&bundle, dir.path(), &board).unwrap();
        assert_eq!(files.openblt, None);
        assert_eq!(files.dfu, Some(dir.path().join("rusefi.hex")));
    }

    #[test]
    fn a_bundle_for_another_board_or_with_nothing_in_it_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let refuse = |board: &str, bundle: Vec<u8>| {
            let board = FirmwareBuild::read(board).unwrap();
            let why = unpack(&bundle, dir.path(), &board).unwrap_err();
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0, "{why}");
            why
        };
        let good = [("a/fome_proteus_f4.ini", INI), ("a/fome_update.srec", "S0")];
        let why = refuse("rusEFI (FOME) x.2026.12.20.proteus_f7.1", zip(&good));
        assert!(
            why.contains("for a FOME proteus_f4, not a FOME proteus_f7"),
            "{why}"
        );
        // The same board name in another project.
        let why = refuse("rusEFI master.2026.12.20.proteus_f4.1", zip(&good));
        assert!(why.contains("not a rusEFI proteus_f4"), "{why}");
        assert!(refuse(FOME_F4, zip(&good[1..])).contains("which board"));
        assert!(refuse(FOME_F4, zip(&good[..1])).contains("no firmware file"));
        assert!(refuse(FOME_F4, b"<html>".to_vec()).contains("can't be unpacked"));
        let twice = [good[0], good[1], ("b/other_update.srec", "S0")];
        assert!(refuse(FOME_F4, zip(&twice)).contains("isn't a firmware bundle"));
    }

    /// A path in the archive that climbs out lands in the folder all the same.
    #[test]
    fn a_bundle_cant_write_outside_its_folder() {
        let board = FirmwareBuild::read(FOME_F4).unwrap();
        let outer = tempfile::tempdir().unwrap();
        let dir = outer.path().join("in");
        std::fs::create_dir(&dir).unwrap();
        let bundle = zip(&[("../../a.ini", INI), ("..\\..\\x_update.srec", "S0")]);
        let files = unpack(&bundle, &dir, &board).unwrap();
        assert_eq!(files.openblt, Some(dir.join("x_update.srec")));
        assert_eq!(std::fs::read_dir(outer.path()).unwrap().count(), 1);
    }
}
