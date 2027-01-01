//! Made-up firmware files, for [`super::BootloaderSimulator`] to be updated with.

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
