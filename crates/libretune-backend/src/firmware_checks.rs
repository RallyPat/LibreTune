//! What is checked before firmware is written: that it is for this board, and
//! that the engine stands still. The firmware of another board, or a restart
//! into the bootloader while driving, is the kind of mistake that can't be
//! undone from the driver's seat.

use crate::signature::compare_signatures;
use crate::types::SignatureMatchType;
use crate::Backend;
use std::path::Path;

/// The project and board a signature names: the rusEFI family writes
/// `rusEFI (FOME) main.2026.12.20.proteus_f4.3302999433`.
#[derive(Debug, PartialEq, Eq)]
struct Board {
    /// "rusefi", "fome" or "epicefi": they use each other's board names.
    project: &'static str,
    name: String,
}

impl Board {
    fn read(signature: &str) -> Option<Self> {
        let (brand, build) = signature.trim().rsplit_once(' ')?;
        let parts: Vec<&str> = build.split('.').collect();
        let [_, year, month, day, name, _] = parts[..] else {
            return None;
        };
        let digits = |s: &str, len| s.len() == len && s.bytes().all(|b| b.is_ascii_digit());
        let plain = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        if !digits(year, 4) || !digits(month, 2) || !digits(day, 2) || name.is_empty() {
            return None;
        }
        let brand = brand.to_ascii_lowercase();
        let project = ["fome", "epicefi", "rusefi"]
            .into_iter()
            .find(|p| brand.contains(p))?;
        name.bytes().all(plain).then(|| Board {
            project,
            name: name.to_ascii_lowercase(),
        })
    }

    /// "FOME's proteus_f4".
    fn said(&self) -> String {
        let project = match self.project {
            "fome" => "FOME",
            "epicefi" => "epicEFI",
            _ => "rusEFI",
        };
        format!("{project}'s {}", self.name)
    }
}

/// Whether a definition with `signature` can take the place of the one with
/// `current`: for the same board when both name one, else for the same kind
/// of ECU.
pub(crate) fn definition_fits(signature: &str, current: &str) -> bool {
    match (Board::read(signature), Board::read(current)) {
        (Some(new), Some(now)) => new == now,
        _ => !matches!(
            compare_signatures(signature, current),
            SignatureMatchType::Mismatch
        ),
    }
}

/// The signature a definition file gives, without loading it.
pub(crate) fn signature_of(ini: &Path) -> Option<String> {
    let text = std::fs::read(ini).ok()?;
    String::from_utf8_lossy(&text).lines().find_map(|line| {
        let value = line.trim().strip_prefix("signature")?.trim_start();
        let value = value.strip_prefix('=')?.trim_start().strip_prefix('"')?;
        Some(value.split('"').next()?.to_string())
    })
}

/// The signature the ECU will answer with once `firmware` is on it: the
/// rusEFI family's firmware holds it as plain text. `None` when the file
/// doesn't say.
pub(crate) fn signature_in(firmware: &Path) -> Option<String> {
    let bytes = std::fs::read(firmware).ok()?;
    let is_hex = firmware
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("hex"));
    let bytes = if is_hex { hex_data(&bytes) } else { bytes };
    // The projects' own names, as their signatures start.
    ["rusEFI ", "epicEFI ", "FOME "].iter().find_map(|start| {
        let start = start.as_bytes();
        bytes
            .windows(start.len())
            .enumerate()
            .filter(|(_, w)| *w == start)
            .find_map(|(at, _)| {
                let text = bytes[at..].iter().take(120);
                let text: String = text
                    .take_while(|b| b.is_ascii_graphic() || **b == b' ')
                    .map(|b| char::from(*b))
                    .collect();
                Board::read(&text).map(|_| text)
            })
    })
}

fn board_of(firmware: &Path) -> Option<Board> {
    Board::read(&signature_in(firmware)?)
}

/// The data of an Intel HEX file's records, one after the other.
fn hex_data(file: &[u8]) -> Vec<u8> {
    let nibble = |b: u8| char::from(b).to_digit(16).map(|d| d as u8);
    let mut data = Vec::new();
    for line in file.split(|b| *b == b'\n') {
        let Some(digits) = line.trim_ascii().strip_prefix(b":") else {
            continue;
        };
        let record: Vec<u8> = digits
            .as_chunks::<2>()
            .0
            .iter()
            .map_while(|[high, low]| Some(nibble(*high)? << 4 | nibble(*low)?))
            .collect();
        // Length, address, type 0 (data), then the data and a checksum.
        if let [len, _, _, 0, rest @ ..] = &record[..] {
            data.extend(rest.iter().take(usize::from(*len)));
        }
    }
    data
}

impl Backend {
    /// Why `firmware` must not be written: it is for another board than this
    /// ECU, or than the open project's when none is connected.
    pub(crate) async fn check_firmware_board(&self, firmware: &Path) -> Result<(), String> {
        let connected = {
            let conn = self.connection.lock().await;
            conn.as_ref()
                .and_then(|c| c.signature())
                .and_then(Board::read)
        };
        let (whose, ours) = match connected {
            Some(board) => ("this ECU is", Some(board)),
            None => {
                let def = self.definition.lock().await;
                let board = def.as_ref().and_then(|d| Board::read(&d.signature));
                ("the open project is for", board)
            }
        };
        let path = firmware.to_path_buf();
        let theirs = tokio::task::spawn_blocking(move || board_of(&path))
            .await
            .unwrap_or_default();
        match (ours, theirs) {
            (Some(ours), Some(theirs)) if ours.name != theirs.name => Err(format!(
                "This firmware is for {}, and {whose} {}. Firmware for another board can \
                 leave an ECU unable to start, so nothing was written.",
                theirs.said(),
                ours.said()
            )),
            _ => Ok(()),
        }
    }

    /// Refuses while the connected ECU says the engine turns: the update
    /// restarts it into its bootloader, and the engine stops with it.
    pub(crate) async fn check_engine_stopped_for_firmware(&self) -> Result<(), String> {
        let Ok(live) = self.get_realtime_data().await else {
            return Ok(());
        };
        let rpm = live.iter().find(|(k, _)| k.eq_ignore_ascii_case("rpm"));
        match rpm {
            Some((_, rpm)) if *rpm > 0.0 => Err(format!(
                "The engine is running ({rpm:.0} rpm). Stop it first: the update restarts the \
                 ECU, and the engine would cut out."
            )),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{board_of, definition_fits, signature_of, Board};
    use crate::test_fixtures::{connect_simulator, parse, session_with_project, INI_SYMBOLS};
    use crate::Backend;
    use libretune_core::simulator::EngineMode;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::Duration;

    const PROTEUS: &str = "rusEFI (FOME) main.2026.12.20.proteus_f4.3302999433";
    const MRE: &str = "rusEFI (FOME) main.2026.12.20.mre_f4.2935165749";

    /// A firmware file with `signature` somewhere in it, as `.bin` or `.hex`.
    fn firmware(dir: &Path, name: &str, signature: &str) -> PathBuf {
        let mut image = vec![0xA5u8; 500];
        image.extend(b"rusEFI Console\0");
        image.extend(signature.as_bytes());
        image.extend([0u8; 90]);
        let path = dir.join(name);
        if name.ends_with(".hex") {
            // The checksum isn't read.
            let mut text = String::from(":020000040800F2\r\n");
            for (i, row) in image.chunks(16).enumerate() {
                text += &format!(":{:02X}{:04X}00", row.len(), i * 16);
                text.extend(row.iter().map(|b| format!("{b:02X}")));
                text += "00\r\n";
            }
            std::fs::write(&path, text + ":00000001FF\r\n").unwrap();
        } else {
            std::fs::write(&path, image).unwrap();
        }
        path
    }

    #[test]
    fn a_signature_names_its_board() {
        let board = |s| Board::read(s).map(|b| b.said());
        assert_eq!(board(PROTEUS).as_deref(), Some("FOME's proteus_f4"));
        assert_eq!(
            board("rusEFI master.2024.02.08.proteus_f7.2515080028").as_deref(),
            Some("rusEFI's proteus_f7")
        );
        assert_eq!(
            board("epicEFI dev.2026.09.12.alphax-8chan_f7.134812558").as_deref(),
            Some("epicEFI's alphax-8chan_f7")
        );
        for none in ["speeduino 202504-dev", "rusEFI master.2026.01.08", ""] {
            assert_eq!(board(none), None, "{none}");
        }
    }

    #[test]
    fn only_a_definition_for_the_same_board_fits() {
        let newer = PROTEUS.replace("2026.12.20", "2027.01.03");
        assert!(definition_fits(&newer, PROTEUS));
        assert!(!definition_fits(MRE, PROTEUS));
        // epicEFI uses rusEFI's board names, with other settings.
        let epic = "epicEFI main.2026.12.20.proteus_f4.1";
        assert!(!definition_fits(epic, PROTEUS));
        // Without boards to go by, the kind of ECU.
        assert!(definition_fits("speeduino 202504", "speeduino 202501"));
        assert!(!definition_fits("MS3 Format 0233.003", "speeduino 202501"));
    }

    #[test]
    fn a_firmware_file_says_its_board() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["fome.bin", "fome.hex", "fome.dfu"] {
            let file = firmware(dir.path(), name, MRE);
            let said = board_of(&file).map(|b| b.name);
            assert_eq!(said.as_deref(), Some("mre_f4"), "{name}");
        }
        let silent = firmware(dir.path(), "other.bin", "nothing");
        assert_eq!(board_of(&silent), None);
        let ini = dir.path().join("a.ini");
        std::fs::write(&ini, format!("[MegaTune]\n signature = \"{MRE}\" ; x\n")).unwrap();
        assert_eq!(signature_of(&ini).as_deref(), Some(MRE));
    }

    #[tokio::test]
    async fn firmware_for_another_board_is_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        let dir = tempfile::tempdir().unwrap();
        let session = Backend::for_test();
        let mre = firmware(dir.path(), "mre.bin", MRE);
        assert_eq!(session.check_firmware_board(&mre).await, Ok(()), "no ECU");

        let ini = format!("[MegaTune]\nsignature = \"{PROTEUS}\"\n");
        *session.definition.lock().await = Some(parse(&ini));
        let refused = session.check_firmware_board(&mre).await.unwrap_err();
        assert!(
            refused.starts_with(
                "This firmware is for FOME's mre_f4, and the open project is for FOME's proteus_f4."
            ),
            "{refused}"
        );
        let ours = firmware(dir.path(), "proteus.bin", PROTEUS);
        assert_eq!(session.check_firmware_board(&ours).await, Ok(()));
        // The way from rusEFI to FOME on the same board stays open.
        let rusefi = PROTEUS.replace(" (FOME)", "");
        let rusefi = firmware(dir.path(), "rusefi.bin", &rusefi);
        assert_eq!(session.check_firmware_board(&rusefi).await, Ok(()));
    }

    #[tokio::test]
    async fn a_running_engine_refuses_the_update() {
        let _symbols = INI_SYMBOLS.lock().await;
        let ini = crate::test_fixtures::STREAM_INI;
        let (session, _host, _dir) = session_with_project(ini).await;
        let session = Arc::new(session);
        assert_eq!(session.check_engine_stopped_for_firmware().await, Ok(()));
        let simulator = connect_simulator(&session).await;
        simulator.set_mode(EngineMode::Idle);
        simulator.tick_engine(Duration::from_secs(3));
        let refused = session.check_engine_stopped_for_firmware().await;
        assert!(refused.unwrap_err().starts_with("The engine is running ("),);
    }
}
