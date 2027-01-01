//! How the chip's flash is divided into sectors.

/// A part of the flash that is erased as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sector {
    pub address: u32,
    pub len: u32,
    /// It can be read, erased and written.
    pub usable: bool,
}

impl Sector {
    fn end(&self) -> u64 {
        u64::from(self.address) + u64::from(self.len)
    }
}

/// The sectors of a chip's own flash, in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlashLayout {
    sectors: Vec<Sector>,
}

/// More sectors than any chip has: the text isn't a layout.
const SECTORS_MAX: usize = 4096;

impl FlashLayout {
    /// Read the name of the loader's flash interface, such as
    /// `@Internal Flash  /0x08000000/04*016Kg,01*064Kg,07*128Kg`: an address,
    /// then how many sectors of what size follow it, repeated for each part.
    /// `None` when this isn't the flash (the option bytes and the one-time
    /// memory have interfaces of their own) or doesn't read as one.
    pub fn read(name: &str) -> Option<Self> {
        let mut parts = name.trim().strip_prefix('@')?.split('/').map(str::trim);
        if !parts.next()?.eq_ignore_ascii_case("Internal Flash") {
            return None;
        }
        let mut sectors = Vec::new();
        while let Some(address) = parts.next() {
            let mut address = u32::from_str_radix(address.strip_prefix("0x")?, 16).ok()?;
            for run in parts.next()?.split(',').map(str::trim) {
                let (count, size) = run.split_once('*')?;
                let kind = size.chars().last().filter(char::is_ascii_alphabetic)?;
                let size = &size[..size.len() - 1];
                let digits = size.trim_end_matches(|c: char| !c.is_ascii_digit());
                let unit = match size[digits.len()..].trim() {
                    "" | "B" => 1,
                    "K" => 1024,
                    "M" => 1024 * 1024,
                    _ => return None,
                };
                let len = digits.trim().parse::<u32>().ok()?.checked_mul(unit)?;
                let count: usize = count.trim().parse().ok()?;
                if len == 0 || sectors.len() + count > SECTORS_MAX {
                    return None;
                }
                for _ in 0..count {
                    sectors.push(Sector {
                        address,
                        len,
                        // "a" reads, "b" erases, "d" writes; "g" is all three.
                        usable: kind.eq_ignore_ascii_case(&'g'),
                    });
                    address = address.checked_add(len)?;
                }
            }
        }
        sectors.sort_by_key(|s| s.address);
        (!sectors.is_empty()).then_some(Self { sectors })
    }

    pub fn sectors(&self) -> &[Sector] {
        &self.sectors
    }

    /// How large the flash is.
    pub fn size(&self) -> u64 {
        self.sectors.iter().map(|s| u64::from(s.len)).sum()
    }

    /// The sectors that hold `len` bytes from `address`; the error is the
    /// first address that has no usable flash.
    pub fn holding(&self, address: u32, len: u32) -> Result<Vec<Sector>, u32> {
        let mut at = u64::from(address);
        let end = at + u64::from(len);
        let mut found = Vec::new();
        while at < end {
            let sector = self
                .sectors
                .iter()
                .find(|s| s.usable && (u64::from(s.address)..s.end()).contains(&at))
                .ok_or(at as u32)?;
            found.push(*sector);
            at = sector.end();
        }
        Ok(found)
    }
}

#[cfg(test)]
mod tests {
    use super::FlashLayout;

    const F4: &str = "@Internal Flash  /0x08000000/04*016Kg,01*064Kg,07*128Kg";

    #[test]
    fn the_sectors_of_each_chip_are_read() {
        let f4 = FlashLayout::read(F4).unwrap();
        assert_eq!(f4.size(), 1024 * 1024);
        assert_eq!(f4.sectors()[5].address, 0x0802_0000);
        let f7 = "@Internal Flash  /0x08000000/04*032Kg,01*128Kg,03*256Kg";
        assert_eq!(FlashLayout::read(f7).unwrap().size(), 1024 * 1024);
        let h7 = "@Internal Flash   /0x08000000/16*128Kg";
        assert_eq!(FlashLayout::read(h7).unwrap().sectors().len(), 16);
        // Two banks with a hole between them, and a size in bytes.
        let banks = "@Internal Flash /0x08000000/8*8 Kg/0x08100000/2*512 g";
        let banks = FlashLayout::read(banks).unwrap();
        assert_eq!(banks.size(), 65536 + 1024);
        assert_eq!(banks.holding(0x0800_f000, 0x2000), Err(0x0801_0000));
        assert_eq!(banks.holding(0x0810_0000, 1024).unwrap().len(), 2);
    }

    #[test]
    fn other_memories_and_nonsense_are_not_the_flash() {
        for name in [
            "@Option Bytes  /0x1FFFC000/01*016 e",
            "@OTP Memory /0x1FFF7800/01*512 e,01*016 e",
            "",
            "@Internal Flash",
            "@Internal Flash  /0x08000000",
            "@Internal Flash  /0x08000000/four*016Kg",
            "@Internal Flash  /0x08000000/99999*016Kg",
            "@Internal Flash  /0xFFFFFFF0/01*016Kg",
            "@Internal Flash  /0x08000000/04*000Kg",
            "@Internal Flash  /0x08000000/04*016Xg",
            "@Internal Flash  /0x08000000/04*é",
        ] {
            assert_eq!(FlashLayout::read(name), None, "{name}");
        }
    }

    #[test]
    fn only_the_sectors_in_use_are_named() {
        let f4 = FlashLayout::read(F4).unwrap();
        let of = |a, len| -> Vec<u32> {
            let held = f4.holding(a, len).unwrap();
            held.iter().map(|s| s.address).collect()
        };
        assert_eq!(of(0x0800_8000, 1), [0x0800_8000]);
        assert_eq!(
            of(0x0800_8000, 0x8001),
            [0x0800_8000, 0x0800_c000, 0x0801_0000]
        );
        assert_eq!(f4.holding(0x080f_ffff, 2), Err(0x0810_0000));
        // Flash the loader may not write.
        let read_only = FlashLayout::read("@Internal Flash /0x08000000/01*016Ka,03*016Kg").unwrap();
        assert_eq!(read_only.holding(0x0800_0000, 16), Err(0x0800_0000));
    }
}
