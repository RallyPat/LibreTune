//! The firmware an update writes: runs of bytes and where each belongs.

use crate::firmware_image::{bin_start_address, FLASH_LEN, FLASH_START, HEADER_LEN};
use thiserror::Error;

/// Why a file can't be used for an OpenBLT update.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ImageError {
    #[error("Line {0} of the file isn't a valid S-record: the file is damaged or incomplete.")]
    BadRecord(usize),
    #[error("The file has no firmware in it.")]
    Empty,
    #[error("The file writes the same address twice (0x{0:08X}).")]
    Overlap(u32),
    #[error(
        "This file holds the bootloader, which an OpenBLT update can't replace. Choose the \
         release's update file (its name ends in _update.srec)."
    )]
    HoldsBootloader,
    #[error("The file writes outside the chip's flash (0x{0:08X}).")]
    OutsideFlash(u32),
    #[error("This isn't firmware for an STM32 ECU: it doesn't start with a program.")]
    NotAnApplication,
}

/// Bytes that belong together in the flash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub address: u32,
    pub data: Vec<u8>,
}

impl Segment {
    pub fn end(&self) -> u32 {
        self.address + self.data.len() as u32
    }
}

/// An application checked to be one the bootloader can take. Its segments
/// are in order and don't touch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirmwareImage {
    segments: Vec<Segment>,
}

impl FirmwareImage {
    /// Read Motorola S-records (`.srec`, `.s19`).
    pub fn from_srec(text: &str) -> Result<Self, ImageError> {
        Self::checked(srec_segments(text)?)
    }

    /// Read a raw `.bin`: it belongs where its own vector table says.
    pub fn from_bin(data: Vec<u8>) -> Result<Self, ImageError> {
        let address = bin_start_address(&data).ok_or(ImageError::NotAnApplication)?;
        Self::checked(vec![Segment { address, data }])
    }

    fn checked(segments: Vec<Segment>) -> Result<Self, ImageError> {
        let first = segments.first().ok_or(ImageError::Empty)?;
        let flash = FLASH_START..FLASH_START + FLASH_LEN;
        for s in &segments {
            if !flash.contains(&s.address) {
                return Err(ImageError::OutsideFlash(s.address));
            }
            if s.end() > flash.end {
                return Err(ImageError::OutsideFlash(flash.end));
            }
        }
        if first.address == FLASH_START {
            return Err(ImageError::HoldsBootloader);
        }
        let header = &first.data[..first.data.len().min(HEADER_LEN)];
        if bin_start_address(header) != Some(first.address) {
            return Err(ImageError::NotAnApplication);
        }
        Ok(Self { segments })
    }

    pub fn segments(&self) -> &[Segment] {
        &self.segments
    }

    /// Where the application starts.
    pub fn start(&self) -> u32 {
        self.segments[0].address
    }

    /// How many bytes there are to write.
    pub fn size(&self) -> usize {
        self.segments.iter().map(|s| s.data.len()).sum()
    }
}

/// The runs of bytes in Motorola S-records.
pub(crate) fn srec_segments(text: &str) -> Result<Vec<Segment>, ImageError> {
    let mut records = Vec::new();
    let mut ended = false;
    for (i, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        match read_record(line).ok_or(ImageError::BadRecord(i + 1))? {
            Record::Data(segment) => records.push(segment),
            Record::End => ended = true,
            Record::Other => {}
        }
    }
    // Without its last line the file was cut off, and so was the firmware.
    if !ended && !records.is_empty() {
        return Err(ImageError::BadRecord(text.lines().count() + 1));
    }
    joined(records)
}

/// Put runs in order, and those that meet together.
pub(crate) fn joined(mut records: Vec<Segment>) -> Result<Vec<Segment>, ImageError> {
    records.sort_by_key(|s| s.address);
    let mut segments: Vec<Segment> = Vec::new();
    for record in records {
        match segments.last_mut() {
            Some(last) if record.address < last.end() => {
                return Err(ImageError::Overlap(record.address))
            }
            Some(last) if record.address == last.end() => last.data.extend(record.data),
            _ => segments.push(record),
        }
    }
    Ok(segments)
}

enum Record {
    Data(Segment),
    End,
    /// The header (S0) and the record counts (S5, S6).
    Other,
}

/// One S-record: "S", its type, then in hex a count, an address, data and a
/// checksum. `None` when any of it is wrong.
fn read_record(line: &str) -> Option<Record> {
    let kind = *line.as_bytes().get(1)?;
    let hex = line.strip_prefix('S')?.get(1..)?;
    if hex.len() % 2 != 0 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
        .collect::<Result<_, _>>()
        .ok()?;
    let (count, body) = bytes.split_first()?;
    // The checksum makes every byte after "Sn" add up to 0xFF.
    let sum = bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b));
    if usize::from(*count) != body.len() || sum != 0xFF {
        return None;
    }
    let address_len = match kind {
        b'1' => 2,
        b'2' => 3,
        b'3' => 4,
        b'7' | b'8' | b'9' => return Some(Record::End),
        b'0' | b'5' | b'6' => return Some(Record::Other),
        _ => return None,
    };
    let body = &body[..body.len() - 1];
    let address = body
        .get(..address_len)?
        .iter()
        .fold(0u32, |a, b| a << 8 | u32::from(*b));
    let data = body[address_len..].to_vec();
    if data.is_empty() {
        return Some(Record::Other);
    }
    address.checked_add(data.len() as u32)?;
    Some(Record::Data(Segment { address, data }))
}

#[cfg(test)]
mod tests {
    use super::{FirmwareImage, ImageError, Segment};
    use crate::simulator::firmware_file::{application, srec};

    const APP: u32 = 0x0800_8000;

    #[test]
    fn an_update_file_becomes_one_run_of_bytes() {
        let app = application(APP, 1000);
        // Records may come in any order, with a header before them.
        let text = srec(APP, &app);
        let mut lines: Vec<&str> = text.lines().collect();
        lines.swap(3, 20);
        lines.insert(0, "S00600004844521B");
        let image = FirmwareImage::from_srec(&lines.join("\n")).unwrap();
        assert_eq!(
            image.segments(),
            [Segment {
                address: APP,
                data: app.clone()
            }]
        );
        assert_eq!((image.start(), image.size()), (APP, 1000));
        assert_eq!(FirmwareImage::from_bin(app).unwrap(), image);
    }

    #[test]
    fn a_gap_makes_two_segments() {
        let app = application(APP, 64);
        let text = srec(APP + 0x1000, &[1, 2, 3]) + &srec(APP, &app);
        let image = FirmwareImage::from_srec(&text).unwrap();
        let at: Vec<_> = image
            .segments()
            .iter()
            .map(|s| (s.address, s.data.len()))
            .collect();
        assert_eq!(at, [(APP, 64), (APP + 0x1000, 3)]);
    }

    #[test]
    fn a_damaged_file_is_refused() {
        let text = srec(APP, &application(APP, 64));
        let error = |text: &str| FirmwareImage::from_srec(text).unwrap_err();
        let digit = text.replacen("20", "21", 1);
        assert_eq!(error(&digit), ImageError::BadRecord(1), "a wrong checksum");
        assert_eq!(error("S3"), ImageError::BadRecord(1));
        assert_eq!(error("hello"), ImageError::BadRecord(1));
        assert_eq!(error("Sé00"), ImageError::BadRecord(1));
        let cut = &text[..text.len() / 2];
        assert!(matches!(error(cut), ImageError::BadRecord(_)), "cut short");
        // Cut exactly between two lines, only the missing end tells.
        let whole_lines: Vec<&str> = text.lines().take(2).collect();
        assert_eq!(error(&whole_lines.join("\n")), ImageError::BadRecord(3));
        assert_eq!(error(""), ImageError::Empty);
        let twice = srec(APP, &application(APP, 64)) + &srec(APP + 8, &[1]);
        assert_eq!(error(&twice), ImageError::Overlap(APP + 8));
    }

    #[test]
    fn only_an_application_is_taken() {
        let bootloader = application(0x0800_0000, 64);
        assert_eq!(
            FirmwareImage::from_bin(bootloader.clone()),
            Err(ImageError::HoldsBootloader)
        );
        assert_eq!(
            FirmwareImage::from_srec(&srec(0x0800_0000, &bootloader)),
            Err(ImageError::HoldsBootloader)
        );
        assert_eq!(
            FirmwareImage::from_bin(vec![0xFF; 64]),
            Err(ImageError::NotAnApplication)
        );
        // Built for one address and placed at another.
        assert_eq!(
            FirmwareImage::from_srec(&srec(0x0802_0000, &application(APP, 64))),
            Err(ImageError::NotAnApplication)
        );
        assert_eq!(
            FirmwareImage::from_srec(&srec(0x2000_0000, &[0; 16])),
            Err(ImageError::OutsideFlash(0x2000_0000))
        );
    }
}
