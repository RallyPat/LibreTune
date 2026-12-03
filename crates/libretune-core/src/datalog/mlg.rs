//! MegaLogViewer binary logs (`.mlg`, format versions 1 and 2).
//!
//! The format TunerStudio writes and MegaLogViewer reads. Only reading is
//! implemented: LibreTune records to `.ltlog`, and the reason to understand `.mlg`
//! is to open logs captured by TunerStudio.
//!
//! Layout, all values big-endian:
//!
//! ```text
//! header      24 bytes  "MLVLG\0", version u16, capture time u32,
//!                       info offset u32, data offset u32,
//!                       record length u16, field count u16
//! field       89 bytes  type u8, name [34], units [10], display style u8,
//!                       scale f32, transform f32, digits u8, category [34]
//! info                  the tune the log was captured with, as MSQ text
//!                       (version 1: a short signature and capture-date note)
//! record                kind u8, counter u8, clock u16 (10 µs ticks), then
//!                       either a payload plus its checksum u8 (kind 0), or
//!                       50 bytes of marker text (kind 1)
//! ```
//!
//! Version 1, written by older TunerStudio releases (e.g. the 2021–2022
//! Speeduino logs used to develop this), differs only ahead of the records: the
//! header is 22 bytes because the info offset is a u16, and a field descriptor
//! is 55 bytes because it has no category. Records are framed identically.

use std::fs::File;
use std::io::{self, BufReader, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use super::LogEntry;

const MAGIC: &[u8; 6] = b"MLVLG\0";
/// Magic plus format version, common to every version's header.
const PREAMBLE_LEN: usize = 8;
/// Widest header (version 2); version 1 uses the first 22 bytes of the layout.
const MAX_HEADER_LEN: usize = 24;
/// kind + counter + 16-bit clock, ahead of every record payload.
const RECORD_PREFIX_LEN: usize = 4;
const KIND_DATA: u8 = 0;
const KIND_MARKER: u8 = 1;
/// Marker text is a fixed-width field, so a marker record is always 54 bytes.
const MARKER_TEXT_LEN: usize = 50;
/// The record clock counts 10 µs ticks and wraps every 65536 of them.
const CLOCK_TICK_MICROS: u64 = 10;
const CLOCK_WRAP: u64 = 1 << 16;
/// A rollover lands the clock near zero, so a backward step is only read as
/// one when it crosses most of the range. Smaller backward steps are records
/// out of order, or a corrupt prefix — it carries no checksum of its own —
/// and must not be paid for with 655 ms of invented elapsed time.
const CLOCK_WRAP_MARGIN: u16 = 1 << 15;

/// A scalar as stored in a record payload.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FieldType {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    I64,
    F32,
}

impl FieldType {
    fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::U8,
            1 => Self::I8,
            2 => Self::U16,
            3 => Self::I16,
            4 => Self::U32,
            5 => Self::I32,
            6 => Self::I64,
            7 => Self::F32,
            _ => return None,
        })
    }

    fn width(self) -> usize {
        match self {
            Self::U8 | Self::I8 => 1,
            Self::U16 | Self::I16 => 2,
            Self::U32 | Self::I32 | Self::F32 => 4,
            Self::I64 => 8,
        }
    }

    /// Decode exactly `self.width()` bytes into the stored number.
    fn read(self, bytes: &[u8]) -> f64 {
        fn array<const N: usize>(bytes: &[u8]) -> [u8; N] {
            bytes[..N].try_into().expect("caller slices to width")
        }
        match self {
            Self::U8 => bytes[0] as f64,
            Self::I8 => bytes[0] as i8 as f64,
            Self::U16 => u16::from_be_bytes(array(bytes)) as f64,
            Self::I16 => i16::from_be_bytes(array(bytes)) as f64,
            Self::U32 => u32::from_be_bytes(array(bytes)) as f64,
            Self::I32 => i32::from_be_bytes(array(bytes)) as f64,
            Self::I64 => i64::from_be_bytes(array(bytes)) as f64,
            Self::F32 => f32::from_be_bytes(array(bytes)) as f64,
        }
    }
}

struct MlgField {
    name: String,
    units: String,
    field_type: FieldType,
    offset: usize,
    scale: f32,
    transform: f32,
}

impl MlgField {
    fn value(&self, payload: &[u8]) -> f64 {
        let raw = self
            .field_type
            .read(&payload[self.offset..self.offset + self.field_type.width()]);
        (raw + self.transform as f64) * self.scale as f64
    }
}

/// The elapsed-seconds channel TunerStudio writes as field 0. Where a log has
/// it, it is the only timeline that survives a pause in logging: the 16-bit
/// record clock wraps every 655 ms, so a longer gap cannot be recovered from
/// it at all.
fn time_channel(fields: &[MlgField]) -> Option<usize> {
    fields
        .iter()
        .position(|f| f.name.eq_ignore_ascii_case("time") && f.units == "s")
}

/// Seconds since the first record, as a `Duration`. Guards the conversion:
/// the values come from the file, so they can be negative, NaN, or absurd.
fn elapsed(seconds: f64) -> Duration {
    Duration::try_from_secs_f64(seconds).unwrap_or(Duration::ZERO)
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

/// A fixed-width, NUL-padded string. TunerStudio writes UTF-8 into these.
fn read_name(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|b| *b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).trim().to_string()
}

struct Header {
    /// Header length for this format version: 22 bytes in v1, 24 in v2.
    len: usize,
    /// Field descriptor length: 55 bytes in v1, 89 in v2 (adds a category).
    descriptor_len: usize,
    data_start: u64,
    record_len: usize,
    field_count: usize,
}

fn read_header(reader: &mut impl Read) -> io::Result<Header> {
    let mut bytes = [0u8; MAX_HEADER_LEN];
    reader
        .read_exact(&mut bytes[..PREAMBLE_LEN])
        .map_err(|_| invalid("file is too short to be an MLG log"))?;
    if &bytes[..6] != MAGIC {
        return Err(invalid("not an MLG log (bad file signature)"));
    }
    let version = u16::from_be_bytes([bytes[6], bytes[7]]);
    // The info offset is the only header field whose width changed: u16 in
    // v1, u32 in v2. Everything after it shifts by those two bytes.
    let (len, descriptor_len, info_offset_len) = match version {
        1 => (22, 55, 2),
        2 => (24, 89, 4),
        _ => {
            return Err(invalid(format!(
                "MLG format version {version} is not supported, expected 1 or 2"
            )))
        }
    };
    reader
        .read_exact(&mut bytes[PREAMBLE_LEN..len])
        .map_err(|_| invalid("file is too short to be an MLG log"))?;
    let rest = &bytes[12 + info_offset_len..len]; // after capture time + info offset
    Ok(Header {
        len,
        descriptor_len,
        data_start: u32::from_be_bytes(rest[0..4].try_into().expect("fixed slice")) as u64,
        record_len: u16::from_be_bytes([rest[4], rest[5]]) as usize,
        field_count: u16::from_be_bytes([rest[6], rest[7]]) as usize,
    })
}

fn read_fields(reader: &mut impl Read, header: &Header) -> io::Result<Vec<MlgField>> {
    let mut bytes = vec![0u8; header.field_count * header.descriptor_len];
    reader
        .read_exact(&mut bytes)
        .map_err(|_| invalid("log ends inside its field descriptors"))?;

    let mut fields = Vec::with_capacity(header.field_count);
    let mut offset = 0usize;
    // Both versions share the first 55 bytes of a descriptor.
    for (index, descriptor) in bytes.chunks_exact(header.descriptor_len).enumerate() {
        let field_type = FieldType::from_code(descriptor[0]).ok_or_else(|| {
            invalid(format!(
                "field {index} has unknown storage type {}",
                descriptor[0]
            ))
        })?;
        let scale = f32::from_be_bytes(descriptor[46..50].try_into().expect("fixed slice"));
        let transform = f32::from_be_bytes(descriptor[50..54].try_into().expect("fixed slice"));
        if !scale.is_finite() || !transform.is_finite() {
            return Err(invalid(format!("field {index} has a non-finite scale")));
        }
        fields.push(MlgField {
            name: read_name(&descriptor[1..35]),
            units: read_name(&descriptor[35..45]),
            field_type,
            offset,
            scale,
            transform,
        });
        offset += field_type.width();
    }
    if offset != header.record_len {
        return Err(invalid(format!(
            "header declares {}-byte records but the fields need {offset}",
            header.record_len
        )));
    }
    Ok(fields)
}

/// Read an `.mlg` log into the same `(channels, entries)` shape as
/// [`super::format::read_csv`].
///
/// Timestamps come from the log's own elapsed-seconds channel where it has
/// one, and from the 16-bit record clock otherwise. The record clock wraps
/// every 655 ms, which is shorter than a pause in logging, so it cannot stand
/// in for a real timeline across one.
///
/// Marker records — the notes TunerStudio writes when logging goes offline and
/// back online — advance the clock but carry no channel values, so they are
/// skipped.
///
/// Damage is reported rather than absorbed: a log that ends mid-record, or
/// carries a record kind with no known length, is an error, because reading on
/// would mean guessing where the next record starts. The one exception is a
/// record whose checksum disagrees with its payload. Those turn up in ordinary
/// captures — five of the thirty-four used to develop this reader carry
/// between one and five of them — so they are left out and counted in a
/// warning instead of costing the user the whole log. A record whose own
/// elapsed-seconds reading is not a finite number goes the same way.
///
/// The whole log is held in memory, exactly like `read_csv`, and `.mlg`
/// captures are large: a few hundred channels over half an hour decode to
/// gigabytes of `f64`. Reading only the channels a caller asked for is the way
/// past that ceiling when it starts to bite.
pub fn read_mlg<P: AsRef<Path>>(path: P) -> io::Result<(Vec<String>, Vec<LogEntry>)> {
    let path = path.as_ref();
    let mut reader = BufReader::new(File::open(path)?);
    let header = read_header(&mut reader)?;
    let fields = read_fields(&mut reader, &header)?;

    let descriptors_end = (header.len + header.field_count * header.descriptor_len) as u64;
    if header.data_start < descriptors_end {
        return Err(invalid("log data would start inside its own header"));
    }
    reader.seek(SeekFrom::Start(header.data_start))?;

    let channels = fields.iter().map(|f| f.name.clone()).collect();
    let mut entries = Vec::new();
    let mut prefix = [0u8; RECORD_PREFIX_LEN];
    let mut data = vec![0u8; header.record_len + 1]; // payload then checksum
    let mut marker = [0u8; MARKER_TEXT_LEN];
    let mut clock = Clock::default();
    let time = time_channel(&fields);
    let mut first_seconds = None;
    let mut index = 0usize;
    let mut failed_checksum = 0usize;
    let mut unusable_timestamp = 0usize;

    loop {
        match fill(&mut reader, &mut prefix)? {
            0 => break,
            filled if filled < prefix.len() => return Err(cut_short(index)),
            _ => {}
        }
        // Advanced for every record, including ones dropped below, so that a
        // rollover on the far side of one is still recognised.
        let ticks = clock.advance(u16::from_be_bytes([prefix[2], prefix[3]]));
        match prefix[0] {
            KIND_DATA => {
                if fill(&mut reader, &mut data)? < data.len() {
                    return Err(cut_short(index));
                }
                let (payload, checksum) = data.split_at(header.record_len);
                if payload.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)) != checksum[0] {
                    failed_checksum += 1;
                    index += 1;
                    continue;
                }
                let timestamp = match time {
                    Some(i) => {
                        let seconds = fields[i].value(payload);
                        // A record whose own clock reading is nonsense is left
                        // out: keeping it would mean either an invented
                        // timestamp, or a baseline that turns every later
                        // subtraction into NaN.
                        if !seconds.is_finite() {
                            unusable_timestamp += 1;
                            index += 1;
                            continue;
                        }
                        elapsed(seconds - *first_seconds.get_or_insert(seconds))
                    }
                    None => Duration::from_micros(ticks * CLOCK_TICK_MICROS),
                };
                entries.push(LogEntry::new(
                    timestamp,
                    fields.iter().map(|f| f.value(payload)).collect(),
                ));
            }
            KIND_MARKER => {
                if fill(&mut reader, &mut marker)? < marker.len() {
                    return Err(cut_short(index));
                }
            }
            // Nothing else has a known length, so there is no way to resync,
            // and reading on would drop the rest of the log in silence.
            kind => {
                return Err(invalid(format!(
                    "record kind {kind} at record {index} is not one this reader knows"
                )))
            }
        }
        index += 1;
    }
    if failed_checksum > 0 || unusable_timestamp > 0 {
        tracing::warn!(
            log = %path.display(),
            failed_checksum,
            unusable_timestamp,
            kept = entries.len(),
            "MLG records were left out of the log"
        );
    }
    if entries.is_empty() {
        return Err(invalid("MLG log contains no readable records"));
    }
    Ok((channels, entries))
}

/// Reads until `buf` is full or the file runs out, returning how many bytes
/// were there. Anything short of a full buffer means the log stops mid-record.
fn fill(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        match reader.read(&mut buf[filled..]) {
            Ok(0) => break,
            Ok(n) => filled += n,
            // A signal, not a damaged log.
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(filled)
}

fn cut_short(index: usize) -> io::Error {
    invalid(format!("log ends part-way through record {index}"))
}

/// Turns the 16-bit record clock back into a tick count from the first record.
#[derive(Default)]
struct Clock {
    start: Option<u64>,
    previous: u16,
    wraps: u64,
}

impl Clock {
    fn advance(&mut self, raw: u16) -> u64 {
        if self.start.is_some() && self.previous.saturating_sub(raw) > CLOCK_WRAP_MARGIN {
            self.wraps += 1;
        }
        self.previous = raw;
        let absolute = self.wraps * CLOCK_WRAP + raw as u64;
        // A record that arrived out of order can sit before the first one.
        absolute.saturating_sub(*self.start.get_or_insert(absolute))
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const MAGIC: &[u8; 6] = b"MLVLG\0";

    /// (header, descriptor) lengths as the given version lays them out. Any
    /// version other than 1 is built with the v2 layout.
    fn layout(version: u16) -> (usize, usize) {
        if version == 1 {
            (22, 55)
        } else {
            (24, 89)
        }
    }

    struct TestField {
        code: u8,
        width: usize,
        name: &'static str,
        units: &'static str,
        scale: f32,
        transform: f32,
    }

    const TIME: TestField = TestField {
        code: 7,
        width: 4,
        name: "Time",
        units: "s",
        scale: 1.0,
        transform: 0.0,
    };
    const CLT: TestField = TestField {
        code: 2,
        width: 2,
        name: "CLT",
        units: "deg C",
        scale: 0.01,
        transform: 0.0,
    };
    const STFT: TestField = TestField {
        code: 7,
        width: 4,
        name: "STFT: Bank 1",
        units: "%",
        scale: 100.0,
        transform: -1.0,
    };

    /// A marker record: kind 1, counter, 16-bit clock, 50 bytes of text.
    /// TunerStudio writes one whenever logging goes offline or back online.
    fn marker(counter: u8, timestamp_10us: u16, text: &str) -> Vec<u8> {
        let mut out = vec![1u8, counter];
        out.extend_from_slice(&timestamp_10us.to_be_bytes());
        out.extend_from_slice(text.as_bytes());
        out.extend(std::iter::repeat_n(0u8, 50 - text.len()));
        out
    }

    /// One data record: kind 0, counter, 16-bit timestamp, payload, checksum.
    fn record(counter: u8, timestamp_10us: u16, payload: &[u8]) -> Vec<u8> {
        let mut out = vec![0u8, counter];
        out.extend_from_slice(&timestamp_10us.to_be_bytes());
        out.extend_from_slice(payload);
        out.push(payload.iter().fold(0u8, |sum, b| sum.wrapping_add(*b)));
        out
    }

    fn build_log(version: u16, fields: &[&TestField], records: &[Vec<u8>]) -> Vec<u8> {
        build_log_with_info(version, fields, "", records)
    }

    /// `info` stands in for the MSQ tune text TunerStudio parks between the
    /// field descriptors and the first record.
    fn build_log_with_info(
        version: u16,
        fields: &[&TestField],
        info: &str,
        records: &[Vec<u8>],
    ) -> Vec<u8> {
        let (header_len, descriptor_len) = layout(version);
        let record_len: usize = fields.iter().map(|f| f.width).sum();
        let info_start = header_len + fields.len() * descriptor_len;
        let data_start = info_start + info.len();

        let mut out = Vec::new();
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&version.to_be_bytes());
        out.extend_from_slice(&1_784_378_352u32.to_be_bytes()); // capture time
        if version == 1 {
            out.extend_from_slice(&(info_start as u16).to_be_bytes());
        } else {
            out.extend_from_slice(&(info_start as u32).to_be_bytes());
        }
        out.extend_from_slice(&(data_start as u32).to_be_bytes());
        out.extend_from_slice(&(record_len as u16).to_be_bytes());
        out.extend_from_slice(&(fields.len() as u16).to_be_bytes());
        assert_eq!(out.len(), header_len);

        for field in fields {
            let start = out.len();
            out.push(field.code);
            let mut fixed = |text: &str, len: usize| {
                let bytes = text.as_bytes();
                out.extend_from_slice(bytes);
                out.extend(std::iter::repeat_n(0u8, len - bytes.len()));
            };
            fixed(field.name, 34);
            fixed(field.units, 10);
            out.push(0); // display style
            out.extend_from_slice(&field.scale.to_be_bytes());
            out.extend_from_slice(&field.transform.to_be_bytes());
            out.push(3); // digits
            if version != 1 {
                out.extend(std::iter::repeat_n(0u8, 34)); // category
            }
            assert_eq!(out.len() - start, descriptor_len);
        }

        out.extend_from_slice(info.as_bytes());
        for r in records {
            out.extend_from_slice(r);
        }
        out
    }

    fn write_temp(bytes: &[u8]) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.mlg");
        std::fs::write(&path, bytes).unwrap();
        (dir, path)
    }

    /// The channel set of a log with no Time channel, where the record clock
    /// is the only timeline available.
    fn untimed(clt: u16, stft: f32) -> Vec<u8> {
        let mut p = clt.to_be_bytes().to_vec();
        p.extend_from_slice(&stft.to_be_bytes());
        p
    }

    fn payload(time: f32, clt: u16, stft: f32) -> Vec<u8> {
        let mut p = time.to_be_bytes().to_vec();
        p.extend_from_slice(&clt.to_be_bytes());
        p.extend_from_slice(&stft.to_be_bytes());
        p
    }

    #[test]
    fn reads_channel_names_and_physically_scaled_values() {
        let bytes = build_log(
            2,
            &[&TIME, &CLT, &STFT],
            &[
                record(0, 1_000, &payload(0.0, 8741, 0.935_228_5)),
                record(1, 2_000, &payload(0.01, 8747, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (channels, entries) = read_mlg(&path).unwrap();

        assert_eq!(channels, vec!["Time", "CLT", "STFT: Bank 1"]);
        assert_eq!(entries.len(), 2);
        // physical = (raw + transform) * scale
        assert!((entries[0].values[1] - 87.41).abs() < 1e-4, "CLT scaling");
        assert!(
            (entries[0].values[2] + 6.477).abs() < 1e-3,
            "trim transform"
        );
        // an untrimmed bank reads raw 1.0, which is 0 % of correction
        assert!(entries[1].values[2].abs() < 1e-4, "neutral trim is 0 %");
    }

    #[test]
    fn timestamps_start_at_zero_and_step_by_the_record_clock() {
        let bytes = build_log(
            2,
            &[&CLT, &STFT],
            &[
                record(0, 1_000, &untimed(8741, 1.0)),
                record(1, 2_000, &untimed(8741, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        // The record clock counts 10 µs ticks: 1000 ticks apart is 10 ms.
        assert_eq!(entries[0].timestamp, std::time::Duration::ZERO);
        assert_eq!(
            entries[1].timestamp,
            std::time::Duration::from_micros(10_000)
        );
    }

    /// Older TunerStudio releases write format version 1: a 22-byte header
    /// (u16 info offset) and 55-byte field descriptors (no category).
    #[test]
    fn reads_a_version_1_log() {
        let bytes = build_log_with_info(
            1,
            &[&TIME, &CLT, &STFT],
            "\"speeduino 202103: Speeduino 2021.03\"\n\0",
            &[
                record(0, 1_000, &payload(0.0, 8741, 0.935_228_5)),
                marker(1, 1_500, "Logging offline"),
                record(2, 2_000, &payload(0.01, 8747, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (channels, entries) = read_mlg(&path).unwrap();

        assert_eq!(channels, vec!["Time", "CLT", "STFT: Bank 1"]);
        assert_eq!(entries.len(), 2);
        assert!((entries[0].values[1] - 87.41).abs() < 1e-4, "CLT scaling");
        assert!(
            (entries[0].values[2] + 6.477).abs() < 1e-3,
            "trim transform"
        );
        assert_eq!(
            entries[1].timestamp,
            std::time::Duration::from_millis(10),
            "Time channel"
        );
    }

    /// A v1 log captured by TunerStudio from Speeduino 202009-dev: 69
    /// channels, 43 data records and 9 marker records. From
    /// hyper-tuner/mlg-cli (MIT) `test/data/markers.mlg`; expected values are
    /// that tool's independent CSV export of the same file.
    #[test]
    fn reads_a_real_version_1_log() {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/mlg/speeduino_202009_v1_markers.mlg"
        );

        let (channels, entries) = read_mlg(path).unwrap();

        assert_eq!(channels.len(), 69);
        assert_eq!(&channels[..4], ["Time", "SecL", "RPM", "MAP"]);
        assert_eq!(entries.len(), 43, "marker records carry no values");
        let col = |name: &str| channels.iter().position(|c| c == name).unwrap();
        let first = &entries[0].values;
        assert_eq!(first[col("SecL")], 8.0);
        assert_eq!(first[col("MAP")], 10.0);
        assert!((first[col("AFR")] - 11.0).abs() < 1e-3);
        assert!((first[col("Lambda")] - 0.748).abs() < 1e-3);
        assert_eq!(first[col("IAT")], 54.0);
        assert_eq!(first[col("CLT")], 68.0);
        let last = entries.last().unwrap();
        assert!((last.timestamp.as_secs_f64() - 1.435).abs() < 1e-3);
    }

    #[test]
    fn rejects_a_file_that_is_not_an_mlg_log() {
        let (_dir, path) = write_temp(b"Time,rpm\n0.0,900\n");
        assert!(read_mlg(&path).is_err());
    }

    #[test]
    fn rejects_a_format_version_it_cannot_decode() {
        let bytes = build_log(3, &[&TIME], &[record(0, 0, &0.0f32.to_be_bytes())]);
        let (_dir, path) = write_temp(&bytes);
        assert!(read_mlg(&path).is_err());
    }

    #[test]
    fn the_fallback_clock_starts_at_the_first_record_of_any_kind() {
        // A log that opens with a marker: taking the start from the first
        // *kept* record instead would swallow the interval before it.
        let bytes = build_log(
            2,
            &[&CLT, &STFT],
            &[
                marker(0, 1_000, "MARK 000 - Going Online"),
                record(1, 3_000, &untimed(8741, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        assert_eq!(entries[0].timestamp, Duration::from_micros(20_000));
    }

    /// A reader that hands back `Interrupted` once before every real read,
    /// the way a signal arriving mid-read looks.
    struct Interrupting<R> {
        inner: R,
        armed: bool,
    }

    impl<R: Read> Read for Interrupting<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            if self.armed {
                self.armed = false;
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            self.armed = true;
            self.inner.read(buf)
        }
    }

    #[test]
    fn an_interrupted_read_is_retried_rather_than_failing_the_log() {
        let mut reader = Interrupting {
            inner: &b"abcd"[..],
            armed: true,
        };
        let mut buf = [0u8; 4];

        assert_eq!(fill(&mut reader, &mut buf).unwrap(), 4);
        assert_eq!(&buf, b"abcd");
    }

    #[test]
    fn rejects_a_log_that_ends_mid_record() {
        let mut bytes = build_log(
            2,
            &[&TIME, &CLT, &STFT],
            &[
                record(0, 1_000, &payload(0.0, 8741, 1.0)),
                record(1, 2_000, &payload(0.01, 8747, 1.0)),
            ],
        );
        bytes.truncate(bytes.len() - 5);

        let (_dir, path) = write_temp(&bytes);

        assert!(read_mlg(&path).is_err());
    }

    #[test]
    fn rejects_a_record_kind_it_cannot_decode() {
        // Only kinds 0 and 1 have a known length, so an unknown one leaves no
        // way to find the next record — reading on would drop the rest of the
        // log without saying so.
        let mut unknown = vec![2u8, 0, 0x0b, 0xb8];
        unknown.extend(std::iter::repeat_n(0u8, 32));

        let bytes = build_log(
            2,
            &[&TIME, &CLT, &STFT],
            &[record(0, 1_000, &payload(0.0, 8741, 1.0)), unknown],
        );
        let (_dir, path) = write_temp(&bytes);

        let error = read_mlg(&path).unwrap_err();

        assert!(
            error.to_string().contains("record kind 2"),
            "expected the unknown kind to be named, got: {error}"
        );
    }

    #[test]
    fn skips_a_record_whose_checksum_does_not_match() {
        let mut corrupt = record(0, 1_000, &payload(0.0, 8741, 1.0));
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0xff;

        let bytes = build_log(
            2,
            &[&TIME, &CLT, &STFT],
            &[corrupt, record(1, 2_000, &payload(0.01, 8747, 1.0))],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        assert_eq!(entries.len(), 1);
        assert!((entries[0].values[1] - 87.47).abs() < 1e-4);
    }
    #[test]
    fn keeps_the_records_that_follow_a_marker() {
        // Markers are shorter than data records, so a reader that mistakes one
        // for a data record loses everything recorded after it.
        let bytes = build_log(
            2,
            &[&TIME, &CLT, &STFT],
            &[
                record(0, 1_000, &payload(0.0, 8741, 1.0)),
                marker(1, 1_500, "MARK 000 - Going Offline"),
                record(2, 2_000, &payload(0.01, 8747, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        assert_eq!(entries.len(), 2);
        assert!((entries[1].values[1] - 87.47).abs() < 1e-4);
    }

    #[test]
    fn rejects_a_log_that_decodes_to_no_records() {
        let bytes = build_log(2, &[&TIME, &CLT, &STFT], &[]);
        let (_dir, path) = write_temp(&bytes);

        assert!(read_mlg(&path).is_err());
    }

    #[test]
    fn takes_the_timeline_from_the_time_channel_when_the_log_has_one() {
        // Logging pauses: 8 of 34 real captures contain a gap longer than the
        // 655 ms the record clock can represent, one of them 25 hours long.
        // Only the Time channel survives that.
        let bytes = build_log(
            2,
            &[&TIME, &CLT, &STFT],
            &[
                record(0, 1_000, &payload(10.0, 8741, 1.0)),
                record(1, 2_000, &payload(4_010.0, 8741, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        // The clock only moved 1000 ticks, but an hour passed.
        assert_eq!(entries[0].timestamp, Duration::ZERO);
        assert_eq!(entries[1].timestamp, Duration::from_secs(4_000));
    }

    #[test]
    fn a_non_finite_time_value_does_not_flatten_the_whole_log() {
        // The baseline is taken from the first record, so a NaN there would
        // make every later subtraction NaN and report the entire log at zero.
        let bytes = build_log(
            2,
            &[&TIME, &CLT, &STFT],
            &[
                record(0, 1_000, &payload(f32::NAN, 8741, 1.0)),
                record(1, 2_000, &payload(10.0, 8741, 1.0)),
                record(2, 3_000, &payload(12.0, 8741, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        assert_eq!(entries.len(), 2, "the unusable record is left out");
        assert_eq!(entries[0].timestamp, Duration::ZERO);
        assert_eq!(entries[1].timestamp, Duration::from_secs(2));
    }

    #[test]
    fn a_wrapped_clock_keeps_time_moving_forward() {
        // The 16-bit clock rolls over every 65536 ticks, roughly twice a second.
        let bytes = build_log(
            2,
            &[&CLT, &STFT],
            &[
                record(0, 65_000, &untimed(8741, 1.0)),
                record(1, 200, &untimed(8741, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        // 65536 + 200 - 65000 = 736 ticks.
        assert_eq!(entries[1].timestamp, Duration::from_micros(7_360));
    }

    #[test]
    fn a_small_backward_clock_step_is_not_a_wrap() {
        // The record prefix carries no checksum, so a single corrupt byte can
        // send the clock backwards. Reading that as a rollover would add
        // 655 ms to every record after it.
        let bytes = build_log(
            2,
            &[&CLT, &STFT],
            &[
                record(0, 1_000, &untimed(8741, 1.0)),
                record(1, 900, &untimed(8741, 1.0)),
                record(2, 1_100, &untimed(8741, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        assert_eq!(entries.len(), 3);
        assert_eq!(entries[2].timestamp, Duration::from_micros(1_000));
    }

    /// Records the reader drops still carry a clock reading, and losing it
    /// loses the rollover it was about to prove: the next record looks like a
    /// step backwards instead of the far side of a wrap.
    #[test]
    fn a_dropped_record_still_advances_the_clock() {
        let mut corrupt = record(1, 60_000, &untimed(8741, 1.0));
        let last = corrupt.len() - 1;
        corrupt[last] ^= 0xff;

        let bytes = build_log(
            2,
            &[&CLT, &STFT],
            &[
                record(0, 1_000, &untimed(8741, 1.0)),
                corrupt,
                record(2, 200, &untimed(8741, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        assert_eq!(entries.len(), 2);
        // 65536 + 200 - 1000 = 64736 ticks.
        assert_eq!(entries[1].timestamp, Duration::from_micros(647_360));
    }

    #[test]
    fn a_marker_still_advances_the_clock() {
        let bytes = build_log(
            2,
            &[&CLT, &STFT],
            &[
                record(0, 1_000, &untimed(8741, 1.0)),
                marker(1, 60_000, "MARK 000 - Going Offline"),
                record(2, 200, &untimed(8741, 1.0)),
            ],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].timestamp, Duration::from_micros(647_360));
    }

    #[test]
    fn skips_the_tune_text_between_the_descriptors_and_the_data() {
        // Real captures carry the whole MSQ tune here — 400 kB is typical.
        let bytes = build_log_with_info(
            2,
            &[&TIME, &CLT, &STFT],
            "<msq><constant name=\"veTable\">80 82 84</constant></msq>",
            &[record(0, 1_000, &payload(0.0, 8741, 1.0))],
        );
        let (_dir, path) = write_temp(&bytes);

        let (_, entries) = read_mlg(&path).unwrap();

        assert_eq!(entries.len(), 1);
        assert!((entries[0].values[1] - 87.41).abs() < 1e-4);
    }

    #[test]
    fn decodes_every_scalar_type_the_format_defines() {
        const TYPES: [TestField; 7] = [
            TestField {
                code: 0,
                width: 1,
                name: "u8",
                units: "",
                scale: 1.0,
                transform: 0.0,
            },
            TestField {
                code: 1,
                width: 1,
                name: "i8",
                units: "",
                scale: 1.0,
                transform: 0.0,
            },
            TestField {
                code: 2,
                width: 2,
                name: "u16",
                units: "",
                scale: 1.0,
                transform: 0.0,
            },
            TestField {
                code: 3,
                width: 2,
                name: "i16",
                units: "",
                scale: 1.0,
                transform: 0.0,
            },
            TestField {
                code: 4,
                width: 4,
                name: "u32",
                units: "",
                scale: 1.0,
                transform: 0.0,
            },
            TestField {
                code: 5,
                width: 4,
                name: "i32",
                units: "",
                scale: 1.0,
                transform: 0.0,
            },
            TestField {
                code: 6,
                width: 8,
                name: "i64",
                units: "",
                scale: 1.0,
                transform: 0.0,
            },
        ];

        let mut wide = Vec::new();
        wide.push(200u8);
        wide.extend_from_slice(&(-5i8).to_be_bytes());
        wide.extend_from_slice(&8741u16.to_be_bytes());
        wide.extend_from_slice(&(-1234i16).to_be_bytes());
        wide.extend_from_slice(&70_000u32.to_be_bytes());
        wide.extend_from_slice(&(-70_000i32).to_be_bytes());
        wide.extend_from_slice(&(-5_000_000_000i64).to_be_bytes());

        let fields: Vec<&TestField> = TYPES.iter().collect();
        let bytes = build_log(2, &fields, &[record(0, 0, &wide)]);
        let (_dir, path) = write_temp(&bytes);

        let (channels, entries) = read_mlg(&path).unwrap();

        assert_eq!(
            channels,
            vec!["u8", "i8", "u16", "i16", "u32", "i32", "i64"]
        );
        assert_eq!(
            entries[0].values,
            vec![
                200.0,
                -5.0,
                8741.0,
                -1234.0,
                70_000.0,
                -70_000.0,
                -5_000_000_000.0
            ]
        );
    }

    /// Checks the reader against a log TunerStudio actually wrote. Repo
    /// fixtures are synthetic because real logs run to hundreds of megabytes,
    /// so point this at one by hand:
    ///
    /// ```text
    /// LIBRETUNE_MLG_FIXTURE=/path/to/log.mlg \
    ///   cargo test -p libretune-core reads_a_real_tunerstudio_log -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "needs a real .mlg log, see LIBRETUNE_MLG_FIXTURE"]
    fn reads_a_real_tunerstudio_log() {
        let Ok(fixture) = std::env::var("LIBRETUNE_MLG_FIXTURE") else {
            panic!("set LIBRETUNE_MLG_FIXTURE to a .mlg log");
        };

        let (channels, entries) = read_mlg(&fixture).unwrap();

        assert!(!channels.is_empty(), "log declares no channels");
        assert!(!entries.is_empty(), "log decoded to no records");
        for entry in &entries {
            assert_eq!(entry.values.len(), channels.len());
        }
        let rpm = channels
            .iter()
            .position(|c| c == "RPM")
            .expect("a rusEFI log has an RPM channel");
        let peak = entries
            .iter()
            .map(|e| e.values[rpm])
            .fold(f64::MIN, f64::max);
        assert!(
            (0.0..=20_000.0).contains(&peak),
            "peak RPM {peak} is not a physical engine speed"
        );
        println!(
            "{} channels, {} records, {:?} long, peak RPM {peak}",
            channels.len(),
            entries.len(),
            entries.last().unwrap().timestamp,
        );
    }
}
