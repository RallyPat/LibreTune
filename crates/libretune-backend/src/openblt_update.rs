//! Firmware updates over the ECU's USB serial port, through its OpenBLT
//! bootloader (`libretune_core::openblt`). No other program is needed.
//!
//! The ECU is asked to restart into the bootloader, which comes back as a
//! serial port of its own. It may have another name, so the board is
//! recognised by its USB serial number, the same in both; no other device is
//! ever written to. An ECU left in its bootloader by an update that stopped
//! halfway is found on the project's port without being asked.

use crate::firmware_update::{
    blocking_flash_step, ini_has_command, install_bundled_ini, push_log, release_ecu,
    resolve_bootloader_command, FirmwareUpdateResult,
};
use crate::tune_io::{resolve_controller_command, send_controller_command_bytes};
use crate::{Backend, BackendResult};
use libretune_core::ini::{EcuDefinition, EcuType};
use libretune_core::openblt::{Bootloader, FirmwareImage, OpenBltError, Phase};
use libretune_core::protocol::serial::{configure_port, list_ports_unprobed, open_port, PortInfo};
use libretune_core::protocol::stream::{CommunicationChannel, SerialChannel};
use libretune_core::protocol::ConnectionType;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::time::sleep;

/// The bootloader's speed; over USB any will do.
const BAUD: u32 = 115_200;

/// The USB ids of rusEFI's, FOME's and epicEFI's serial ports (ST's own).
const ST_SERIAL: (u16, u16) = (0x0483, 0x5740);

/// rusEFI's console command to restart into the bootloader. Its definitions
/// have had no command for that since September 2026 (rusefi@2b0e573).
const REBOOT_OPENBLT: &str = "reboot_openblt";

/// Asks a rusEFI whether it has the bootloader: it answers 1.
const HAS_OPENBLT: &[u8] = b"L";

/// How long one port gets to answer as a bootloader.
const ANSWER: Duration = Duration::from_millis(300);

/// The ECU needs a moment to go away before its bootloader comes back.
const RESTART: Duration = if cfg!(test) {
    Duration::ZERO
} else {
    Duration::from_secs(1)
};

/// How long to look for the bootloader: after a restart, and when the ECU
/// should be in it already.
const LOOK_AFTER_RESTART: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 15 });
const LOOK: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 3 });

/// The computer's serial ports; tests put a simulated ECU here.
pub(crate) trait SerialPorts: Send + Sync + 'static {
    fn list(&self) -> Vec<PortInfo>;
    fn open(&self, name: &str) -> Result<Box<dyn CommunicationChannel>, String>;
}

pub(crate) struct SystemPorts;

impl SerialPorts for SystemPorts {
    fn list(&self) -> Vec<PortInfo> {
        list_ports_unprobed()
    }

    fn open(&self, name: &str) -> Result<Box<dyn CommunicationChannel>, String> {
        let mut port = open_port(name, Some(BAUD)).map_err(|e| e.to_string())?;
        configure_port(port.as_mut()).map_err(|e| e.to_string())?;
        Ok(Box::new(SerialChannel::new(port)))
    }
}

/// Whether an ECU with this definition can be updated through OpenBLT.
pub(crate) fn openblt_available(def: &EcuDefinition) -> bool {
    ini_has_command(def, "cmd_openblt") || def.ecu_type == EcuType::RusEFI
}

/// Read the application out of an update file. The error says why it can't
/// be written this way.
pub(crate) fn load_image(path: &Path) -> Result<FirmwareImage, String> {
    let read = || std::fs::read(path).map_err(|e| format!("Couldn't read {}: {e}", path.display()));
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase());
    match ext.as_deref() {
        Some("srec" | "s19") => FirmwareImage::from_srec(&String::from_utf8_lossy(&read()?)),
        Some("bin") => FirmwareImage::from_bin(read()?),
        _ => {
            return Err(
                "OpenBLT takes the release's update file: its name ends in _update.srec.".into(),
            )
        }
    }
    .map_err(|e| e.to_string())
}

/// The ECU to look for among the ports.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Target {
    port: String,
    usb_serial: Option<String>,
}

impl Target {
    /// The ECU on `port`, and its USB serial number while it is there.
    fn on(port: &str, ports: &[PortInfo]) -> Self {
        let usb_serial = ports
            .iter()
            .find(|p| p.name == port)
            .and_then(|p| p.serial_number.clone())
            .filter(|s| !s.trim().is_empty());
        Self {
            port: port.to_string(),
            usb_serial,
        }
    }

    /// The ECU already in its bootloader: on the project's `port`, or, when
    /// that isn't there, the only board of its kind plugged in. Windows goes
    /// on listing the port of a board that is gone, without saying what it
    /// is: such a port must open (`opens`) to be taken for there.
    fn in_bootloader(
        port: Option<&str>,
        ports: &[PortInfo],
        opens: impl FnOnce(&str) -> bool,
    ) -> Result<Self, String> {
        let listed = port.and_then(|n| ports.iter().find(|p| p.name == n));
        if let Some(p) = listed.filter(|p| p.vid.is_some() || opens(&p.name)) {
            return Ok(Self::on(&p.name, ports));
        }
        let mut boards: Vec<&PortInfo> = ports
            .iter()
            .filter(|p| p.vid.zip(p.pid) == Some(ST_SERIAL))
            .collect();
        // A Mac lists each port twice, as cu.… and tty.…
        boards.dedup_by(|a, b| a.serial_number.is_some() && a.serial_number == b.serial_number);
        match boards.as_slice() {
            [one] => Ok(Self::on(&one.name, ports)),
            // Another program may have it.
            [] if listed.is_some() => Ok(Self::on(port.unwrap_or_default(), ports)),
            [] => Err("No ECU was found on USB. Plug it in, and connect to it if it runs.".into()),
            _ => Err(
                "Several boards are plugged in. Leave only the ECU to update, or connect to it \
                 first."
                    .into(),
            ),
        }
    }

    /// Its ports among `ports`, the one it was on first.
    fn among(&self, ports: Vec<PortInfo>) -> Vec<String> {
        let mut names: Vec<String> = ports
            .into_iter()
            .filter(|p| {
                p.name == self.port
                    || self.usb_serial.is_some() && p.serial_number == self.usb_serial
            })
            .map(|p| p.name)
            .collect();
        names.sort_by_key(|n| *n != self.port);
        names
    }
}

/// Look for the bootloader on the ECU's ports for as long as `wait`.
fn find_bootloader(
    ports: &dyn SerialPorts,
    target: &Target,
    wait: Duration,
) -> Result<(String, Bootloader), String> {
    let deadline = Instant::now() + wait;
    let mut seen = false;
    loop {
        for name in target.among(ports.list()) {
            seen = true;
            let Ok(channel) = ports.open(&name) else {
                continue;
            };
            match Bootloader::connect(channel, ANSWER) {
                Ok(bootloader) => return Ok((name, bootloader)),
                // It is a bootloader, but not one this can work with.
                Err(e @ OpenBltError::Refused { .. }) => return Err(e.to_string()),
                Err(_) => {}
            }
        }
        if Instant::now() >= deadline {
            return Err(if seen {
                "No OpenBLT bootloader answered. If the ECU runs, connect to it first; if it \
                 has no OpenBLT bootloader, use DFU. Close any other program using its port."
            } else {
                "The ECU didn't come back on USB. Check the cable, then write again."
            }
            .into());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

impl Backend {
    /// What restarts the connected ECU into its bootloader: its name for the
    /// log, and its bytes.
    async fn openblt_restart(&self) -> Result<(String, Vec<u8>), String> {
        let command = {
            let def = self.definition.lock().await;
            let def = def.as_ref().ok_or("No INI definition loaded")?;
            match resolve_bootloader_command(def, "openblt") {
                Ok(command) => Some(command),
                Err(_) if openblt_available(def) => None,
                Err(e) => return Err(e),
            }
        };
        if let Some(command) = command {
            let bytes = resolve_controller_command(self, &command).await?;
            return Ok((command, bytes));
        }
        // An ECU without the bootloader would ignore the command, and only
        // the wait for it would tell.
        let answer = {
            let mut conn = self.connection.lock().await;
            let conn = conn.as_mut().ok_or("Not connected to ECU")?;
            conn.send_raw_bytes_with_response(HAS_OPENBLT, Duration::from_secs(1))
        };
        if !matches!(answer.as_deref(), Ok([1])) {
            tracing::info!("no OpenBLT bootloader: {answer:?}");
            return Err("This ECU has no OpenBLT bootloader. Use DFU instead.".into());
        }
        // `E` runs a line of its console.
        let bytes = [b"E", REBOOT_OPENBLT.as_bytes()].concat();
        Ok((REBOOT_OPENBLT.into(), bytes))
    }

    /// Write the application in `path` through the ECU's OpenBLT bootloader.
    pub(crate) async fn update_over_openblt(
        &self,
        path: PathBuf,
        ports: Arc<dyn SerialPorts>,
    ) -> BackendResult<FirmwareUpdateResult> {
        let file = path.clone();
        let image = blocking_flash_step(move || load_image(&file)).await?;
        if *self.demo_mode.lock().await {
            return Err("The demo ECU has no firmware to update.".to_string().into());
        }

        let mut log = Vec::new();
        push_log(self, &mut log, "Preparing firmware update…");
        let config = self
            .connection
            .lock()
            .await
            .as_ref()
            .map(|c| c.config().clone());
        let list = {
            let ports = ports.clone();
            blocking_flash_step(move || Ok(ports.list())).await?
        };
        let (target, wait) = if let Some(config) = config {
            if config.connection_type == ConnectionType::Tcp {
                return Err(
                    "OpenBLT updates go over USB. Connect to the ECU with its USB cable instead \
                     of WiFi."
                        .to_string()
                        .into(),
                );
            }
            let (command, bytes) = self.openblt_restart().await?;
            push_log(self, &mut log, format!("Sending {command} to ECU…"));
            send_controller_command_bytes(self, &bytes).await?;
            release_ecu(self).await;
            push_log(self, &mut log, "Waiting for the OpenBLT bootloader…");
            sleep(RESTART).await;
            (Target::on(&config.port_name, &list), LOOK_AFTER_RESTART)
        } else {
            let port = {
                let project = self.current_project.lock().await;
                project
                    .as_ref()
                    .and_then(|p| p.config.connection.port.clone())
            };
            push_log(
                self,
                &mut log,
                "Not connected: looking for an ECU already in its OpenBLT bootloader…",
            );
            let ports = ports.clone();
            let target = blocking_flash_step(move || {
                Target::in_bootloader(port.as_deref(), &list, |name| ports.open(name).is_ok())
            });
            (target.await?, LOOK)
        };

        // The write blocks for its half minute, so it runs on a worker and
        // sends its lines back to be shown as they come.
        let (tell, mut lines) = tokio::sync::mpsc::unbounded_channel::<String>();
        let write = tokio::spawn(blocking_flash_step(move || {
            let (port, bootloader) = find_bootloader(ports.as_ref(), &target, wait)?;
            let _ = tell.send(format!(
                "Found the bootloader on {port}. Writing {} kB at 0x{:08X}…",
                image.size() / 1024,
                image.start()
            ));
            let mut told = (Phase::Erase, 0);
            bootloader
                .update(&image, |phase, percent| {
                    let tenth = (phase, percent / 10);
                    if tenth != told {
                        told = tenth;
                        let what = match phase {
                            Phase::Erase => "Erasing",
                            Phase::Write => "Writing",
                        };
                        let _ = tell.send(format!("{what}: {}%", tenth.1 * 10));
                    }
                })
                .map_err(|e| {
                    format!(
                        "{e} The ECU stays in its bootloader, so you can check the cable and the \
                         file and write again."
                    )
                })
        }));
        while let Some(line) = lines.recv().await {
            push_log(self, &mut log, line);
        }
        write
            .await
            .map_err(|e| format!("The firmware update stopped: {e}"))??;

        let message = "Firmware update complete. The ECU is starting its new firmware.";
        push_log(self, &mut log, message);
        install_bundled_ini(self, &path, &mut log).await;
        Ok(FirmwareUpdateResult {
            success: true,
            log,
            message: message.to_string(),
            should_reconnect: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{load_image, SerialPorts, Target, ST_SERIAL};
    use crate::events::Event;
    use crate::test_fixtures::{connect_simulator, session_with_project, INI_SYMBOLS};
    use crate::testing::RecordingHost;
    use crate::Backend;
    use libretune_core::protocol::serial::{PortInfo, PortKind};
    use libretune_core::protocol::stream::CommunicationChannel;
    use libretune_core::simulator::firmware_file::{application, srec};
    use libretune_core::simulator::{BootloaderSimulator, EcuSimulator};
    use std::path::PathBuf;
    use std::sync::Arc;

    const APP: u32 = 0x0800_8000;

    const INI: &str = r#"
[MegaTune]
signature = "FOME test 1"

[TunerStudio]
signature = "FOME test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1

[ControllerCommands]
cmd_openblt = "Z\x00\xbc\x00\x00"
"#;

    fn port(name: &str, serial: Option<&str>) -> PortInfo {
        PortInfo {
            name: name.into(),
            kind: PortKind::Usb,
            vid: Some(ST_SERIAL.0),
            pid: Some(ST_SERIAL.1),
            manufacturer: None,
            product: None,
            serial_number: serial.map(Into::into),
        }
    }

    /// An entry Windows left behind: a name, and nothing about a device.
    const STALE: &str = "COM5";

    fn stale() -> PortInfo {
        PortInfo {
            kind: PortKind::Unknown,
            vid: None,
            pid: None,
            ..port(STALE, None)
        }
    }

    /// Ports with a simulated ECU on one of them; [`STALE`] can't be opened,
    /// and opening any other fails the test.
    struct FakePorts {
        ports: Vec<PortInfo>,
        ecu_on: &'static str,
        ecu: BootloaderSimulator,
    }

    impl SerialPorts for FakePorts {
        fn list(&self) -> Vec<PortInfo> {
            self.ports.clone()
        }

        fn open(&self, name: &str) -> Result<Box<dyn CommunicationChannel>, String> {
            if name == STALE && self.ecu_on != STALE {
                return Err("The system cannot find the file specified.".into());
            }
            assert_eq!(name, self.ecu_on, "only the ECU's port may be opened");
            Ok(Box::new(self.ecu.channel()))
        }
    }

    struct Bench {
        session: Arc<Backend>,
        host: Arc<RecordingHost>,
        ecu: BootloaderSimulator,
        app: Vec<u8>,
        file: PathBuf,
        _dirs: (tempfile::TempDir, tempfile::TempDir),
    }

    async fn bench() -> Bench {
        bench_of(INI).await
    }

    async fn bench_of(ini: &str) -> Bench {
        let (session, host, project) = session_with_project(ini).await;
        let files = tempfile::tempdir().unwrap();
        let app = application(APP, 50_000);
        let file = files.path().join("fome_update.srec");
        std::fs::write(&file, srec(APP, &app)).unwrap();
        Bench {
            session: Arc::new(session),
            host,
            ecu: BootloaderSimulator::f4(),
            app,
            file,
            _dirs: (project, files),
        }
    }

    impl Bench {
        async fn update(
            &self,
            ports: Vec<PortInfo>,
            ecu_on: &'static str,
        ) -> Result<crate::firmware_update::FirmwareUpdateResult, String> {
            let ecu = self.ecu.clone();
            let ports = Arc::new(FakePorts { ports, ecu_on, ecu });
            self.session
                .update_over_openblt(self.file.clone(), ports)
                .await
                .map_err(|e| e.to_string())
        }

        fn log(&self) -> Vec<String> {
            let line = |e| match e {
                Event::FirmwareUpdateLog(line) => Some(line),
                _ => None,
            };
            self.host.events().into_iter().filter_map(line).collect()
        }
    }

    /// Connected to an ECU on the port "COM3".
    async fn connect(bench: &Bench) -> EcuSimulator {
        let def = bench.session.definition.lock().await.clone().unwrap();
        let ecu = EcuSimulator::from_definition(&def);
        let channel = ecu.channel();
        let config = libretune_core::protocol::ConnectionConfig {
            port_name: "COM3".into(),
            ..Default::default()
        };
        bench
            .session
            .connect_with(config, move |c| c.connect_with_channel(Box::new(channel)))
            .await
            .unwrap();
        ecu
    }

    #[tokio::test]
    async fn a_connected_ecu_is_restarted_written_and_let_go() {
        let _lock = INI_SYMBOLS.lock().await;
        let bench = bench().await;
        let _running = connect(&bench).await;
        let result = bench
            .update(
                vec![port("COM1", Some("other")), port("COM3", None)],
                "COM3",
            )
            .await
            .unwrap();
        assert_eq!(bench.ecu.flash(APP, bench.app.len()), bench.app);
        assert!(bench.ecu.restarted());
        assert!(result.success && result.should_reconnect);
        assert!(bench.session.connection.lock().await.is_none());
        assert_eq!(
            result.log[..4],
            [
                "Preparing firmware update…",
                "Sending cmd_openblt to ECU…",
                "Waiting for the OpenBLT bootloader…",
                "Found the bootloader on COM3. Writing 48 kB at 0x08008000…",
            ]
        );
        assert!(result.log.contains(&"Erasing: 100%".to_string()));
        assert!(result.log.contains(&"Writing: 50%".to_string()));
        assert_eq!(bench.log(), result.log, "shown as it happened");
    }

    #[tokio::test]
    async fn an_ecu_left_in_its_bootloader_is_updated_without_connecting() {
        let _lock = INI_SYMBOLS.lock().await;
        let bench = bench().await;
        bench.ecu.unplug_after(40);
        let error = bench
            .update(vec![port("COM7", Some("A1"))], "COM7")
            .await
            .unwrap_err();
        assert!(
            error.ends_with(
                "The ECU stays in its bootloader, so you can check the cable and the file and \
                 write again."
            ),
            "{error}"
        );
        bench.ecu.plug_in();
        bench
            .update(vec![port("COM7", Some("A1"))], "COM7")
            .await
            .unwrap();
        assert_eq!(bench.ecu.flash(APP, bench.app.len()), bench.app);
    }

    #[tokio::test]
    async fn a_port_windows_left_behind_isnt_taken_for_the_bootloader() {
        let _lock = INI_SYMBOLS.lock().await;
        let mut bench = bench().await;
        {
            let mut project = bench.session.current_project.lock().await;
            project.as_mut().unwrap().config.connection.port = Some(STALE.into());
        }
        bench
            .update(vec![stale(), port("COM6", Some("A1"))], "COM6")
            .await
            .unwrap();
        assert_eq!(bench.ecu.flash(APP, bench.app.len()), bench.app);
        // A port that says as little but opens is the ECU's.
        bench.ecu = BootloaderSimulator::f4();
        bench
            .update(vec![stale(), port("COM6", Some("A1"))], STALE)
            .await
            .unwrap();
        // With nothing else there, it says what may hold the port.
        let error = bench.update(vec![stale()], "").await.unwrap_err();
        assert!(error.contains("Close any other program"), "{error}");
    }

    /// What rusEFI's definitions have been since September 2026: no
    /// `cmd_openblt` (rusefi@2b0e573). It asks and answers in frames.
    fn rusefi_ini() -> String {
        INI.replace("FOME test 1", "rusEFI master.2026.12.29.mre_f4.1")
            .replace(
                "[Constants]\n",
                "[Constants]\nmessageEnvelopeFormat = msEnvelope_1.0\n",
            )
            .replace("cmd_openblt = \"Z\\x00\\xbc", "cmd_dfu = \"Z\\x00\\xba")
    }

    #[tokio::test]
    async fn rusefi_without_the_command_is_restarted_by_its_console() {
        let _lock = INI_SYMBOLS.lock().await;
        let mut bench = bench_of(&rusefi_ini()).await;
        let guidance = bench
            .session
            .get_firmware_update_guidance(None, "openblt".into())
            .await
            .unwrap();
        assert!(guidance.openblt_available && guidance.dfu_available);

        let running = connect(&bench).await;
        running.script_console(&[("reboot_openblt", &[])]);
        // An ECU without the bootloader keeps running, and its connection.
        for answer in [None, Some(false)] {
            if let Some(has) = answer {
                running.says_openblt(has);
            }
            let error = bench.update(vec![port("COM3", None)], "COM3").await;
            let error = error.unwrap_err();
            assert!(error.contains("no OpenBLT bootloader"), "{error}");
            assert!(bench.session.connection.lock().await.is_some());
        }
        assert!(running.console_commands_run().is_empty());

        running.says_openblt(true);
        let result = bench
            .update(vec![port("COM3", None)], "COM3")
            .await
            .unwrap();
        assert_eq!(running.console_commands_run(), ["reboot_openblt"]);
        assert_eq!(result.log[1], "Sending reboot_openblt to ECU…");
        assert_eq!(bench.ecu.flash(APP, bench.app.len()), bench.app);
        // One already in its bootloader needs no command.
        bench.ecu = BootloaderSimulator::f4();
        bench
            .update(vec![port("COM7", Some("A1"))], "COM7")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn nothing_is_written_without_a_bootloader_to_answer() {
        let _lock = INI_SYMBOLS.lock().await;
        let bench = bench().await;
        let before = bench.ecu.flash(APP, 1000);
        bench.ecu.run_application();
        let error = bench.update(vec![port("COM7", None)], "COM7").await;
        assert!(error
            .unwrap_err()
            .starts_with("No OpenBLT bootloader answered."));
        let error = bench.update(vec![], "").await.unwrap_err();
        assert!(error.starts_with("No ECU was found on USB."));
        assert_eq!(bench.ecu.flash(APP, 1000), before);

        *bench.session.demo_mode.lock().await = true;
        assert_eq!(
            bench.update(vec![], "").await.unwrap_err(),
            "The demo ECU has no firmware to update."
        );
    }

    #[tokio::test]
    async fn nothing_connects_while_firmware_is_written() {
        let _lock = INI_SYMBOLS.lock().await;
        let bench = bench().await;
        let running = &bench.session.firmware_update_running;
        running.store(true, std::sync::atomic::Ordering::SeqCst);
        let error = bench
            .session
            .connect_with(Default::default(), |_| panic!("the port was opened"))
            .await
            .err()
            .unwrap();
        assert!(error
            .to_string()
            .starts_with("New firmware is being written"));
        let probe = bench.session.probe_port("COM3".into(), vec![115_200]);
        assert!(matches!(
            probe.await,
            crate::identify::Probe::Failed(why) if why.starts_with("New firmware")
        ));
        running.store(false, std::sync::atomic::Ordering::SeqCst);

        // Nor does a connect that was already waiting for its turn.
        let turn = bench.session.connection_transition.lock().await;
        let session = bench.session.clone();
        let waiting = tokio::spawn(async move {
            let open = |_: &mut _| panic!("the port was opened");
            session.connect_with(Default::default(), open).await.err()
        });
        tokio::task::yield_now().await;
        running.store(true, std::sync::atomic::Ordering::SeqCst);
        drop(turn);
        let error = waiting.await.unwrap().unwrap();
        assert!(error
            .to_string()
            .starts_with("New firmware is being written"));
        running.store(false, std::sync::atomic::Ordering::SeqCst);
        connect_simulator(&bench.session).await;
    }

    #[tokio::test]
    async fn an_update_waits_for_a_connect_under_way() {
        let _lock = INI_SYMBOLS.lock().await;
        let bench = bench().await;
        let connecting = bench.session.connection_transition.lock().await;
        let session = bench.session.clone();
        let file = bench.file.display().to_string();
        // Refused in the end: the demo has no firmware.
        *session.demo_mode.lock().await = true;
        let update = tokio::spawn(async move {
            session
                .update_ecu_firmware(file, "openblt".into(), None)
                .await
        });
        for _ in 0..20 {
            tokio::task::yield_now().await;
        }
        let running = &bench.session.firmware_update_running;
        assert!(!running.load(std::sync::atomic::Ordering::SeqCst));
        drop(connecting);
        assert!(update.await.unwrap().is_err());
        assert!(!running.load(std::sync::atomic::Ordering::SeqCst));
    }

    #[test]
    fn the_ecu_is_followed_by_its_usb_serial_number() {
        let before = [port("COM1", Some("B2")), port("COM3", Some("A1"))];
        let ecu = Target::on("COM3", &before);
        let after = || vec![port("COM1", Some("B2")), port("COM9", Some("A1"))];
        assert_eq!(ecu.among(after()), ["COM9"]);
        let mut both = after();
        both.push(port("COM3", Some("A1")));
        assert_eq!(ecu.among(both), ["COM3", "COM9"], "its old port first");
        // Without a serial number only the name can tell.
        let bridge = Target::on("COM3", &[port("COM3", None), port("COM4", None)]);
        assert_eq!(bridge.among(vec![port("COM4", None)]), Vec::<String>::new());
    }

    #[test]
    fn an_ecu_in_its_bootloader_is_only_picked_when_there_is_no_doubt() {
        let one = [port("COM9", Some("A1"))];
        let pick = |port: Option<&str>, ports: &[PortInfo]| {
            Target::in_bootloader(port, ports, |_| false).map(|t| t.port)
        };
        assert_eq!(pick(Some("COM9"), &one).unwrap(), "COM9");
        assert_eq!(pick(Some("COM3"), &one).unwrap(), "COM9");
        let two = [port("COM8", Some("B2")), port("COM9", Some("A1"))];
        assert_eq!(pick(Some("COM9"), &two).unwrap(), "COM9");
        assert!(pick(Some("COM3"), &two)
            .unwrap_err()
            .starts_with("Several boards"));
        let mac = [
            port("/dev/cu.usbmodem1", Some("A1")),
            port("/dev/tty.usbmodem1", Some("A1")),
        ];
        assert_eq!(pick(None, &mac).unwrap(), "/dev/cu.usbmodem1");
        let mut other = port("COM5", None);
        other.vid = Some(0x1a86);
        assert!(pick(None, &[other]).is_err());
    }

    #[test]
    fn only_update_files_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let hex = dir.path().join("rusefi.hex");
        assert!(load_image(&hex).unwrap_err().contains("_update.srec"));
        let missing = dir.path().join("a.srec");
        assert!(load_image(&missing)
            .unwrap_err()
            .starts_with("Couldn't read"));
        let app = dir.path().join("APP.BIN");
        std::fs::write(&app, application(APP, 100)).unwrap();
        assert_eq!(load_image(&app).unwrap().start(), APP);
    }
}
