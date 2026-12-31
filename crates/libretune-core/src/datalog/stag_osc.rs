//! Experimental offline import for STAG-300 / Digitronic 3D Power.
//!
//! Layout inferred from the StagOscV2 reader and writer in Digitronic DGI
//! 11.2.25. Only the common measurement fields are decoded. These are
//! application files, not packets sent to a controller. The format does
//! not give us a verified time base, so the caller supplies the interval.
//! Keep this out of automatic LogFormat dispatch and AutoTune matching.

use std::io::{self, Read, Write};

const HEADER: usize = 11 + 2 + 2 + 2 * 256;
const MAX_RECORD: usize = 185;

fn invalid(reason: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, reason)
}

fn record_width(input: &mut impl Read) -> io::Result<usize> {
    let mut header = [0; HEADER];
    input.read_exact(&mut header)?;
    if &header[..11] != b"\x09StagOscV2\0" {
        return Err(invalid(
            "Expected a StagOscV2 recording from Digitronic DGI",
        ));
    }
    // The second word and the two maps are not oscilloscope samples.
    // The extensions after the common 65 bytes vary by format revision.
    let version = u16::from_le_bytes([header[11], header[12]]);
    match version {
        4 => Ok(65),
        5 => Ok(113),
        6 => Ok(146),
        7 => Ok(147),
        8 => Ok(163),
        9 => Ok(173),
        10..=14 => Ok(181 + usize::from(version - 10)),
        _ => Err(invalid(&format!(
            "Unsupported StagOscV2 revision {version}. Expected 4 through 14."
        ))),
    }
}

/// Convert measurements to LibreTune's millisecond CSV format. Discard the
/// output on error, since a partial final sample invalidates the recording.
/// A separate output column retains the sample index independent of timing.
pub fn convert_to_csv(
    mut input: impl Read,
    mut output: impl Write,
    interval_ms: u32,
) -> io::Result<()> {
    if interval_ms == 0 {
        return Err(invalid("Enter the sample interval in milliseconds"));
    }
    let width = record_width(&mut input)?;
    write!(output, "Time (ms),stag_sample,stag_rpm,stag_gas_bar,stag_map_bar,stag_lambda1_v,stag_lambda2_v,stag_battery_v,stag_gas_c,stag_reducer_c,stag_load_pct")?;
    for fuel in ["petrol", "gas"] {
        for cyl in 1..=8 {
            write!(output, ",stag_{fuel}{cyl}_ms")?;
        }
    }
    writeln!(output)?;

    let mut record = [0_u8; MAX_RECORD];
    let mut index = 0_u64;
    loop {
        // Only EOF between complete records is normal. read_exact retries
        // short reads and interrupted operations.
        match input.read_exact(&mut record[..1]) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof && index > 0 => break,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(invalid("The OSC file contains no samples"))
            }
            result => result?,
        }
        input.read_exact(&mut record[1..width]).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                invalid(&format!("Incomplete OSC sample at index {index}"))
            } else {
                e
            }
        })?;
        let word = |i: usize| u16::from_le_bytes([record[i], record[i + 1]]);
        let hundredths = |i| f64::from(word(i)) / 100.0;
        let time = index
            .checked_mul(u64::from(interval_ms))
            .ok_or_else(|| invalid("OSC duration overflow"))?;
        write!(
            output,
            "{time},{index},{},{},{},{},{},{},{},{},{}",
            word(1),
            hundredths(3),
            hundredths(5),
            hundredths(7),
            hundredths(61),
            hundredths(9),
            record[59] as i8,
            record[60] as i8,
            record[64]
        )?;
        // Eight petrol pulses (u16) followed by eight gas pulses (u32).
        // Keep all slots, including zeroes on engines with fewer injectors.
        for i in (11..27).step_by(2) {
            write!(output, ",{}", f64::from(word(i)) / 10.0)?;
        }
        for i in (27..59).step_by(4) {
            let ticks =
                u32::from_le_bytes([record[i], record[i + 1], record[i + 2], record[i + 3]]);
            write!(output, ",{}", f64::from(ticks) / 10.0)?;
        }
        writeln!(output)?;
        index += 1;
    }
    output.flush()
}

/// A recording carries two additional curves outside the timed samples.
/// Keep them separate from the CSV channels. No fuel assignment is inferred.
#[derive(Debug, Clone)]
pub struct Recording {
    pub version: u16,
    pub samples: u64,
    pub maps: [[f64; 256]; 2],
    pub rpm: (u16, u16),
    pub gas_bar: (f64, f64),
    pub battery_v: (f64, f64),
    pub gas_temp: (i8, i8),
    pub reducer_temp: (i8, i8),
    pub injectors: [Injector; 8],
}

#[derive(Default, Debug, Clone, Copy)]
pub struct Injector {
    pub petrol_count: u64,
    pub gas_count: u64,
    pub petrol_mean_ms: f64,
    pub gas_mean_ms: f64,
}

impl Injector {
    fn observe(&mut self, petrol_ms: f64, gas_ms: f64) {
        if petrol_ms > 0.0 {
            self.petrol_count += 1;
            self.petrol_mean_ms += (petrol_ms - self.petrol_mean_ms) / self.petrol_count as f64;
        }
        if gas_ms > 0.0 {
            self.gas_count += 1;
            self.gas_mean_ms += (gas_ms - self.gas_mean_ms) / self.gas_count as f64;
        }
    }
}

impl Recording {
    pub fn maps_csv(&self) -> String {
        use std::fmt::Write as _;
        let mut out = String::from("index,map_a_ms,map_b_ms,b_minus_a_ms\n");
        for (i, (a, b)) in self.maps[0].iter().zip(&self.maps[1]).enumerate() {
            writeln!(out, "{i},{a:.1},{b:.1},{:.1}", b - a).unwrap();
        }
        out
    }
}

fn observe<T: PartialOrd + Copy>(range: &mut (T, T), x: T) {
    if x < range.0 {
        range.0 = x;
    }
    if x > range.1 {
        range.1 = x;
    }
}

pub fn inspect(mut input: impl Read) -> io::Result<Recording> {
    let mut header = [0; HEADER];
    input.read_exact(&mut header)?;
    let width = record_width(&mut header.as_slice())?;
    let mut summary = Recording {
        version: u16::from_le_bytes([header[11], header[12]]),
        samples: 0,
        maps: std::array::from_fn(|m| {
            std::array::from_fn(|i| f64::from(header[15 + m * 256 + i]) / 10.0)
        }),
        rpm: (u16::MAX, 0),
        gas_bar: (f64::MAX, 0.0),
        battery_v: (f64::MAX, 0.0),
        gas_temp: (i8::MAX, i8::MIN),
        reducer_temp: (i8::MAX, i8::MIN),
        injectors: [Injector::default(); 8],
    };
    let mut record = [0; MAX_RECORD];
    loop {
        match input.read_exact(&mut record[..1]) {
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof && summary.samples > 0 => {
                return Ok(summary)
            }
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                return Err(invalid("The OSC file contains no samples"))
            }
            result => result?,
        }
        input.read_exact(&mut record[1..width])?;
        summary.samples += 1;
        let word = |i: usize| u16::from_le_bytes([record[i], record[i + 1]]);
        observe(&mut summary.rpm, word(1));
        observe(&mut summary.gas_bar, f64::from(word(3)) / 100.0);
        observe(&mut summary.battery_v, f64::from(word(9)) / 100.0);
        observe(&mut summary.gas_temp, record[59] as i8);
        observe(&mut summary.reducer_temp, record[60] as i8);
        for (i, injector) in summary.injectors.iter_mut().enumerate() {
            let gas = u32::from_le_bytes(record[27 + i * 4..31 + i * 4].try_into().unwrap());
            injector.observe(f64::from(word(11 + i * 2)) / 10.0, f64::from(gas) / 10.0);
        }
    }
}
