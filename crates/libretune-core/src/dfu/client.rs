//! ST's DFU protocol, as its AN3156 describes it, from the computer's side.
//!
//! Everything is a request to the loader's flash interface. DNLOAD with
//! block 0 carries a command (set the address, erase); with block 2 or more
//! it carries data. The loader does either only when it is then asked for its
//! status, which says "busy", and asked again it says how it went.

use super::image::{DfuImage, BLANK};
use super::layout::{FlashLayout, Sector};
use crate::firmware_image::{reset_handler, FLASH_START};
use std::time::{Duration, Instant};
use thiserror::Error;

const DNLOAD: u8 = 1;
const UPLOAD: u8 = 2;
const GET_STATUS: u8 = 3;
const CLEAR_STATUS: u8 = 4;
const ABORT: u8 = 6;

const SET_ADDRESS: u8 = 0x21;
const ERASE: u8 = 0x41;

/// The loader's states this needs to know (DFU 1.1, table A.2).
const IDLE: u8 = 2;
const BUSY: u8 = 4;
const DNLOAD_IDLE: u8 = 5;
const ERROR: u8 = 10;

const OK: u8 = 0;
/// "This address isn't mine", and what a read-protected chip answers.
const ERR_TARGET: u8 = 1;
const ERR_VENDOR: u8 = 11;

/// For a request the loader answers at once.
const ANSWER: Duration = Duration::from_secs(5);

/// How long a step may take. A 256 kB sector is erased in up to four seconds
/// and a whole chip in about a minute; a worn one is slower.
const WRITE_MAX: Duration = Duration::from_secs(10);
const ERASE_MAX: Duration = Duration::from_secs(30);
const ERASE_ALL_MAX: Duration = Duration::from_secs(180);

/// The loader says how long to wait before asking again. Some say hours.
const WAIT_MAX: Duration = Duration::from_millis(500);

/// How much of a program shows that it is one.
const PROGRAM_START: usize = 32;

/// Blocks are numbered from the address set last; start again after this many.
const BLOCKS: usize = 1024;

/// A USB request that didn't go through.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum UsbError {
    /// The loader refused it.
    #[error("the board refused a request")]
    Stall,
    #[error("the board went away")]
    Gone,
    #[error("{0}")]
    Other(String),
}

/// The flash interface of a chip in DFU mode.
pub trait DfuPort: Send {
    /// The interface's name, which holds the flash's layout.
    fn name(&self) -> &str;
    /// The most data one request may carry (`wTransferSize`).
    fn transfer_size(&self) -> usize;
    fn send(
        &mut self,
        request: u8,
        value: u16,
        data: &[u8],
        timeout: Duration,
    ) -> Result<(), UsbError>;
    fn receive(
        &mut self,
        request: u8,
        value: u16,
        len: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, UsbError>;
}

/// Why firmware couldn't be written over DFU.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DfuError {
    #[error("The board stopped answering ({0}).")]
    Usb(UsbError),
    #[error("The board took too long.")]
    TooLong,
    #[error("LibreTune can't read how this chip's flash is laid out (\"{0}\").")]
    UnknownLayout(String),
    #[error(
        "The firmware doesn't fit this chip: it has no flash at 0x{0:08X}. Is the file for \
         this board?"
    )]
    DoesntFit(u32),
    #[error(
        "This file holds only the application, and the chip has no bootloader to start it. \
         Choose the file that holds both, or use Recovery."
    )]
    NoBootloader,
    #[error(
        "This file is for a chip with smaller flash sectors: writing it at 0x{0:08X} would erase \
         the bootloader too. Is the file for this board?"
    )]
    TakesBootloader(u32),
    #[error(
        "The chip's flash is protected against reading. Only erasing all of it removes that, \
         which STM32CubeProgrammer can do."
    )]
    Protected,
    #[error("The board refused to {0} at 0x{1:08X} (DFU status {2}).")]
    Refused(&'static str, u32, u8),
    #[error("The flash doesn't hold what was written at 0x{0:08X}. It may be write-protected or worn out.")]
    Differs(u32),
}

/// What an update is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Erase,
    Write,
    Check,
}

/// An update that failed, and whether the flash was changed by then.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{error}")]
pub struct Failure {
    pub error: DfuError,
    pub flash_changed: bool,
}

/// Write `image` and check it, then start it. Only the sectors it needs are
/// erased, or the whole chip with `erase_all`. `progress` gets each phase's
/// percentage. The chip is started only when all of it reads back right.
pub fn update(
    port: &mut dyn DfuPort,
    image: &DfuImage,
    erase_all: bool,
    mut progress: impl FnMut(Phase, u8),
) -> Result<(), Failure> {
    let mut loader = Loader { port };
    let sectors = loader.prepare(image, erase_all).map_err(|error| Failure {
        error,
        flash_changed: false,
    })?;
    loader
        .replace(image, &sectors, erase_all, &mut progress)
        .map_err(|error| Failure {
            error,
            flash_changed: true,
        })
}

struct Loader<'a> {
    port: &'a mut dyn DfuPort,
}

impl Loader<'_> {
    /// Everything that can be found wrong before the flash is touched; gives
    /// the sectors to erase.
    fn prepare(&mut self, image: &DfuImage, erase_all: bool) -> Result<Vec<Sector>, DfuError> {
        let name = self.port.name().to_string();
        let layout = FlashLayout::read(&name).ok_or(DfuError::UnknownLayout(name))?;
        let mut sectors: Vec<Sector> = Vec::new();
        for s in image.segments() {
            let held = layout
                .holding(s.address, s.data.len() as u32)
                .map_err(DfuError::DoesntFit)?;
            // Two runs may end and start in one sector.
            for sector in held {
                if !sectors.contains(&sector) {
                    sectors.push(sector);
                }
            }
        }
        // Shows too that the chip answers and may be read.
        let start = self.read(FLASH_START, PROGRAM_START)?;
        if !image.starts_the_chip() {
            let application = image.start();
            if erase_all {
                return Err(DfuError::NoBootloader);
            }
            if sectors.iter().any(|s| s.address < application) {
                return Err(DfuError::TakesBootloader(application));
            }
            if !self.has_bootloader_for(application, &start)? {
                return Err(DfuError::NoBootloader);
            }
        }
        Ok(sectors)
    }

    /// Whether the program at the `start` of the flash is a bootloader for an
    /// application at `application`. Firmware built without a bootloader
    /// starts the same way, but it goes on at that address, where a
    /// bootloader has its application, or nothing when it has none yet or
    /// an update stopped.
    fn has_bootloader_for(&mut self, application: u32, start: &[u8]) -> Result<bool, DfuError> {
        if reset_handler(start).is_none_or(|r| r >= application) {
            return Ok(false);
        }
        let there = self.read(application, PROGRAM_START)?;
        Ok(there.iter().all(|b| *b == BLANK)
            || reset_handler(&there).is_some_and(|r| r >= application))
    }

    fn replace(
        &mut self,
        image: &DfuImage,
        sectors: &[Sector],
        erase_all: bool,
        progress: &mut dyn FnMut(Phase, u8),
    ) -> Result<(), DfuError> {
        self.idle()?;
        progress(Phase::Erase, 0);
        if erase_all {
            self.command(&[ERASE], "erase", FLASH_START, ERASE_ALL_MAX)?;
        } else {
            for (i, sector) in sectors.iter().enumerate() {
                self.at(ERASE, sector.address, "erase", ERASE_MAX)?;
                progress(Phase::Erase, percent(i + 1, sectors.len()));
            }
        }
        progress(Phase::Erase, 100);

        let total = image.size();
        let size = self.block_size();
        let mut done = 0;
        for s in image.segments() {
            for (i, block) in s.data.chunks(size).enumerate() {
                let address = s.address + (i * size) as u32;
                let number = i % BLOCKS;
                // The chip counts in blocks of the length it is given, so a
                // shorter last one needs its address set.
                let number = if number == 0 || block.len() < size {
                    self.at(SET_ADDRESS, address, "write", ANSWER)?;
                    2
                } else {
                    number as u16 + 2
                };
                self.send(DNLOAD, number, block)?;
                self.carry_out("write", address, WRITE_MAX)?;
                done += block.len();
                progress(Phase::Write, percent(done, total));
            }
        }

        let mut done = 0;
        for s in image.segments() {
            // Block by block, so a difference is found where it is.
            for (i, wanted) in s.data.chunks(size * BLOCKS).enumerate() {
                let address = s.address + (i * size * BLOCKS) as u32;
                let mut at = 0;
                self.read_each(address, wanted.len(), &mut |read| {
                    let differs = read.iter().zip(&wanted[at..]).position(|(a, b)| a != b);
                    if let Some(n) = differs {
                        return Err(DfuError::Differs(address + (at + n) as u32));
                    }
                    at += read.len();
                    done += read.len();
                    progress(Phase::Check, percent(done, total));
                    Ok(())
                })?;
            }
        }
        self.start();
        Ok(())
    }

    /// Leave DFU mode: the chip starts what is at the start of its flash. It
    /// goes away while it answers, so an error here says nothing.
    fn start(&mut self) {
        let left = self
            .idle()
            .and_then(|()| self.at(SET_ADDRESS, FLASH_START, "start", ANSWER))
            .and_then(|()| self.send(DNLOAD, 2, &[]));
        if left.is_ok() {
            let _ = self.port.receive(GET_STATUS, 0, 6, ANSWER);
        }
    }

    /// The most a block may hold: the chip's own limit, in whole flash steps.
    fn block_size(&self) -> usize {
        self.port.transfer_size().clamp(32, 2048) / 32 * 32
    }

    fn read(&mut self, address: u32, len: usize) -> Result<Vec<u8>, DfuError> {
        let mut data = Vec::with_capacity(len);
        self.read_each(address, len, &mut |block| {
            data.extend_from_slice(block);
            Ok(())
        })?;
        Ok(data)
    }

    /// Read `len` bytes (up to [`BLOCKS`] blocks), giving `each` one block at
    /// a time.
    fn read_each(
        &mut self,
        address: u32,
        len: usize,
        each: &mut dyn FnMut(&[u8]) -> Result<(), DfuError>,
    ) -> Result<(), DfuError> {
        let size = self.block_size();
        let mut done = 0;
        while done < len {
            let n = size.min(len - done);
            if done == 0 || n < size {
                self.idle()?;
                self.at(SET_ADDRESS, address + done as u32, "read", ANSWER)?;
                self.idle()?;
            }
            let number = if n < size {
                2
            } else {
                (done / size) as u16 + 2
            };
            let at = address + done as u32;
            let block = match self.port.receive(UPLOAD, number, n, ANSWER) {
                Ok(block) if block.len() == n => block,
                Ok(_) | Err(UsbError::Stall) => {
                    let (status, _, _) = self.status(ANSWER)?;
                    return Err(refusal("be read", at, status));
                }
                Err(e) => return Err(DfuError::Usb(e)),
            };
            each(&block)?;
            done += n;
        }
        Ok(())
    }

    /// A command that takes an address.
    fn at(
        &mut self,
        command: u8,
        address: u32,
        what: &'static str,
        longest: Duration,
    ) -> Result<(), DfuError> {
        let [a, b, c, d] = address.to_le_bytes();
        self.command(&[command, a, b, c, d], what, address, longest)
    }

    fn command(
        &mut self,
        command: &[u8],
        what: &'static str,
        address: u32,
        longest: Duration,
    ) -> Result<(), DfuError> {
        self.send(DNLOAD, 0, command)?;
        self.carry_out(what, address, longest)
    }

    fn send(&mut self, request: u8, value: u16, data: &[u8]) -> Result<(), DfuError> {
        self.port
            .send(request, value, data, ANSWER)
            .map_err(DfuError::Usb)
    }

    /// Have the loader do what it was just sent, and wait until it has.
    fn carry_out(
        &mut self,
        what: &'static str,
        address: u32,
        longest: Duration,
    ) -> Result<(), DfuError> {
        let deadline = Instant::now() + longest;
        loop {
            // The chip may keep the request waiting while it works.
            let (status, wait, state) = self.status(longest)?;
            match (status, state) {
                (OK, DNLOAD_IDLE) => return Ok(()),
                (OK, BUSY) if Instant::now() < deadline => {
                    std::thread::sleep(wait.min(WAIT_MAX));
                }
                (OK, BUSY) => return Err(DfuError::TooLong),
                _ => return Err(refusal(what, address, status)),
            }
        }
    }

    /// The status, how long to wait before the next one, and the state.
    fn status(&mut self, timeout: Duration) -> Result<(u8, Duration, u8), DfuError> {
        let answer = self
            .port
            .receive(GET_STATUS, 0, 6, timeout)
            .map_err(DfuError::Usb)?;
        let [status, a, b, c, state, ..] = answer[..] else {
            return Err(DfuError::Usb(UsbError::Other("a short answer".into())));
        };
        let wait = Duration::from_millis(u32::from_le_bytes([a, b, c, 0]).into());
        Ok((status, wait, state))
    }

    /// Bring the loader back to where it takes any request, whatever an
    /// update that stopped halfway left it doing.
    fn idle(&mut self) -> Result<(), DfuError> {
        for _ in 0..5 {
            let (_, wait, state) = self.status(ANSWER)?;
            match state {
                IDLE => return Ok(()),
                ERROR => self.send(CLEAR_STATUS, 0, &[])?,
                BUSY => std::thread::sleep(wait.min(WAIT_MAX)),
                // Between two blocks, either way, or waiting for one.
                _ => self.send(ABORT, 0, &[])?,
            }
        }
        Err(DfuError::TooLong)
    }
}

fn refusal(what: &'static str, address: u32, status: u8) -> DfuError {
    match status {
        ERR_VENDOR => DfuError::Protected,
        ERR_TARGET => DfuError::DoesntFit(address),
        _ => DfuError::Refused(what, address, status),
    }
}

fn percent(done: usize, total: usize) -> u8 {
    (done * 100 / total.max(1)).min(100) as u8
}

#[cfg(test)]
mod tests {
    use super::{update, DfuError, DfuImage, Failure, Phase, UsbError};
    use crate::simulator::dfu::DfuSimulator;
    use crate::simulator::firmware_file::application;

    const START: u32 = 0x0800_0000;
    const APP: u32 = 0x0800_8000;

    fn image(address: u32, len: usize) -> DfuImage {
        DfuImage::read("bin", application(address, len), Some(address)).unwrap()
    }

    fn write(chip: &DfuSimulator, image: &DfuImage, all: bool) -> Result<(), Failure> {
        update(&mut chip.port(), image, all, |_, _| {})
    }

    fn failure(chip: &DfuSimulator, image: &DfuImage) -> (DfuError, bool) {
        let f = write(chip, image, false).unwrap_err();
        (f.error, f.flash_changed)
    }

    #[test]
    fn whole_firmware_is_written_checked_and_started() {
        for chip in [DfuSimulator::f4(), DfuSimulator::f7(), DfuSimulator::h7()] {
            let file = application(START, 300_001);
            let image = image(START, 300_001);
            let mut seen = Vec::new();
            update(&mut chip.port(), &image, false, |phase, percent| {
                seen.push((phase, percent));
            })
            .unwrap();
            assert_eq!(chip.flash(START, file.len()), file);
            assert!(chip.started());
            assert_eq!(seen[0], (Phase::Erase, 0));
            assert_eq!(seen.last(), Some(&(Phase::Check, 100)));
            assert!(seen
                .windows(2)
                .all(|w| w[0].0 != w[1].0 || w[0].1 <= w[1].1));
        }
    }

    #[test]
    fn an_application_leaves_the_bootloader_and_the_rest_alone() {
        let chip = DfuSimulator::f4();
        chip.fill(START, &application(START, 0x8000));
        chip.fill(APP, &application(APP, 50_000));
        // The last sector, where the ECU may keep its settings.
        chip.fill(0x080E_0000, &[0x5A; 64]);
        write(&chip, &image(APP, 100_000), false).unwrap();
        assert_eq!(chip.flash(START, 0x8000), application(START, 0x8000));
        assert_eq!(chip.flash(APP, 100_000), application(APP, 100_000));
        assert_eq!(chip.flash(0x080E_0000, 64), [0x5A; 64]);
        assert_eq!(
            chip.erased(),
            [0x0800_8000, 0x0800_c000, 0x0801_0000, 0x0802_0000]
        );
        assert!(chip.started());
    }

    #[test]
    fn erasing_everything_erases_everything() {
        let chip = DfuSimulator::f7();
        chip.fill(0x080C_0000, &[0x5A; 64]);
        let both = image(START, 1000).with(image(APP, 5000)).unwrap();
        write(&chip, &both, true).unwrap();
        assert_eq!(chip.flash(START, 1000), application(START, 1000));
        assert_eq!(chip.flash(APP, 5000), application(APP, 5000));
        assert_eq!(chip.flash(0x080C_0000, 64), [0xFF; 64]);
    }

    #[test]
    fn what_wouldnt_work_is_found_before_anything_is_erased() {
        let chip = DfuSimulator::f4();
        chip.fill(START, &[0xFF; 64]);
        let app = image(APP, 5000);
        assert_eq!(failure(&chip, &app), (DfuError::NoBootloader, false));
        // Erasing everything would take the bootloader too.
        chip.fill(START, &application(START, 64));
        let all = write(&chip, &app, true).unwrap_err();
        assert_eq!(
            (all.error, all.flash_changed),
            (DfuError::NoBootloader, false)
        );

        let large = image(START, 1024 * 1024 + 1);
        let beyond = DfuError::DoesntFit(0x0810_0000);
        assert_eq!(failure(&chip, &large), (beyond, false));

        let locked = DfuSimulator::f4().read_protected();
        let whole = image(START, 5000);
        assert_eq!(failure(&locked, &whole), (DfuError::Protected, false));

        let odd = DfuSimulator::f4().named("@Something else");
        let name = DfuError::UnknownLayout("@Something else".into());
        assert_eq!(failure(&odd, &whole), (name, false));
        for chip in [chip, locked, odd] {
            assert!(chip.erased().is_empty() && !chip.started());
        }
    }

    #[test]
    fn an_application_for_a_chip_with_smaller_sectors_is_refused() {
        // An F4's or F7's: an H7's first sector is 128 kB, and erasing it
        // takes the bootloader along.
        let chip = DfuSimulator::h7();
        chip.fill(START, &application(START, 0x8000));
        chip.fill(APP, &application(APP, 64));
        assert_eq!(
            failure(&chip, &image(APP, 100_000)),
            (DfuError::TakesBootloader(APP), false)
        );
        assert!(chip.erased().is_empty() && !chip.started());
        // An H7's own goes after it.
        let own = 0x0802_0000;
        chip.fill(own, &application(own, 64));
        write(&chip, &image(own, 100_000), false).unwrap();
        assert_eq!(chip.erased(), [own]);
        assert_eq!(chip.flash(START, 0x8000), application(START, 0x8000));
    }

    #[test]
    fn an_application_never_goes_into_the_middle_of_another_program() {
        // Firmware built without a bootloader is one program from the start.
        let chip = DfuSimulator::f4();
        chip.fill(START, &application(START, 500_000));
        let app = image(APP, 100_000);
        assert_eq!(failure(&chip, &app), (DfuError::NoBootloader, false));
        assert!(chip.erased().is_empty() && !chip.started());

        // A bootloader whose application was erased takes one, and takes it
        // again after a write that stopped.
        let chip = DfuSimulator::f4();
        chip.fill(START, &application(START, 0x8000));
        chip.fill(APP, &[0xFF; 64]);
        chip.unplug_after(60);
        assert!(write(&chip, &app, false).unwrap_err().flash_changed);
        chip.plug_in();
        write(&chip, &app, false).unwrap();
        assert_eq!(chip.flash(APP, 100_000), application(APP, 100_000));
    }

    #[test]
    fn a_write_that_didnt_take_is_not_started() {
        // Neither erasing nor writing a protected sector is an error to the
        // chip (AN3156): only reading it back shows it.
        let chip = DfuSimulator::f4().write_protected(0x0800_4000);
        let image = image(START, 50_000);
        assert_eq!(
            failure(&chip, &image),
            (DfuError::Differs(0x0800_4000), true)
        );
        assert!(!chip.started());
    }

    #[test]
    fn a_stopped_update_can_be_run_again() {
        let chip = DfuSimulator::f4();
        let image = image(START, 50_000);
        chip.unplug_after(60);
        assert_eq!(
            failure(&chip, &image),
            (DfuError::Usb(UsbError::Gone), true)
        );
        chip.plug_in();
        write(&chip, &image, false).unwrap();
        assert!(chip.started());

        // Also when the board stayed plugged in and only the app went away.
        let chip = DfuSimulator::f4();
        chip.stall_in_the_middle();
        write(&chip, &image, false).unwrap();
    }
}
