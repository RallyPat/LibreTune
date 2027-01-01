//! Command Builder
//!
//! Builds protocol commands from INI format strings.
//!
//! Format string placeholders:
//! - %2i : 16-bit page index (big-endian)
//! - %2o : 16-bit offset (big-endian)  
//! - %2c : 16-bit count/length (big-endian)
//! - %v  : variable-length data bytes
//!
//! For rusEFI/modern protocol, commands are wrapped in CRC framing.

use super::{Packet, ProtocolError};
use byteorder::{BigEndian, ByteOrder, LittleEndian};

/// Build a command from an INI format string
pub struct CommandBuilder {
    /// Use little-endian byte order (for rusEFI)
    little_endian: bool,
}

impl CommandBuilder {
    pub fn new(little_endian: bool) -> Self {
        Self { little_endian }
    }

    /// The number that `%2i` turns back into an INI's `pageIdentifier` bytes,
    /// as they are written. One byte is a plain number; none is `None`.
    pub fn page_identifier(&self, bytes: &[u8]) -> Option<u16> {
        match *bytes {
            [] => None,
            [id] => Some(u16::from(id)),
            [first, second, ..] if self.little_endian => Some(u16::from_le_bytes([first, second])),
            [first, second, ..] => Some(u16::from_be_bytes([first, second])),
        }
    }

    /// Build a read command from format string
    /// e.g., "R%2i%2o%2c" with page=0, offset=0, count=256
    pub fn build_read_command(
        &self,
        format: &str,
        page: u16,
        offset: u16,
        count: u16,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.build_command(format, page, offset, count, &[])
    }

    /// Build a write command from format string
    /// e.g., "C%2i%2o%2c%v" with page=0, offset=0, count=len(data), data
    pub fn build_write_command(
        &self,
        format: &str,
        page: u16,
        offset: u16,
        data: &[u8],
    ) -> Result<Vec<u8>, ProtocolError> {
        self.build_command(format, page, offset, data.len() as u16, data)
    }

    /// Build a burn command from format string
    /// e.g., "B%2i" with page=0
    pub fn build_burn_command(&self, format: &str, page: u16) -> Result<Vec<u8>, ProtocolError> {
        self.build_command(format, page, 0, 0, &[])
    }

    /// Build a CRC check command from format string
    /// e.g., "k%2i%2o%2c" with page=0, offset=0, count=pageSize
    pub fn build_crc_command(
        &self,
        format: &str,
        page: u16,
        offset: u16,
        count: u16,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.build_command(format, page, offset, count, &[])
    }

    /// Build an OCH (Output Channel) command from format string
    /// e.g., "O%2o%2c" with offset=0, count=ochBlockSize
    pub fn build_och_command(
        &self,
        format: &str,
        offset: u16,
        count: u16,
    ) -> Result<Vec<u8>, ProtocolError> {
        self.build_command(format, 0, offset, count, &[])
    }

    /// Generic command builder that parses format string and substitutes values
    fn build_command(
        &self,
        format: &str,
        page: u16,
        offset: u16,
        count: u16,
        data: &[u8],
    ) -> Result<Vec<u8>, ProtocolError> {
        let mut result = Vec::new();
        let chars: Vec<char> = format.chars().collect();
        let mut i = 0;

        while i < chars.len() {
            if chars[i] == '%' && i + 2 <= chars.len() {
                // Check for format specifier
                if i + 2 < chars.len() && chars[i + 1] == '2' {
                    match chars[i + 2] {
                        'i' => {
                            // 16-bit page index
                            let mut buf = [0u8; 2];
                            if self.little_endian {
                                LittleEndian::write_u16(&mut buf, page);
                            } else {
                                BigEndian::write_u16(&mut buf, page);
                            }
                            result.extend_from_slice(&buf);
                            i += 3;
                            continue;
                        }
                        'o' => {
                            // 16-bit offset
                            let mut buf = [0u8; 2];
                            if self.little_endian {
                                LittleEndian::write_u16(&mut buf, offset);
                            } else {
                                BigEndian::write_u16(&mut buf, offset);
                            }
                            result.extend_from_slice(&buf);
                            i += 3;
                            continue;
                        }
                        'c' => {
                            // 16-bit count
                            let mut buf = [0u8; 2];
                            if self.little_endian {
                                LittleEndian::write_u16(&mut buf, count);
                            } else {
                                BigEndian::write_u16(&mut buf, count);
                            }
                            result.extend_from_slice(&buf);
                            i += 3;
                            continue;
                        }
                        _ => {}
                    }
                } else if i + 1 < chars.len() && chars[i + 1] == 'v' {
                    // Variable data
                    result.extend_from_slice(data);
                    i += 2;
                    continue;
                }
            }

            // Backslash escapes. INI command strings carry literal bytes this
            // way — Speeduino's ochGetCommand is `r\$tsCanId\x30%2o%2c`, where
            // `\x30` is the single byte 0x30 selecting the output-channel
            // block. Without this the four characters `\`, `x`, `3`, `0` went
            // out verbatim, making a 10-byte request where the ECU expects 7;
            // it answered with silence and realtime data never arrived.
            if chars[i] == '\\' && i + 1 < chars.len() {
                // Same escape set as `parse_command_string` in connection.rs —
                // the two decoders read the same INI syntax, and diverging on
                // e.g. `\r` would make the same command mean different bytes
                // depending on which path built it.
                let simple = match chars[i + 1] {
                    'n' => Some(b'\n'),
                    'r' => Some(b'\r'),
                    't' => Some(b'\t'),
                    '0' => Some(0u8),
                    '\\' => Some(b'\\'),
                    _ => None,
                };
                if let Some(b) = simple {
                    result.push(b);
                    i += 2;
                    continue;
                }
                match chars[i + 1] {
                    'x' | 'X' if i + 3 < chars.len() => {
                        let hex: String = chars[i + 2..i + 4].iter().collect();
                        if let Ok(b) = u8::from_str_radix(&hex, 16) {
                            result.push(b);
                            i += 4;
                            continue;
                        }
                    }
                    _ => {}
                }
            }

            // Regular character - add as byte
            result.push(chars[i] as u8);
            i += 1;
        }

        Ok(result)
    }

    /// Wrap command in CRC packet for modern protocol
    pub fn wrap_in_packet(&self, command: Vec<u8>) -> Packet {
        Packet::new(command)
    }
}

/// Helper to build a simple single-byte command (legacy protocol)
pub fn legacy_command(cmd: char) -> Vec<u8> {
    vec![cmd as u8]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Speeduino's ochGetCommand is `r\$tsCanId\x30%2o%2c`, where `\x30` is a
    /// single byte selecting the output-channel block. Emitting it as the four
    /// characters `\`, `x`, `3`, `0` made a 10-byte request where the ECU
    /// expects 7 — it answered with silence and realtime data never arrived.
    #[test]
    fn hex_escapes_become_single_bytes() {
        let builder = CommandBuilder::new(true); // Speeduino: little-endian fields
        let cmd = builder
            .build_och_command("r\0\\x30%2o%2c", 0, 130)
            .expect("builds");
        assert_eq!(
            cmd,
            vec![b'r', 0x00, 0x30, 0x00, 0x00, 0x82, 0x00],
            "r | canid | 0x30 | offset u16 LE | count u16 LE"
        );
    }

    /// The escape decode is shared by every command family, not just OCH —
    /// MS-lineage INIs carry `\xNN` bytes in pageReadCommand/pageValueWrite
    /// too, and those go over LEGACY connections. A read command with an
    /// escaped selector byte must come out one byte shorter than its text.
    #[test]
    fn hex_escapes_decode_in_read_commands_too() {
        let builder = CommandBuilder::new(false);
        let cmd = builder
            .build_read_command("r\\x00\\x06%2o%2c", 0, 0x0204, 16)
            .expect("builds");
        assert_eq!(
            cmd,
            vec![b'r', 0x00, 0x06, 0x02, 0x04, 0x00, 0x10],
            "r | canid 0x00 | table 0x06 | offset u16 BE | count u16 BE"
        );
    }

    #[test]
    fn test_read_command_big_endian() {
        let builder = CommandBuilder::new(false);
        let cmd = builder
            .build_read_command("R%2i%2o%2c", 0, 100, 256)
            .unwrap();
        assert_eq!(
            cmd,
            vec![
                b'R', 0, 0, // page 0
                0, 100, // offset 100
                1, 0, // count 256
            ]
        );
    }

    #[test]
    fn test_read_command_little_endian() {
        let builder = CommandBuilder::new(true);
        let cmd = builder
            .build_read_command("R%2i%2o%2c", 1, 0x0100, 0x0200)
            .unwrap();
        assert_eq!(
            cmd,
            vec![
                b'R', 1, 0, // page 1 (little-endian)
                0, 1, // offset 0x0100 (little-endian)
                0, 2, // count 0x0200 (little-endian)
            ]
        );
    }

    #[test]
    fn test_write_command() {
        let builder = CommandBuilder::new(false);
        let data = vec![0xAA, 0xBB, 0xCC];
        let cmd = builder
            .build_write_command("C%2i%2o%2c%v", 0, 50, &data)
            .unwrap();
        assert_eq!(
            cmd,
            vec![
                b'C', 0, 0, // page 0
                0, 50, // offset 50
                0, 3, // count 3
                0xAA, 0xBB, 0xCC, // data
            ]
        );
    }

    #[test]
    fn test_burn_command() {
        let builder = CommandBuilder::new(false);
        let cmd = builder.build_burn_command("B%2i", 0).unwrap();
        assert_eq!(cmd, vec![b'B', 0, 0]);
    }

    #[test]
    fn test_empty_format() {
        let builder = CommandBuilder::new(false);
        // Empty burn command for non-burnable pages
        let cmd = builder.build_burn_command("", 0).unwrap();
        assert!(cmd.is_empty());
    }
}
