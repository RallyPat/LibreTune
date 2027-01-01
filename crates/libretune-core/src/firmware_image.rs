//! Where a raw firmware image (`.bin`) belongs in an STM32's flash.
//!
//! A `.bin` carries no address, and the firmware projects ship more than one
//! kind: the application alone, for a board that keeps its bootloader, or the
//! bootloader and the application in one file. The application's own place
//! differs too: 32 kB into the flash on an F4 or F7, 128 kB on an H7. Written
//! to the wrong place, the ECU doesn't start.
//!
//! The image says where it was built to run, though. A Cortex-M program opens
//! with its vector table: the initial stack pointer, then the addresses of
//! the reset, NMI and hard fault handlers. The startup code comes right after
//! the table, so the reset handler's address gives the start of the image.

/// Where the flash begins. An image that starts here holds the bootloader.
pub const FLASH_START: u32 = 0x0800_0000;

/// The largest flash of the chips these ECUs use (2 MB).
pub const FLASH_LEN: u32 = 0x0020_0000;

/// The F7 also shows its flash here, and its firmware is built to run there.
const F7_FLASH_ALIAS: u32 = 0x0020_0000;

/// Programs start on a flash sector; 16 kB is the smallest.
const SECTOR: u32 = 0x4000;

/// How far into the image the reset handler can be: past the vector table,
/// which is at most 1 kB, and what startup code sits before it.
const STARTUP_LEN: u32 = 0x1000;

/// How much of the file [`bin_start_address`] needs.
pub const HEADER_LEN: usize = 16;

/// The flash address a raw image was built for, from its first bytes;
/// `None` when they aren't an STM32 vector table.
pub fn bin_start_address(header: &[u8]) -> Option<u32> {
    let word = |i: usize| {
        let bytes = header.get(i * 4..i * 4 + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    if !is_stack(word(0)?) {
        return None;
    }
    let start = in_flash(word(1)?)? / SECTOR * SECTOR;
    if in_flash(word(1)?)? - start >= STARTUP_LEN {
        return None;
    }
    // The other two handlers live in the same image.
    (in_flash(word(2)?)? >= start && in_flash(word(3)?)? >= start).then_some(start)
}

/// Where a program starts running, from its first bytes: its reset handler's
/// address. `None` when they aren't a program's. [`bin_start_address`] asks
/// for more, as it has to find where the program itself belongs.
pub fn reset_handler(data: &[u8]) -> Option<u32> {
    let word = |i: usize| {
        let bytes = data.get(i * 4..i * 4 + 4)?;
        Some(u32::from_le_bytes(bytes.try_into().ok()?))
    };
    word(0).filter(|w| is_stack(*w))?;
    in_flash(word(1)?)
}

/// The first word of a program: the top of its stack, in one of the RAMs.
pub(crate) fn is_stack(word: u32) -> bool {
    let ram = [0x1000_0000..0x1008_0000, 0x2000_0000..0x3900_0000];
    word.is_multiple_of(4) && ram.iter().any(|r| r.contains(&word))
}

/// A handler's address in the flash's usual range. Handlers are odd: the low
/// bit says "Thumb code".
fn in_flash(handler: u32) -> Option<u32> {
    if handler.is_multiple_of(2) {
        return None;
    }
    let address = if (F7_FLASH_ALIAS..F7_FLASH_ALIAS + FLASH_LEN).contains(&handler) {
        handler - F7_FLASH_ALIAS + FLASH_START
    } else {
        handler
    };
    (FLASH_START..FLASH_START + FLASH_LEN)
        .contains(&address)
        .then_some(address - 1)
}

#[cfg(test)]
mod tests {
    use super::{bin_start_address, FLASH_START};

    fn header(words: [u32; 4]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// The first words of files released by FOME and rusEFI in December 2026.
    #[test]
    fn released_images_say_where_they_belong() {
        let cases = [
            // Bootloader and application in one file.
            (
                "FOME F4 fome.bin",
                [0x2000_1020, 0x0800_0351, 0x0800_3d95, 0x0800_0391],
                FLASH_START,
            ),
            (
                "FOME F7 fome.bin",
                [0x2002_1020, 0x0020_0371, 0x0020_3cc9, 0x0020_03a1],
                FLASH_START,
            ),
            (
                "FOME H7 fome.bin",
                [0x2000_1000, 0x0800_0411, 0x0800_4759, 0x0800_0441],
                FLASH_START,
            ),
            (
                "rusEFI F4 rusefi.bin",
                [0x2000_1010, 0x0800_0349, 0x0800_3b75, 0x0800_0389],
                FLASH_START,
            ),
            (
                "rusEFI F7 rusefi.bin",
                [0x2002_1000, 0x0020_03d5, 0x0027_154d, 0x0020_0405],
                FLASH_START,
            ),
            // The application alone (what each update .srec holds).
            (
                "FOME F4 application",
                [0x2000_1020, 0x0800_83b9, 0x0802_4d01, 0x0800_83f9],
                0x0800_8000,
            ),
            (
                "FOME F7 application",
                [0x2002_1020, 0x0020_83d9, 0x0021_e971, 0x0020_8409],
                0x0800_8000,
            ),
            (
                "FOME H7 application",
                [0x2000_1000, 0x0802_0479, 0x0803_78d1, 0x0802_04a9],
                0x0802_0000,
            ),
        ];
        for (name, words, start) in cases {
            assert_eq!(bin_start_address(&header(words)), Some(start), "{name}");
        }
    }

    #[test]
    fn anything_else_gives_no_address() {
        let good = [0x2000_1020, 0x0800_83b9, 0x0802_4d01, 0x0800_83f9];
        let with = |i: usize, word: u32| {
            let mut words = good;
            words[i] = word;
            bin_start_address(&header(words))
        };
        assert_eq!(bin_start_address(&[]), None);
        assert_eq!(bin_start_address(&header(good)[..12]), None, "cut short");
        assert_eq!(bin_start_address(&[0xff; 64]), None, "blank flash");
        assert_eq!(bin_start_address(&[0; 64]), None);
        assert_eq!(with(0, 0x0800_0000), None, "the stack isn't in RAM");
        assert_eq!(with(0, 0x2000_1021), None, "an odd stack pointer");
        assert_eq!(with(1, 0x0800_83b8), None, "not a Thumb address");
        assert_eq!(with(1, 0x0900_0001), None, "outside the flash");
        assert_eq!(with(1, 0x0800_b001), None, "too far to tell the start");
        assert_eq!(with(2, 0x0800_0351), None, "a handler before the image");
    }
}
