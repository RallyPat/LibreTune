//! Firmware updates through OpenBLT, the bootloader rusEFI, FOME and epicEFI
//! boards carry, over the ECU's own USB serial port. No other program is
//! needed.
//!
//! - [`image`] reads the file: the `.srec` a release ships for updates, or a
//!   `.bin` with the application alone.
//! - [`client`] speaks the bootloader's protocol: XCP packets, each behind a
//!   length byte. It erases, writes, and restarts the ECU.
//!
//! The bootloader sits in its own part of the flash and refuses to be erased
//! or written. It checks the whole application before starting it, so after
//! an update that stopped halfway it stays in charge, and the update can be
//! run again. `simulator::BootloaderSimulator` stands in for it in tests.

pub mod client;
pub mod image;

pub use client::{Bootloader, OpenBltError, Phase};
pub use image::{FirmwareImage, ImageError, Segment};
