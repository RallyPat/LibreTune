//! Firmware updates over DFU, the USB loader every STM32 chip carries in its
//! ROM. No other program is needed.
//!
//! - [`image`] reads the file: `.hex`, `.bin`, `.srec` or `.dfu`.
//! - [`layout`] reads how the chip's flash is divided, which the loader says
//!   in the name of its USB interface.
//! - [`client`] speaks the loader's protocol (ST's AN3156): it erases the
//!   sectors the firmware needs, writes, reads everything back, and starts
//!   the firmware.
//!
//! The loader is in ROM, so nothing written here can damage it. A write that
//! stopped halfway can be run again while the board stays powered, and after
//! that once the board is put in DFU mode by hand.
//! `simulator::DfuSimulator` stands in for the chip in tests.

pub mod client;
pub mod image;
pub mod layout;

pub use client::{update, DfuError, DfuPort, Phase, UsbError};
pub use image::{DfuImage, DfuImageError};
pub use layout::FlashLayout;
