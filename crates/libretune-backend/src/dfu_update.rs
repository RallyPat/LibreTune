//! Firmware updates and recovery over DFU, the USB loader in every STM32's
//! ROM. LibreTune writes the flash itself (`libretune_core::dfu`). Where the
//! system doesn't let it open the board, STM32CubeProgrammer or dfu-util is
//! used when it is installed.
//!
//! A chip in DFU mode doesn't say which board it is on, so only one may be
//! plugged in, and none before the ECU is asked to restart.

use crate::dfu_usb::DfuPorts;
use crate::firmware_update::{
    blocking_flash_step, firmware_extension, flash_with_tool, install_bundled_ini, push_log,
    release_ecu, resolve_bin_address, resolve_bootloader_command, FirmwareUpdateResult,
};
use crate::tune_io::{resolve_controller_command, send_controller_command_bytes};
use crate::{Backend, BackendResult};
use libretune_core::dfu::{self, DfuImage, DfuPort, Phase};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How long to look for the board: after the ECU was asked to restart, and
/// when it should be in DFU mode already.
const LOOK_AFTER_RESTART: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 15 });
const LOOK: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 3 });

/// The system may still be setting the board up when it is first seen.
const OPEN_FOR: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 2000 });

const SEVERAL: &str = "Several boards are in DFU mode. Leave only the ECU plugged in.";

/// A file to write, and where a raw `.bin` goes.
pub(crate) type DfuFile = (PathBuf, Option<u32>);

/// Read a firmware file; `address` is a `.bin`'s. The error names the file.
pub(crate) fn load_dfu_image(path: &Path, address: Option<u32>) -> Result<DfuImage, String> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let data = std::fs::read(path).map_err(|e| format!("Couldn't read {name}: {e}"))?;
    DfuImage::read(&firmware_extension(path), data, address).map_err(|e| format!("{name}: {e}"))
}

enum Board {
    Open(Box<dyn DfuPort>),
    /// It is there, but can't be opened from here, and why.
    NoAccess(String),
}

/// Look for the board for as long as `wait`.
fn find_board(ports: &dyn DfuPorts, wait: Duration, missing: &str) -> Result<Board, String> {
    let deadline = Instant::now() + wait;
    let mut seen = None;
    loop {
        match ports.count()? {
            0 if Instant::now() >= deadline => return Err(missing.into()),
            0 => {}
            1 => {
                let first = *seen.get_or_insert_with(Instant::now);
                match ports.open() {
                    Ok(port) => return Ok(Board::Open(port)),
                    Err(why) if first.elapsed() >= OPEN_FOR => return Ok(Board::NoAccess(why)),
                    Err(_) => {}
                }
            }
            _ => return Err(SEVERAL.into()),
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

impl Backend {
    /// Write the firmware in `path` over DFU. A connected ECU is asked to
    /// restart into it; otherwise a board in DFU mode is looked for, where an
    /// update that stopped halfway leaves it until its power goes.
    pub(crate) async fn update_over_dfu(
        &self,
        path: PathBuf,
        bin_address: Option<u32>,
        ports: Arc<dyn DfuPorts>,
    ) -> BackendResult<FirmwareUpdateResult> {
        let file = path.clone();
        let image = blocking_flash_step(move || load_dfu_image(&file, bin_address)).await?;
        if *self.demo_mode.lock().await {
            return Err("The demo ECU has no firmware to update.".to_string().into());
        }
        let command = {
            let def = self.definition.lock().await;
            let def = def.as_ref().ok_or("No INI definition loaded")?;
            resolve_bootloader_command(def, "dfu")?
        };

        let mut log = Vec::new();
        push_log(self, &mut log, "Preparing firmware update…");
        let connected = self.connection.lock().await.is_some();
        let (wait, missing) = if connected {
            let there = {
                let ports = ports.clone();
                blocking_flash_step(move || ports.count()).await?
            };
            if there > 0 {
                return Err(
                    "Another board is in DFU mode already. Unplug it, so that only the ECU is \
                     written to."
                        .to_string()
                        .into(),
                );
            }
            let bytes = resolve_controller_command(self, &command).await?;
            push_log(self, &mut log, format!("Sending {command} to ECU…"));
            send_controller_command_bytes(self, &bytes).await?;
            release_ecu(self).await;
            push_log(self, &mut log, "Waiting for the board in DFU mode…");
            (
                LOOK_AFTER_RESTART,
                "The ECU didn't come back in DFU mode. Check that it is connected with its USB \
                 cable, unplug it and plug it back in, then try again.",
            )
        } else {
            push_log(
                self,
                &mut log,
                "Not connected: looking for a board already in DFU mode…",
            );
            (
                LOOK,
                "No board in DFU mode was found. If the ECU runs, connect to it first. If it \
                 doesn't, put it in DFU mode by hand, usually by holding its PROG button while \
                 you power it.",
            )
        };

        let files = vec![(path.clone(), bin_address)];
        self.write_over_dfu(&mut log, image, false, files, wait, missing, ports)
            .await?;

        let message = "Firmware update complete. Power-cycle the ECU, then reconnect and verify the new firmware version.";
        push_log(self, &mut log, message);
        install_bundled_ini(self, &path, &mut log).await;
        Ok(FirmwareUpdateResult {
            success: true,
            log,
            message: message.to_string(),
            should_reconnect: false,
        })
    }

    /// Write a bootloader and an application, or one file that holds both,
    /// to a board put in DFU mode by hand.
    pub(crate) async fn recover_over_dfu(
        &self,
        bootloader: PathBuf,
        app: PathBuf,
        app_address: Option<String>,
        erase_all: bool,
        ports: Arc<dyn DfuPorts>,
    ) -> BackendResult<FirmwareUpdateResult> {
        let is_bin = |p: &Path| firmware_extension(p) == "bin";
        let app_address = is_bin(&app)
            .then(|| resolve_bin_address(&app, app_address.as_deref()))
            .transpose()?;
        let mut image = load_dfu_image(&app, app_address)?;
        let mut files: Vec<DfuFile> = vec![(app.clone(), app_address)];
        if !image.starts_the_chip() {
            if bootloader.as_os_str().is_empty() {
                return Err(
                    "This file holds only the application. Choose the bootloader file too."
                        .to_string()
                        .into(),
                );
            }
            let address = is_bin(&bootloader)
                .then(|| resolve_bin_address(&bootloader, Some("0x08000000")))
                .transpose()?;
            let boot = load_dfu_image(&bootloader, address)?;
            if !boot.starts_the_chip() {
                return Err(format!(
                    "The bootloader file is for 0x{:08X}, not for the start of the flash. Is it \
                     an application?",
                    boot.start()
                )
                .into());
            }
            image = boot.with(image).map_err(|e| e.to_string())?;
            files.insert(0, (bootloader, address));
        }

        let mut log = Vec::new();
        push_log(
            self,
            &mut log,
            if files.len() == 1 {
                "Starting DFU recovery (the file holds the bootloader and the application)…"
            } else {
                "Starting DFU recovery (bootloader and application)…"
            },
        );
        let missing = "No board in DFU mode was found. Put it in DFU mode by hand, usually by \
                       holding its PROG button while you power it.";
        self.write_over_dfu(&mut log, image, erase_all, files, LOOK, missing, ports)
            .await?;

        let message = "Recovery flash complete. Disconnect USB, power-cycle the ECU, then reconnect in normal mode.";
        push_log(self, &mut log, message);
        install_bundled_ini(self, &app, &mut log).await;
        Ok(FirmwareUpdateResult {
            success: true,
            log,
            message: message.to_string(),
            should_reconnect: false,
        })
    }

    /// Find the board, and write `image` to it; with another program, which
    /// is given `files`, when the board can't be opened from here.
    #[allow(clippy::too_many_arguments)]
    async fn write_over_dfu(
        &self,
        log: &mut Vec<String>,
        image: DfuImage,
        erase_all: bool,
        files: Vec<DfuFile>,
        wait: Duration,
        missing: &'static str,
        ports: Arc<dyn DfuPorts>,
    ) -> Result<(), String> {
        let board = blocking_flash_step(move || find_board(ports.as_ref(), wait, missing)).await?;
        let mut port = match board {
            Board::Open(port) => port,
            Board::NoAccess(why) => return flash_with_tool(self, log, files, erase_all, why).await,
        };
        push_log(
            self,
            log,
            format!(
                "Found the board. Writing {} kB at 0x{:08X}…",
                image.size() / 1024,
                image.start()
            ),
        );
        // The write takes a minute or so: it runs on a worker, and sends its
        // lines back to be shown as they come.
        let (tell, mut lines) = tokio::sync::mpsc::unbounded_channel::<String>();
        let write = tokio::spawn(blocking_flash_step(move || {
            let mut told = (Phase::Erase, 0);
            dfu::update(port.as_mut(), &image, erase_all, |phase, percent| {
                let tenth = (phase, percent / 10);
                if tenth != told {
                    told = tenth;
                    let what = match phase {
                        Phase::Erase => "Erasing",
                        Phase::Write => "Writing",
                        Phase::Check => "Checking",
                    };
                    let _ = tell.send(format!("{what}: {}%", tenth.1 * 10));
                }
            })
            .map_err(|e| {
                let next = if e.flash_changed {
                    "The new firmware isn't complete, so the ECU can't start yet. If it kept \
                     its power, write again. If not, first put it in DFU mode by hand, usually \
                     by holding its PROG button while you power it."
                } else {
                    "Nothing on the board was changed. Unplug it and plug it back in to start it."
                };
                format!("{e} {next}")
            })
        }));
        while let Some(line) = lines.recv().await {
            push_log(self, log, line);
        }
        write
            .await
            .map_err(|e| format!("The firmware update stopped: {e}"))?
    }
}

#[cfg(test)]
mod tests {
    use crate::dfu_usb::DfuPorts;
    use crate::events::Event;
    use crate::test_fixtures::{connect_simulator, session_with_project, INI_SYMBOLS};
    use crate::testing::RecordingHost;
    use crate::Backend;
    use libretune_core::dfu::DfuPort;
    use libretune_core::simulator::firmware_file::{application, hex, srec};
    use libretune_core::simulator::DfuSimulator;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    const START: u32 = 0x0800_0000;
    const APP: u32 = 0x0800_8000;

    const INI: &str = r#"
[MegaTune]
signature = "rusEFI master.2026.09.02 test"

[TunerStudio]
signature = "rusEFI master.2026.09.02 test"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1

[ControllerCommands]
cmd_dfu = "Z\x00\xba\x00\x00"
"#;

    /// The boards in DFU mode each time they are counted; the last stays.
    struct Usb {
        chip: DfuSimulator,
        counts: Vec<usize>,
        asked: AtomicUsize,
        refuses: Option<&'static str>,
    }

    impl Usb {
        fn with(chip: &DfuSimulator, counts: &[usize]) -> Arc<Self> {
            Arc::new(Self {
                chip: chip.clone(),
                counts: counts.to_vec(),
                asked: AtomicUsize::new(0),
                refuses: None,
            })
        }

        fn refusing(chip: &DfuSimulator, why: &'static str) -> Arc<Self> {
            Arc::new(Self {
                refuses: Some(why),
                chip: chip.clone(),
                counts: vec![1],
                asked: AtomicUsize::new(0),
            })
        }
    }

    impl DfuPorts for Usb {
        fn count(&self) -> Result<usize, String> {
            let n = self.asked.fetch_add(1, Ordering::SeqCst);
            Ok(self.counts[n.min(self.counts.len() - 1)])
        }

        fn open(&self) -> Result<Box<dyn DfuPort>, String> {
            match self.refuses {
                Some(why) => Err(why.into()),
                None => Ok(Box::new(self.chip.port())),
            }
        }
    }

    fn file(dir: &Path, name: &str, data: impl AsRef<[u8]>) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, data).unwrap();
        path
    }

    async fn update(session: &Backend, path: &Path, usb: Arc<Usb>) -> Result<Vec<String>, String> {
        let path = path.display().to_string();
        let done = session
            .update_firmware_on(path, "dfu".into(), None, usb)
            .await;
        done.map(|r| r.log).map_err(|e| e.to_string())
    }

    fn told(host: &RecordingHost) -> Vec<String> {
        let line = |e| match e {
            Event::FirmwareUpdateLog(line) => Some(line),
            _ => None,
        };
        host.events().into_iter().filter_map(line).collect()
    }

    #[tokio::test]
    async fn a_connected_ecu_is_restarted_written_and_checked() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(INI).await;
        let session = Arc::new(session);
        let _ecu = connect_simulator(&session).await;
        let bundle = tempfile::tempdir().unwrap();
        let firmware = application(START, 50_000);
        let path = file(bundle.path(), "rusefi.bin", &firmware);
        let newer = INI.replace("2026.09.02", "2026.12.01");
        file(bundle.path(), "rusefi.ini", newer);

        let chip = DfuSimulator::f4();
        // None before the ECU is asked, one after.
        let log = update(&session, &path, Usb::with(&chip, &[0, 1]))
            .await
            .unwrap();
        assert_eq!(chip.flash(START, firmware.len()), firmware);
        assert!(chip.started());
        assert_eq!(
            log[..4],
            [
                "Preparing firmware update…",
                "Sending cmd_dfu to ECU…",
                "Waiting for the board in DFU mode…",
                "Found the board. Writing 48 kB at 0x08000000…",
            ]
        );
        for line in ["Erasing: 100%", "Writing: 50%", "Checking: 100%"] {
            assert!(log.iter().any(|l| l == line), "{line}: {log:?}");
        }
        assert!(log[log.len() - 2].starts_with("Firmware update complete. Power-cycle"));
        assert!(log[log.len() - 1].starts_with("Copied rusefi.ini"));
        assert_eq!(told(&host), log, "each line as it happened");
        assert!(session.connection.lock().await.is_none());
        assert_eq!(
            session.definition.lock().await.as_ref().unwrap().signature,
            "rusEFI master.2026.12.01 test"
        );
    }

    #[tokio::test]
    async fn another_board_in_dfu_mode_is_never_written() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(INI).await;
        let session = Arc::new(session);
        let _ecu = connect_simulator(&session).await;
        let files = tempfile::tempdir().unwrap();
        let path = file(files.path(), "a.bin", application(START, 5000));
        let chip = DfuSimulator::f4();
        let e = update(&session, &path, Usb::with(&chip, &[1])).await;
        assert!(e.unwrap_err().starts_with("Another board is in DFU mode"));
        assert!(
            session.connection.lock().await.is_some(),
            "the ECU wasn't restarted"
        );
        let e = update(&session, &path, Usb::with(&chip, &[0, 2])).await;
        assert!(e.unwrap_err().starts_with("Several boards"));
        assert!(chip.erased().is_empty());
    }

    #[tokio::test]
    async fn an_ecu_put_in_dfu_mode_from_the_menu_is_the_one_written() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, host, _dir) = session_with_project(INI).await;
        let session = Arc::new(session);
        let _ecu = connect_simulator(&session).await;
        // Over WiFi or a serial adapter no port goes away to tell.
        session
            .execute_controller_command("cmd_dfu".into())
            .await
            .unwrap();
        assert!(session.connection.lock().await.is_none());
        let released = |e: &Event| *e == Event::EcuReleased;
        assert_eq!(host.events().iter().filter(|e| released(e)).count(), 1);
        let files = tempfile::tempdir().unwrap();
        let firmware = application(START, 5000);
        let path = file(files.path(), "a.bin", &firmware);
        let chip = DfuSimulator::f4();
        update(&session, &path, Usb::with(&chip, &[1]))
            .await
            .unwrap();
        assert_eq!(chip.flash(START, firmware.len()), firmware);
    }

    #[tokio::test]
    async fn a_stopped_update_goes_on_without_a_connection() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(INI).await;
        let files = tempfile::tempdir().unwrap();
        let firmware = application(START, 50_000);
        let path = file(files.path(), "a.hex", hex(START, &firmware));
        let chip = DfuSimulator::f4();
        chip.unplug_after(60);
        let e = update(&session, &path, Usb::with(&chip, &[1]))
            .await
            .unwrap_err();
        assert!(e.contains("went away") && e.contains("write again"), "{e}");
        chip.plug_in();
        let log = update(&session, &path, Usb::with(&chip, &[1])).await;
        assert!(log.unwrap()[1].starts_with("Not connected: looking"));
        assert_eq!(chip.flash(START, firmware.len()), firmware);

        // An application for a chip without a bootloader changes nothing.
        let blank = DfuSimulator::f4();
        let app = file(files.path(), "a.srec", srec(APP, &application(APP, 5000)));
        let e = update(&session, &app, Usb::with(&blank, &[1]))
            .await
            .unwrap_err();
        assert!(e.contains("only the application") && e.contains("Nothing on the board"));
        // Nor does the demo.
        *session.demo_mode.lock().await = true;
        let e = update(&session, &path, Usb::with(&blank, &[1])).await;
        assert!(e.unwrap_err().contains("demo"));
        assert!(blank.erased().is_empty());
    }

    #[tokio::test]
    async fn a_board_that_cant_be_opened_says_what_helps() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(INI).await;
        let files = tempfile::tempdir().unwrap();
        // No other program is installed here.
        let _none = crate::firmware_update::tests::FakeTools::in_dir(files.path());
        let path = file(files.path(), "a.bin", application(START, 5000));
        let usb = Usb::refusing(&DfuSimulator::f4(), "Add the rule.");
        assert_eq!(
            update(&session, &path, usb).await.unwrap_err(),
            "Add the rule."
        );
    }

    #[tokio::test]
    async fn a_recovery_writes_the_bootloader_and_the_application() {
        let _lock = INI_SYMBOLS.lock().await;
        let session = Backend::new(RecordingHost::new());
        let files = tempfile::tempdir().unwrap();
        let dir = files.path();
        let boot = file(dir, "openblt.bin", application(START, 3000));
        let app = file(dir, "app.hex", hex(APP, &application(APP, 5000)));
        let app_bin = file(dir, "app.bin", application(APP, 5000));
        let whole = file(dir, "whole.hex", hex(START, &application(START, 9000)));
        let recover = |boot: &Path, app: &Path, chip: &DfuSimulator, erase| {
            let (boot, app) = (boot.display().to_string(), app.display().to_string());
            let usb = Usb::with(chip, &[1]);
            let session = &session;
            async move {
                let done = session
                    .recover_firmware_on(boot, app, None, erase, usb)
                    .await;
                done.map(|r| r.log).map_err(|e| e.to_string())
            }
        };
        let chip = DfuSimulator::f7();
        let log = recover(&boot, &app, &chip, true).await.unwrap();
        assert_eq!(
            log[0],
            "Starting DFU recovery (bootloader and application)…"
        );
        assert_eq!(chip.flash(START, 3000), application(START, 3000));
        assert_eq!(chip.flash(APP, 5000), application(APP, 5000));
        assert_eq!(
            chip.flash(0x080C_0000, 4),
            [0xFF; 4],
            "all of it was erased"
        );

        // A file that holds both needs no other, and the other isn't written.
        let none = Path::new("");
        for boot in [none, &boot] {
            let chip = DfuSimulator::f7();
            recover(boot, &whole, &chip, false).await.unwrap();
            assert_eq!(chip.flash(START, 9000), application(START, 9000));
        }

        let chip = DfuSimulator::f7();
        for (boot, app, why) in [
            (none, &app, "Choose the bootloader file too"),
            (&app_bin, &app, "app.bin is built to start at 0x08008000"),
            (&app, &app_bin, "The bootloader file is for 0x08008000"),
            (Path::new("/none/b.bin"), &app, "Couldn't read b.bin"),
            (Path::new("/none/b.hex"), &app, "Couldn't read b.hex"),
            (&boot, &PathBuf::from("/none/a.hex"), "Couldn't read a.hex"),
        ] {
            let e = recover(boot, app, &chip, false).await.unwrap_err();
            assert!(e.contains(why), "{e}");
        }
        assert!(chip.erased().is_empty());
        let usb = Usb::with(&chip, &[0]);
        let whole = whole.display().to_string();
        let e = session.recover_firmware_on(String::new(), whole, None, false, usb);
        assert!(e.await.unwrap_err().to_string().contains("PROG button"));
    }
}
