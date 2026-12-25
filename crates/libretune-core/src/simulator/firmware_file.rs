//! Made-up firmware files, for [`super::BootloaderSimulator`] and
//! [`super::DfuSimulator`] to be updated with.

/// An application built to start at `start`.
pub fn application(start: u32, len: usize) -> Vec<u8> {
    let words = [0x2000_1020, start + 0x351, start + 0x3d95, start + 0x391];
    let mut data: Vec<u8> = words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
    data.extend((data.len()..len).map(|i| (i * 7 + i / 251) as u8));
    data
}

/// `data` at `address` as an `.srec`, 16 bytes a line like the releases'.
pub fn srec(address: u32, data: &[u8]) -> String {
    let line = |kind: u8, address: u32, data: &[u8]| {
        let mut bytes = vec![data.len() as u8 + 5];
        bytes.extend(address.to_be_bytes());
        bytes.extend(data);
        let sum = bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        bytes.push(!sum);
        let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
        format!("S{kind}{hex}\r\n")
    };
    let mut text = String::new();
    for (i, chunk) in data.chunks(16).enumerate() {
        text += &line(3, address + i as u32 * 16, chunk);
    }
    text + &line(7, address, &[])
}

/// `data` at `address` as Intel HEX, 16 bytes a line.
pub fn hex(address: u32, data: &[u8]) -> String {
    let line = |kind: u8, offset: u16, data: &[u8]| {
        let mut bytes = vec![data.len() as u8];
        bytes.extend(offset.to_be_bytes());
        bytes.push(kind);
        bytes.extend(data);
        let sum = bytes.iter().fold(0u8, |a, b| a.wrapping_add(*b));
        bytes.push(sum.wrapping_neg());
        let hex: String = bytes.iter().map(|b| format!("{b:02X}")).collect();
        format!(":{hex}\r\n")
    };
    let mut text = String::new();
    let mut base = None;
    for (i, chunk) in data.chunks(16).enumerate() {
        let at = address + i as u32 * 16;
        if base != Some(at >> 16) {
            base = Some(at >> 16);
            text += &line(4, 0, &((at >> 16) as u16).to_be_bytes());
        }
        text += &line(0, at as u16, chunk);
    }
    text + &line(1, 0, &[])
}

/// `data` at `address` as ST's `.dfu`.
pub fn dfu(address: u32, data: &[u8]) -> Vec<u8> {
    let len = data.len() as u32;
    let mut out = b"DfuSe\x01".to_vec();
    out.extend((11 + 274 + 8 + len).to_le_bytes());
    out.push(1);
    out.extend(b"Target\0");
    out.extend([0; 4 + 255]);
    out.extend((8 + len).to_le_bytes());
    out.extend(1u32.to_le_bytes());
    out.extend(address.to_le_bytes());
    out.extend(len.to_le_bytes());
    out.extend(data);
    out.extend([0xFF, 0xFF, 0x11, 0xDF, 0x83, 0x04, 0x1A, 0x01]);
    out.extend(b"UFD\x10");
    let crc = !crc32fast::hash(&out);
    out.extend(crc.to_le_bytes());
    out
}
