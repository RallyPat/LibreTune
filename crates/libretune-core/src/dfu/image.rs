//! The firmware a DFU update writes. Unlike an OpenBLT update it may hold the
//! bootloader, alone or with the application.

use crate::firmware_image::{reset_handler, FLASH_LEN, FLASH_START};
use crate::openblt::image::{joined, srec_segments, ImageError, Segment};
use thiserror::Error;

/// Flash is written in steps of up to 32 bytes (an H7's), and starts on one.
const STEP: usize = 32;

/// What erased flash reads as.
pub(super) const BLANK: u8 = 0xFF;

/// Why a file can't be written over DFU.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DfuImageError {
    #[error(transparent)]
    File(#[from] ImageError),
    #[error("Line {0} of the file isn't a valid .hex line: the file is damaged or incomplete.")]
    BadHexLine(usize),
    #[error("This isn't a DFU file for an STM32, or it is damaged.")]
    BadDfu,
    #[error("LibreTune writes .hex, .bin, .srec and .dfu files over DFU.")]
    UnknownKind,
    #[error("LibreTune can't read from this .bin where it belongs. Use the .hex file, or give the flash address.")]
    NoAddress,
}

/// Firmware checked to be a program for an STM32's flash. Its segments are in
/// order, don't touch, and are padded to whole steps with blank bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DfuImage {
    segments: Vec<Segment>,
}

impl DfuImage {
    /// Read a file by its extension, without the dot. `address` is where a
    /// raw `.bin` belongs.
    pub fn read(ext: &str, data: Vec<u8>, address: Option<u32>) -> Result<Self, DfuImageError> {
        let segments = match ext.to_ascii_lowercase().as_str() {
            "bin" if data.is_empty() => Err(ImageError::Empty)?,
            "bin" => vec![Segment {
                address: address.ok_or(DfuImageError::NoAddress)?,
                data,
            }],
            "hex" => hex_segments(&String::from_utf8_lossy(&data))?,
            "srec" | "s19" => srec_segments(&String::from_utf8_lossy(&data))?,
            "dfu" => dfu_segments(&data)?,
            _ => return Err(DfuImageError::UnknownKind),
        };
        Self::checked(segments)
    }

    /// The bootloader and the application, written together.
    pub fn with(self, other: Self) -> Result<Self, DfuImageError> {
        Self::checked([self.segments, other.segments].concat())
    }

    fn checked(segments: Vec<Segment>) -> Result<Self, DfuImageError> {
        // Checked first: adding them up may not overflow.
        if let Some(s) = segments
            .iter()
            .find(|s| u32::try_from(u64::from(s.address) + s.data.len() as u64).is_err())
        {
            Err(ImageError::OutsideFlash(s.address))?;
        }
        let segments = joined(segments)?;
        let first = segments.first().ok_or(ImageError::Empty)?;
        let flash = u64::from(FLASH_START)..u64::from(FLASH_START + FLASH_LEN);
        for s in &segments {
            if !flash.contains(&s.address.into()) {
                Err(ImageError::OutsideFlash(s.address))?;
            }
            if u64::from(s.address) + s.data.len() as u64 > flash.end {
                Err(ImageError::OutsideFlash(flash.end as u32))?;
            }
        }
        // It may be past a hole in the file, in another run of bytes.
        let runs = reset_handler(&first.data)
            .is_some_and(|r| segments.iter().any(|s| (s.address..s.end()).contains(&r)));
        if !runs {
            Err(ImageError::NotAnApplication)?;
        }
        Ok(Self {
            segments: padded(segments),
        })
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    pub fn start(&self) -> u32 {
        self.segments[0].address
    }

    /// It starts at the start of the flash, where the chip starts a program.
    pub fn starts_the_chip(&self) -> bool {
        self.start() == FLASH_START
    }

    /// How many bytes there are to write.
    pub fn size(&self) -> usize {
        self.segments.iter().map(|s| s.data.len()).sum()
    }
}

/// Fill each run up to whole steps, joining those that then meet.
fn padded(segments: Vec<Segment>) -> Vec<Segment> {
    let mut out: Vec<Segment> = Vec::new();
    for s in segments {
        let before = s.address as usize % STEP;
        let address = s.address - before as u32;
        match out.last_mut() {
            Some(last) if address <= last.end() => {
                // The last step of the run before holds this one's start.
                let at = (s.address - last.address) as usize;
                last.data.truncate(at);
                last.data.resize(at, BLANK);
                last.data.extend(s.data);
            }
            _ => {
                let mut data = vec![BLANK; before];
                data.extend(s.data);
                out.push(Segment { address, data });
            }
        }
        if let Some(last) = out.last_mut() {
            let whole = last.data.len().next_multiple_of(STEP);
            last.data.resize(whole, BLANK);
        }
    }
    out
}

/// Intel HEX: ":", then in hex a count, a 16-bit address, a type, data and a
/// checksum that makes them add up to 0. Types 2 and 4 give the address's
/// upper part for the lines after them; type 1 ends the file.
fn hex_segments(text: &str) -> Result<Vec<Segment>, DfuImageError> {
    let mut segments: Vec<Segment> = Vec::new();
    let mut base = 0u32;
    let mut lines = 0;
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        lines = i + 1;
        let bad = DfuImageError::BadHexLine(lines);
        let Some((kind, offset, data)) = hex_line(line) else {
            return Err(bad);
        };
        match (kind, data.as_slice()) {
            (0, _) => {
                let address = base.checked_add(offset.into()).ok_or(bad.clone())?;
                address.checked_add(data.len() as u32).ok_or(bad)?;
                match segments.last_mut() {
                    Some(last) if last.end() == address => last.data.extend(data),
                    _ => segments.push(Segment { address, data }),
                }
            }
            (1, []) => return Ok(segments),
            (2, [high, low]) => base = u32::from(u16::from_be_bytes([*high, *low])) << 4,
            (4, [high, low]) => base = u32::from(u16::from_be_bytes([*high, *low])) << 16,
            // Where the program starts; its vector table says so too.
            (3 | 5, _) => {}
            _ => return Err(bad),
        }
    }
    // Without its last line the file was cut off, and so was the firmware.
    if lines == 0 {
        Err(ImageError::Empty)?;
    }
    Err(DfuImageError::BadHexLine(lines + 1))
}

fn hex_line(line: &str) -> Option<(u8, u16, Vec<u8>)> {
    let hex = line.strip_prefix(':')?;
    if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).ok())
        .collect::<Option<_>>()?;
    let sum = bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    let [count, high, low, kind, rest @ ..] = bytes.as_slice() else {
        return None;
    };
    let data = rest.get(..usize::from(*count))?;
    (sum == 0 && rest.len() == data.len() + 1).then(|| {
        let offset = u16::from_be_bytes([*high, *low]);
        (*kind, offset, data.to_vec())
    })
}

/// ST's `.dfu` (UM0391): an 11-byte prefix, for each USB interface a 274-byte
/// header and its runs of data, and a 16-byte suffix that ends in a CRC of
/// everything before it. Its numbers are little-endian, though UM0391 says
/// otherwise.
fn dfu_segments(data: &[u8]) -> Result<Vec<Segment>, DfuImageError> {
    const SUFFIX: usize = 16;
    let bad = || DfuImageError::BadDfu;
    let body = data.len().checked_sub(SUFFIX).ok_or_else(bad)?;
    let (body, suffix) = data.split_at(body);
    let crc = u32::from_le_bytes(suffix[12..].try_into().map_err(|_| bad())?);
    if &suffix[8..11] != b"UFD" || !crc32fast::hash(&data[..data.len() - 4]) != crc {
        return Err(bad());
    }
    let mut rest = body;
    let mut take = |n: usize| -> Result<&[u8], DfuImageError> {
        let (taken, left) = rest.split_at_checked(n).ok_or_else(bad)?;
        rest = left;
        Ok(taken)
    };
    let number = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let prefix = take(11)?;
    if &prefix[..6] != b"DfuSe\x01" || number(&prefix[6..]) as usize != body.len() {
        return Err(bad());
    }
    let mut segments = Vec::new();
    for _ in 0..prefix[10] {
        let target = take(274)?;
        // Interface 0 is the flash; the others hold the chip's options,
        // which an update has no business changing.
        if &target[..6] != b"Target" || target[6] != 0 {
            return Err(bad());
        }
        for _ in 0..number(&target[270..]) {
            let header = take(8)?;
            let (address, len) = (number(header), number(&header[4..]) as usize);
            segments.push(Segment {
                address,
                data: take(len)?.to_vec(),
            });
        }
    }
    segments.retain(|s| !s.data.is_empty());
    Ok(segments)
}

#[cfg(test)]
mod tests {
    use super::{DfuImage, DfuImageError};
    use crate::openblt::image::{ImageError, Segment};
    use crate::simulator::firmware_file::{application, dfu, hex, srec};

    const APP: u32 = 0x0800_8000;

    fn read(ext: &str, data: impl Into<Vec<u8>>) -> Result<DfuImage, DfuImageError> {
        DfuImage::read(ext, data.into(), None)
    }

    #[test]
    fn every_kind_of_file_gives_the_same_firmware() {
        // Over a 64 kB border, where a .hex moves its base address.
        let app = application(APP, 0x9000);
        let one = [Segment {
            address: APP,
            data: app.clone(),
        }];
        let bin = DfuImage::read("BIN", app.clone(), Some(APP)).unwrap();
        assert_eq!(bin.segments(), one);
        assert!(!bin.starts_the_chip());
        for (ext, data) in [
            ("hex", hex(APP, &app).into_bytes()),
            ("srec", srec(APP, &app).into_bytes()),
            ("dfu", dfu(APP, &app)),
        ] {
            assert_eq!(read(ext, data).unwrap().segments(), one, "{ext}");
        }
        assert_eq!(read("bin", app), Err(DfuImageError::NoAddress));
        assert_eq!(read("elf", ""), Err(DfuImageError::UnknownKind));
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let app = application(APP, 1000);
        let text = hex(APP, &app);
        let changed = text.replacen(":10", ":11", 1);
        assert_eq!(read("hex", changed), Err(DfuImageError::BadHexLine(2)));
        let cut = &text[..text.len() / 2];
        assert!(matches!(
            read("hex", cut),
            Err(DfuImageError::BadHexLine(_))
        ));
        let no_end: Vec<&str> = text.lines().collect();
        let no_end = no_end[..no_end.len() - 1].join("\n");
        assert!(matches!(
            read("hex", no_end),
            Err(DfuImageError::BadHexLine(_))
        ));
        assert_eq!(read("hex", "\n"), Err(ImageError::Empty.into()));
        assert_eq!(read("bin", ""), Err(ImageError::Empty.into()));

        let good = dfu(APP, &app);
        for at in [0, 5, 7, 20, 290, good.len() - 1] {
            let mut data = good.clone();
            data[at] ^= 1;
            assert_eq!(read("dfu", data), Err(DfuImageError::BadDfu), "byte {at}");
        }
        assert_eq!(read("dfu", &good[..200]), Err(DfuImageError::BadDfu));
        assert_eq!(read("dfu", &good[..3]), Err(DfuImageError::BadDfu));
    }

    #[test]
    fn what_isnt_a_program_for_the_flash_is_refused() {
        let app = application(APP, 1000);
        assert_eq!(
            DfuImage::read("bin", app.clone(), Some(0x0801_0000)),
            Err(ImageError::NotAnApplication.into()),
            "a program for somewhere else"
        );
        assert_eq!(
            read("hex", hex(APP, &[0xFF; 64])),
            Err(ImageError::NotAnApplication.into())
        );
        let ram = application(0x2000_0000, 64);
        assert_eq!(
            read("hex", hex(0x2000_0000, &ram)),
            Err(ImageError::OutsideFlash(0x2000_0000).into())
        );
    }

    /// As rusEFI's `.hex` files have one, between the vector table and the code.
    #[test]
    fn a_hole_before_the_code_is_filled_in() {
        let mut app = application(APP, 2000);
        let file =
            hex(APP, &app[..512]).replace(":00000001FF\r\n", "") + &hex(APP + 520, &app[520..]);
        app[512..520].fill(0xFF);
        let image = read("hex", file).unwrap();
        assert_eq!(image.segments()[0].data[..2000], app);
    }

    #[test]
    fn a_bootloader_and_an_application_become_one_image() {
        let boot = DfuImage::read("bin", application(0x0800_0000, 1000), Some(0x0800_0000));
        let app = DfuImage::read("bin", application(APP, 900), Some(APP));
        let both = boot.clone().unwrap().with(app.clone().unwrap()).unwrap();
        assert!(both.starts_the_chip());
        assert_eq!(both.segments().len(), 2);
        assert_eq!(both.size(), 1024 + 928, "whole steps of 32 bytes");
        assert!(both.segments()[0].data[1000..].iter().all(|b| *b == 0xFF));
        let twice = app.clone().unwrap().with(app.unwrap());
        assert_eq!(twice, Err(ImageError::Overlap(APP).into()));
    }

    #[test]
    fn runs_that_share_a_step_are_written_once() {
        let app = application(APP, 1000);
        // Bytes 1000 to 1003 are missing from the file.
        let mut text = hex(APP, &app);
        let end = text.find(":00000001FF").unwrap();
        text.insert_str(end, ":0483EC00AABBCCDD7F\n");
        let image = read("hex", text).unwrap();
        let [one] = image.segments() else {
            panic!("{image:?}")
        };
        assert_eq!(one.data.len(), 1024);
        assert_eq!(one.data[..1000], app);
        let blank = 0xFF;
        let rest = [blank, blank, blank, blank, 0xAA, 0xBB, 0xCC, 0xDD, blank];
        assert_eq!(one.data[1000..1009], rest);
    }
}
