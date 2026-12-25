//! Talking to the bootloader: XCP over a serial port, as OpenBLT speaks it.
//!
//! Every packet, both ways, is a length byte and then that many bytes. The
//! first byte of a command says which it is; an answer starts with 0xFF when
//! it worked, or 0xFE and an error code. One command is out at a time.

use super::image::FirmwareImage;
use crate::protocol::CommunicationChannel;
use std::io;
use std::time::{Duration, Instant};
use thiserror::Error;

const CONNECT: u8 = 0xFF;
const SET_ADDRESS: u8 = 0xF6;
const PROGRAM_START: u8 = 0xD2;
const PROGRAM_CLEAR: u8 = 0xD1;
const PROGRAM: u8 = 0xD0;
const PROGRAM_RESET: u8 = 0xCF;
const PROGRAM_MAX: u8 = 0xC9;

const OK: u8 = 0xFF;
const ERROR: u8 = 0xFE;

/// How long the bootloader may take over each kind of command. Erasing a
/// 128 kB sector is the slow one, up to 4 s on an H7.
const ANSWER: Duration = Duration::from_secs(1);
const ERASE: Duration = Duration::from_secs(10);
const WRITE: Duration = Duration::from_secs(3);
const RESET: Duration = Duration::from_secs(1);

/// Erase and write in steps of this many bytes, on its boundaries.
///
/// Some bootloaders on F7 boards with 1 MB of flash leave the second sector
/// as it was when one request spans two. A step this small never does, as
/// sectors are multiples of 16 kB; and asking again for a sector that is
/// already blank costs next to nothing.
const STEP: u32 = 4096;

#[derive(Debug, Error)]
pub enum OpenBltError {
    #[error("The connection to the bootloader failed: {0}")]
    Io(#[from] io::Error),
    #[error("The bootloader didn't answer ({0}).")]
    NoAnswer(&'static str),
    #[error("The bootloader refused ({command}): {}", reason(*.code))]
    Refused { command: &'static str, code: u8 },
    #[error(
        "The bootloader wrote the firmware but didn't start it: it didn't pass the bootloader's \
         check. Make sure the file is the update for this board."
    )]
    NotStarted,
    #[error("The bootloader gave an answer LibreTune doesn't understand ({0}).")]
    Unexpected(&'static str),
}

/// XCP's error codes in words.
fn reason(code: u8) -> String {
    match code {
        0x10 => "it is busy".into(),
        0x20 => "it doesn't know the command".into(),
        0x22 => "a value is out of range".into(),
        0x24 | 0x25 => "it is locked with a key".into(),
        0x31 => "the flash couldn't be erased or written there".into(),
        _ => format!("error 0x{code:02X}"),
    }
}

fn name(command: u8) -> &'static str {
    match command {
        CONNECT => "connect",
        SET_ADDRESS => "set address",
        PROGRAM_START => "start programming",
        PROGRAM_CLEAR => "erase",
        PROGRAM_RESET => "restart",
        _ => "write",
    }
}

/// What an update is doing, for its progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Erase,
    Write,
}

/// A bootloader that answered and is ready to be written through.
pub struct Bootloader {
    channel: Box<dyn CommunicationChannel>,
    big_endian: bool,
    /// The most bytes one programming command may have.
    max_packet: usize,
}

impl Bootloader {
    /// Ask whether a bootloader is on `channel`, waiting `timeout` for its
    /// answer, and put it into programming mode. A running ECU doesn't
    /// answer this.
    pub fn connect(
        channel: Box<dyn CommunicationChannel>,
        timeout: Duration,
    ) -> Result<Self, OpenBltError> {
        let mut this = Self {
            channel,
            big_endian: false,
            max_packet: 0,
        };
        this.channel.clear_input_buffer()?;
        let hello = this.ask(&[CONNECT, 0], timeout)?;
        // Resources, the byte order, the largest command, and versions.
        if hello.len() != 8 {
            return Err(OpenBltError::Unexpected(name(CONNECT)));
        }
        this.big_endian = hello[2] & 1 != 0;
        let started = this.ask(&[PROGRAM_START], ANSWER)?;
        this.max_packet = match started.get(3) {
            Some(0) => usize::from(hello[3]),
            Some(max) => usize::from(*max),
            None => 0,
        };
        // The shortest useful command is PROGRAM with one byte.
        if this.max_packet < 8 {
            return Err(OpenBltError::Unexpected(name(PROGRAM_START)));
        }
        Ok(this)
    }

    /// Erase what `image` covers, write it, and restart the ECU into it.
    /// `progress` hears how much of each phase is done, in percent.
    pub fn update(
        mut self,
        image: &FirmwareImage,
        mut progress: impl FnMut(Phase, u8),
    ) -> Result<(), OpenBltError> {
        self.each_step(image, Phase::Erase, &mut progress)?;
        self.each_step(image, Phase::Write, &mut progress)?;
        // An empty write ends the session: what the bootloader still holds
        // goes to the flash.
        self.expect(&[PROGRAM, 0], WRITE)?;
        // The bootloader checks the whole application, then starts it. An
        // ECU that starts it is gone without an answer, and its port with
        // it; an answer means the bootloader is still there.
        match self.expect(&[PROGRAM_RESET], RESET) {
            Ok(()) => Err(OpenBltError::NotStarted),
            Err(e @ OpenBltError::Refused { .. }) => Err(e),
            Err(_) => Ok(()),
        }
    }

    fn each_step(
        &mut self,
        image: &FirmwareImage,
        phase: Phase,
        progress: &mut impl FnMut(Phase, u8),
    ) -> Result<(), OpenBltError> {
        let mut done = 0;
        for segment in image.segments() {
            let mut offset = 0;
            while offset < segment.data.len() {
                let address = segment.address + offset as u32;
                let to_boundary = (STEP - address % STEP) as usize;
                let end = segment.data.len().min(offset + to_boundary);
                match phase {
                    Phase::Erase => self.erase(address, (end - offset) as u32)?,
                    Phase::Write => self.write(address, &segment.data[offset..end])?,
                }
                done += end - offset;
                offset = end;
                progress(phase, (done * 100 / image.size()) as u8);
            }
        }
        Ok(())
    }

    fn erase(&mut self, address: u32, len: u32) -> Result<(), OpenBltError> {
        self.set_address(address)?;
        let command = self.with_number(PROGRAM_CLEAR, len);
        self.expect(&command, ERASE)
    }

    /// Write `data` from `address` on; the bootloader moves along by itself.
    fn write(&mut self, address: u32, data: &[u8]) -> Result<(), OpenBltError> {
        self.set_address(address)?;
        let full = self.max_packet - 1;
        for chunk in data.chunks(full) {
            let mut command = if chunk.len() == full {
                vec![PROGRAM_MAX]
            } else {
                vec![PROGRAM, chunk.len() as u8]
            };
            command.extend(chunk);
            self.expect(&command, WRITE)?;
        }
        Ok(())
    }

    fn set_address(&mut self, address: u32) -> Result<(), OpenBltError> {
        let command = self.with_number(SET_ADDRESS, address);
        self.expect(&command, ANSWER)
    }

    /// A command, three unused bytes and a 32-bit number.
    fn with_number(&self, command: u8, number: u32) -> [u8; 8] {
        let n = if self.big_endian {
            number.to_be_bytes()
        } else {
            number.to_le_bytes()
        };
        [command, 0, 0, 0, n[0], n[1], n[2], n[3]]
    }

    /// Send a command that is answered with nothing but "it worked".
    fn expect(&mut self, command: &[u8], timeout: Duration) -> Result<(), OpenBltError> {
        match self.ask(command, timeout)?.len() {
            1 => Ok(()),
            _ => Err(OpenBltError::Unexpected(name(command[0]))),
        }
    }

    /// Send a command and return its answer, error answers as errors.
    fn ask(&mut self, command: &[u8], timeout: Duration) -> Result<Vec<u8>, OpenBltError> {
        let mut packet = vec![command.len() as u8];
        packet.extend(command);
        self.channel.write_all(&packet)?;
        self.channel.flush()?;

        let what = name(command[0]);
        let deadline = Instant::now() + timeout;
        let mut len = [0];
        self.read(&mut len, deadline, what)?;
        let mut answer = vec![0; usize::from(len[0])];
        self.read(&mut answer, deadline, what)?;
        match answer.first() {
            Some(&OK) => Ok(answer),
            Some(&ERROR) => Err(OpenBltError::Refused {
                command: what,
                code: answer.get(1).copied().unwrap_or(0),
            }),
            _ => Err(OpenBltError::Unexpected(what)),
        }
    }

    fn read(
        &mut self,
        mut buf: &mut [u8],
        deadline: Instant,
        what: &'static str,
    ) -> Result<(), OpenBltError> {
        use io::ErrorKind::{Interrupted, TimedOut, WouldBlock};
        while !buf.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(OpenBltError::NoAnswer(what));
            }
            self.channel.set_timeout(left)?;
            match self.channel.read(buf) {
                // Some ports report "nothing yet" as an empty read.
                Ok(0) => std::thread::sleep(Duration::from_millis(1)),
                Ok(n) => buf = &mut buf[n..],
                Err(e) if matches!(e.kind(), Interrupted | TimedOut | WouldBlock) => {}
                Err(e) => return Err(e.into()),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::image::FirmwareImage;
    use super::{Bootloader, OpenBltError, Phase};
    use crate::simulator::firmware_file::{application, srec};
    use crate::simulator::BootloaderSimulator;
    use std::time::Duration;

    const APP: u32 = 0x0800_8000;
    const SOON: Duration = Duration::from_millis(200);

    fn update(ecu: &BootloaderSimulator, image: &FirmwareImage) -> Result<(), OpenBltError> {
        Bootloader::connect(Box::new(ecu.channel()), SOON)?.update(image, |_, _| {})
    }

    #[test]
    fn an_update_replaces_the_application_and_restarts_the_ecu() {
        let ecu = BootloaderSimulator::f4();
        let app = application(APP, 150_001);
        let image = FirmwareImage::from_srec(&srec(APP, &app)).unwrap();
        let mut seen = Vec::new();
        Bootloader::connect(Box::new(ecu.channel()), SOON)
            .unwrap()
            .update(&image, |phase, percent| seen.push((phase, percent)))
            .unwrap();
        assert_eq!(ecu.flash(APP, app.len()), app);
        assert!(ecu.restarted());
        assert_eq!(
            ecu.flash(0x0800_0000, 0x8000),
            vec![0xB0; 0x8000],
            "the bootloader is as it was"
        );
        assert!(seen.is_sorted_by_key(|(phase, percent)| (*phase == Phase::Write, *percent)));
        assert!(seen.contains(&(Phase::Erase, 100)));
        assert_eq!(seen.last(), Some(&(Phase::Write, 100)));
    }

    #[test]
    fn packet_sizes_and_byte_orders_of_other_bootloaders_work() {
        let app = application(APP, 10_000);
        let image = FirmwareImage::from_bin(app.clone()).unwrap();
        for (max, big_endian) in [(8, false), (240, true), (255, false)] {
            let ecu = BootloaderSimulator::f4().with_protocol(max, big_endian);
            update(&ecu, &image).unwrap();
            assert_eq!(ecu.flash(APP, app.len()), app, "{max} {big_endian}");
        }
    }

    #[test]
    fn every_sector_is_erased_on_an_f7_that_erases_one_a_request() {
        // The release's own case: sectors of 32, 128 and 256 kB.
        let ecu = BootloaderSimulator::f7_with_erase_bug();
        let app = application(APP, 700_000);
        update(&ecu, &FirmwareImage::from_bin(app.clone()).unwrap()).unwrap();
        assert_eq!(ecu.flash(APP, app.len()), app);
    }

    #[test]
    fn the_bootloaders_refusal_is_passed_on() {
        // An F4's application sent to an H7, whose bootloader is larger.
        let ecu = BootloaderSimulator::h7();
        let image = FirmwareImage::from_bin(application(APP, 64)).unwrap();
        let error = update(&ecu, &image).unwrap_err();
        assert_eq!(
            error.to_string(),
            "The bootloader refused (erase): the flash couldn't be erased or written there"
        );
        assert!(!ecu.restarted());
    }

    #[test]
    fn firmware_the_bootloader_wont_start_is_not_a_success() {
        let ecu = BootloaderSimulator::f4().that_rejects_applications();
        let image = FirmwareImage::from_bin(application(APP, 64)).unwrap();
        let error = update(&ecu, &image).unwrap_err();
        assert!(matches!(error, OpenBltError::NotStarted));
        assert!(!ecu.restarted());
    }

    #[test]
    fn a_stopped_update_can_be_run_again() {
        let ecu = BootloaderSimulator::f4();
        let app = application(APP, 60_000);
        let image = FirmwareImage::from_bin(app.clone()).unwrap();
        ecu.unplug_after(120);
        assert!(matches!(
            update(&ecu, &image).unwrap_err(),
            OpenBltError::Io(_)
        ));
        assert_ne!(ecu.flash(APP, app.len()), app);
        assert!(!ecu.restarted());
        ecu.plug_in();
        update(&ecu, &image).unwrap();
        assert_eq!(ecu.flash(APP, app.len()), app);
    }

    #[test]
    fn a_running_ecu_is_not_a_bootloader() {
        let ecu = BootloaderSimulator::f4();
        ecu.run_application();
        let error = Bootloader::connect(Box::new(ecu.channel()), Duration::from_millis(20))
            .err()
            .unwrap();
        assert!(matches!(error, OpenBltError::NoAnswer("connect")));
    }
}
