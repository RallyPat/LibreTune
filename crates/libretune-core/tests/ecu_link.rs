//! The link to the ECU stays in step and says what the ECU really did:
//! controller commands, burns, page addressing and long reads, over
//! `Connection` against the simulator.

use libretune_core::ini::EcuDefinition;
use libretune_core::protocol::{
    commands::{ReadMemoryParams, WriteMemoryParams},
    CommunicationChannel, Connection, ConnectionConfig, ProtocolError,
};
use libretune_core::simulator::{AnswerFate, EcuSimulator, SimulatorChannel};
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Speeduino's way of declaring pages: the CAN id, then the page's number.
const SPEEDUINO: &str = r#"
[MegaTune]
signature = "speeduino 202501"
queryCommand = "Q"

[TunerStudio]
signature = "speeduino 202501"

[PcVariables]
tsCanId = bits, U08, [0:3], "CAN ID 0", "CAN ID 1"

[Constants]
messageEnvelopeFormat = msEnvelope_1.0
endianness = little
nPages = 3
pageSize = 16, 16, 16
pageIdentifier = "\$tsCanId\x01", "\$tsCanId\x02", "\$tsCanId\x03"
pageReadCommand = "p%2i%2o%2c", "p%2i%2o%2c", "p%2i%2o%2c"
pageValueWrite = "M%2i%2o%2c%v", "M%2i%2o%2c%v", "M%2i%2o%2c%v"
burnCommand = "b%2i", "b%2i", "b%2i"
blockReadTimeout = 300
pageActivationDelay = 10
blockingFactor = 251

[OutputChannels]
ochGetCommand = "r\$tsCanId\x30%2o%2c"
ochBlockSize = 16
rpm = scalar, U16, 4, "rpm", 1, 0
burnPending = bits, U08, 9, [4:4]
"#;

/// A big-endian INI in the shape MS3's have: the identifier is still the CAN
/// id, then the table number.
const MS3: &str = r#"
[MegaTune]
signature = "MS3 Format 0233.00 "
queryCommand = "Q"

[TunerStudio]
signature = "MS3 Format 0233.00 "

[PcVariables]
tsCanId = bits, U08, [0:3], "CAN ID 0", "CAN ID 1"

[Constants]
messageEnvelopeFormat = msEnvelope_1.0
endianness = big
nPages = 2
pageSize = 1024, 1024
pageIdentifier = "\$tsCanId\x04", "\$tsCanId\x05"
pageReadCommand = "r%2i%2o%2c", "r%2i%2o%2c"
pageValueWrite = "w%2i%2o%2c%v", "w%2i%2o%2c%v"
burnCommand = "b%2i", "b%2i"
blockReadTimeout = 300
blockingFactor = 2048

[OutputChannels]
ochGetCommand = "r\$tsCanId\x07%2o%2c"
ochBlockSize = 16
rpm = scalar, U16, 6, "rpm", 1, 0
"#;

/// The rusEFI family's way: page numbers as the bytes of a little-endian
/// number, and commands of their own.
const RUSEFI: &str = r#"
[MegaTune]
signature = "rusEFI main.2026.01.01.uaefi.1"
queryCommand = "S"

[TunerStudio]
signature = "rusEFI main.2026.01.01.uaefi.1"
maxUnusedRuntimeRange = 1000

[Constants]
messageEnvelopeFormat = msEnvelope_1.0
endianness = little
nPages = 2
pageSize = 600, 16
pageIdentifier = "\x00\x00", "\x00\x01"
pageReadCommand = "R%2i%2o%2c", "R%2i%2o%2c"
pageValueWrite = "C%2i%2o%2c%v", "C%2i%2o%2c%v"
burnCommand = "B%2i", "B%2i"
blockReadTimeout = 300
pageActivationDelay = 10
blockingFactor = 256

[OutputChannels]
ochGetCommand = "O%2o%2c"
ochBlockSize = 600
rpm = scalar, U16, 4, "rpm", 1, 0
"#;

/// FOME has one page, which its commands don't name.
const FOME: &str = r#"
[MegaTune]
signature = "FOME main.2026.01.01.test.1"
queryCommand = "S"

[TunerStudio]
signature = "FOME main.2026.01.01.test.1"

[Constants]
messageEnvelopeFormat = msEnvelope_1.0
endianness = little
nPages = 1
pageSize = 600
pageIdentifier = "\x00\x00"
pageReadCommand = "R%2o%2c"
burnCommand = "B"
pageChunkWrite = "C%2o%2c%v"
blockingFactor = 4000
"#;

/// Tests share the INI parser's global symbols.
static SYMBOLS: Mutex<()> = Mutex::new(());

fn parse(ini: &str) -> EcuDefinition {
    let _symbols = SYMBOLS.lock().unwrap_or_else(|e| e.into_inner());
    EcuDefinition::from_str(ini).expect("the test INI parses")
}

/// A channel that keeps what is sent over it.
struct Tapped(SimulatorChannel, Arc<Mutex<Vec<Vec<u8>>>>);

impl Read for Tapped {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Tapped {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.1.lock().unwrap().push(buf.to_vec());
        self.0.write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.0.flush()
    }
}

impl CommunicationChannel for Tapped {
    fn set_timeout(&mut self, timeout: Duration) -> io::Result<()> {
        self.0.set_timeout(timeout)
    }
    fn clear_input_buffer(&mut self) -> io::Result<()> {
        self.0.clear_input_buffer()
    }
    fn clear_output_buffer(&mut self) -> io::Result<()> {
        self.0.clear_output_buffer()
    }
    fn try_clone(&self) -> io::Result<Box<dyn CommunicationChannel>> {
        self.0.try_clone()
    }
    fn bytes_to_read(&mut self) -> io::Result<u32> {
        self.0.bytes_to_read()
    }
}

struct Link {
    conn: Connection,
    sim: EcuSimulator,
    sent: Arc<Mutex<Vec<Vec<u8>>>>,
}

impl Link {
    fn to(ini: &str) -> Self {
        let def = parse(ini);
        let sim = EcuSimulator::from_definition(&def);
        let mut link = Self {
            conn: Self::connection(&def),
            sim,
            sent: Default::default(),
        };
        link.connect();
        link
    }

    fn connection(def: &EcuDefinition) -> Connection {
        let mut conn = Connection::with_protocol(
            ConnectionConfig::default(),
            def.protocol.clone(),
            def.endianness,
        );
        conn.set_ecu_type(def.ecu_type);
        conn
    }

    fn connect(&mut self) {
        let channel = Tapped(self.sim.channel(), self.sent.clone());
        self.conn
            .connect_with_channel(Box::new(channel))
            .expect("connects");
        self.sent.lock().unwrap().clear();
    }

    /// A new connection to the same, still running, ECU.
    fn reconnect(&mut self, ini: &str) {
        self.conn = Self::connection(&parse(ini));
        self.connect();
    }

    /// The commands sent since the last call, without length and CRC.
    fn commands(&self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.sent.lock().unwrap())
            .into_iter()
            .map(|frame| frame[2..frame.len() - 4].to_vec())
            .collect()
    }

    fn write(&mut self, page: u8, offset: u16, data: &[u8]) -> Result<(), ProtocolError> {
        self.conn.write_memory(WriteMemoryParams {
            can_id: 0,
            page,
            offset,
            data: data.to_vec(),
        })
    }

    fn read(&mut self, page: u8, offset: u16, length: u16) -> Result<Vec<u8>, ProtocolError> {
        self.conn.read_memory(ReadMemoryParams {
            can_id: 0,
            page,
            offset,
            length,
        })
    }
}

#[test]
fn a_commands_answer_is_read_so_later_answers_stay_in_step() {
    let mut link = Link::to(SPEEDUINO);
    for _ in 0..3 {
        link.conn.send_raw_bytes(b"E\x02\x01").unwrap();
    }
    assert_eq!(link.conn.get_realtime_data().unwrap().len(), 16);
    link.write(0, 3, &[0x5A]).unwrap();
    assert_eq!(link.read(0, 3, 1).unwrap(), [0x5A]);
}

#[test]
fn a_command_the_ecu_refuses_is_an_error() {
    let mut link = Link::to(SPEEDUINO);
    let err = link.conn.send_raw_bytes(b"?").unwrap_err();
    assert!(
        matches!(err, ProtocolError::EcuStatusError { code: 0x83, .. }),
        "{err}"
    );
    assert_eq!(link.conn.get_realtime_data().unwrap().len(), 16);
}

#[test]
fn a_command_without_an_answer_neither_fails_nor_freezes_the_link() {
    let mut link = Link::to(SPEEDUINO);
    link.sim.script_answers(&[AnswerFate::Lost]);
    let sent = Instant::now();
    link.conn.send_raw_bytes(b"E\x02\x01").unwrap();
    assert_eq!(link.conn.get_realtime_data().unwrap().len(), 16);
    assert!(sent.elapsed() < Duration::from_secs(2));
}

#[test]
fn a_late_answer_is_not_taken_for_the_next_one() {
    let mut link = Link::to(SPEEDUINO);
    // A command's: its "OK" must not pass for the write's.
    link.sim.script_answers(&[AnswerFate::Late]);
    link.conn.send_raw_bytes(b"E\x02\x01").unwrap();
    link.write(1, 0, &[7]).unwrap();
    assert_eq!(link.read(1, 0, 1).unwrap(), [7]);

    // A read's, which timed out.
    link.sim.script_answers(&[AnswerFate::Late]);
    assert!(matches!(link.read(1, 0, 1), Err(ProtocolError::Timeout)));
    link.write(1, 0, &[8]).unwrap();
    assert_eq!(link.read(1, 0, 1).unwrap(), [8]);

    // And when the first try to catch up gets nothing either.
    link.sim
        .script_answers(&[AnswerFate::Late, AnswerFate::Late]);
    assert!(link.read(1, 0, 1).is_err());
    assert!(link.read(1, 0, 1).is_err());
    assert_eq!(link.read(1, 0, 1).unwrap(), [8]);
    assert_eq!(link.conn.get_realtime_data().unwrap().len(), 16);
}

#[test]
fn a_burn_the_ecu_refuses_is_an_error_and_the_page_stays_marked() {
    let mut link = Link::to(SPEEDUINO);
    link.conn.send_burn_command().unwrap();
    link.write(1, 0, &[42]).unwrap();

    link.sim.refuse_burns(&[0x86]);
    let err = link.conn.send_burn_command().unwrap_err();
    assert!(
        matches!(err, ProtocolError::BurnFailed { page: 1, .. }),
        "{err}"
    );
    assert_eq!(link.conn.dirty_pages(), [1]);

    link.conn.send_burn_command().unwrap();
    assert!(link.conn.dirty_pages().is_empty());
    link.sim.reboot();
    assert_eq!(link.read(1, 0, 1).unwrap(), [42]);
}

#[test]
fn a_burn_without_an_answer_is_an_error_and_the_page_stays_marked() {
    let mut link = Link::to(SPEEDUINO);
    link.conn.send_burn_command().unwrap();
    link.write(1, 0, &[42]).unwrap();
    link.sim.script_answers(&[AnswerFate::Lost]);

    let err = link.conn.send_burn_command().unwrap_err();

    assert!(
        matches!(err, ProtocolError::BurnFailed { page: 1, .. }),
        "{err}"
    );
    assert_eq!(link.conn.dirty_pages(), [1]);
    link.conn.send_burn_command().unwrap();
    assert!(link.conn.dirty_pages().is_empty());
}

#[test]
fn one_refused_page_doesnt_keep_the_others_out_of_flash() {
    let mut link = Link::to(SPEEDUINO);
    link.write(2, 0, &[9]).unwrap();
    // The edited page burns first, then the ones that may have changed.
    link.sim.refuse_burns(&[]);
    link.conn.set_auto_burn_on_page_change(false);
    link.write(0, 0, &[8]).unwrap();
    link.sim.refuse_burns(&[0x84]);

    let err = link.conn.send_burn_command().unwrap_err();

    assert!(
        matches!(err, ProtocolError::BurnFailed { page: 0, .. }),
        "{err}"
    );
    assert_eq!(link.sim.burned_pages(), [2, 1]);
    assert_eq!(link.conn.dirty_pages(), [0]);
}

#[test]
fn a_refused_auto_burn_doesnt_drop_the_edit_that_set_it_off() {
    let mut link = Link::to(SPEEDUINO);
    link.write(1, 0, &[5]).unwrap();
    link.sim.refuse_burns(&[0x84]);
    link.write(2, 0, &[6]).unwrap();
    assert_eq!(link.read(2, 0, 1).unwrap(), [6]);
    assert_eq!(link.conn.dirty_pages(), [1, 2]);
}

#[test]
fn the_first_burn_after_connecting_takes_every_page_and_the_next_only_changes() {
    let mut link = Link::to(SPEEDUINO);
    link.write(1, 0, &[42]).unwrap();
    link.reconnect(SPEEDUINO);
    assert!(link.conn.dirty_pages().is_empty(), "nothing written here");

    link.conn.send_burn_command().unwrap();

    assert_eq!(link.sim.burned_pages(), [0, 1, 2]);
    link.sim.reboot();
    assert_eq!(link.read(1, 0, 1).unwrap(), [42]);

    link.write(2, 0, &[1]).unwrap();
    link.conn.send_burn_command().unwrap();
    assert_eq!(link.sim.burned_pages(), [0, 1, 2, 2]);
}

#[test]
fn a_page_whose_write_got_no_answer_is_burned_too() {
    let mut link = Link::to(SPEEDUINO);
    link.conn.send_burn_command().unwrap();
    link.sim.script_answers(&[AnswerFate::Lost]);
    assert!(link.write(1, 0, &[42]).is_err());

    link.conn.send_burn_command().unwrap();

    link.sim.reboot();
    assert_eq!(link.read(1, 0, 1).unwrap(), [42], "it had landed");
}

/// Without an envelope nothing answers a burn, and that is no error. The live
/// data says when it is written.
#[test]
fn a_plain_protocol_burn_needs_no_answer() {
    let plain = SPEEDUINO.replace("messageEnvelopeFormat = msEnvelope_1.0\n", "");
    let mut link = Link::to(&plain);
    assert!(!link.conn.is_modern_protocol());
    let started = Instant::now();

    link.conn.send_burn_command().unwrap();

    assert_eq!(link.sim.burned_pages(), [0, 1, 2]);
    assert!(
        started.elapsed() < Duration::from_millis(4500),
        "not the full wait for each page"
    );
}

/// The bytes each family gets, so a change to one can't move another's.
#[test]
fn page_commands_carry_the_identifier_as_the_ini_writes_it() {
    // MegaSquirt: identifier as written, numbers big-endian.
    let mut link = Link::to(MS3);
    link.write(0, 0x0102, &[0xAA, 0xBB]).unwrap();
    assert_eq!(link.read(0, 0x0102, 2).unwrap(), [0xAA, 0xBB]);
    assert_eq!(link.read(1, 0x0102, 2).unwrap(), [0, 0], "another table");
    assert_eq!(link.conn.get_realtime_data().unwrap().len(), 16);
    link.conn
        .burn(libretune_core::protocol::commands::BurnParams { can_id: 0, page: 1 })
        .unwrap();
    assert_eq!(
        link.commands(),
        [
            b"w\x00\x04\x01\x02\x00\x02\xAA\xBB".to_vec(),
            b"r\x00\x04\x01\x02\x00\x02".to_vec(),
            b"r\x00\x05\x01\x02\x00\x02".to_vec(),
            b"r\x00\x07\x00\x00\x00\x10".to_vec(),
            b"b\x00\x05".to_vec(),
        ]
    );

    // Speeduino: the same identifier shape, numbers little-endian.
    let mut link = Link::to(SPEEDUINO);
    link.write(1, 0x0003, &[0xAA]).unwrap();
    link.read(1, 0x0003, 1).unwrap();
    link.conn.send_burn_command().unwrap();
    let mut commands = link.commands();
    // After each burn, whether it is written.
    commands.retain(|c| c[0] != b'r');
    assert_eq!(
        commands,
        [
            b"M\x00\x02\x03\x00\x01\x00\xAA".to_vec(),
            b"p\x00\x02\x03\x00\x01\x00".to_vec(),
            b"b\x00\x02".to_vec(),
            b"b\x00\x01".to_vec(),
            b"b\x00\x03".to_vec(),
        ]
    );

    // rusEFI, and epicEFI with the same declarations.
    let mut link = Link::to(RUSEFI);
    link.write(1, 0x0003, &[0xAA]).unwrap();
    link.read(1, 0x0003, 1).unwrap();
    assert_eq!(
        link.commands(),
        [
            b"C\x00\x01\x03\x00\x01\x00\xAA".to_vec(),
            b"R\x00\x01\x03\x00\x01\x00".to_vec(),
        ]
    );
}

/// The simulator has no commands without a page, so FOME's are only looked at.
#[test]
fn fomes_commands_name_no_page() {
    let mut link = Link::to(FOME);
    let _ = link.write(0, 0x0102, &[0xAA]);
    link.commands();
    let _ = link.read(0, 0x0102, 3);
    assert_eq!(
        link.commands().last().unwrap(),
        &b"R\x02\x01\x03\x00".to_vec()
    );
}

#[test]
fn a_can_id_other_than_zero_goes_first_too() {
    let ini = MS3.replace(
        "[OutputChannels]",
        "[ConstantsExtensions]\ndefaultValue = tsCanId, 1\n[OutputChannels]",
    );
    let mut link = Link::to(&ini);
    link.read(0, 0, 1).unwrap();
    assert_eq!(link.commands(), [b"r\x01\x04\x00\x00\x00\x01".to_vec()]);
}

#[test]
fn a_read_longer_than_the_blocking_factor_goes_in_parts() {
    let mut link = Link::to(RUSEFI);
    let page: Vec<u8> = (0..600u16).map(|i| (i % 251) as u8).collect();
    link.write(0, 0, &page).unwrap();
    link.commands();

    assert_eq!(link.read(0, 10, 580).unwrap(), page[10..590]);

    assert_eq!(
        link.commands(),
        [
            b"R\x00\x00\x0A\x00\x00\x01".to_vec(),
            b"R\x00\x00\x0A\x01\x00\x01".to_vec(),
            b"R\x00\x00\x0A\x02\x44\x00".to_vec(),
        ]
    );
}

#[test]
fn realtime_data_goes_in_parts_only_when_its_block_doesnt_fit() {
    let mut link = Link::to(RUSEFI);
    link.sim.tick_engine(Duration::from_secs(1));
    let block = link.conn.get_realtime_data().unwrap();
    assert_eq!(block.len(), 600);
    assert_ne!(&block[4..6], [0, 0], "rpm is where it belongs");
    assert_eq!(
        link.commands(),
        [
            b"O\x00\x00\x00\x01".to_vec(),
            b"O\x00\x01\x00\x01".to_vec(),
            b"O\x00\x02\x58\x00".to_vec(),
        ]
    );

    let mut link = Link::to(&RUSEFI.replace("blockingFactor = 256", "blockingFactor = 600"));
    link.conn.get_realtime_data().unwrap();
    assert_eq!(link.commands(), [b"O\x00\x00\x58\x02".to_vec()]);
}

/// It answers a burn after the first few bytes, and its one "not finished"
/// flag is cleared by the next page's burn when that has nothing to write.
#[test]
fn a_speeduino_burn_is_done_only_once_all_of_it_is_written() {
    let plain = SPEEDUINO.replace("messageEnvelopeFormat = msEnvelope_1.0\n", "");
    for ini in [SPEEDUINO, &plain] {
        let mut link = Link::to(ini);
        link.sim.write_flash_slowly(5);
        link.write(1, 0, &[42; 16]).unwrap();

        link.conn.send_burn_command().unwrap();

        link.sim.reboot();
        assert_eq!(link.read(1, 0, 16).unwrap(), [42; 16]);
    }
}

/// Speeduino up to 202202 has no channel that says so. A page that did change
/// gets the time it takes; the others don't hold the first burn up as long.
#[test]
fn a_speeduino_that_doesnt_say_when_it_is_done_is_waited_for() {
    let old = SPEEDUINO.replace("burnPending", "somethingElse");
    let mut link = Link::to(&old);
    link.write(1, 0, &[42]).unwrap();
    let started = Instant::now();
    link.conn.send_burn_command().unwrap();
    let took = started.elapsed().as_millis();
    assert!((2600 + 2 * 1000..7000).contains(&took), "{took} ms");
}

/// Every page is burned the first time, also ones the ECU never burns.
#[test]
fn a_page_nobody_changed_cant_fail_a_burn() {
    let mut link = Link::to(SPEEDUINO);
    link.sim.never_burn(0, 0x84);
    for value in [7, 8] {
        link.write(2, 0, &[value]).unwrap();
        link.conn.send_burn_command().unwrap();
        assert!(link.conn.dirty_pages().is_empty());
    }
    link.sim.reboot();
    assert_eq!(link.read(2, 0, 1).unwrap(), [8]);

    link.write(0, 0, &[1]).unwrap();
    let err = link.conn.send_burn_command().unwrap_err();
    assert!(
        matches!(err, ProtocolError::BurnFailed { page: 0, .. }),
        "an edited page still does: {err}"
    );
}

/// rusEFI answers "over-run" while its queue of saves is full.
#[test]
fn a_burn_the_ecu_has_no_room_for_yet_is_tried_again() {
    let mut link = Link::to(RUSEFI);
    link.write(1, 0, &[9]).unwrap();
    link.sim.refuse_burns(&[0x81, 0x85]);
    link.conn.send_burn_command().unwrap();
    link.sim.reboot();
    assert_eq!(link.read(1, 0, 1).unwrap(), [9]);
}

#[test]
fn disconnecting_ends_the_wait_for_a_burn() {
    let mut link = Link::to(MS3);
    let cancel = link.conn.cancel_handle();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        cancel.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let started = Instant::now();

    let err = link.conn.send_burn_command().unwrap_err();

    assert!(matches!(err, ProtocolError::ConnectionClosed), "{err}");
    assert!(started.elapsed() < Duration::from_secs(1));
    assert_eq!(link.sim.burned_pages(), [0], "the next page isn't started");
}

/// A reset is what brings back an ECU that stopped answering.
#[test]
fn a_command_goes_out_to_an_ecu_that_doesnt_answer() {
    let mut link = Link::to(SPEEDUINO);
    link.sim.script_answers(&[AnswerFate::Lost; 3]);
    assert!(link.write(0, 0, &[1]).is_err());
    link.commands();

    link.conn.send_raw_bytes(b"E\x02\x01").unwrap();

    assert!(link.commands().contains(&b"E\x02\x01".to_vec()));
    assert_eq!(link.conn.get_realtime_data().unwrap().len(), 16);
}
