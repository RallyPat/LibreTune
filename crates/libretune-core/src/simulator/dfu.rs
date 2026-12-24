//! A stand-in for an STM32 in DFU mode: the other end of
//! [`crate::dfu::client`], strict about what ST's AN3156 says. A request in
//! the wrong state is refused, a step is done only when the status is asked
//! for, addresses are counted in blocks of the request's own length, and
//! flash must be erased before it is written.

use crate::dfu::client::{DfuPort, UsbError};
use crate::dfu::layout::FlashLayout;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

const FLASH_START: u32 = 0x0800_0000;

enum Pending {
    Nothing,
    Command(Vec<u8>),
    Write(u32, Vec<u8>),
    Leave,
}

struct State {
    name: String,
    transfer_size: usize,
    /// How many bytes must be written together, on such a border.
    step: usize,
    flash: Vec<u8>,
    state: u8,
    status: u8,
    pointer: u32,
    pending: Pending,
    protected: bool,
    write_protected: Option<u32>,
    erased: Vec<u32>,
    started: bool,
    /// Requests left until the cable is pulled.
    unplug_after: Option<usize>,
}

/// The simulated chip. Clones and ports share one flash.
#[derive(Clone)]
pub struct DfuSimulator(Arc<Mutex<State>>);

impl DfuSimulator {
    fn new(name: &str, transfer_size: usize, step: usize) -> Self {
        let size = FlashLayout::read(name).map_or(0, |l| l.size());
        Self(Arc::new(Mutex::new(State {
            name: name.into(),
            transfer_size,
            step,
            // An old firmware, so writing without erasing shows.
            flash: vec![0x55; size as usize],
            state: 2,
            status: 0,
            pointer: FLASH_START,
            pending: Pending::Nothing,
            protected: false,
            write_protected: None,
            erased: Vec::new(),
            started: false,
            unplug_after: None,
        })))
    }

    /// 1 MB in sectors of 16, 64 and 128 kB.
    pub fn f4() -> Self {
        let name = "@Internal Flash  /0x08000000/04*016Kg,01*064Kg,07*128Kg";
        Self::new(name, 2048, 4)
    }

    /// 1 MB in sectors of 32, 128 and 256 kB.
    pub fn f7() -> Self {
        let name = "@Internal Flash  /0x08000000/04*032Kg,01*128Kg,03*256Kg";
        Self::new(name, 2048, 4)
    }

    /// 2 MB in sectors of 128 kB, written 32 bytes at a time.
    pub fn h7() -> Self {
        Self::new("@Internal Flash   /0x08000000/16*128Kg", 1024, 32)
    }

    /// Give the flash interface another name.
    pub fn named(self, name: &str) -> Self {
        self.state().name = name.into();
        self
    }

    /// Protect the flash against reading, which stops writing too.
    pub fn read_protected(self) -> Self {
        self.state().protected = true;
        self
    }

    /// Protect the sector at `address`: it never changes, without an error.
    pub fn write_protected(self, address: u32) -> Self {
        self.state().write_protected = Some(address);
        self
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The USB interface of this chip.
    pub fn port(&self) -> SimulatedDfuPort {
        let state = self.state();
        SimulatedDfuPort {
            name: state.name.clone(),
            transfer_size: state.transfer_size,
            chip: self.clone(),
        }
    }

    /// `len` bytes of the flash from `address`.
    pub fn flash(&self, address: u32, len: usize) -> Vec<u8> {
        let at = (address - FLASH_START) as usize;
        self.state().flash[at..at + len].to_vec()
    }

    /// Put `data` in the flash, as if it had always been there.
    pub fn fill(&self, address: u32, data: &[u8]) {
        let at = (address - FLASH_START) as usize;
        self.state().flash[at..at + data.len()].copy_from_slice(data);
    }

    /// The sectors erased one by one, in order.
    pub fn erased(&self) -> Vec<u32> {
        self.state().erased.clone()
    }

    /// The chip was told to leave DFU mode.
    pub fn started(&self) -> bool {
        self.state().started
    }

    /// Pull the cable after this many more requests.
    pub fn unplug_after(&self, requests: usize) {
        self.state().unplug_after = Some(requests);
    }

    /// Plug it in again. It kept its power, and what it was doing.
    pub fn plug_in(&self) {
        self.state().unplug_after = None;
    }

    /// Leave it in an error, as a program that stopped halfway may.
    pub fn stall_in_the_middle(&self) {
        let mut s = self.state();
        s.state = 10;
        s.status = 15;
    }
}

impl State {
    fn request(&mut self) -> Result<(), UsbError> {
        if self.started {
            return Err(UsbError::Gone);
        }
        match &mut self.unplug_after {
            Some(0) => Err(UsbError::Gone),
            Some(n) => {
                *n -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }

    fn fail(&mut self, status: u8) -> UsbError {
        self.state = 10;
        self.status = status;
        UsbError::Stall
    }

    fn send(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), UsbError> {
        self.request()?;
        match request {
            // DNLOAD
            1 if !matches!(self.state, 2 | 5) => Err(self.fail(15)),
            1 => {
                self.pending = match value {
                    _ if data.is_empty() => Pending::Leave,
                    0 => Pending::Command(data.to_vec()),
                    1 => return Err(self.fail(15)),
                    _ => {
                        let offset = (u32::from(value) - 2) * data.len() as u32;
                        Pending::Write(self.pointer + offset, data.to_vec())
                    }
                };
                self.state = 3;
                Ok(())
            }
            // CLRSTATUS
            4 if self.state == 10 => {
                self.state = 2;
                self.status = 0;
                Ok(())
            }
            // ABORT
            6 if matches!(self.state, 2 | 3 | 5 | 6 | 9) => {
                self.state = 2;
                self.pending = Pending::Nothing;
                Ok(())
            }
            _ => Err(self.fail(15)),
        }
    }

    fn receive(&mut self, request: u8, value: u16, len: usize) -> Result<Vec<u8>, UsbError> {
        self.request()?;
        match request {
            // UPLOAD
            2 if !matches!(self.state, 2 | 9) || value < 2 => Err(self.fail(15)),
            2 if self.protected => Err(self.fail(11)),
            2 => {
                let at = self.pointer + (u32::from(value) - 2) * len as u32;
                let at = (at - FLASH_START) as usize;
                let Some(data) = self.flash.get(at..at + len) else {
                    return Err(self.fail(1));
                };
                let data = data.to_vec();
                self.state = 9;
                Ok(data)
            }
            // GETSTATUS
            3 => {
                match self.state {
                    // Asked for the first time, it says it is busy…
                    3 if matches!(self.pending, Pending::Leave) => {
                        self.state = 7;
                        self.started = true;
                    }
                    3 => self.state = 4,
                    // …and has done it by the next.
                    4 => self.do_pending(),
                    _ => {}
                }
                Ok(vec![self.status, 1, 0, 0, self.state, 0])
            }
            _ => Err(self.fail(15)),
        }
    }

    fn do_pending(&mut self) {
        let done = match std::mem::replace(&mut self.pending, Pending::Nothing) {
            Pending::Command(c) => match c[..] {
                [0x21, a, b, c, d] => {
                    let pointer = u32::from_le_bytes([a, b, c, d]);
                    self.sector(pointer).map(|_| self.pointer = pointer)
                }
                [0x41] if !self.protected => {
                    self.flash.fill(0xFF);
                    Ok(())
                }
                [0x41, a, b, c, d] if !self.protected => {
                    let address = u32::from_le_bytes([a, b, c, d]);
                    self.sector(address).map(|(start, len)| {
                        self.erased.push(start);
                        if self.write_protected != Some(start) {
                            let at = (start - FLASH_START) as usize;
                            self.flash[at..at + len as usize].fill(0xFF);
                        }
                    })
                }
                [0x41, ..] => Err(11),
                _ => Err(15),
            },
            Pending::Write(..) if self.protected => Err(11),
            Pending::Write(address, data) => self.write(address, &data),
            Pending::Leave | Pending::Nothing => Err(15),
        };
        (self.state, self.status) = match done {
            Ok(()) => (5, 0),
            Err(status) => (10, status),
        };
    }

    /// The sector that holds `address`: its start and length.
    fn sector(&self, address: u32) -> Result<(u32, u32), u8> {
        let layout = FlashLayout::read(&self.name).ok_or(1u8)?;
        let held = layout.holding(address, 1).map_err(|_| 1u8)?;
        Ok((held[0].address, held[0].len))
    }

    fn write(&mut self, address: u32, data: &[u8]) -> Result<(), u8> {
        if !(address as usize).is_multiple_of(self.step) || !data.len().is_multiple_of(self.step) {
            return Err(3);
        }
        let (start, _) = self.sector(address)?;
        self.sector(address + data.len() as u32 - 1)?;
        if self.write_protected == Some(start) {
            return Ok(());
        }
        let at = (address - FLASH_START) as usize;
        let cells = &mut self.flash[at..at + data.len()];
        if cells.iter().any(|b| *b != 0xFF) {
            return Err(5);
        }
        cells.copy_from_slice(data);
        Ok(())
    }
}

/// A connection to a [`DfuSimulator`].
pub struct SimulatedDfuPort {
    name: String,
    transfer_size: usize,
    chip: DfuSimulator,
}

impl DfuPort for SimulatedDfuPort {
    fn name(&self) -> &str {
        &self.name
    }

    fn transfer_size(&self) -> usize {
        self.transfer_size
    }

    fn send(&mut self, r: u8, value: u16, data: &[u8], _: Duration) -> Result<(), UsbError> {
        self.chip.state().send(r, value, data)
    }

    fn receive(&mut self, r: u8, value: u16, len: usize, _: Duration) -> Result<Vec<u8>, UsbError> {
        self.chip.state().receive(r, value, len)
    }
}
