//! LibreTune native datalog (`.ltlog`).
//!
//! Compact, little-endian, crash-tolerant binary log. A torn write or a
//! corrupt block loses only that block: earlier CRC-valid blocks still read.
//!
//! ```text
//! header     "LTLg" u16 version u16 flags u32 schema_len
//!            schema JSON (UTF-8)  u32 crc32(schema)
//! block*     "LTBK" u32 raw_len u32 zstd_len u32 crc32(zstd)
//!            zstd payload:
//!              u16 n_samples  u64 t0_us
//!              per sample: u32 dt_us  f32[n_channels]
//! marker*    "LTMK" u64 t_us u32 text_len text(UTF-8) u32 crc32(t_us..text)
//!            (between blocks; readers that don't know it skip it as junk)
//! footer     "LTFT" u64 samples u32 blocks u64 duration_us u32 crc32
//!            (optional; a file without one is still valid)
//! ```
//!
//! Every block is handed to the OS as it is written, and the file is
//! synced to the disk every [`SYNC_EVERY`], so a crash loses about a
//! second and a power cut a couple of seconds at most.

use std::fs::File;
use std::io::{self, BufReader, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::time::{Duration, Instant};

use byteorder::{LittleEndian, ReadBytesExt, WriteBytesExt};
use serde::{Deserialize, Serialize};

use super::LogEntry;

const MAGIC: &[u8; 4] = b"LTLg";
const BLOCK_SYNC: &[u8; 4] = b"LTBK";
const FOOTER_SYNC: &[u8; 4] = b"LTFT";
const MARKER_SYNC: &[u8; 4] = b"LTMK";
/// The longest marker text kept (bytes).
pub const MARKER_TEXT_MAX: usize = 200;
/// How often the file is synced to the disk while recording.
pub const SYNC_EVERY: Duration = Duration::from_secs(2);
const VERSION: u16 = 1;
/// Flush a block once this many samples are pending.
const BLOCK_SAMPLES: usize = 128;
/// Also flush if a block has been open this long (crash window).
const BLOCK_WALL_FLUSH: Duration = Duration::from_secs(1);
const ZSTD_LEVEL: i32 = 3;

/// Channel metadata stored once in the file header.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LtlogChannel {
    pub name: String,
    #[serde(default)]
    pub unit: String,
    #[serde(default)]
    pub ini_type: String,
}

/// Self-describing schema written as JSON after the binary preamble.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LtlogSchema {
    pub created_utc: String,
    #[serde(default)]
    pub ini_signature: Option<String>,
    pub sample_rate_hz: f64,
    pub channels: Vec<LtlogChannel>,
}

impl LtlogSchema {
    pub fn channel_names(&self) -> Vec<String> {
        self.channels.iter().map(|c| c.name.clone()).collect()
    }
}

/// Streaming writer used by the live recorder.
pub struct LtlogWriter {
    file: BufWriter<File>,
    n_channels: usize,
    pending: Vec<LogEntry>,
    samples_written: u64,
    blocks_written: u32,
    last_flush: Instant,
    last_sync: Instant,
    finished: bool,
    last_duration_us: u64,
}

/// A note put in the log at a moment of it (Space while recording).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LogMarker {
    /// From the log's start.
    pub time: Duration,
    pub text: String,
}

impl LtlogWriter {
    /// Create (overwrite) `path` and write the header immediately.
    pub fn create<P: AsRef<Path>>(path: P, schema: &LtlogSchema) -> io::Result<Self> {
        let path = path.as_ref();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let mut file = BufWriter::new(File::create(path)?);
        write_header(&mut file, schema)?;
        file.flush()?;
        Ok(Self {
            file,
            n_channels: schema.channels.len(),
            pending: Vec::with_capacity(BLOCK_SAMPLES),
            samples_written: 0,
            blocks_written: 0,
            last_flush: Instant::now(),
            last_sync: Instant::now(),
            finished: false,
            last_duration_us: 0,
        })
    }

    /// Buffer a sample; may compress-and-append a block.
    pub fn push(&mut self, entry: &LogEntry) -> io::Result<()> {
        if self.finished {
            return Err(io::Error::other("ltlog writer already finished"));
        }
        if entry.values.len() != self.n_channels {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "ltlog sample has {} values, schema has {} channels",
                    entry.values.len(),
                    self.n_channels
                ),
            ));
        }
        self.last_duration_us = entry.timestamp.as_micros() as u64;
        self.pending.push(entry.clone());
        if self.pending.len() >= BLOCK_SAMPLES || self.last_flush.elapsed() >= BLOCK_WALL_FLUSH {
            self.flush_block()?;
        }
        Ok(())
    }

    fn flush_block(&mut self) -> io::Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let n = self.pending.len();
        write_block(&mut self.file, self.n_channels, &self.pending)?;
        self.samples_written += n as u64;
        self.blocks_written += 1;
        self.pending.clear();
        self.last_flush = Instant::now();
        self.hand_over()
    }

    /// To the OS now; to the disk every [`SYNC_EVERY`] (a power cut
    /// loses what the OS still held).
    fn hand_over(&mut self) -> io::Result<()> {
        self.file.flush()?;
        if self.last_sync.elapsed() >= SYNC_EVERY {
            self.file.get_ref().sync_data()?;
            self.last_sync = Instant::now();
        }
        Ok(())
    }

    /// Put a marker in at `time`, after every sample pushed so far.
    pub fn push_marker(&mut self, time: Duration, text: &str) -> io::Result<()> {
        if self.finished {
            return Err(io::Error::other("ltlog writer already finished"));
        }
        self.flush_block()?;
        write_marker(&mut self.file, time, text)?;
        self.hand_over()
    }

    /// Write any pending samples so a concurrent reader sees them.
    pub fn flush_pending(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        self.flush_block()
    }

    /// Flush the last block and write the optional footer.
    pub fn finish(&mut self) -> io::Result<()> {
        if self.finished {
            return Ok(());
        }
        self.flush_block()?;
        write_footer(
            &mut self.file,
            self.samples_written,
            self.blocks_written,
            self.last_duration_us,
        )?;
        self.file.flush()?;
        self.file.get_ref().sync_all()?;
        self.finished = true;
        Ok(())
    }
}

impl Drop for LtlogWriter {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.finish();
        }
    }
}

/// Write a complete log in one shot (manual save).
pub fn write_ltlog<P: AsRef<Path>>(
    path: P,
    schema: &LtlogSchema,
    entries: &[LogEntry],
) -> io::Result<()> {
    let mut w = LtlogWriter::create(path, schema)?;
    for e in entries {
        w.push(e)?;
    }
    w.finish()
}

/// Chart / IPC cap: the file stays on disk; the UI only ever sees this many
/// points (evenly strided), so a multi-hour log cannot fill RAM.
pub const UI_SAMPLE_CAP: usize = 4096;

/// Read only the header (channel names, rate, signature). No samples.
pub fn read_ltlog_schema<P: AsRef<Path>>(path: P) -> io::Result<LtlogSchema> {
    let mut r = BufReader::new(File::open(path)?);
    read_header(&mut r)
}

/// Visit every sample without accumulating the log. RAM is one compressed
/// block (~128 rows) plus whatever the callback keeps.
pub fn visit_ltlog<P, F>(path: P, visit: F) -> io::Result<LtlogSchema>
where
    P: AsRef<Path>,
    F: FnMut(&LogEntry) -> io::Result<()>,
{
    visit_samples(&mut BufReader::new(File::open(path)?), visit)
}

fn visit_samples<R, F>(r: &mut R, mut visit: F) -> io::Result<LtlogSchema>
where
    R: Read + Seek,
    F: FnMut(&LogEntry) -> io::Result<()>,
{
    let schema = read_header(r)?;
    let n_channels = schema.channels.len();
    loop {
        match read_next_block(r, n_channels) {
            Ok(Some(block)) => {
                for e in &block {
                    visit(e)?;
                }
            }
            Ok(None) => break,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(e),
        }
    }
    Ok(schema)
}

/// Read a `.ltlog` into `(channel names, entries)`.
///
/// Loads the whole file. Prefer [`visit_ltlog`], [`downsample_ltlog`], or
/// [`extract_ltlog_columns`] for anything that might be large.
///
/// A truncated or CRC-failed last block is skipped. Earlier valid blocks are
/// kept. A header-only file (crash before the first block) returns the
/// channel list and no samples.
pub fn read_ltlog<P: AsRef<Path>>(path: P) -> io::Result<(Vec<String>, Vec<LogEntry>)> {
    let mut entries = Vec::new();
    let schema = visit_ltlog(path, |e| {
        entries.push(e.clone());
        Ok(())
    })?;
    Ok((schema.channel_names(), entries))
}

/// Evenly stride the file down to at most `max_points` samples.
///
/// Returns `(schema, preview, true_sample_count)`. RAM is O(max_points).
pub fn downsample_ltlog<P: AsRef<Path>>(
    path: P,
    max_points: usize,
) -> io::Result<(LtlogSchema, Vec<LogEntry>, u64)> {
    let path = path.as_ref();
    let max_points = max_points.max(1);
    let n = match footer_sample_count(path) {
        Some(n) => n,
        None => {
            let mut n = 0u64;
            visit_ltlog(path, |_| {
                n += 1;
                Ok(())
            })?;
            n
        }
    };
    if n == 0 {
        let schema = read_ltlog_schema(path)?;
        return Ok((schema, Vec::new(), 0));
    }
    if n as usize <= max_points {
        let mut entries = Vec::with_capacity(n as usize);
        let schema = visit_ltlog(path, |e| {
            entries.push(e.clone());
            Ok(())
        })?;
        return Ok((schema, entries, n));
    }
    let stride = n as f64 / max_points as f64;
    let mut out = Vec::with_capacity(max_points);
    let mut next = 0.0f64;
    let mut i = 0u64;
    let schema = visit_ltlog(path, |e| {
        if (i as f64) >= next && out.len() < max_points {
            out.push(e.clone());
            next += stride;
        }
        i += 1;
        Ok(())
    })?;
    Ok((schema, out, n))
}

/// Pull named columns in one pass. Missing names yield empty vectors.
///
/// Used by offline analysis so a 100-channel log never sits in RAM — only
/// the handful of channels the caller asked for.
pub fn extract_ltlog_columns<P: AsRef<Path>>(
    path: P,
    names: &[&str],
) -> io::Result<(LtlogSchema, Vec<f64>, Vec<Vec<f64>>)> {
    let schema = read_ltlog_schema(&path)?;
    let idx: Vec<Option<usize>> = names
        .iter()
        .map(|want| schema.channels.iter().position(|c| c.name == *want))
        .collect();
    let mut time_ms = Vec::new();
    let mut cols: Vec<Vec<f64>> = names.iter().map(|_| Vec::new()).collect();
    visit_ltlog(path, |e| {
        time_ms.push(e.timestamp.as_secs_f64() * 1000.0);
        for (col, src) in cols.iter_mut().zip(&idx) {
            if let Some(i) = *src {
                col.push(e.values.get(i).copied().unwrap_or(f64::NAN));
            }
        }
        Ok(())
    })?;
    Ok((schema, time_ms, cols))
}

/// What a finished log's footer says: its sample count and length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LtlogFooter {
    pub samples: u64,
    pub duration: Duration,
}

/// A finished log's footer, read from its last 28 bytes. `None` for a log
/// still being written, or one cut short (a crash), which has none.
pub fn read_ltlog_footer<P: AsRef<Path>>(path: P) -> Option<LtlogFooter> {
    let mut f = File::open(path).ok()?;
    let len = f.metadata().ok()?.len();
    if len < 28 {
        return None;
    }
    f.seek(SeekFrom::End(-28)).ok()?;
    let mut buf = [0u8; 28];
    f.read_exact(&mut buf).ok()?;
    if &buf[0..4] != FOOTER_SYNC {
        return None;
    }
    let crc = u32::from_le_bytes(buf[24..28].try_into().ok()?);
    if crc32fast::hash(&buf[4..24]) != crc {
        return None;
    }
    Some(LtlogFooter {
        samples: u64::from_le_bytes(buf[4..12].try_into().ok()?),
        duration: Duration::from_micros(u64::from_le_bytes(buf[16..24].try_into().ok()?)),
    })
}

/// A log's length: its footer's, or for one cut short (no footer: the app
/// crashed or was killed while recording) its last sample's time, read
/// block by block.
pub fn ltlog_length<P: AsRef<Path>>(path: P) -> Option<Duration> {
    let path = path.as_ref();
    if let Some(footer) = read_ltlog_footer(path) {
        return Some(footer.duration);
    }
    let mut last = None;
    visit_ltlog(path, |e| {
        last = Some(e.timestamp);
        Ok(())
    })
    .ok()?;
    last
}

fn footer_sample_count(path: &Path) -> Option<u64> {
    read_ltlog_footer(path).map(|f| f.samples)
}

fn write_header<W: Write>(w: &mut W, schema: &LtlogSchema) -> io::Result<()> {
    let json = serde_json::to_vec(schema).map_err(io::Error::other)?;
    let crc = crc32fast::hash(&json);
    w.write_all(MAGIC)?;
    w.write_u16::<LittleEndian>(VERSION)?;
    w.write_u16::<LittleEndian>(0)?;
    w.write_u32::<LittleEndian>(json.len() as u32)?;
    w.write_all(&json)?;
    w.write_u32::<LittleEndian>(crc)?;
    Ok(())
}

fn read_header<R: Read>(r: &mut R) -> io::Result<LtlogSchema> {
    let mut magic = [0u8; 4];
    r.read_exact(&mut magic)?;
    if &magic != MAGIC {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not an .ltlog file (bad magic)",
        ));
    }
    let version = r.read_u16::<LittleEndian>()?;
    if version != VERSION {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported ltlog version {version}"),
        ));
    }
    let _flags = r.read_u16::<LittleEndian>()?;
    let schema_len = r.read_u32::<LittleEndian>()? as usize;
    if schema_len > 16 * 1024 * 1024 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ltlog schema is implausibly large",
        ));
    }
    let mut json = vec![0u8; schema_len];
    r.read_exact(&mut json)?;
    let crc = r.read_u32::<LittleEndian>()?;
    if crc32fast::hash(&json) != crc {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "ltlog header CRC mismatch",
        ));
    }
    serde_json::from_slice(&json).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}

fn write_block<W: Write>(w: &mut W, n_channels: usize, entries: &[LogEntry]) -> io::Result<()> {
    let raw = pack_samples(n_channels, entries)?;
    let compressed = zstd::encode_all(raw.as_slice(), ZSTD_LEVEL).map_err(io::Error::other)?;
    let crc = crc32fast::hash(&compressed);
    w.write_all(BLOCK_SYNC)?;
    w.write_u32::<LittleEndian>(raw.len() as u32)?;
    w.write_u32::<LittleEndian>(compressed.len() as u32)?;
    w.write_u32::<LittleEndian>(crc)?;
    w.write_all(&compressed)?;
    Ok(())
}

fn pack_samples(n_channels: usize, entries: &[LogEntry]) -> io::Result<Vec<u8>> {
    let n = u16::try_from(entries.len()).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "ltlog block has too many samples",
        )
    })?;
    let t0_us = entries
        .first()
        .map(|e| e.timestamp.as_micros() as u64)
        .unwrap_or(0);
    let mut raw = Vec::with_capacity(10 + entries.len() * (4 + 4 * n_channels));
    raw.write_u16::<LittleEndian>(n)?;
    raw.write_u64::<LittleEndian>(t0_us)?;
    let mut prev = t0_us;
    for (i, e) in entries.iter().enumerate() {
        let us = e.timestamp.as_micros() as u64;
        let dt = if i == 0 {
            0u32
        } else {
            us.saturating_sub(prev).min(u32::MAX as u64) as u32
        };
        raw.write_u32::<LittleEndian>(dt)?;
        for v in &e.values {
            raw.write_f32::<LittleEndian>(*v as f32)?;
        }
        prev = prev.saturating_add(dt as u64);
    }
    Ok(raw)
}

fn unpack_samples(n_channels: usize, raw: &[u8]) -> io::Result<Vec<LogEntry>> {
    let mut cur = raw;
    let n = cur.read_u16::<LittleEndian>()? as usize;
    let t0_us = cur.read_u64::<LittleEndian>()?;
    let mut prev = t0_us;
    let mut out = Vec::with_capacity(n);
    let row = 4 + 4 * n_channels;
    for i in 0..n {
        if cur.len() < row {
            break;
        }
        let dt = cur.read_u32::<LittleEndian>()?;
        let us = if i == 0 {
            t0_us
        } else {
            prev.saturating_add(dt as u64)
        };
        prev = us;
        let mut values = Vec::with_capacity(n_channels);
        for _ in 0..n_channels {
            values.push(cur.read_f32::<LittleEndian>()? as f64);
        }
        out.push(LogEntry::new(Duration::from_micros(us), values));
    }
    Ok(out)
}

/// Read one sample block, skipping junk until the next `LTBK` (or EOF / footer).
///
/// A block that doesn't check out (its lengths, checksum or contents) is
/// scanned again from just past its sync, so a corrupt length can't swallow
/// the good blocks after it.
fn read_next_block<R: Read + Seek>(
    r: &mut R,
    n_channels: usize,
) -> io::Result<Option<Vec<LogEntry>>> {
    loop {
        match find_sync(r)? {
            SyncFound::Block => {}
            SyncFound::Footer | SyncFound::Eof => return Ok(None),
        }
        let after_sync = r.stream_position()?;
        if let Some(block) = read_block_body(r, n_channels)? {
            return Ok(Some(block));
        }
        r.seek(SeekFrom::Start(after_sync))?;
    }
}

/// A block after its sync; `None` when it is damaged or cut off.
fn read_block_body<R: Read>(r: &mut R, n_channels: usize) -> io::Result<Option<Vec<LogEntry>>> {
    let mut head = [0u8; 12];
    if !read_whole(r, &mut head)? {
        return Ok(None);
    }
    let field = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
    let (raw_len, zlen, crc) = (field(0) as usize, field(4) as usize, field(8));
    if zlen > 64 * 1024 * 1024 || raw_len > 128 * 1024 * 1024 {
        return Ok(None);
    }
    let mut compressed = vec![0u8; zlen];
    if !read_whole(r, &mut compressed)? || crc32fast::hash(&compressed) != crc {
        return Ok(None);
    }
    match zstd::decode_all(compressed.as_slice()) {
        Ok(raw) if raw.len() == raw_len => Ok(unpack_samples(n_channels, &raw).ok()),
        _ => Ok(None),
    }
}

/// Fill `buf`; `false` when the file ends first. One `read` may give fewer
/// bytes than asked for in the middle of a file, so a short one is not the
/// end of it.
fn read_whole<R: Read>(r: &mut R, buf: &mut [u8]) -> io::Result<bool> {
    match r.read_exact(buf) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => Ok(false),
        Err(e) => Err(e),
    }
}

enum SyncFound {
    Block,
    Footer,
    Eof,
}

/// Scan to the next block, or to a footer whose checksum is right (its four
/// letters may also turn up inside a damaged block or a marker's text).
fn find_sync<R: Read + Seek>(r: &mut R) -> io::Result<SyncFound> {
    let mut window = [0u8; 4];
    if !read_whole(r, &mut window)? {
        return Ok(SyncFound::Eof);
    }
    loop {
        if &window == BLOCK_SYNC {
            return Ok(SyncFound::Block);
        }
        if &window == FOOTER_SYNC && footer_follows(r)? {
            return Ok(SyncFound::Footer);
        }
        window.copy_within(1.., 0);
        if !read_whole(r, &mut window[3..])? {
            return Ok(SyncFound::Eof);
        }
    }
}

/// Whether a real footer follows its sync. Leaves `r` where it was.
fn footer_follows<R: Read + Seek>(r: &mut R) -> io::Result<bool> {
    let at = r.stream_position()?;
    let mut rest = [0u8; 24];
    let whole = read_whole(r, &mut rest)?;
    r.seek(SeekFrom::Start(at))?;
    Ok(whole && crc32fast::hash(&rest[..20]).to_le_bytes() == rest[20..])
}

fn write_marker<W: Write>(w: &mut W, time: Duration, text: &str) -> io::Result<()> {
    let mut end = text.len().min(MARKER_TEXT_MAX);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let text = &text.as_bytes()[..end];
    let mut body = Vec::with_capacity(12 + text.len());
    body.write_u64::<LittleEndian>(time.as_micros() as u64)?;
    body.write_u32::<LittleEndian>(text.len() as u32)?;
    body.extend_from_slice(text);
    w.write_all(MARKER_SYNC)?;
    w.write_all(&body)?;
    w.write_u32::<LittleEndian>(crc32fast::hash(&body))?;
    Ok(())
}

/// The markers in a log, in order. Blocks are stepped over, not read; a
/// marker torn or corrupt (its checksum wrong) is left out.
pub fn read_ltlog_markers<P: AsRef<Path>>(path: P) -> io::Result<Vec<LogMarker>> {
    let mut r = BufReader::new(File::open(path)?);
    read_header(&mut r)?;
    let mut out = Vec::new();
    let mut window = [0u8; 4];
    if r.read_exact(&mut window).is_err() {
        return Ok(out);
    }
    loop {
        let mut step = true;
        if &window == FOOTER_SYNC && footer_follows(&mut r)? {
            break;
        }
        if &window == BLOCK_SYNC {
            let at = r.stream_position()?;
            let lens = (|| -> io::Result<(u32, u32)> {
                let raw = r.read_u32::<LittleEndian>()?;
                let z = r.read_u32::<LittleEndian>()?;
                r.read_u32::<LittleEndian>()?;
                Ok((raw, z))
            })();
            match lens {
                // Stepped over only when something of ours follows it: a
                // damaged length would jump over the markers after it.
                Ok((raw, z))
                    if z <= 64 * 1024 * 1024
                        && raw <= 128 * 1024 * 1024
                        && sync_follows(&mut r, z)? =>
                {
                    step = false;
                }
                // Not a real block: on from the byte after its sync.
                Ok(_) => {
                    r.seek(SeekFrom::Start(at))?;
                }
                Err(_) => break,
            }
        } else if &window == MARKER_SYNC {
            let at = r.stream_position()?;
            match read_marker_body(&mut r) {
                Ok(Some(m)) => {
                    out.push(m);
                    step = false;
                }
                Ok(None) => {
                    r.seek(SeekFrom::Start(at))?;
                }
                Err(_) => break,
            }
        }
        if step {
            window.copy_within(1.., 0);
            if !read_whole(&mut r, &mut window[3..])? {
                break;
            }
        } else if r.read_exact(&mut window).is_err() {
            break;
        }
    }
    Ok(out)
}

/// Step over `len` bytes; whether a block, marker or footer starts there.
/// Ends up at its start when one does.
fn sync_follows(r: &mut BufReader<File>, len: u32) -> io::Result<bool> {
    r.seek_relative(i64::from(len))?;
    let mut next = [0u8; 4];
    let found =
        read_whole(r, &mut next)? && [BLOCK_SYNC, MARKER_SYNC, FOOTER_SYNC].contains(&&next);
    if found {
        r.seek_relative(-4)?;
    }
    Ok(found)
}

/// A marker after its sync; `None` when its checksum is wrong.
fn read_marker_body<R: Read>(r: &mut R) -> io::Result<Option<LogMarker>> {
    let t_us = r.read_u64::<LittleEndian>()?;
    let len = r.read_u32::<LittleEndian>()? as usize;
    if len > MARKER_TEXT_MAX {
        return Ok(None);
    }
    let mut text = vec![0u8; len];
    r.read_exact(&mut text)?;
    let crc = r.read_u32::<LittleEndian>()?;
    let mut body = Vec::with_capacity(12 + len);
    body.write_u64::<LittleEndian>(t_us)?;
    body.write_u32::<LittleEndian>(len as u32)?;
    body.extend_from_slice(&text);
    if crc32fast::hash(&body) != crc {
        return Ok(None);
    }
    Ok(Some(LogMarker {
        time: Duration::from_micros(t_us),
        text: String::from_utf8_lossy(&text).into_owned(),
    }))
}

fn write_footer<W: Write>(
    w: &mut W,
    samples: u64,
    blocks: u32,
    duration_us: u64,
) -> io::Result<()> {
    let mut body = [0u8; 20];
    {
        let mut c = &mut body[..];
        c.write_u64::<LittleEndian>(samples)?;
        c.write_u32::<LittleEndian>(blocks)?;
        c.write_u64::<LittleEndian>(duration_us)?;
    }
    let crc = crc32fast::hash(&body);
    w.write_all(FOOTER_SYNC)?;
    w.write_all(&body)?;
    w.write_u32::<LittleEndian>(crc)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schema(names: &[&str]) -> LtlogSchema {
        LtlogSchema {
            created_utc: "2026-01-01T00:00:00Z".into(),
            ini_signature: Some("speeduino 202501".into()),
            sample_rate_hz: 50.0,
            channels: names
                .iter()
                .map(|n| LtlogChannel {
                    name: (*n).into(),
                    unit: "rpm".into(),
                    ini_type: "float".into(),
                })
                .collect(),
        }
    }

    fn sample(t_ms: u64, values: Vec<f64>) -> LogEntry {
        LogEntry::new(Duration::from_millis(t_ms), values)
    }

    #[test]
    fn round_trips_samples_and_channel_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run.ltlog");
        let sch = schema(&["rpm", "map"]);
        let entries = vec![
            sample(0, vec![800.0, 40.0]),
            sample(20, vec![1200.0, 55.5]),
            sample(40, vec![3000.0, 100.0]),
        ];
        write_ltlog(&path, &sch, &entries).unwrap();

        let (names, read) = read_ltlog(&path).unwrap();
        assert_eq!(names, vec!["rpm", "map"]);
        assert_eq!(read.len(), 3);
        assert!((read[1].values[0] - 1200.0).abs() < 0.01);
        assert_eq!(read[2].timestamp, Duration::from_millis(40));
    }

    #[test]
    fn a_finished_log_says_its_length_and_an_unfinished_one_does_not() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run.ltlog");
        let entries = vec![sample(0, vec![800.0]), sample(1500, vec![900.0])];
        write_ltlog(&path, &schema(&["rpm"]), &entries).unwrap();
        assert_eq!(
            read_ltlog_footer(&path),
            Some(LtlogFooter {
                samples: 2,
                duration: Duration::from_millis(1500),
            })
        );

        // Still being written: blocks, no footer yet.
        let open = dir.path().join("open.ltlog");
        let mut w = LtlogWriter::create(&open, &schema(&["rpm"])).unwrap();
        w.push(&sample(0, vec![800.0])).unwrap();
        w.flush_pending().unwrap();
        assert_eq!(read_ltlog_footer(&open), None);
        assert_eq!(read_ltlog_footer(dir.path().join("missing.ltlog")), None);

        // Cut short (killed while recording): the length is the last
        // sample's time.
        w.push(&sample(2250, vec![900.0])).unwrap();
        w.flush_pending().unwrap();
        std::mem::forget(w);
        assert_eq!(read_ltlog_footer(&open), None);
        assert_eq!(ltlog_length(&open), Some(Duration::from_millis(2250)));
        assert_eq!(ltlog_length(&path), Some(Duration::from_millis(1500)));
        assert_eq!(ltlog_length(dir.path().join("missing.ltlog")), None);
    }

    #[test]
    fn header_only_file_returns_channels_and_no_samples() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.ltlog");
        write_ltlog(&path, &schema(&["rpm"]), &[]).unwrap();
        let (names, entries) = read_ltlog(&path).unwrap();
        assert_eq!(names, vec!["rpm"]);
        assert!(entries.is_empty());
    }

    #[test]
    fn truncated_tail_keeps_earlier_block() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("trunc.ltlog");
        let sch = schema(&["rpm"]);
        let mut entries = Vec::new();
        for i in 0..200 {
            entries.push(sample(i * 10, vec![i as f64]));
        }
        write_ltlog(&path, &sch, &entries).unwrap();

        let mut bytes = std::fs::read(&path).unwrap();
        bytes.truncate(bytes.len() - 40);
        std::fs::write(&path, &bytes).unwrap();

        let (_, read) = read_ltlog(&path).unwrap();
        assert!(read.len() >= BLOCK_SAMPLES, "got {} samples", read.len());
        assert!(read.len() < 200);
        assert_eq!(read[0].values[0], 0.0);
    }

    #[test]
    fn corrupt_later_block_keeps_earlier_samples() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corrupt.ltlog");
        let sch = schema(&["rpm"]);
        let mut entries = Vec::new();
        for i in 0..200 {
            entries.push(sample(i * 10, vec![i as f64]));
        }
        write_ltlog(&path, &sch, &entries).unwrap();

        let mut bytes = std::fs::read(&path).unwrap();
        let first = find_nth(&bytes, BLOCK_SYNC, 0).expect("first block");
        let second = find_nth(&bytes, BLOCK_SYNC, first + 4).expect("second block");
        // Flip a byte inside the second block's compressed payload.
        let flip = second + 16;
        bytes[flip] ^= 0xff;
        std::fs::write(&path, &bytes).unwrap();

        let (_, read) = read_ltlog(&path).unwrap();
        assert_eq!(read.len(), BLOCK_SAMPLES);
        assert_eq!(read[0].values[0], 0.0);
        assert_eq!(
            read[BLOCK_SAMPLES - 1].values[0],
            (BLOCK_SAMPLES - 1) as f64
        );
    }

    /// Reads hand back as little as one byte, as a buffered file may anywhere.
    struct OneByte<R>(R);
    impl<R: Read> Read for OneByte<R> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let n = buf.len().min(1);
            self.0.read(&mut buf[..n])
        }
    }
    impl<R: Seek> Seek for OneByte<R> {
        fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
            self.0.seek(to)
        }
    }

    /// A read shorter than asked for was once taken for the end of the
    /// file, so whether a long log opened whole was down to where its
    /// blocks fell.
    #[test]
    fn short_reads_do_not_end_a_log_early() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("short.ltlog");
        let entries: Vec<_> = (0..600).map(|i| sample(i * 10, vec![i as f64])).collect();
        write_ltlog(&path, &schema(&["rpm"]), &entries).unwrap();
        let mut n = 0;
        let mut r = OneByte(File::open(&path).unwrap());
        visit_samples(&mut r, |_| {
            n += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(n, 600);
    }

    /// The same with a real file: a block's sync laid across the end of the
    /// reader's buffer, at each place it can be split.
    #[test]
    fn a_block_across_the_read_buffers_end_is_read() {
        const BUFFER: usize = 8 * 1024; // BufReader's own
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("split.ltlog");
        let entries: Vec<_> = (0..4000)
            .map(|i| sample(i * 50, vec![(i * 7919 % 6000) as f64]))
            .collect();
        let write = |pad: usize| {
            let mut sch = schema(&["rpm"]);
            sch.created_utc = "x".repeat(pad);
            write_ltlog(&path, &sch, &entries).unwrap();
            std::fs::read(&path).unwrap()
        };
        let bytes = write(0);
        let mut at = 0;
        while let Some(next) = find_nth(&bytes, BLOCK_SYNC, at + 1).filter(|n| *n < BUFFER - 3) {
            at = next;
        }
        for split in 1..4 {
            let pad = BUFFER - split - at;
            let bytes = write(pad);
            assert_eq!(&bytes[at + pad..][..4], BLOCK_SYNC);
            assert_eq!(read_ltlog(&path).unwrap().1.len(), 4000, "{split} before");
        }
    }

    /// A block with its length damaged loses only itself, even when the
    /// length then points past the end of the file.
    #[test]
    fn a_corrupt_length_loses_only_its_own_block() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("len.ltlog");
        let mut w = LtlogWriter::create(&path, &schema(&["rpm"])).unwrap();
        for i in 0..5 * BLOCK_SAMPLES as u64 {
            w.push(&sample(i * 10, vec![i as f64])).unwrap();
        }
        // Text that looks like the file's own marks ends nothing.
        w.push_marker(Duration::from_secs(9), "LTFT LTBK").unwrap();
        w.push(&sample(10_000, vec![1.0])).unwrap();
        w.finish().unwrap();
        let good = std::fs::read(&path).unwrap();
        let second = {
            let first = find_nth(&good, BLOCK_SYNC, 0).unwrap();
            find_nth(&good, BLOCK_SYNC, first + 4).unwrap()
        };
        for zlen in [2_000u32, 60_000_000, u32::MAX] {
            let mut bytes = good.clone();
            bytes[second + 8..second + 12].copy_from_slice(&zlen.to_le_bytes());
            std::fs::write(&path, &bytes).unwrap();
            let (_, read) = read_ltlog(&path).unwrap();
            assert_eq!(read.len(), 4 * BLOCK_SAMPLES + 1, "length {zlen}");
            assert_eq!(read_ltlog_markers(&path).unwrap().len(), 1, "length {zlen}");
        }
    }

    fn find_nth(hay: &[u8], needle: &[u8], start: usize) -> Option<usize> {
        hay[start..]
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|i| start + i)
    }

    #[test]
    fn ltlog_is_much_smaller_than_csv_for_a_typical_session() {
        // 100 channels, 50 Hz, 10 s. Most ECU channels sit still or drift
        // slowly; only a handful move like RPM/MAP. That is what zstd eats.
        let n_ch = 100usize;
        let names: Vec<String> = (0..n_ch).map(|i| format!("ch{i:03}")).collect();
        let sch = LtlogSchema {
            created_utc: "2026-01-01T00:00:00Z".into(),
            ini_signature: None,
            sample_rate_hz: 50.0,
            channels: names
                .iter()
                .map(|n| LtlogChannel {
                    name: n.clone(),
                    unit: String::new(),
                    ini_type: String::new(),
                })
                .collect(),
        };
        let mut entries = Vec::new();
        for s in 0..500 {
            let t = s as f64 * 0.02;
            let rpm = 800.0 + t * 40.0;
            let map = 35.0 + (t * 0.7).sin() * 8.0;
            let values: Vec<f64> = (0..n_ch)
                .map(|c| match c {
                    0 => rpm,
                    1 => map,
                    2 => 14.7,
                    3 => 90.0 + t * 0.05,
                    _ if c < 20 => 0.0,
                    _ => 1.0,
                })
                .collect();
            entries.push(LogEntry::new(Duration::from_secs_f64(t), values));
        }
        let dir = tempfile::tempdir().unwrap();
        let lt = dir.path().join("a.ltlog");
        let csv = dir.path().join("a.csv");
        write_ltlog(&lt, &sch, &entries).unwrap();
        crate::datalog::format::write_csv(&csv, &names, &entries).unwrap();
        let lt_sz = std::fs::metadata(&lt).unwrap().len() as f64;
        let csv_sz = std::fs::metadata(&csv).unwrap().len() as f64;
        let ratio = csv_sz / lt_sz;
        eprintln!("size check: csv={csv_sz:.0} ltlog={lt_sz:.0} ratio={ratio:.1}x");
        assert!(
            ratio >= 8.0,
            "expected .ltlog to be at least 8× smaller than CSV, got {ratio:.1}x (csv={csv_sz}, ltlog={lt_sz})"
        );
    }

    #[test]
    fn downsample_keeps_bounds_not_every_sample() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.ltlog");
        let sch = schema(&["rpm"]);
        let entries: Vec<_> = (0..500).map(|i| sample(i * 10, vec![i as f64])).collect();
        write_ltlog(&path, &sch, &entries).unwrap();

        let mut visited = 0u64;
        visit_ltlog(&path, |_| {
            visited += 1;
            Ok(())
        })
        .unwrap();
        assert_eq!(visited, 500);

        let (_, preview, n) = downsample_ltlog(&path, 50).unwrap();
        assert_eq!(n, 500);
        assert!(preview.len() <= 50);
        assert!(preview.len() >= 40);
        assert_eq!(preview[0].values[0], 0.0);
        assert!(preview.last().unwrap().values[0] >= 450.0);
    }

    #[test]
    fn extract_columns_skips_unknown_names() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("cols.ltlog");
        write_ltlog(
            &path,
            &schema(&["rpm", "map"]),
            &[sample(0, vec![800.0, 40.0]), sample(20, vec![1200.0, 55.0])],
        )
        .unwrap();
        let (_, time, cols) = extract_ltlog_columns(&path, &["map", "nope"]).unwrap();
        assert_eq!(time.len(), 2);
        assert_eq!(cols[0], vec![40.0, 55.0]);
        assert!(cols[1].is_empty());
    }

    #[test]
    fn markers_sit_between_samples_and_old_readers_skip_them() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("m.ltlog");
        let mut w = LtlogWriter::create(&path, &schema(&["rpm"])).unwrap();
        for i in 0..300u64 {
            w.push(&sample(i * 10, vec![i as f64])).unwrap();
            if i == 100 {
                w.push_marker(Duration::from_millis(1000), "Third gear pull")
                    .unwrap();
            }
            if i == 250 {
                w.push_marker(Duration::from_millis(2500), "Marker 2")
                    .unwrap();
            }
        }
        w.finish().unwrap();

        let markers = read_ltlog_markers(&path).unwrap();
        assert_eq!(
            markers,
            [
                LogMarker {
                    time: Duration::from_millis(1000),
                    text: "Third gear pull".into()
                },
                LogMarker {
                    time: Duration::from_millis(2500),
                    text: "Marker 2".into()
                },
            ]
        );
        // The samples read as before, every one of them.
        let (_, entries) = read_ltlog(&path).unwrap();
        assert_eq!(entries.len(), 300);
        assert_eq!(entries[299].values, vec![299.0]);
        assert_eq!(ltlog_length(&path), Some(Duration::from_millis(2990)));
    }

    #[test]
    fn a_torn_marker_is_left_out_and_a_long_one_is_cut() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("t.ltlog");
        let mut w = LtlogWriter::create(&path, &schema(&["rpm"])).unwrap();
        w.push(&sample(0, vec![1.0])).unwrap();
        w.push_marker(Duration::from_millis(5), &"é".repeat(150))
            .unwrap();
        w.push_marker(Duration::from_millis(9), "kept").unwrap();
        w.push(&sample(10, vec![2.0])).unwrap();
        drop(w);
        let markers = read_ltlog_markers(&path).unwrap();
        assert_eq!(markers.len(), 2);
        assert_eq!(
            markers[0].text.chars().count(),
            MARKER_TEXT_MAX / 2,
            "cut on a char"
        );

        // Flip a byte of the second marker's text: it goes, the rest stays.
        let mut bytes = std::fs::read(&path).unwrap();
        let at = bytes.windows(4).position(|w| w == b"kept").unwrap();
        bytes[at] ^= 0xff;
        std::fs::write(&path, &bytes).unwrap();
        let markers = read_ltlog_markers(&path).unwrap();
        assert_eq!(markers.len(), 1);
        assert_eq!(read_ltlog(&path).unwrap().1.len(), 2);

        // Cut off inside a marker (a crash): the ones before it read.
        let cut = bytes.windows(4).position(|w| w == b"LTMK").unwrap() + 10;
        std::fs::write(&path, &bytes[..cut]).unwrap();
        assert_eq!(read_ltlog_markers(&path).unwrap(), []);
        assert_eq!(read_ltlog(&path).unwrap().1.len(), 1);
    }
}
