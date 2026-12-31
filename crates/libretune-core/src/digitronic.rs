//! Experimental offline Digitronic DGI / STAG-300 settings interchange.
//!
//! Layout inferred from the file operations in DGI 11.2.25. A UST is a
//! backup, not an ECU page. Never synthesize a complete tune or treat these
//! offsets as controller addresses. Retain all unrecognized bytes verbatim.

use std::fmt::Write as _;
use std::ops::Range;

pub const MAX_UST: usize = 4 * 1024 * 1024;
const LEGACY: &[u8] = b"\x09StagUstV2\0";
const MODERN: &[u8] = b"\x09NoweUstV2\0";
const CONTROLLER: &[u8] = b"StagUst_TKontrolerStag_v2";
const COUNT: usize = 66;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Settings,
    Injectors,
    Multiplier,
    Rpm,
    Temperature,
    Identification,
}

impl Group {
    pub const ALL: [Self; 6] = [
        Self::Settings,
        Self::Injectors,
        Self::Multiplier,
        Self::Rpm,
        Self::Temperature,
        Self::Identification,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Settings => "Settings",
            Self::Injectors => "Injectors",
            Self::Multiplier => "Multiplier",
            Self::Rpm => "RPM correction",
            Self::Temperature => "Temperature",
            Self::Identification => "Controller",
        }
    }
}

#[derive(Clone, Copy, Debug)]
enum Encoding {
    Raw,
    Flag(u8),
    Byte,
    Signed,
    Word,
    // These are two decimal components, sometimes hundreds of bytes apart.
    Rpm { hundreds: usize },
}

#[derive(Clone, Debug)]
pub struct Field {
    pub group: Group,
    pub name: String,
    pub units: &'static str,
    pub index: Option<usize>,
    encoding: Encoding,
    at: usize,
    step: f64,
    bias: f64,
    limits: Option<(f64, f64)>,
}

impl Field {
    pub fn limits(&self) -> Option<(f64, f64)> {
        self.limits
    }
    pub fn step(&self) -> f64 {
        self.step
    }

    fn decode(&self, bytes: &[u8]) -> f64 {
        let v = bytes[self.at];
        let raw = match self.encoding {
            Encoding::Raw | Encoding::Byte => f64::from(v),
            Encoding::Signed => f64::from(v as i8),
            Encoding::Flag(bit) => f64::from((v >> bit) & 1),
            Encoding::Word => f64::from(u16::from_le_bytes([v, bytes[self.at + 1]])),
            Encoding::Rpm { hundreds } => f64::from(v) + 100.0 * f64::from(bytes[hundreds]),
        };
        let value = raw * self.step + self.bias;
        // A decoded endpoint (e.g. 255 × 0.01) can land one ULP beyond
        // its decimal limit. Keep it editable and undoable without
        // clamping unknown, out-of-range values into the supported set.
        if let Some((lo, hi)) = self.limits {
            if (value - lo).abs() < 1e-10 {
                return lo;
            }
            if (value - hi).abs() < 1e-10 {
                return hi;
            }
        }
        value
    }

    fn write(&self, data: &mut [u8], value: f64) -> Result<(), String> {
        let (min, max) = self.limits.ok_or("This field is read-only")?;
        if !value.is_finite() || !(min..=max).contains(&value) {
            return Err(format!(
                "{} must be between {min} and {max} {}",
                self.name, self.units
            ));
        }
        let count = (value - self.bias) / self.step;
        if (count - count.round()).abs() > 1e-6 {
            return Err(format!(
                "Use increments of {} from {} {}",
                self.step, self.bias, self.units
            ));
        }
        let n = count.round() as i32;
        match self.encoding {
            Encoding::Byte => data[self.at] = u8::try_from(n).map_err(|_| "Outside byte range")?,
            Encoding::Signed => {
                data[self.at] = i8::try_from(n).map_err(|_| "Outside signed byte range")? as u8
            }
            Encoding::Word => data[self.at..self.at + 2].copy_from_slice(
                &u16::try_from(n)
                    .map_err(|_| "Outside word range")?
                    .to_le_bytes(),
            ),
            Encoding::Rpm { hundreds } => {
                let high = u8::try_from(n / 100).map_err(|_| "Outside RPM range")?;
                data[hundreds] = high;
                data[self.at] = (n % 100) as u8;
            }
            Encoding::Raw | Encoding::Flag(_) => return Err("This field is read-only".into()),
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct Settings {
    pub format: &'static str,
    pub firmware: Option<(u8, u8)>,
    demo: bool,
    original: Vec<u8>,
    data: Vec<u8>,
    fields: Vec<Field>,
    history: Vec<(usize, f64)>,
}

impl Settings {
    pub fn parse(bytes: Vec<u8>) -> Result<Self, String> {
        if bytes.len() > MAX_UST {
            return Err("UST exceeds 4 MiB".into());
        }
        let mut fields = Vec::new();
        let (format, firmware, offsets) = if bytes.starts_with(LEGACY) {
            if bytes.len() != 700 || bytes[11] != 2 {
                return Err("Expected a 700-byte StagUstV2 revision 2 backup".into());
            }
            ("StagUstV2", None, legacy_offsets())
        } else if bytes.starts_with(MODERN) {
            let (fw, offsets) = modern_layout(&bytes, &mut fields)?;
            ("NoweUstV2", Some(fw), offsets)
        } else {
            return Err("Expected a Digitronic DGI .ust backup (StagUstV2 or NoweUstV2)".into());
        };
        add_fields(&mut fields, &offsets, firmware.is_none());
        for field in &fields {
            if let Encoding::Rpm { hundreds } = field.encoding {
                if bytes[field.at] >= 100 || hundreds >= bytes.len() {
                    return Err(format!("Unexpected {} encoding", field.name));
                }
            }
        }
        Ok(Self {
            format,
            firmware,
            demo: false,
            original: bytes.clone(),
            data: bytes,
            fields,
            history: Vec::new(),
        })
    }

    /// Illustration for the editor only. This is not a usable backup.
    pub fn demo() -> Self {
        let mut bytes = vec![0; 700];
        bytes[..12].copy_from_slice(b"\x09StagUstV2\0\x02");
        bytes[14] = 18;
        bytes[15] = 60;
        bytes[27] = 35;
        bytes[28] = 110;
        bytes[35] = 60;
        bytes[42..52].copy_from_slice(&[0, 15, 30, 45, 70, 90, 120, 160, 200, 255]);
        for (i, n) in bytes[52..308].iter_mut().enumerate() {
            *n = (101 + i.min(48) / 2 - i.saturating_sub(48) / 7) as u8;
        }
        bytes[311] = 40;
        bytes[313..321].fill(128);
        bytes[321] = 6;
        for (i, n) in bytes[326..664].iter_mut().enumerate() {
            *n = (110 + i / 13 + i % 13) as u8;
        }
        bytes[664..690].fill(128);
        bytes[690..695].copy_from_slice(&[108, 128, 148, 168, 188]);
        let mut demo = Self::parse(bytes).expect("fixed demo layout");
        demo.demo = true;
        demo
    }

    pub fn is_demo(&self) -> bool {
        self.demo
    }

    pub fn bytes(&self) -> &[u8] {
        &self.data
    }
    pub fn fields(&self) -> &[Field] {
        &self.fields
    }
    pub fn value(&self, id: usize) -> Option<f64> {
        self.fields.get(id).map(|f| f.decode(&self.data))
    }
    pub fn original(&self, id: usize) -> Option<f64> {
        self.fields.get(id).map(|f| f.decode(&self.original))
    }
    pub fn changed(&self, id: usize) -> bool {
        self.value(id) != self.original(id)
    }
    pub fn change_count(&self) -> usize {
        self.fields
            .iter()
            .filter(|f| f.decode(&self.original) != f.decode(&self.data))
            .count()
    }
    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn set(&mut self, id: usize, value: f64) -> Result<(), String> {
        let f = self.fields.get(id).ok_or("Unknown DGI setting")?;
        let before = f.decode(&self.data);
        if f.limits.is_none() {
            return Err("Read-only controller field".into());
        }
        // Do not change values outside our known representation, even to
        // repair them. This also keeps every edit reversible.
        let (lo, hi) = f.limits.unwrap();
        if !(lo..=hi).contains(&before) {
            return Err("Unrecognized original value. Keeping the original bytes.".into());
        }
        if (value - before).abs() < 1e-10 {
            return Ok(());
        }
        f.write(&mut self.data, value)?;
        self.history.push((id, before));
        Ok(())
    }

    pub fn undo(&mut self) {
        if let Some((id, value)) = self.history.pop() {
            self.fields[id]
                .write(&mut self.data, value)
                .expect("an accepted change has an encodable original");
        }
    }

    pub fn reset(&mut self) {
        self.data.clone_from(&self.original);
        self.history.clear();
    }

    pub fn export_csv(&self) -> String {
        let mut out = String::from("Group,Setting,Index,Original,Current,Unit,Editable\n");
        for f in &self.fields {
            let index = f.index.map(|i| i.to_string()).unwrap_or_default();
            writeln!(
                out,
                "{},{},{},{:.6},{:.6},{},{}",
                f.group.label(),
                f.name,
                index,
                f.decode(&self.original),
                f.decode(&self.data),
                f.units,
                f.limits.is_some()
            )
            .unwrap();
        }
        out
    }
}

// Logical fields shared by the two file layouts. In the fixed layout
// several values have padding / share a byte. Never write those bytes wholesale.
fn legacy_offsets() -> [usize; COUNT] {
    [
        12, 13, 695, 696, 17, 18, 19, 20, 22, 23, 24, 25, 26, 26, 26, 26, 26, 26, 26, 26, 27, 28,
        30, 32, 34, 35, 37, 309, 39, 40, 41, 42, 43, 44, 45, 46, 47, 48, 49, 50, 51, 52, 308, 308,
        308, 308, 310, 311, 313, 314, 315, 316, 317, 318, 319, 320, 697, 322, 323, 324, 325, 326,
        664, 690, 698, 699,
    ]
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn take(&mut self, size: usize) -> Result<Range<usize>, String> {
        let end = self
            .at
            .checked_add(size)
            .filter(|n| *n <= self.bytes.len())
            .ok_or("Truncated UST record")?;
        let range = self.at..end;
        self.at = end;
        Ok(range)
    }

    fn size(&mut self) -> Result<usize, String> {
        let range = self.take(4)?;
        Ok(u32::from_le_bytes(self.bytes[range].try_into().unwrap()) as usize)
    }

    fn record(&mut self, expected: usize) -> Result<usize, String> {
        let extra = self.size()?;
        let length = self.size()?;
        if length != expected {
            return Err(format!(
                "Unsupported UST block at byte {} ({} bytes, expected {})",
                self.at - 8,
                length,
                expected
            ));
        }
        self.take(extra)?;
        Ok(self.take(length)?.start)
    }
}

fn modern_layout(
    bytes: &[u8],
    fields: &mut Vec<Field>,
) -> Result<((u8, u8), [usize; COUNT]), String> {
    let header = bytes.get(..64).ok_or("Truncated DGI header")?;
    if usize::from(header[11]) != CONTROLLER.len()
        || !header[12..62].starts_with(CONTROLLER)
        || header[12 + CONTROLLER.len()..62].iter().any(|v| *v != 0)
        || header[63] != 2
    {
        return Err("Unsupported DGI controller or backup version".into());
    }
    let mut cursor = Cursor { bytes, at: 64 };
    let names = [
        "Firmware major",
        "Firmware minor",
        "Build day",
        "Build month",
        "Build year",
        "Build hour",
        "Build minute",
        "Build second",
        "Model code",
        "Controller type",
        "Board revision",
        "Injector capacity",
        "Required software major",
    ];
    let mut info = [0; 13];
    for (i, name) in names.into_iter().enumerate() {
        let at = cursor.record(if i == 4 { 2 } else { 1 })?;
        info[i] = bytes[at];
        fields.push(Field {
            group: Group::Identification,
            name: name.into(),
            units: "",
            index: None,
            at,
            encoding: if i == 4 {
                Encoding::Word
            } else {
                Encoding::Raw
            },
            step: 1.0,
            bias: 0.0,
            limits: None,
        });
    }
    let mut offsets = [0; COUNT];
    for (i, offset) in offsets.iter_mut().enumerate() {
        // Unlike the other fields the level sensor has a count, two
        // individual selections and a reserved word.
        if i == 8 {
            if cursor.size()? != 2 {
                return Err("Unsupported DGI level sensor section".into());
            }
            cursor.take(2)?;
            if cursor.size()? != 0 {
                return Err("Unsupported DGI level sensor extension".into());
            }
        }
        let width = match i {
            2 | 3 | 47 | 56 => 2,
            41 => 256,
            61 => 13 * 26,
            62 => 26,
            63 => 5,
            _ => 1,
        };
        *offset = cursor.record(width)?;
    }
    // Firmware-specific extensions follow. Leave their layout and contents alone.
    Ok(((info[0], info[1]), offsets))
}

fn add_fields(fields: &mut Vec<Field>, offsets: &[usize; COUNT], legacy: bool) {
    use Encoding::*;
    use Group::{
        Identification, Injectors, Multiplier, Rpm as RpmMap, Settings as Gas, Temperature,
    };

    let scalar = |i: usize, group, name: &str, units, encoding, step, limits| Field {
        group,
        name: name.to_string(),
        units,
        index: None,
        at: offsets[i],
        encoding,
        step,
        bias: 0.0,
        limits,
    };
    for (i, name, units, encoding, step, lo, hi) in [
        (
            20,
            "Reducer switch temperature",
            "°C",
            Signed,
            1.0,
            15.0,
            100.0,
        ),
        (47, "Switch delay", "s", Word, 0.5, 2.0, 1000.0),
        (
            28,
            "Cylinder switching delay",
            "ms",
            Byte,
            10.0,
            0.0,
            2550.0,
        ),
        (
            57,
            "Minimum gas temperature",
            "°C",
            Signed,
            1.0,
            -30.0,
            100.0,
        ),
        (21, "Working pressure", "bar", Byte, 0.01, 0.0, 2.55),
        (25, "Minimum pressure", "bar", Byte, 0.01, 0.30, 2.55),
        (26, "Pressure fault delay", "ms", Byte, 10.0, 0.0, 1500.0),
        (27, "Cylinder shutoff delay", "ms", Byte, 10.0, 0.0, 2550.0),
        (
            24,
            "Calibration temperature",
            "°C",
            Signed,
            1.0,
            -128.0,
            127.0,
        ),
        (22, "Calibration pulse", "ms", Byte, 0.1, 0.0, 25.5),
        (23, "Calibration multiplier", "×", Byte, 0.01, 0.0, 2.55),
    ] {
        fields.push(scalar(i, Gas, name, units, encoding, step, Some((lo, hi))));
    }
    for (i, name, hi, high_byte) in [
        (2, "Switch to gas", 7000.0, 14),
        (56, "Minimum on gas", 20000.0, 321),
        (3, "Maximum on gas", 20000.0, 15),
    ] {
        let hundreds = if legacy { high_byte } else { offsets[i] + 1 };
        fields.push(scalar(
            i,
            Gas,
            name,
            "rpm",
            Rpm { hundreds },
            1.0,
            Some((0.0, hi)),
        ));
    }
    for i in 0..4 {
        fields.push(scalar(
            4 + i,
            Gas,
            &format!("Level indicator {}", i + 1),
            "V",
            Byte,
            0.02,
            Some((0.0, 5.1)),
        ));
    }
    for i in 0..8 {
        let mut f = scalar(
            48 + i,
            Injectors,
            &format!("Injector {} correction", i + 1),
            "%",
            Byte,
            0.787,
            Some((-100.0, 100.0)),
        );
        f.bias = -128.0 * f.step;
        fields.push(f);
    }
    for (i, name) in [
        (29, "Injector open/close time"),
        (46, "Start of current limiting"),
    ] {
        fields.push(scalar(
            i,
            Injectors,
            name,
            "ms",
            Byte,
            0.1,
            Some((0.0, 25.5)),
        ));
    }
    // The unit of the heater setting still needs confirmation.
    fields.push(scalar(
        65,
        Injectors,
        "Injector heating time",
        "raw",
        Raw,
        1.0,
        None,
    ));
    for i in 0..10 {
        fields.push(scalar(
            31 + i,
            Multiplier,
            &format!("Anchor {}", i + 1),
            "ms",
            Byte,
            0.1,
            Some((0.0, 25.5)),
        ));
    }
    for (i, group, name, unit, count, step, bias, lo, hi) in [
        (41, Multiplier, "Multiplier", "×", 256, 0.01, 0.0, 0.0, 2.55),
        (
            61,
            RpmMap,
            "RPM correction",
            "%",
            338,
            0.78125,
            -99.955,
            -100.0,
            100.0,
        ),
        (
            62,
            Temperature,
            "Temperature correction",
            "%",
            26,
            1.0,
            -128.0,
            -100.0,
            100.0,
        ),
        (
            63,
            Temperature,
            "Temperature anchor",
            "°C",
            5,
            1.0,
            -128.0,
            -128.0,
            100.0,
        ),
    ] {
        for j in 0..count {
            fields.push(Field {
                group,
                name: name.into(),
                units: unit,
                index: Some(j),
                encoding: Byte,
                at: offsets[i] + j,
                step,
                bias,
                limits: Some((lo, hi)),
            });
        }
    }
    // Choices depend on the exact controller and wiring. Expose identifiers
    // without substituting an option list from a different ECU.
    for (i, name) in [
        (0, "Cylinders per coil"),
        (1, "Cylinder count"),
        (8, "Reducer sensor"),
        (9, "Gas temperature sensor"),
        (10, "Gas pressure sensor"),
        (11, "Manifold sensor"),
        (30, "Injector type"),
        (59, "Lambda type"),
        (64, "Injection control"),
    ] {
        fields.push(scalar(i, Identification, name, "code", Raw, 1.0, None));
    }
    for (i, name) in [
        (12, "Injector current limiting"),
        (13, "Strong RPM signal"),
        (14, "Synchronous switching"),
        (15, "Turbo"),
        (16, "Calibrated"),
        (17, "Continuous alarm"),
        (18, "Map lock"),
        (19, "Positive petrol drive"),
        (42, "Switch on first pressure fault"),
        (43, "CNG"),
        (44, "Renix"),
        (45, "Injector heating"),
    ] {
        let encoding = if legacy {
            Flag(if i < 20 { i as u8 - 12 } else { i as u8 - 42 })
        } else {
            Raw
        };
        fields.push(scalar(i, Identification, name, "code", encoding, 1.0, None));
    }
    fields.push(scalar(
        58,
        Identification,
        "Current limit duty",
        "%",
        Byte,
        0.392,
        None,
    ));
    fields.push(scalar(
        60,
        Identification,
        "RPM detection threshold",
        "V",
        Byte,
        1.0 / 17.0,
        None,
    ));
}
