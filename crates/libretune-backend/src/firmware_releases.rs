//! The firmware released for the ECU's board: the list from the project's
//! GitHub releases or epicEFI's firmware page, and the download of one of them (core
//! `firmware_releases` picks and unpacks). Downloads are kept in
//! `firmware/<project>/<release>/<board>` in the app's data folder, with the
//! definition that goes with them.

use crate::{Backend, BackendResult};
use libretune_core::firmware_releases::{
    build_beside, epicefi_releases, files_in, releases_for, unpack, BoardReleases, Bundle,
    FirmwareBuild, FirmwareFiles, FirmwareProject, PublishedRelease,
};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// How long a list is good for before it is asked for again. GitHub allows
/// 60 questions an hour.
const FRESH: Duration = Duration::from_secs(30 * 60);

/// How many releases to ask for. rusEFI has one a night.
const RELEASES: usize = 12;

/// The largest bundle to download; rusEFI's full ones are about 125 MB, and
/// epicEFI's 115 MB.
const BUNDLE_MAX: u64 = 300 * 1024 * 1024;

/// A project's releases and when they were read.
pub type ReleaseCache = Option<(FirmwareProject, Instant, Vec<PublishedRelease>)>;

/// Where releases are listed and downloaded from; tests serve their own.
struct Site<'a> {
    api: &'a str,
    downloads: &'a str,
    epicefi: &'a str,
}

const SITE: Site = Site {
    api: "https://api.github.com",
    downloads: "https://github.com",
    epicefi: "https://www.epicefi.com/firmware",
};

impl Site<'_> {
    /// What the addresses of `project`'s bundles start with.
    fn bundles(&self, project: FirmwareProject) -> String {
        match project.repository() {
            Some(repository) => format!("{}/{repository}/releases/download/", self.downloads),
            None => format!("{}/", self.epicefi),
        }
    }
}

/// Who `project`'s releases are asked from, for the user.
fn host(project: FirmwareProject) -> &'static str {
    match project.repository() {
        Some(_) => "GitHub",
        None => "epicEFI's website",
    }
}

/// What there is for the ECU.
#[derive(Debug, Clone)]
pub enum FirmwareChoice {
    /// Why LibreTune has no list for this ECU, for the user.
    NoList(String),
    Releases {
        /// The board, as the ECU or else the project's definition has it.
        build: FirmwareBuild,
        /// The ECU itself said so, just now.
        from_ecu: bool,
        found: BoardReleases,
        /// The releases already downloaded, by tag.
        downloaded: Vec<(String, FirmwareFiles)>,
        /// The project's releases in the browser.
        page: String,
    },
}

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .read_timeout(Duration::from_secs(30))
        .user_agent(concat!("LibreTune/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())
}

async fn ask(
    client: &reqwest::Client,
    host: &str,
    url: String,
) -> Result<reqwest::Response, String> {
    let answer = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("Couldn't reach {host}: {e}"))?;
    if matches!(answer.status().as_u16(), 403 | 429) {
        return Err(format!(
            "{host} has answered too many questions from this network. Try again in an hour, \
             or download the file yourself."
        ));
    }
    answer
        .error_for_status()
        .map_err(|e| format!("{host} didn't have it: {e}"))
}

async fn published(
    site: &Site<'_>,
    project: FirmwareProject,
) -> Result<Vec<PublishedRelease>, String> {
    let client = client()?;
    let host = host(project);
    let unread = |e: reqwest::Error| format!("Couldn't read the releases: {e}");
    let Some(repository) = project.repository() else {
        let answer = ask(&client, host, format!("{}/list.php", site.epicefi)).await?;
        let files: Vec<String> = answer.json().await.map_err(unread)?;
        return Ok(epicefi_releases(&files, site.epicefi));
    };
    let base = format!("{}/repos/{repository}/releases", site.api);
    let mut all: Vec<PublishedRelease> = ask(&client, host, format!("{base}?per_page={RELEASES}"))
        .await?
        .json()
        .await
        .map_err(unread)?;
    if project == FirmwareProject::RusEfi {
        // The newest stable one is further back than the nightlies.
        let latest = ask(&client, host, format!("{base}/latest")).await?;
        all.push(latest.json().await.map_err(unread)?);
    }
    Ok(all)
}

/// Download `bundle`, and check it is what GitHub says it is. epicEFI's has
/// no checksum: its files are checked by the archive's own as they are
/// unpacked.
async fn fetch(
    site: &Site<'_>,
    project: FirmwareProject,
    bundle: &Bundle,
    progress: &(impl Fn(f32) + Send + Sync),
) -> Result<Vec<u8>, String> {
    let refused = || Err("That release's file isn't one LibreTune downloads.".to_string());
    if !bundle.url.starts_with(&site.bundles(project)) {
        return refused();
    }
    let broke = |e: &dyn std::fmt::Display| format!("The download stopped: {e}");
    let mut answer = ask(&client()?, host(project), bundle.url.clone()).await?;
    let Some(size) = bundle.size.or(answer.content_length()) else {
        return Err(broke(&"the server doesn't say how large the file is"));
    };
    if size > BUNDLE_MAX {
        return refused();
    }
    let mut bytes = Vec::with_capacity(size as usize);
    while let Some(chunk) = answer.chunk().await.map_err(|e| broke(&e))? {
        if (bytes.len() + chunk.len()) as u64 > size {
            return Err(broke(&"the file is larger than it should be"));
        }
        bytes.extend_from_slice(&chunk);
        progress(bytes.len() as f32 / size.max(1) as f32);
    }
    if bytes.len() as u64 != size {
        return Err(broke(&"the file isn't complete"));
    }
    if let Some(expected) = &bundle.sha256 {
        let sum = ring::digest::digest(&ring::digest::SHA256, &bytes);
        let sum: String = sum.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        if sum != *expected {
            return Err(
                "The download doesn't match GitHub's checksum, so it wasn't kept. Try \
                        again."
                    .into(),
            );
        }
    }
    Ok(bytes)
}

impl Backend {
    fn firmware_folder(&self) -> PathBuf {
        self.app_data_dir().join("firmware")
    }

    fn release_folder(&self, build: &FirmwareBuild, tag: &str) -> PathBuf {
        self.firmware_folder()
            .join(build.project.slug())
            .join(tag)
            .join(&build.board)
    }

    /// The signature of the connected ECU, else of the project's
    /// definition; and whether the ECU itself said it.
    async fn ecu_signature(&self) -> (Option<String>, bool) {
        let connection = self.connection.lock().await;
        let said = connection
            .as_ref()
            .and_then(|c| c.signature())
            .map(str::to_string);
        drop(connection);
        if said.is_some() {
            return (said, true);
        }
        let definition = self.definition.lock().await;
        (definition.as_ref().map(|d| d.signature.clone()), false)
    }

    /// The releases with a build for the ECU's board. `again` asks
    /// even if the last answer is fresh.
    pub async fn firmware_releases(&self, again: bool) -> BackendResult<FirmwareChoice> {
        Ok(self.releases_at(&SITE, again).await?)
    }

    async fn releases_at(&self, site: &Site<'_>, again: bool) -> Result<FirmwareChoice, String> {
        let (signature, from_ecu) = self.ecu_signature().await;
        let build = match FirmwareBuild::read(signature.as_deref().unwrap_or_default()) {
            Ok(build) => build,
            Err(why) => return Ok(FirmwareChoice::NoList(why)),
        };
        let mut cache = self.firmware_release_cache.lock().await;
        let fresh = matches!(&*cache, Some((project, at, _))
            if *project == build.project && at.elapsed() < FRESH);
        if again || !fresh {
            let list = published(site, build.project).await?;
            *cache = Some((build.project, Instant::now(), list));
        }
        let list = cache.as_ref().map_or(&[][..], |(_, _, list)| list);
        let found = releases_for(&build, list);
        let downloaded = found
            .releases
            .iter()
            .filter_map(|r| {
                Some((
                    r.tag.clone(),
                    files_in(&self.release_folder(&build, &r.tag))?,
                ))
            })
            .collect();
        Ok(FirmwareChoice::Releases {
            from_ecu,
            found,
            downloaded,
            page: build.project.page(),
            build,
        })
    }

    /// Download the release `tag` for the ECU's board and unpack what an
    /// update needs. `progress` hears how much is here, 0 to 1. Nothing is
    /// written to the ECU.
    pub async fn download_firmware(
        &self,
        tag: String,
        progress: impl Fn(f32) + Send + Sync,
    ) -> BackendResult<FirmwareFiles> {
        Ok(self.download_at(&SITE, &tag, progress).await?)
    }

    async fn download_at(
        &self,
        site: &Site<'_>,
        tag: &str,
        progress: impl Fn(f32) + Send + Sync,
    ) -> Result<FirmwareFiles, String> {
        // Listed again, so it is for the ECU as it is now.
        let FirmwareChoice::Releases { build, found, .. } = self.releases_at(site, false).await?
        else {
            return Err("There is no firmware list for this ECU.".into());
        };
        let release = found
            .releases
            .iter()
            .find(|r| r.tag == tag)
            .ok_or_else(|| format!("{tag} has no build for {}.", build.a_board()))?;
        let folder = self.release_folder(&build, tag);
        if let Some(files) = files_in(&folder) {
            return Ok(files);
        }
        let bytes = fetch(site, build.project, &release.bundle, &progress).await?;
        let unpacked = tokio::task::spawn_blocking(move || {
            // Beside its place, then moved there whole.
            let parent = folder.parent().ok_or("No folder to keep it in")?;
            let saved = |e: std::io::Error| format!("Couldn't save the firmware: {e}");
            std::fs::create_dir_all(parent).map_err(saved)?;
            let new = tempfile::tempdir_in(parent).map_err(saved)?;
            unpack(&bytes, new.path(), &build)?;
            if folder.exists() {
                std::fs::remove_dir_all(&folder).map_err(saved)?;
            }
            std::fs::rename(new.path(), &folder).map_err(saved)?;
            files_in(&folder).ok_or_else(|| "Couldn't read the unpacked firmware.".to_string())
        });
        unpacked.await.map_err(|e| e.to_string())?
    }

    /// The files of the download that `file` is from, for the other method;
    /// `None` for a file from elsewhere.
    pub fn downloaded_with(&self, file: &Path) -> Option<FirmwareFiles> {
        file.starts_with(self.firmware_folder())
            .then(|| files_in(file.parent()?))
            .flatten()
    }

    /// Why a downloaded `file` can't go on this ECU: it is for another
    /// board, as after connecting to a different one. Files from elsewhere
    /// don't say which board they are for.
    pub(crate) async fn wrong_board(&self, file: &Path) -> Option<String> {
        if !file.starts_with(self.firmware_folder()) {
            return None;
        }
        let Some(firmware) = build_beside(file) else {
            return Some("This download is incomplete. Download it again.".into());
        };
        // Recovery needs no project: then there is nothing to compare with.
        let ecu = self.ecu_signature().await.0?;
        match FirmwareBuild::read(&ecu) {
            Ok(ecu) if ecu.same_board(&firmware) => None,
            Ok(ecu) => Some(format!(
                "This firmware is for {}, and the ECU is {}. Written to it, the ECU might not \
                 start.",
                firmware.a_board(),
                ecu.a_board()
            )),
            Err(_) => Some(format!(
                "This firmware is for {}, and the ECU isn't one.",
                firmware.a_board()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{FirmwareChoice, Site};
    use crate::testing::RecordingHost;
    use crate::Backend;
    use std::collections::HashMap;
    use std::io::{Read as _, Write as _};
    use std::sync::{Arc, Mutex};

    /// A stand-in for GitHub on this machine: `pages` by path, and what was
    /// asked for.
    struct Hub {
        url: String,
        pages: Arc<Mutex<HashMap<String, Vec<u8>>>>,
        asked: Arc<Mutex<Vec<String>>>,
    }

    impl Hub {
        fn open() -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}", listener.local_addr().unwrap());
            let pages: Arc<Mutex<HashMap<String, Vec<u8>>>> = Arc::default();
            let asked: Arc<Mutex<Vec<String>>> = Arc::default();
            let (serving, hearing) = (pages.clone(), asked.clone());
            std::thread::spawn(move || {
                for to in listener.incoming() {
                    let Ok(mut to) = to else { return };
                    let (mut request, mut byte) = (Vec::new(), [0]);
                    while !request.ends_with(b"\r\n\r\n") && to.read(&mut byte).unwrap_or(0) == 1 {
                        request.push(byte[0]);
                    }
                    let request = String::from_utf8_lossy(&request).into_owned();
                    let path = request.split(' ').nth(1).unwrap_or_default().to_string();
                    let page = serving.lock().unwrap().get(&path).cloned();
                    hearing.lock().unwrap().push(path);
                    let (status, body) = match page {
                        Some(body) => ("200 OK", body),
                        None => ("404 Not Found", Vec::new()),
                    };
                    let head = format!(
                        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    );
                    let _ = to.write_all(head.as_bytes());
                    let _ = to.write_all(&body);
                }
            });
            Self { url, pages, asked }
        }

        fn site(&self) -> Site<'_> {
            Site {
                api: &self.url,
                downloads: &self.url,
                epicefi: &self.url,
            }
        }

        fn put(&self, path: &str, body: Vec<u8>) {
            self.pages.lock().unwrap().insert(path.into(), body);
        }

        /// One FOME release with `bundle` for the proteus_f4, under `sum`.
        fn release(&self, bundle: &[u8], sum: &str) {
            let file = "/FOME-Tech/fome-fw/releases/download/r1/fome_bundle_proteus_f4.zip";
            self.put(file, bundle.to_vec());
            let list = serde_json::json!([{
                "tag_name": "r1", "name": "One", "html_url": "https://example.invalid/r1",
                "published_at": "2026-12-20T02:43:43Z",
                "assets": [{
                    "name": "fome_bundle_proteus_f4.zip", "size": bundle.len(),
                    "browser_download_url": format!("{}{file}", self.url),
                    "digest": format!("sha256:{sum}"),
                }],
            }]);
            self.put(
                "/repos/FOME-Tech/fome-fw/releases?per_page=12",
                list.to_string().into_bytes(),
            );
        }
    }

    fn signature(board: &str) -> String {
        format!("rusEFI (FOME) release_2612.2026.12.20.{board}.3302999433")
    }

    async fn load(session: &Backend, signature: &str) {
        let ini = format!("[MegaTune]\nsignature = \"{signature}\"\n");
        let mut def = libretune_core::ini::EcuDefinition::from_str(&ini).unwrap();
        def.signature = signature.into();
        *session.definition.lock().await = Some(def);
    }

    /// A stored (not packed) zip, written by hand: name and contents.
    fn zip(files: &[(&str, &str)]) -> Vec<u8> {
        let (mut out, mut index) = (Vec::new(), Vec::new());
        for (name, text) in files {
            let at = out.len() as u32;
            let mut crc = !0u32;
            for b in text.bytes() {
                crc ^= u32::from(b);
                for _ in 0..8 {
                    crc = (crc >> 1) ^ (0xEDB8_8320 & (crc & 1).wrapping_neg());
                }
            }
            let mut common = vec![10, 0, 0, 0, 0, 0, 0, 0, 0x21, 0];
            for n in [!crc, text.len() as u32, text.len() as u32] {
                common.extend(n.to_le_bytes());
            }
            common.extend((name.len() as u16).to_le_bytes());
            common.extend([0, 0]);
            out.extend(b"PK\x03\x04");
            out.extend(&common);
            out.extend(name.bytes().chain(text.bytes()));
            index.extend(b"PK\x01\x02\x0a\x00");
            index.extend(&common);
            index.extend([0; 10]);
            index.extend(at.to_le_bytes());
            index.extend(name.bytes());
        }
        let (at, n) = (out.len() as u32, files.len() as u16);
        out.extend(&index);
        out.extend(b"PK\x05\x06\0\0\0\0");
        out.extend(n.to_le_bytes());
        out.extend(n.to_le_bytes());
        out.extend((index.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend([0, 0]);
        out
    }

    fn bundle(board: &str) -> Vec<u8> {
        let ini = format!("signature = \"{}\"\n", signature(board));
        zip(&[
            ("a/fome.ini", &ini),
            ("a/fome_update.srec", "S0"),
            ("a/fome.bin", "all"),
        ])
    }

    fn sum(bytes: &[u8]) -> String {
        let sum = ring::digest::digest(&ring::digest::SHA256, bytes);
        sum.as_ref().iter().map(|b| format!("{b:02x}")).collect()
    }

    #[tokio::test]
    async fn a_release_is_listed_downloaded_once_and_kept() {
        let session = Backend::new(RecordingHost::new());
        load(&session, &signature("proteus_f4")).await;
        let hub = Hub::open();
        let bytes = bundle("proteus_f4");
        hub.release(&bytes, &sum(&bytes));

        let site = hub.site();
        let list = |again| session.releases_at(&site, again);
        let FirmwareChoice::Releases {
            build,
            from_ecu,
            found,
            downloaded,
            ..
        } = list(false).await.unwrap()
        else {
            panic!("no list");
        };
        assert_eq!((build.board.as_str(), from_ecu), ("proteus_f4", false));
        assert_eq!(found.releases.len(), 1);
        assert!(downloaded.is_empty());

        let heard = Mutex::new(0.0f32);
        let files = session
            .download_at(&hub.site(), "r1", |f| *heard.lock().unwrap() = f)
            .await
            .unwrap();
        assert_eq!(*heard.lock().unwrap(), 1.0);
        let update = files.openblt.clone().unwrap();
        assert_eq!(std::fs::read(&update).unwrap(), b"S0");
        assert!(update.starts_with(session.app_data_dir().join("firmware")));
        // Again: from the disk, and nothing half-made is left beside it.
        let again = session
            .download_at(&hub.site(), "r1", |_| ())
            .await
            .unwrap();
        assert_eq!(again, files);
        let kept = update.parent().unwrap().parent().unwrap();
        assert_eq!(std::fs::read_dir(kept).unwrap().count(), 1);
        assert_eq!(hub.asked.lock().unwrap().len(), 2, "one list, one file");
        let FirmwareChoice::Releases { downloaded, .. } = list(true).await.unwrap() else {
            panic!("no list");
        };
        assert_eq!(downloaded, [("r1".to_string(), files.clone())]);
        assert_eq!(session.downloaded_with(&update), Some(files));
        let own = session.app_data_dir().join("fome.bin");
        assert_eq!(session.downloaded_with(&own), None);
        assert_eq!(
            hub.asked.lock().unwrap().len(),
            3,
            "asked again when told to"
        );
        assert!(session
            .download_at(&hub.site(), "r2", |_| ())
            .await
            .unwrap_err()
            .contains("no build for a FOME proteus_f4"));
    }

    #[tokio::test]
    async fn a_download_that_isnt_what_it_should_be_is_not_kept() {
        let session = Backend::new(RecordingHost::new());
        load(&session, &signature("proteus_f4")).await;
        let good = bundle("proteus_f4");
        let other = bundle("proteus_f7");
        for (bytes, sum, why) in [
            (&good, "0".repeat(64), "checksum"),
            (&other, sum(&other), "for a FOME proteus_f7"),
        ] {
            let hub = Hub::open();
            hub.release(bytes, &sum);
            *session.firmware_release_cache.lock().await = None;
            let error = session
                .download_at(&hub.site(), "r1", |_| ())
                .await
                .unwrap_err();
            assert!(error.contains(why), "{error}");
            assert!(!session
                .app_data_dir()
                .join("firmware/fome/r1/proteus_f4")
                .exists());
        }
        // A file from anywhere but the project's own releases.
        let hub = Hub::open();
        hub.release(&good, &sum(&good));
        *session.firmware_release_cache.lock().await = None;
        let elsewhere = Site {
            api: &hub.url,
            downloads: "https://github.com",
            epicefi: &hub.url,
        };
        let error = session
            .download_at(&elsewhere, "r1", |_| ())
            .await
            .unwrap_err();
        assert!(error.contains("isn't one LibreTune downloads"), "{error}");
    }

    #[tokio::test]
    async fn epicefis_builds_come_from_its_own_page() {
        let session = Backend::new(RecordingHost::new());
        load(&session, "epicEFI master.2026.12.24.uaefi.1").await;
        let hub = Hub::open();
        hub.put(
            "/list.php",
            br#"["2026-12-25/epicefi_bundle_uaefi.zip", "2026-12-24/epicefi_bundle_uaefi.zip"]"#
                .to_vec(),
        );
        let bundle = zip(&[
            (
                "k/epicefi_uaefi.ini",
                "signature = \"epicEFI master.2026.12.25.uaefi.1\"\n",
            ),
            ("k/epicefi.hex", ":00"),
        ]);
        hub.put("/2026-12-25/epicefi_bundle_uaefi.zip", bundle);
        let heard = Mutex::new(0.0f32);
        let files = session
            .download_at(&hub.site(), "2026-12-25", |f| *heard.lock().unwrap() = f)
            .await
            .unwrap();
        assert_eq!(*heard.lock().unwrap(), 1.0, "the size came with the file");
        assert_eq!(files.openblt, None);
        let kept = session
            .app_data_dir()
            .join("firmware/epicefi/2026-12-25/uaefi");
        assert_eq!(files.dfu, Some(kept.join("epicefi.hex")));
        assert_eq!(session.wrong_board(&kept.join("epicefi.hex")).await, None);

        // The day before isn't there: said by its own name, not GitHub's.
        let error = session
            .download_at(&hub.site(), "2026-12-24", |_| ())
            .await
            .unwrap_err();
        assert!(
            error.starts_with("epicEFI's website didn't have it"),
            "{error}"
        );

        // A rusEFI on the same board is another firmware.
        load(&session, "rusEFI master.2026.12.24.uaefi.1").await;
        let why = session
            .wrong_board(&kept.join("epicefi.hex"))
            .await
            .unwrap();
        assert!(why.contains("the ECU is a rusEFI uaefi"), "{why}");
    }

    #[tokio::test]
    async fn speeduino_is_told_why_there_is_no_list() {
        let session = Backend::new(RecordingHost::new());
        let hub = Hub::open();
        load(&session, "speeduino 202501.6").await;
        match session.releases_at(&hub.site(), false).await.unwrap() {
            FirmwareChoice::NoList(said) => assert!(said.contains("FOME, rusEFI"), "{said}"),
            other => panic!("{other:?}"),
        }
        assert!(hub.asked.lock().unwrap().is_empty());
        // And GitHub failing is an error, to try again.
        load(&session, &signature("proteus_f4")).await;
        let error = session.releases_at(&hub.site(), false).await.unwrap_err();
        assert!(error.contains("GitHub"), "{error}");
    }

    /// Downloaded for one board, then another ECU is on the cable.
    #[tokio::test]
    async fn a_download_for_another_board_isnt_written() {
        let session = Backend::new(RecordingHost::new());
        load(&session, &signature("proteus_f4")).await;
        let hub = Hub::open();
        let bytes = bundle("proteus_f4");
        hub.release(&bytes, &sum(&bytes));
        let files = session
            .download_at(&hub.site(), "r1", |_| ())
            .await
            .unwrap();
        let file = files.dfu.unwrap();
        assert_eq!(session.wrong_board(&file).await, None);
        load(&session, &signature("proteus_f7")).await;
        let why = session.wrong_board(&file).await.unwrap();
        assert!(
            why.contains("for a FOME proteus_f4, and the ECU is a FOME proteus_f7"),
            "{why}"
        );
        for method in ["dfu", "openblt"] {
            let refused = session
                .update_ecu_firmware(file.display().to_string(), method.into(), None)
                .await
                .unwrap_err()
                .to_string();
            assert_eq!(refused, why);
            let guidance = session
                .get_firmware_update_guidance(Some(file.display().to_string()), method.into())
                .await
                .unwrap();
            assert_eq!(guidance.problem.as_ref(), Some(&why));
        }
        let recovery = session
            .recover_ecu_firmware_dfu("boot.bin".into(), file.display().to_string(), None, true)
            .await;
        assert_eq!(recovery.unwrap_err().to_string(), why);
        *session.definition.lock().await = None;
        assert_eq!(session.wrong_board(&file).await, None);
        // The user's own file is the user's business.
        let own = session.app_data_dir().join("own.hex");
        std::fs::write(&own, ":00").unwrap();
        assert_eq!(session.wrong_board(&own).await, None);
    }
}
