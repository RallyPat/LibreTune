//! Settings › About's "Install and restart": fetch the newer release's file
//! for the way this copy was installed, check its signature, and put it in
//! this copy's place, at once or when the app quits. The replacing itself is
//! `cargo-packager-updater`'s, the other half of the tool that makes the
//! installers; a portable .exe is ours (`replace_running`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cargo_packager_updater::{Config, Update, UpdateFormat};
use libretune_core::updates::{Installer, Release, PUBLIC_KEY};

use crate::{Backend, BackendResult};

/// Where this copy is and how it got there.
#[derive(Debug, Clone, PartialEq)]
pub struct Installed {
    pub installer: Installer,
    /// What an update replaces: the .app, the .AppImage, the portable .exe,
    /// or on Windows the folder the installer works on.
    pub path: PathBuf,
}

/// What [`installed`] looks at, apart from the program's own path.
#[derive(Debug, Default)]
struct Around {
    /// Set by a running AppImage: its file, and where it is mounted.
    appimage: Option<PathBuf>,
    appdir: Option<PathBuf>,
    /// Windows: the setup .exe leaves an uninstaller beside the program.
    uninstaller: bool,
    program_files: Option<PathBuf>,
    /// The program is where cargo puts what it builds: not a copy to replace.
    built_here: bool,
}

/// How this copy was installed; `None` when an update can't replace it (a
/// .deb, a build from source).
pub fn installed() -> Option<Installed> {
    // It can't change while the program runs, and is asked on every redraw.
    static FOUND: std::sync::OnceLock<Option<Installed>> = std::sync::OnceLock::new();
    FOUND.get_or_init(look_around).clone()
}

fn look_around() -> Option<Installed> {
    let exe = std::env::current_exe().ok()?;
    let var = |name| std::env::var_os(name).map(PathBuf::from);
    let around = Around {
        appimage: var("APPIMAGE"),
        appdir: var("APPDIR"),
        uninstaller: exe.with_file_name("uninstall.exe").is_file(),
        program_files: var("ProgramFiles"),
        // cargo marks its target folder with this file.
        built_here: exe
            .ancestors()
            .skip(1)
            .any(|dir| dir.join("CACHEDIR.TAG").is_file()),
    };
    installed_as(system(), &exe, &around)
}

fn installed_as(system: &str, exe: &Path, around: &Around) -> Option<Installed> {
    let found = |installer, path: &Path| {
        Some(Installed {
            installer,
            path: path.to_path_buf(),
        })
    };
    match system {
        "darwin" => {
            let macos = exe.parent()?;
            let app = macos.parent()?.parent()?;
            // macOS runs a freshly downloaded app from a read-only copy
            // until it is moved: replacing that would do nothing.
            let translocated = app
                .components()
                .any(|c| c.as_os_str() == "AppTranslocation");
            let bundle = macos.ends_with("Contents/MacOS")
                && app.extension().is_some_and(|e| e == "app")
                && !translocated;
            bundle.then(|| found(Installer::App, app))?
        }
        "linux" => {
            // A program started from another AppImage (a terminal) inherits
            // its variables, so the mount has to hold this very program.
            let (file, mount) = (around.appimage.as_ref()?, around.appdir.as_ref()?);
            exe.starts_with(mount)
                .then(|| found(Installer::AppImage, file))?
        }
        "windows" => {
            let folder = exe.parent()?;
            if around.uninstaller {
                found(Installer::Nsis, folder)
            } else if around
                .program_files
                .as_ref()
                .is_some_and(|p| folder.starts_with(p))
            {
                found(Installer::Msi, folder)
            } else if around.built_here {
                None
            } else {
                found(Installer::Portable, exe)
            }
        }
        _ => None,
    }
}

/// This system as the feed calls it.
fn system() -> &'static str {
    if cfg!(target_os = "macos") {
        "darwin"
    } else {
        std::env::consts::OS
    }
}

/// Whether [`Backend::download_update`] has something for this copy.
pub fn can_install(release: &Release) -> bool {
    installed().is_some_and(|i| {
        release
            .package(system(), std::env::consts::ARCH, i.installer)
            .is_some()
    })
}

/// A downloaded update whose signature is right, ready to install.
pub struct ReadyUpdate {
    update: Update,
    bytes: Vec<u8>,
    installer: Installer,
}

impl std::fmt::Debug for ReadyUpdate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadyUpdate")
            .field("version", &self.update.version)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

impl ReadyUpdate {
    /// Put it in this copy's place, then give what to start again. On
    /// Windows this doesn't return: the installer needs the app closed, so it
    /// ends the process and starts the new version itself. Everything must be
    /// saved before.
    pub fn install(self: Arc<Self>) -> BackendResult<PathBuf> {
        let path = &self.update.extract_path;
        let failed = |e: String| format!("Couldn't replace {}: {e}", path.display());
        if self.installer == Installer::Portable {
            replace_running(path, &self.bytes).map_err(|e| failed(e.to_string()))?;
        } else {
            self.update
                .install(self.bytes.clone())
                .map_err(|e| failed(e.to_string()))?;
        }
        Ok(path.clone())
    }

    /// Whether [`Self::install_quietly`] can: without an administrator's
    /// password, so never an .msi.
    pub fn installs_quietly(&self) -> bool {
        let folder = self.update.extract_path.parent();
        match self.installer {
            Installer::Msi => false,
            Installer::Nsis => true,
            _ => folder.is_some_and(|f| tempfile::tempfile_in(f).is_ok()),
        }
    }

    /// Put it in this copy's place as the app quits, asking nothing and
    /// starting nothing. The next start is the new version.
    pub fn install_quietly(self: Arc<Self>) -> BackendResult<()> {
        if !self.installs_quietly() {
            return Err("This copy needs an administrator to replace it".into());
        }
        if self.installer == Installer::Nsis {
            return Ok(run_setup(&self.bytes)?);
        }
        self.install().map(|_| ())
    }

    pub fn version(&self) -> &str {
        &self.update.version
    }

    pub fn installer(&self) -> Installer {
        self.installer
    }
}

/// Run the setup .exe without a window; it waits for nothing here. (The
/// updater's own way starts the app again afterwards.)
#[cfg(windows)]
fn run_setup(bytes: &[u8]) -> Result<(), String> {
    use std::io::Write as _;
    let failed = |e: std::io::Error| format!("Couldn't start the installer: {e}");
    let mut file = tempfile::Builder::new()
        .prefix("LibreTune-setup")
        .suffix(".exe")
        .tempfile()
        .map_err(failed)?;
    file.write_all(bytes).map_err(failed)?;
    let (file, path) = file.keep().map_err(|e| failed(e.error))?;
    drop(file);
    std::process::Command::new(path)
        .arg("/S")
        .spawn()
        .map(|_| ())
        .map_err(failed)
}

#[cfg(not(windows))]
fn run_setup(_: &[u8]) -> Result<(), String> {
    Err("Only Windows has a setup .exe".into())
}

/// Where the portable .exe being replaced goes: Windows lets a running
/// program be renamed, not deleted.
fn aside(exe: &Path) -> PathBuf {
    exe.with_extension("old")
}

/// Put `bytes` in the place of the running program at `exe`. The new file is
/// written whole beside it first, so a full disk leaves the old one alone.
fn replace_running(exe: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write as _;
    let folder = exe.parent().unwrap_or(Path::new("."));
    let mut new = tempfile::NamedTempFile::new_in(folder)?;
    new.write_all(bytes)?;
    new.as_file().sync_all()?;
    let old = aside(exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(exe, &old)?;
    if let Err(e) = new.persist(exe) {
        std::fs::rename(&old, exe)?;
        return Err(e.error);
    }
    Ok(())
}

/// Delete the portable .exe an update replaced. Called at start; one still
/// closing is left for the next.
pub fn clear_replaced() {
    if let Some(Installed {
        installer: Installer::Portable,
        path,
    }) = installed()
    {
        let _ = std::fs::remove_file(aside(&path));
    }
}

fn ready(
    release: &Release,
    current: String,
    to: Installed,
    key: &str,
    progress: impl Fn(f32) + Send + 'static,
) -> Result<ReadyUpdate, String> {
    let package = release
        .package(system(), std::env::consts::ARCH, to.installer)
        .ok_or("This release has no file for this computer")?;
    let update = Update {
        config: Config {
            pubkey: key.to_string(),
            ..Config::default()
        },
        body: None,
        current_version: current,
        version: release.version.clone(),
        date: None,
        target: system().to_string(),
        extract_path: to.path,
        download_url: package
            .url
            .parse()
            .map_err(|e| format!("The release feed's address didn't read: {e}"))?,
        signature: package.signature.clone(),
        // Of the whole download, so a stalled one ends some time.
        timeout: Some(std::time::Duration::from_secs(15 * 60)),
        headers: Default::default(),
        format: match to.installer {
            Installer::App => UpdateFormat::App,
            Installer::AppImage => UpdateFormat::AppImage,
            // Only downloaded and checked by the updater (see `install`).
            Installer::Nsis | Installer::Portable => UpdateFormat::Nsis,
            Installer::Msi => UpdateFormat::Wix,
        },
    };
    let had = std::cell::Cell::new(0u64);
    let shown = std::cell::Cell::new(0u64);
    let bytes = update
        .download_extended(
            |n, total| {
                had.set(had.get() + n as u64);
                if let Some(total) = total.filter(|t| *t > 0) {
                    // Once per percent, not once per packet.
                    let percent = had.get() * 100 / total;
                    if percent > shown.replace(percent) {
                        progress((percent as f32 / 100.).min(1.));
                    }
                }
            },
            || {},
        )
        .map_err(|e| format!("Couldn't download the update: {e}"))?;
    Ok(ReadyUpdate {
        update,
        bytes,
        installer: to.installer,
    })
}

impl Backend {
    /// Fetch the file that updates this copy (at version `current`) to
    /// `release` and check its signature. `progress` hears how much is here,
    /// 0 to 1. Nothing is replaced yet: see [`ReadyUpdate::install`].
    pub async fn download_update(
        &self,
        release: Release,
        current: String,
        progress: impl Fn(f32) + Send + 'static,
    ) -> BackendResult<ReadyUpdate> {
        let to = installed().ok_or("This copy can't be updated in place")?;
        // The updater waits for the network on its own thread.
        let ready =
            tokio::task::spawn_blocking(move || ready(&release, current, to, PUBLIC_KEY, progress))
                .await
                .map_err(|e| e.to_string())??;
        Ok(ready)
    }
}

#[cfg(test)]
mod tests {
    use super::{aside, installed_as, replace_running, Around, Installed, Installer};
    use std::path::{Path, PathBuf};

    fn as_on(system: &str, exe: &str, around: Around) -> Option<(Installer, PathBuf)> {
        installed_as(system, Path::new(exe), &around)
            .map(|Installed { installer, path }| (installer, path))
    }

    #[test]
    fn a_mac_app_is_its_bundle_and_a_bare_program_is_not() {
        assert_eq!(
            as_on(
                "darwin",
                "/Applications/LibreTune.app/Contents/MacOS/libretune",
                Around::default()
            ),
            Some((Installer::App, "/Applications/LibreTune.app".into()))
        );
        assert_eq!(
            as_on("darwin", "/src/target/release/libretune", Around::default()),
            None
        );
        // Still where it was downloaded to: macOS runs a read-only copy.
        assert_eq!(
            as_on(
                "darwin",
                "/private/var/folders/x/AppTranslocation/1/d/LibreTune.app/Contents/MacOS/libretune",
                Around::default()
            ),
            None
        );
    }

    #[test]
    fn an_appimage_is_its_file_and_a_deb_is_not_ours_to_replace() {
        let image = || Around {
            appimage: Some("/home/a/LibreTune.AppImage".into()),
            appdir: Some("/tmp/.mount_Libre1".into()),
            ..Around::default()
        };
        assert_eq!(
            as_on("linux", "/tmp/.mount_Libre1/usr/bin/libretune", image()),
            Some((Installer::AppImage, "/home/a/LibreTune.AppImage".into()))
        );
        assert_eq!(
            as_on("linux", "/usr/bin/libretune", Around::default()),
            None
        );
        // The .deb started from a terminal that is itself an AppImage.
        assert_eq!(as_on("linux", "/usr/bin/libretune", image()), None);
    }

    #[test]
    fn on_windows_the_uninstaller_tells_setup_from_msi_from_portable() {
        // Slashes that read as folders wherever the test runs.
        let program_files = || Some(PathBuf::from("C:/Program Files"));
        assert_eq!(
            as_on(
                "windows",
                "C:/Users/a/AppData/Local/LibreTune/libretune.exe",
                Around {
                    uninstaller: true,
                    program_files: program_files(),
                    ..Around::default()
                }
            )
            .map(|f| f.0),
            Some(Installer::Nsis)
        );
        assert_eq!(
            as_on(
                "windows",
                "C:/Program Files/LibreTune/libretune.exe",
                Around {
                    program_files: program_files(),
                    ..Around::default()
                }
            )
            .map(|f| f.0),
            Some(Installer::Msi)
        );
        assert_eq!(
            as_on(
                "windows",
                "C:/Users/a/Downloads/LibreTune-portable.exe",
                Around {
                    program_files: program_files(),
                    ..Around::default()
                }
            ),
            Some((
                Installer::Portable,
                "C:/Users/a/Downloads/LibreTune-portable.exe".into()
            ))
        );
        assert_eq!(
            as_on(
                "windows",
                "C:/src/target/release/libretune.exe",
                Around {
                    built_here: true,
                    ..Around::default()
                }
            ),
            None
        );
    }

    #[test]
    fn a_portable_copy_is_swapped_and_the_old_one_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("LibreTune-portable.exe");
        std::fs::write(&exe, "old").unwrap();
        // Left behind by an earlier update.
        std::fs::write(aside(&exe), "older").unwrap();
        replace_running(&exe, b"new").unwrap();
        assert_eq!(std::fs::read(&exe).unwrap(), b"new");
        assert_eq!(std::fs::read(aside(&exe)).unwrap(), b"old");
        // Nothing half-written stays in the folder.
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 2);
    }

    /// Replacing a copy, with a tiny signed "app" served from this machine.
    /// (Windows' half runs an installer and ends the process.)
    #[cfg(unix)]
    mod in_place {
        use crate::update_install::{ready, system, Installed, ReadyUpdate};
        use libretune_core::updates::{Installer, Package, Release};
        use std::io::{Read as _, Write as _};
        use std::path::{Path, PathBuf};
        use std::sync::{Arc, Mutex};

        const FILE: &[u8] = include_bytes!("../test-data/update/LibreTune.app.tar.gz");
        const SIGNATURE: &str = include_str!("../test-data/update/LibreTune.app.tar.gz.sig");
        const KEY: &str = include_str!("../test-data/update/test-key.pub");

        /// Serve `body` once on this machine; the address ends in `name`.
        fn serve(body: Vec<u8>, name: &str) -> String {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!("http://{}/{name}", listener.local_addr().unwrap());
            std::thread::spawn(move || {
                let (mut to, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") && to.read(&mut byte).unwrap() == 1 {
                    request.push(byte[0]);
                }
                let head = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = to.write_all(head.as_bytes());
                let _ = to.write_all(&body);
            });
            url
        }

        /// What this system replaces, put in `dir` as an old version.
        fn old_copy(dir: &Path) -> (Installed, PathBuf) {
            let (installer, path, program) = if cfg!(target_os = "macos") {
                let app = dir.join("LibreTune.app");
                let program = app.join("Contents/MacOS/libretune");
                (Installer::App, app, program)
            } else {
                let file = dir.join("LibreTune.AppImage");
                (Installer::AppImage, file.clone(), file)
            };
            std::fs::create_dir_all(program.parent().unwrap()).unwrap();
            std::fs::write(&program, "the old version").unwrap();
            (Installed { installer, path }, program)
        }

        fn download(
            body: Vec<u8>,
            to: Installed,
            progress: impl Fn(f32) + Send + 'static,
        ) -> Result<ReadyUpdate, String> {
            let name = match to.installer {
                Installer::App => "LibreTune.app.tar.gz",
                _ => "LibreTune.AppImage",
            };
            let package = Package {
                url: serve(body, name),
                signature: SIGNATURE.trim().into(),
            };
            let release = Release {
                version: "0.3.0".into(),
                notes: None,
                date: None,
                packages: [(format!("{}-{}", system(), std::env::consts::ARCH), package)].into(),
            };
            ready(&release, "0.2.0".into(), to, KEY.trim(), progress)
        }

        #[test]
        fn a_signed_update_takes_the_old_copys_place() {
            let dir = tempfile::tempdir().unwrap();
            let (to, program) = old_copy(dir.path());
            let path = to.path.clone();
            let heard = Arc::new(Mutex::new(Vec::new()));
            let hears = heard.clone();
            let update =
                download(FILE.to_vec(), to, move |f| hears.lock().unwrap().push(f)).unwrap();
            assert_eq!(heard.lock().unwrap().last(), Some(&1.0));
            // Downloading alone changes nothing.
            assert_eq!(
                std::fs::read_to_string(&program).unwrap(),
                "the old version"
            );

            assert_eq!(Arc::new(update).install().unwrap(), path);
            let now = std::fs::read(&program).unwrap();
            if cfg!(target_os = "macos") {
                assert_eq!(now, b"the new version\n");
            } else {
                // An AppImage is replaced by the download as it is.
                assert_eq!(now, FILE);
            }
        }

        #[test]
        fn quitting_installs_what_was_downloaded() {
            let dir = tempfile::tempdir().unwrap();
            let (to, program) = old_copy(dir.path());
            let update = download(FILE.to_vec(), to, |_| {}).unwrap();
            assert_eq!(update.version(), "0.3.0");
            assert!(update.installs_quietly());
            Arc::new(update).install_quietly().unwrap();
            assert_ne!(std::fs::read(&program).unwrap(), b"the old version");
        }

        #[test]
        fn a_file_that_was_tampered_with_is_refused() {
            let dir = tempfile::tempdir().unwrap();
            let (to, program) = old_copy(dir.path());
            let mut body = FILE.to_vec();
            *body.last_mut().unwrap() ^= 1;
            let refused = download(body, to, |_| {}).unwrap_err();
            assert!(refused.contains("download the update"), "{refused}");
            assert_eq!(
                std::fs::read_to_string(&program).unwrap(),
                "the old version"
            );
        }
    }
}
