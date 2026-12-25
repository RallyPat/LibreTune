//! A stand-in for an ECU sitting in its OpenBLT bootloader: the other end of
//! [`crate::openblt::client`], with a flash that behaves like the chip's. It
//! must be erased before it is written, it is erased by whole sectors, and
//! the bootloader's own part can't be touched.

use crate::protocol::CommunicationChannel;
use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const FLASH_START: u32 = 0x0800_0000;
const FLASH_LEN: usize = 0x10_0000;
const BLANK: u8 = 0xFF;

struct State {
    flash: Vec<u8>,
    /// Sector sizes, from the start of the flash.
    sectors: Vec<usize>,
    bootloader_len: usize,
    /// Leaves the second sector alone when one request spans two.
    erases_one_sector: bool,
    /// Finds fault with every application, so it never starts one.
    rejects_applications: bool,
    max_packet: u8,
    big_endian: bool,
    running: bool,
    programming: bool,
    address: u32,
    restarted: bool,
    /// Packets left until the cable is pulled.
    unplug_after: Option<usize>,
    input: Vec<u8>,
    output: VecDeque<u8>,
}

/// The simulated ECU. Clones and channels share one flash.
#[derive(Clone)]
pub struct BootloaderSimulator(Arc<Mutex<State>>);

impl BootloaderSimulator {
    fn new(sectors: Vec<usize>, bootloader_len: usize) -> Self {
        let mut flash = vec![0x55; FLASH_LEN];
        flash[..bootloader_len].fill(0xB0);
        Self(Arc::new(Mutex::new(State {
            flash,
            sectors,
            bootloader_len,
            erases_one_sector: false,
            rejects_applications: false,
            max_packet: 240,
            big_endian: false,
            running: false,
            programming: false,
            address: 0,
            restarted: false,
            unplug_after: None,
            input: Vec::new(),
            output: VecDeque::new(),
        })))
    }

    /// 1 MB in sectors of 16, 64 and 128 kB; an old application in place.
    pub fn f4() -> Self {
        let k = 1024;
        let sectors = [vec![16 * k; 4], vec![64 * k], vec![128 * k; 7]].concat();
        Self::new(sectors, 32 * k)
    }

    /// 1 MB in sectors of 32, 128 and 256 kB, with the bootloader that
    /// erases only the first sector a request touches.
    pub fn f7_with_erase_bug() -> Self {
        let k = 1024;
        let sectors = [vec![32 * k; 4], vec![128 * k], vec![256 * k; 3]].concat();
        let this = Self::new(sectors, 32 * k);
        this.state().erases_one_sector = true;
        this
    }

    /// 1 MB in sectors of 128 kB, the first for the bootloader.
    pub fn h7() -> Self {
        Self::new(vec![128 * 1024; 8], 128 * 1024)
    }

    /// Fail the check of every application written.
    pub fn that_rejects_applications(self) -> Self {
        self.state().rejects_applications = true;
        self
    }

    /// Take commands of up to `max_packet` bytes, numbers in this order.
    pub fn with_protocol(self, max_packet: u8, big_endian: bool) -> Self {
        {
            let mut s = self.state();
            s.max_packet = max_packet;
            s.big_endian = big_endian;
        }
        self
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The serial port this ECU is on.
    pub fn channel(&self) -> BootloaderChannel {
        BootloaderChannel(self.clone())
    }

    /// `len` bytes of the flash from `address`.
    pub fn flash(&self, address: u32, len: usize) -> Vec<u8> {
        let at = (address - FLASH_START) as usize;
        self.state().flash[at..at + len].to_vec()
    }

    /// The update ended and the ECU was told to start its application.
    pub fn restarted(&self) -> bool {
        self.state().restarted
    }

    /// Run the application: the bootloader no longer answers.
    pub fn run_application(&self) {
        self.state().running = true;
    }

    /// Restart into the bootloader, as the firmware does when asked.
    pub fn enter_bootloader(&self) {
        let mut s = self.state();
        s.running = false;
        s.restarted = false;
    }

    /// Pull the cable after this many more packets.
    pub fn unplug_after(&self, packets: usize) {
        self.state().unplug_after = Some(packets);
    }

    pub fn plug_in(&self) {
        let mut s = self.state();
        s.unplug_after = None;
        s.programming = false;
        s.input.clear();
        s.output.clear();
    }
}

impl State {
    fn plugged_in(&self) -> io::Result<()> {
        match self.unplug_after {
            Some(0) => Err(io::Error::new(io::ErrorKind::BrokenPipe, "unplugged")),
            _ => Ok(()),
        }
    }

    fn number(&self, bytes: &[u8]) -> u32 {
        let bytes: [u8; 4] = bytes.try_into().expect("four bytes");
        if self.big_endian {
            u32::from_be_bytes(bytes)
        } else {
            u32::from_le_bytes(bytes)
        }
    }

    fn receive(&mut self, bytes: &[u8]) -> io::Result<()> {
        self.plugged_in()?;
        self.input.extend(bytes);
        while let Some(&len) = self.input.first() {
            let end = 1 + usize::from(len);
            if self.input.len() < end {
                break;
            }
            let packet: Vec<u8> = self.input.drain(..end).skip(1).collect();
            if self.running {
                continue;
            }
            let answer = self.answer(&packet);
            // Told to restart, the ECU is gone before it could answer.
            if !self.running {
                self.output.push_back(answer.len() as u8);
                self.output.extend(answer);
            }
            if let Some(left) = &mut self.unplug_after {
                *left = left.saturating_sub(1);
            }
        }
        Ok(())
    }

    fn answer(&mut self, packet: &[u8]) -> Vec<u8> {
        const UNKNOWN: [u8; 2] = [0xFE, 0x20];
        const OUT_OF_RANGE: [u8; 2] = [0xFE, 0x22];
        const FAILED: [u8; 2] = [0xFE, 0x31];
        let done = |ok: bool| if ok { vec![0xFF] } else { FAILED.to_vec() };
        let order = u8::from(self.big_endian);
        let max = self.max_packet;
        if packet.len() > usize::from(max) {
            return OUT_OF_RANGE.to_vec();
        }
        match packet {
            [0xFF, _] => vec![0xFF, 0x10, order, max, max, 0, 1, 1],
            [0xD2] => {
                self.programming = true;
                vec![0xFF, 0, 0, max, 0, 0, 0]
            }
            _ if !self.programming => UNKNOWN.to_vec(),
            [0xF6, 0, 0, 0, address @ ..] if address.len() == 4 => {
                self.address = self.number(address);
                vec![0xFF]
            }
            [0xD1, 0, 0, 0, len @ ..] if len.len() == 4 => {
                let len = self.number(len) as usize;
                done(self.erase(len))
            }
            [0xD0, 0] => vec![0xFF],
            [0xD0, len, data @ ..] if usize::from(*len) == data.len() => done(self.write(data)),
            [0xC9, data @ ..] if data.len() == usize::from(max) - 1 => done(self.write(data)),
            [0xCF] if self.rejects_applications => vec![0xFF],
            [0xCF] => {
                self.restarted = true;
                self.running = true;
                self.programming = false;
                vec![0xFF]
            }
            _ => UNKNOWN.to_vec(),
        }
    }

    /// Where the next erase or write lands; `None` when it isn't allowed.
    fn target(&self, len: usize) -> Option<std::ops::Range<usize>> {
        let start = self.address.checked_sub(FLASH_START)? as usize;
        let end = start.checked_add(len)?;
        (start >= self.bootloader_len && end <= self.flash.len()).then_some(start..end)
    }

    fn erase(&mut self, len: usize) -> bool {
        let Some(range) = self.target(len) else {
            return false;
        };
        let mut start = 0;
        for size in self.sectors.clone() {
            let sector = start..start + size;
            start += size;
            if sector.start < range.end && sector.end > range.start {
                self.flash[sector].fill(BLANK);
                if self.erases_one_sector {
                    break;
                }
            }
        }
        true
    }

    /// Flash can only be written where it is blank.
    fn write(&mut self, data: &[u8]) -> bool {
        let Some(range) = self.target(data.len()) else {
            return false;
        };
        self.address += data.len() as u32;
        let cells = &mut self.flash[range];
        if cells.iter().any(|b| *b != BLANK) {
            return false;
        }
        cells.copy_from_slice(data);
        true
    }
}

/// One end of the simulated cable.
pub struct BootloaderChannel(BootloaderSimulator);

impl Read for BootloaderChannel {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut s = self.0.state();
        s.plugged_in()?;
        if s.output.is_empty() {
            return Err(io::ErrorKind::TimedOut.into());
        }
        s.output.read(buf)
    }
}

impl Write for BootloaderChannel {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.state().receive(buf)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl CommunicationChannel for BootloaderChannel {
    fn set_timeout(&mut self, _: Duration) -> io::Result<()> {
        Ok(())
    }

    fn clear_input_buffer(&mut self) -> io::Result<()> {
        self.0.state().output.clear();
        Ok(())
    }

    fn clear_output_buffer(&mut self) -> io::Result<()> {
        Ok(())
    }

    fn try_clone(&self) -> io::Result<Box<dyn CommunicationChannel>> {
        Ok(Box::new(self.0.channel()))
    }

    fn bytes_to_read(&mut self) -> io::Result<u32> {
        Ok(self.0.state().output.len() as u32)
    }
}
