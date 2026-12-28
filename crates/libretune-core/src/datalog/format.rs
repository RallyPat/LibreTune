//! Log file formats
//!
//! Supports reading/writing log files in various formats.

use std::fs::File;
use std::io::{self, BufWriter, Write};
use std::path::Path;

use super::fields::{number, separator, split};
use super::LogEntry;

/// Supported log file formats
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogFormat {
    /// Comma-separated values (import of older LibreTune logs)
    Csv,
    /// MegaLogViewer format (.mlg) — read only
    Mlg,
    /// Native LibreTune binary log
    Ltlog,
    /// Text logs from other tuning software (`.msl`, `.log`): tab- or
    /// comma-separated after a preamble, with a units row — read only
    Msl,
}

impl LogFormat {
    /// Detect format from file extension
    pub fn from_extension(path: &Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_lowercase().as_str() {
            "csv" => Some(LogFormat::Csv),
            "mlg" => Some(LogFormat::Mlg),
            "ltlog" => Some(LogFormat::Ltlog),
            "msl" | "log" => Some(LogFormat::Msl),
            _ => None,
        }
    }

    /// Get the file extension for this format
    pub fn extension(&self) -> &'static str {
        match self {
            LogFormat::Csv => "csv",
            LogFormat::Mlg => "mlg",
            LogFormat::Ltlog => "ltlog",
            LogFormat::Msl => "msl",
        }
    }
}

/// Visit every sample without requiring the caller to hold the whole log.
///
/// `.ltlog` is streamed. CSV / `.mlg` still load, then iterate (those formats
/// have no block reader).
pub fn visit_log<P, F>(path: P, mut visit: F) -> io::Result<Vec<String>>
where
    P: AsRef<Path>,
    F: FnMut(&LogEntry) -> io::Result<()>,
{
    let path = path.as_ref();
    match LogFormat::from_extension(path) {
        Some(LogFormat::Ltlog) => {
            let schema = super::ltlog::visit_ltlog(path, visit)?;
            Ok(schema.channel_names())
        }
        _ => {
            let (channels, entries) = read_log(path)?;
            for e in &entries {
                visit(e)?;
            }
            Ok(channels)
        }
    }
}

/// Read a saved log, choosing the reader from the file extension.
pub fn read_log<P: AsRef<Path>>(path: P) -> io::Result<(Vec<String>, Vec<LogEntry>)> {
    let path = path.as_ref();
    match LogFormat::from_extension(path) {
        Some(LogFormat::Csv) => read_csv(path),
        Some(LogFormat::Mlg) => super::mlg::read_mlg(path),
        Some(LogFormat::Ltlog) => super::ltlog::read_ltlog(path),
        Some(LogFormat::Msl) => read_msl(path),
        None => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("{} is not a log format LibreTune reads", path.display()),
        )),
    }
}

/// Write log entries to a CSV file
#[allow(dead_code)]
pub fn write_csv<P: AsRef<Path>>(
    path: P,
    channels: &[String],
    entries: &[LogEntry],
) -> io::Result<()> {
    let file = File::create(path)?;
    let mut writer = BufWriter::new(file);

    // Write header
    write!(writer, "Time")?;
    for channel in channels {
        write!(writer, ",{}", channel)?;
    }
    writeln!(writer)?;

    // Write data rows
    for entry in entries {
        write!(writer, "{:.3}", entry.timestamp.as_secs_f64())?;
        write_values(&mut writer, &entry.values)?;
        writeln!(writer)?;
    }

    writer.flush()?;
    Ok(())
}

/// A row's values, a missing one as an empty field.
fn write_values<W: Write>(writer: &mut W, values: &[f64]) -> io::Result<()> {
    for value in values {
        if value.is_nan() {
            write!(writer, ",")?;
        } else {
            write!(writer, ",{value:.4}")?;
        }
    }
    Ok(())
}

/// Write a log (any format [`visit_log`] reads) as a CSV that [`read_csv`]
/// reads back: a `Time` column, then one per channel. An `.ltlog` is
/// streamed, so a long log needs no more memory than a short one.
pub fn copy_as_csv<P: AsRef<Path>, Q: AsRef<Path>>(src: P, dst: Q) -> io::Result<()> {
    let src = src.as_ref();
    let channels = match LogFormat::from_extension(src) {
        Some(LogFormat::Ltlog) => super::ltlog::read_ltlog_schema(src)?.channel_names(),
        _ => read_log(src)?.0,
    };
    let mut writer = BufWriter::new(File::create(dst)?);
    write!(writer, "Time")?;
    for channel in &channels {
        write!(writer, ",{channel}")?;
    }
    writeln!(writer)?;
    visit_log(src, |entry| {
        write!(writer, "{:.3}", entry.timestamp.as_secs_f64())?;
        write_values(&mut writer, &entry.values)?;
        writeln!(writer)
    })?;
    writer.flush()
}

/// Read a CSV log back into `(channels, entries)`.
///
/// Accepts the files [`write_csv`] and the streaming recorder produce — a
/// `Time` header column followed by one column per channel — and is tolerant
/// of the usual real-world cruft: a UTF-8 BOM, quotes, trailing empty lines,
/// and short/malformed rows (skipped with a count rather than failing the
/// whole read). The fields may be separated by `;` or tabs, with decimal
/// commas. An empty field is a gap in its channel (NaN). Channel names keep
/// their file order, which is the recorder's channel order.
///
/// Returns an error when the file has no header row or no parsable data
/// rows, so callers can distinguish "empty log" from "not a CSV log".
pub fn read_csv<P: AsRef<Path>>(path: P) -> io::Result<(Vec<String>, Vec<LogEntry>)> {
    // Not always UTF-8: a "°C" in a name may be in an old Windows code page.
    let bytes = std::fs::read(path)?;
    let raw = String::from_utf8_lossy(&bytes);
    // Strip a UTF-8 BOM if present (some editors add one).
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);

    let mut lines = raw.lines();
    let header = lines
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "log file has no header row"))?;
    let sep = separator(header, lines.clone());
    let mut header_fields = split(header, sep).into_iter();
    // First column is the time axis: "Time" (seconds, the streaming format)
    // or "Time (ms)" (manual save_log format). Anything else is not a log.
    let time_header = header_fields.next().unwrap_or_default();
    if !time_header.to_lowercase().starts_with("time") {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unexpected first column {time_header:?}; expected 'Time'"),
        ));
    }
    let timestamps_in_ms = time_header.to_lowercase().contains("ms");
    let mut channels: Vec<String> = header_fields.collect();
    // Drop trailing empty column names (a trailing comma in the header).
    while channels.last().is_some_and(|c| c.is_empty()) {
        channels.pop();
    }
    if channels.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "log header has no channel columns",
        ));
    }

    let mut entries = Vec::new();
    let mut skipped = 0usize;
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let fields = split(line, sep);
        let time = number(&fields[0], sep)
            .map(|t| if timestamps_in_ms { t / 1000.0 } else { t })
            .and_then(|t| std::time::Duration::try_from_secs_f64(t.max(0.0)).ok());
        // Fields past the last channel may only be a trailing separator's.
        let whole = fields.len() > channels.len()
            && fields[channels.len() + 1..].iter().all(String::is_empty);
        let values: Option<Vec<f64>> = fields[1..]
            .iter()
            .take(channels.len())
            .map(|f| match f.as_str() {
                "" => Some(f64::NAN),
                f => number(f, sep),
            })
            .collect();
        match (time, values) {
            (Some(time), Some(values)) if whole => entries.push(LogEntry::new(time, values)),
            _ => skipped += 1,
        }
    }

    if entries.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("log has no parsable data rows ({skipped} skipped)"),
        ));
    }
    Ok((channels, entries))
}

/// How far into a text log its header may be, past a preamble.
const HEADER_SCAN_LINES: usize = 10;

/// Read a text log from other tuning software (`.msl`, `.log`).
///
/// Such a file may open with a preamble (a signature line, capture notes, a
/// `#`), so the header is the first of the first lines that splits into
/// several fields with a time column (`Time`, in seconds, or
/// `timestamp_ms`); tabs are tried before `;` and commas. A units row may
/// follow it (its time field isn't a number). A field that isn't a number is
/// `On`/`Off` (1/0) or keeps the channel's last value; an empty one is a gap. The times needn't
/// start at 0 or come in order (a stretch cut out of a longer log keeps the
/// longer log's times): the samples are put in order and start at 0.
pub fn read_msl<P: AsRef<Path>>(path: P) -> io::Result<(Vec<String>, Vec<LogEntry>)> {
    let bytes = std::fs::read(path)?;
    let raw = String::from_utf8_lossy(&bytes);
    let raw = raw.strip_prefix('\u{feff}').unwrap_or(&raw);
    parse_msl(raw)
}

fn parse_msl(raw: &str) -> io::Result<(Vec<String>, Vec<LogEntry>)> {
    let is_time = |name: &str| {
        matches!(
            name.to_lowercase().as_str(),
            "time" | "timestamp_ms" | "timestamp"
        )
    };
    let lines: Vec<&str> = raw.lines().collect();
    let (head, sep) = lines
        .iter()
        .take(HEADER_SCAN_LINES)
        .enumerate()
        .find_map(|(i, line)| {
            ['\t', ';', ','].into_iter().find_map(|sep| {
                let f = split(line, sep);
                (f.len() > 1 && f.iter().any(|n| is_time(n))).then_some((i, sep))
            })
        })
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "no header with a time column in the first lines",
            )
        })?;
    let header = split(lines[head], sep);
    let time = header.iter().position(|n| is_time(n)).expect("found above");
    let seconds = !header[time].to_lowercase().contains("ms");
    let channels: Vec<String> = header
        .iter()
        .enumerate()
        .filter(|(i, _)| *i != time)
        .map(|(_, n)| n.clone())
        .collect();
    let mut last = vec![f64::NAN; channels.len()];
    let mut rows: Vec<(f64, Vec<f64>)> = Vec::new();
    for line in &lines[head + 1..] {
        let fields = split(line, sep);
        if fields.len() < header.len() {
            continue;
        }
        // A units row, or any other row without a time.
        let Some(t) = number(&fields[time], sep).filter(|t| t.is_finite()) else {
            continue;
        };
        let mut numbers = 0;
        let values: Vec<f64> = fields
            .iter()
            .take(header.len())
            .enumerate()
            .filter(|(i, _)| *i != time)
            .enumerate()
            .map(|(c, (_, f))| {
                if f.is_empty() {
                    return f64::NAN;
                }
                let v = match number(f, sep) {
                    Some(v) => Some(v),
                    None => match f.to_lowercase().as_str() {
                        "on" | "true" | "yes" => Some(1.0),
                        "off" | "false" | "no" => Some(0.0),
                        _ => None,
                    },
                };
                if let Some(v) = v {
                    numbers += 1;
                    last[c] = v;
                }
                last[c]
            })
            .collect();
        if numbers > 0 {
            rows.push((if seconds { t } else { t / 1000.0 }, values));
        }
    }
    if rows.is_empty() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "log has no parsable data rows",
        ));
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    let start = rows[0].0;
    let entries = rows
        .into_iter()
        .map(|(t, values)| LogEntry::new(std::time::Duration::from_secs_f64(t - start), values))
        .collect();
    Ok((channels, entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_copies_as_a_csv_that_reads_back() {
        use crate::datalog::ltlog::{write_ltlog, LtlogChannel, LtlogSchema};
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("drive.ltlog");
        let schema = LtlogSchema {
            created_utc: String::new(),
            ini_signature: None,
            sample_rate_hz: 20.0,
            channels: ["rpm", "afr"]
                .map(|name| LtlogChannel {
                    name: name.into(),
                    unit: String::new(),
                    ini_type: String::new(),
                })
                .to_vec(),
        };
        let entries: Vec<LogEntry> = (0..300)
            .map(|i| LogEntry::new(Duration::from_millis(i * 50), vec![800. + i as f64, 14.7]))
            .collect();
        write_ltlog(&src, &schema, &entries).unwrap();

        let dst = dir.path().join("drive.csv");
        copy_as_csv(&src, &dst).unwrap();
        let (channels, read) = read_csv(&dst).unwrap();
        assert_eq!(channels, ["rpm", "afr"]);
        assert_eq!(read.len(), 300);
        assert_eq!(read[299].values, [1099., 14.7]);
        assert_eq!(read[299].timestamp, Duration::from_millis(299 * 50));
    }

    #[test]
    fn a_text_log_with_a_preamble_and_units_row_is_read() {
        let raw = "\"speeduino 202501: Speeduino 2025.01.4\"\n\
                   \"Capture Date: Tue Jan 07 2025\"\n\
                   #\n\
                   Time\tRPM\tMAP\tFan\n\
                   s\trpm\tkPa\t\n\
                   -11923.5\t900\t35.5\tOff\n\
                   0.000\t850\t34\tOn\n\
                   -11923.4\t910\t36\tOn\n\
                   -11923.3\t920\t-\tOff\n";
        let (channels, entries) = parse_msl(raw).unwrap();
        assert_eq!(channels, ["RPM", "MAP", "Fan"]);
        assert_eq!(entries.len(), 4);
        // In time order from 0: the 0.000 row comes last, far along.
        assert_eq!(entries[0].timestamp, std::time::Duration::ZERO);
        assert_eq!(entries[0].values, [900.0, 35.5, 0.0]);
        assert!((entries[1].timestamp.as_secs_f64() - 0.1).abs() < 1e-6);
        // A dash keeps the channel's last value.
        assert_eq!(entries[2].values, [920.0, 36.0, 0.0]);
        assert!((entries[3].timestamp.as_secs_f64() - 11923.5).abs() < 1e-6);
        assert_eq!(entries[3].values, [850.0, 34.0, 1.0]);
    }

    #[test]
    fn a_comma_text_log_in_milliseconds_is_read_and_junk_is_refused() {
        let (channels, entries) = parse_msl("timestamp_ms,rpm\n0,800\n500,820\n").unwrap();
        assert_eq!(channels, ["rpm"]);
        assert!((entries[1].timestamp.as_secs_f64() - 0.5).abs() < 1e-9);
        assert!(parse_msl("hello\nworld\n").is_err());
        assert!(parse_msl("Time\trpm\ns\trpm\n").is_err());
    }

    #[test]
    fn test_format_detection() {
        assert_eq!(
            LogFormat::from_extension(Path::new("log.csv")),
            Some(LogFormat::Csv)
        );
        assert_eq!(
            LogFormat::from_extension(Path::new("log.mlg")),
            Some(LogFormat::Mlg)
        );
        assert_eq!(
            LogFormat::from_extension(Path::new("log.ltlog")),
            Some(LogFormat::Ltlog)
        );
        assert_eq!(LogFormat::from_extension(Path::new("log.txt")), None);
    }

    #[test]
    fn csv_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.csv");
        let channels = vec!["rpm".to_string(), "map".to_string()];
        let entries = vec![
            LogEntry::new(std::time::Duration::from_secs_f64(0.0), vec![800.0, 40.0]),
            LogEntry::new(std::time::Duration::from_secs_f64(0.5), vec![1200.0, 55.0]),
        ];
        write_csv(&path, &channels, &entries).unwrap();

        let (read_ch, read_entries) = read_csv(&path).unwrap();
        assert_eq!(read_ch, channels);
        assert_eq!(read_entries.len(), 2);
        assert_eq!(read_entries[0].values, vec![800.0, 40.0]);
        assert_eq!(read_entries[1].values[0], 1200.0);
    }

    #[test]
    fn csv_reader_skips_bad_rows_and_bom() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.csv");
        std::fs::write(
            &path,
            "\u{feff}Time,rpm,map\n0.0,900,50\n\nnot-a-number,1,2\n1.0,1000\n1.5,1100,60\n",
        )
        .unwrap();

        let (channels, entries) = read_csv(&path).unwrap();
        assert_eq!(channels, vec!["rpm", "map"]);
        // "not-a-number" row and the short "1.0,1000" row are skipped.
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[1].values, vec![1100.0, 60.0]);
    }

    #[test]
    fn a_csv_with_semicolons_and_decimal_commas_reads_the_same() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("log.csv");
        // An old code page's degree sign, quoted names, a trailing separator.
        let mut bytes = b"\"Time\";\"RPM\";\"AFR\";\"CLT \xb0C\";\r\n".to_vec();
        bytes.extend(b"s;rpm;AFR;C;\r\n0,00;850;14,7;80;\r\n0,05;1.900,5;12,85;-5,5;\r\n");
        std::fs::write(&path, bytes).unwrap();
        let (channels, entries) = read_csv(&path).unwrap();
        assert_eq!(channels[..2], ["RPM", "AFR"]);
        assert_eq!(channels.len(), 3);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].values, [850.0, 14.7, 80.0]);
        assert_eq!(entries[1].values, [1900.5, 12.85, -5.5]);
        assert_eq!(entries[1].timestamp, std::time::Duration::from_millis(50));
    }

    #[test]
    fn an_empty_field_is_a_gap_in_its_own_channel() {
        let dir = tempfile::tempdir().unwrap();
        for (name, text) in [
            (
                "a.csv",
                "Time,rpm,afr,clt\n0,800,,80\n1,,14.7,\n2,900,14.6,81\n",
            ),
            (
                "b.csv",
                "Time;rpm;afr;clt\n0;800;;80\n1;;14,7;\n2;900;14,6;81\n",
            ),
            (
                "c.log",
                "Time,rpm,afr,clt\n0,800,,80\n1,,14.7,\n2,900,14.6,81\n",
            ),
        ] {
            let path = dir.path().join(name);
            std::fs::write(&path, text).unwrap();
            let (_, entries) = read_log(&path).unwrap();
            assert_eq!(entries.len(), 3, "{name}");
            let (a, b) = (&entries[0].values, &entries[1].values);
            assert_eq!((a[0], a[2]), (800.0, 80.0), "{name}");
            assert!(a[1].is_nan() && b[0].is_nan() && b[2].is_nan(), "{name}");
            assert_eq!(b[1], 14.7, "{name}");
            assert_eq!(entries[2].values, [900.0, 14.6, 81.0], "{name}");

            // Copied as a CSV, the gaps stay gaps.
            let copy = dir.path().join("copy.csv");
            copy_as_csv(&path, &copy).unwrap();
            let text = std::fs::read_to_string(&copy).unwrap();
            assert!(text.contains("0.000,800.0000,,80.0000"), "{text}");
        }
    }

    #[test]
    fn csv_reader_rejects_headerless_or_empty_logs() {
        let dir = tempfile::tempdir().unwrap();
        let empty = dir.path().join("empty.csv");
        std::fs::write(&empty, "").unwrap();
        assert!(read_csv(&empty).is_err());

        let header_only = dir.path().join("header.csv");
        std::fs::write(&header_only, "Time,rpm\n").unwrap();
        assert!(read_csv(&header_only).is_err());
    }
    #[test]
    fn read_log_picks_the_reader_from_the_extension() {
        let dir = tempfile::tempdir().unwrap();
        let csv = dir.path().join("log.csv");
        std::fs::write(&csv, "Time,rpm\n0.0,900\n").unwrap();

        let (channels, entries) = read_log(&csv).unwrap();

        assert_eq!(channels, vec!["rpm"]);
        assert_eq!(entries[0].values, vec![900.0]);
    }

    #[test]
    fn read_log_rejects_an_extension_it_has_no_reader_for() {
        let dir = tempfile::tempdir().unwrap();
        // Readable CSV under a .txt name: read_csv would happily parse it, so
        // the rejection can only come from the extension, not the content.
        let path = dir.path().join("log.txt");
        std::fs::write(&path, "Time,rpm\n0.0,900\n").unwrap();

        let error = read_log(&path).unwrap_err();

        assert_eq!(error.kind(), io::ErrorKind::InvalidInput);
        assert!(
            error.to_string().contains("not a log format"),
            "expected the extension to be named as the reason, got: {error}"
        );
    }
    #[test]
    fn read_log_sends_mlg_files_to_the_mlg_reader() {
        let dir = tempfile::tempdir().unwrap();
        // CSV text under an .mlg name, long enough to reach the signature
        // check: only the MLG reader rejects it, so this proves the dispatch.
        let path = dir.path().join("log.mlg");
        std::fs::write(&path, "Time,rpm\n0.0,900\n1.0,1000\n2.0,1100\n").unwrap();

        let error = read_log(&path).unwrap_err();

        assert!(
            error.to_string().contains("signature"),
            "expected the MLG reader to reject it, got: {error}"
        );
    }
}
