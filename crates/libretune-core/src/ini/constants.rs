//! Constants section parser
//!
//! Parses the [Constants] section which defines editable ECU parameters.

use super::split_constant_fields;
use super::types::{DataType, DynamicSizeRefs, Endianness, Shape};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A constant/parameter definition from the INI file
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Constant {
    /// Constant name/identifier
    pub name: String,

    /// Human-readable label
    pub label: Option<String>,

    /// ECU page number (0-indexed)
    pub page: u8,

    /// Byte offset within page
    pub offset: u16,

    /// Data type
    pub data_type: DataType,

    /// Per-field endianness override (from BU08, BS16, etc. types)
    /// If None, use global ECU endianness
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endianness_override: Option<Endianness>,

    /// Shape (scalar, 1D, 2D)
    pub shape: Shape,

    /// For bits type: starting bit index from INI `[start:end]`
    pub bit_position: Option<u8>,

    /// For bits type: bit count (`end - start + 1` from INI `[start:end]`)
    pub bit_size: Option<u8>,

    /// For bits type: display offset (e.g., +1 means raw 0 displays as 1)
    /// Used in notations like [4:7+1] where the +1 is added to displayed value
    pub display_offset: i8,

    /// Unit of measurement
    pub units: String,

    /// Scale factor (multiply raw by this)
    pub scale: f64,

    /// Translation offset (add this after scaling)
    pub translate: f64,

    /// Minimum allowed value (display units)
    pub min: f64,

    /// Maximum allowed value (display units)
    pub max: f64,

    /// Number of decimal digits for display
    pub digits: u8,

    /// Tooltip/help text
    pub help: Option<String>,

    /// Condition expression for visibility
    pub visibility_condition: Option<String>,

    /// For bits type: option labels (e.g., ["Off", "On"])
    pub bit_options: Vec<String>,

    /// Whether this is a PC variable (stored locally, not on ECU)
    pub is_pc_variable: bool,

    /// Present when the INI sizes this array with `{const}` refs (resizable tables).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dynamic_size: Option<DynamicSizeRefs>,

    /// Raw INI text of the scale field when it is an expression rather than a
    /// literal, e.g. Speeduino's `{fuelLoadRes}` (which resolves to 2.0 or 0.5
    /// depending on the `algorithm` constant). Such a field cannot be resolved
    /// at parse time because it depends on tune values, so the expression is
    /// kept here and applied by [`resolve_dynamic_scale`] once those are known.
    /// Without it the field silently fell back to 1.0 and every affected axis
    /// displayed raw storage units (a Speeduino load axis read 8-50 instead of
    /// 16-100 kPa).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_expr: Option<String>,

    /// Same as [`Constant::scale_expr`], for the translate field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub translate_expr: Option<String>,
    /// Same as [`Constant::scale_expr`], for the min field.
    pub min_expr: Option<String>,
    /// Same as [`Constant::scale_expr`], for the max field.
    pub max_expr: Option<String>,
    /// Are [`Constant::min`] and [`Constant::max`] the range the INI declares?
    ///
    /// False while a `{expression}` bound is unresolved, because the numeric
    /// fallback is then the raw-byte span rather than the real range.
    /// `advTable2` declares `{ ign2ValuesMin }` / `{ ign2ValuesMax }` and would
    /// otherwise fall back to 0..255 - which on a table with `translate = -40`
    /// refuses every retard value while still waving through an advance far
    /// past the real maximum. Not clamping is better than clamping to a lie.
    pub range_resolved: bool,
}

/// Extract a deferred expression from an INI numeric field.
///
/// Returns `Some(expr)` when the field is a `{...}` expression that cannot be
/// parsed as a literal, and `None` when it is a plain number (or empty).
pub fn deferred_expr(field: &str) -> Option<String> {
    let t = field.trim();
    if t.parse::<f64>().is_ok() {
        return None;
    }
    let inner = t.strip_prefix('{')?.strip_suffix('}')?.trim();
    (!inner.is_empty()).then(|| inner.to_string())
}

impl Constant {
    /// Create a new scalar constant with defaults
    pub fn new(name: impl Into<String>, page: u8, offset: u16, data_type: DataType) -> Self {
        Self {
            name: name.into(),
            label: None,
            page,
            offset,
            data_type,
            endianness_override: None,
            shape: Shape::Scalar,
            bit_position: None,
            bit_size: None,
            display_offset: 0,
            units: String::new(),
            scale: 1.0,
            translate: 0.0,
            min: 0.0,
            max: 255.0,
            digits: 0,
            help: None,
            visibility_condition: None,
            bit_options: Vec::new(),
            is_pc_variable: false,
            dynamic_size: None,
            scale_expr: None,
            translate_expr: None,
            min_expr: None,
            max_expr: None,
            range_resolved: true,
        }
    }

    /// Total size in bytes for this constant
    pub fn size_bytes(&self) -> usize {
        if self.data_type == DataType::Bits {
            // Bits don't take extra space, they're packed
            0
        } else if self.data_type == DataType::String {
            // Strings have their length stored in shape (1 byte per character)
            self.shape.element_count()
        } else {
            self.data_type.size_bytes() * self.shape.element_count()
        }
    }

    /// Convert a raw value to display value: `(raw + translate) * scale`.
    ///
    /// The translate is applied to the raw value, before scaling, as the INI
    /// format defines it. Speeduino's `idleAdvBins` (`scale 10, translate -50`)
    /// stores an RPM delta as `delta / 10 + 50` (`computeIdleAdvanceRpmDelta`
    /// in `corrections.cpp`), so raw 30 is -200 RPM, not 250. Its Fahrenheit
    /// temperatures (`scale 1.8, translate -22.23`, raw = degC + 40) only give
    /// degF this way. This is also the formula MLG logs use (see
    /// `datalog::mlg`). The two orders agree only when the scale is 1 or the
    /// translate is 0.
    pub fn raw_to_display(&self, raw: f64) -> f64 {
        (raw + self.translate) * self.scale
    }

    /// The exact inverse of [`raw_to_display`](Self::raw_to_display), with no
    /// range clamp: for callers that check or clamp the raw value themselves.
    pub fn display_to_raw_unclamped(&self, display: f64) -> f64 {
        display / self.scale - self.translate
    }

    /// Convert a display value to raw storage, clamped to the declared range.
    ///
    /// The clamp lives here because this is the one funnel every write path
    /// already passes through - tables, curves, scalars and bit fields alike.
    /// Without it `advTable1`, declared `min -40, max 70`, accepted 200 degrees
    /// of ignition advance: `(200 - -40) / 1.0` is 240, a perfectly legal U08,
    /// so nothing downstream had cause to object. Confirmed on a bench ECU -
    /// written and read back as 200 degrees. The only ceiling was the byte
    /// itself, at 215.
    ///
    /// Skipped when the range is not trustworthy; see
    /// [`Constant::range_resolved`].
    pub fn display_to_raw(&self, display: f64) -> f64 {
        let value = if self.range_resolved {
            // Ordered rather than trusted: f64::clamp panics when lo > hi and a
            // hand-edited INI can declare them either way round.
            let lo = self.min.min(self.max);
            let hi = self.min.max(self.max);
            display.clamp(lo, hi)
        } else {
            display
        };
        self.display_to_raw_unclamped(value)
    }

    /// The raw value a `bits` constant's MSQ text stands for.
    ///
    /// An MSQ stores a bits value as its option label, so the label is looked
    /// up first (exactly, then ignoring ASCII case). Where the slot has no
    /// usable label, registered TS writes the number itself instead: a pin
    /// list padded with `"INVALID"` saves raw 63 as `"63"`, and a bits field
    /// declared with no options saves raw 2 as `"2"`. So a number that is not
    /// a label is read as the raw value, if it fits the field.
    pub fn bit_value_for_label(&self, label: &str) -> Option<u32> {
        if let Some(i) = self.bit_options.iter().position(|o| o == label) {
            return u32::try_from(i).ok();
        }
        if let Some(i) = self
            .bit_options
            .iter()
            .position(|o| o.eq_ignore_ascii_case(label))
        {
            return u32::try_from(i).ok();
        }
        let value: u32 = label.trim().parse().ok()?;
        let fits = match self.bit_size {
            Some(bits) if bits < 32 => value < (1u32 << bits),
            _ => true,
        };
        fits.then_some(value)
    }

    /// The MSQ text for a raw `bits` value, as registered TS writes it: the
    /// option label, or the number itself where the slot is `"INVALID"` or
    /// past the end of the options, so that it reads back as the same value.
    /// (Writing `"INVALID"` would read back as the first INVALID slot.)
    pub fn bit_label_for_value(&self, value: u32) -> String {
        match self.bit_options.get(value as usize) {
            Some(label) if label != "INVALID" => label.clone(),
            _ => value.to_string(),
        }
    }

    /// Check if a display value is within allowed range
    pub fn is_in_range(&self, display_value: f64) -> bool {
        display_value >= self.min && display_value <= self.max
    }
}

impl Default for Constant {
    fn default() -> Self {
        Self {
            name: String::new(),
            label: None,
            page: 0,
            offset: 0,
            data_type: DataType::U08,
            endianness_override: None,
            shape: Shape::Scalar,
            bit_position: None,
            bit_size: None,
            display_offset: 0,
            units: String::new(),
            scale: 1.0,
            translate: 0.0,
            min: 0.0,
            max: 255.0,
            digits: 0,
            help: None,
            visibility_condition: None,
            bit_options: Vec::new(),
            is_pc_variable: false,
            dynamic_size: None,
            scale_expr: None,
            translate_expr: None,
            min_expr: None,
            max_expr: None,
            range_resolved: true,
        }
    }
}

/// Parse a constant definition line from INI
///
/// Format: name = class, type, offset, shape, units, scale, translate, min, max, digits
/// Note: Uses split_constant_fields to properly handle expressions with commas inside braces,
/// such as: { bitStringValue(algorithmUnits , algorithm) }
/// The last_offset parameter supports the "lastOffset" keyword which means "use running offset counter"
/// Supports per-field big-endian types (BU08, BS16, etc.) that override global endianness.
/// The help parameter is the extracted help text from the field name (if any).
#[cfg(test)]
pub fn parse_constant_line(
    name: &str,
    value: &str,
    page: u8,
    last_offset: u16,
    help: Option<String>,
) -> Option<Constant> {
    parse_constant_line_with_defines(name, value, page, last_offset, help, &HashMap::new())
}

/// [`parse_constant_line`], expanding `$name` option lists from the INI's
/// `#define`s before indexed options are placed.
pub fn parse_constant_line_with_defines(
    name: &str,
    value: &str,
    page: u8,
    last_offset: u16,
    help: Option<String>,
    defines: &HashMap<String, Vec<String>>,
) -> Option<Constant> {
    let parts_vec = split_constant_fields(value);
    let parts: Vec<&str> = parts_vec.iter().map(|s| s.as_str()).collect();

    if parts.len() < 3 {
        return None;
    }

    // parts[0] = class (scalar, array, bits)
    // parts[1] = type (U08, S16, BU16, etc. - B* types force big-endian)
    // parts[2] = offset (can be numeric or "lastOffset" keyword)

    let class = parts[0].to_lowercase();
    let (data_type, endianness_override) = DataType::from_ini_str_with_endianness(parts[1])?;

    // Handle "lastOffset" keyword - use the running offset counter
    let offset: u16 = if parts[2].trim().to_lowercase() == "lastoffset" {
        last_offset
    } else {
        parts[2].parse().ok()?
    };

    let mut constant = Constant::new(name, page, offset, data_type);
    constant.endianness_override = endianness_override;
    constant.help = help;

    // Parse shape based on class and remaining parts
    if class == "bits" {
        constant.data_type = DataType::Bits;
        // Format: bits, U08, offset, [start:end+display_offset], "Option1", ...
        // TunerStudio bit ranges are inclusive start:end (not position:size).
        // Examples: [6:6] → 1 bit at 6; [0:3] → 4 bits; [4:7+1] → 4 bits, display+1
        if parts.len() > 3 {
            if let Some((start, size, display_offset)) = parse_bit_range_spec(parts[3]) {
                constant.bit_position = Some(start);
                constant.bit_size = Some(size);
                constant.display_offset = display_offset;
            }
        }
        // Collect bit options (everything after the bit spec)
        // These are the labels for each possible value (e.g., "Off", "On")
        constant.bit_options =
            collect_bit_options(&parts[4.min(parts.len())..], constant.bit_size, defines);
        return Some(constant);
    } else if class == "array" && parts.len() > 3 {
        let (shape, dyn_refs) = Shape::parse_with_dynamic(parts[3]);
        constant.shape = shape;
        constant.dynamic_size = dyn_refs;
    } else if class == "string" && parts.len() > 3 {
        // String constants: name = string, ASCII, offset, length
        // The 4th field is the length in bytes
        if let Ok(length) = parts[3].trim().parse::<usize>() {
            constant.shape = Shape::Array1D(length);
        }
    }

    // Parse units (index 4 for bits/array, 3 for scalar)
    let units_idx = if class == "bits" || class == "array" {
        4
    } else {
        3
    };
    if parts.len() > units_idx {
        constant.units = parts[units_idx].trim_matches('"').to_string();
    }

    apply_scale_and_range(&mut constant, &parts, units_idx + 1);

    Some(constant)
}

/// Read the trailing `scale, translate, min, max, digits` columns into
/// `constant`, starting at `scale_idx`.
///
/// Any of scale/translate/min/max may be a `{expr}` reference to another
/// constant (Speeduino's `{fuelLoadRes}`); those are recorded for deferred
/// resolution instead of silently collapsing to the literal fallback, and a
/// deferred min/max clears `range_resolved` so `display_to_raw` does not clamp
/// against a range the INI never declared. Shared by `[Constants]` and
/// `[PcVariables]`, which used to disagree: the PcVariable path parsed the same
/// columns without any of the deferral, fabricating a 0..255 range.
fn apply_scale_and_range(constant: &mut Constant, parts: &[&str], scale_idx: usize) {
    if parts.len() > scale_idx {
        constant.scale_expr = deferred_expr(parts[scale_idx]);
        constant.scale = parts[scale_idx].parse().unwrap_or(1.0);
    }
    if parts.len() > scale_idx + 1 {
        constant.translate_expr = deferred_expr(parts[scale_idx + 1]);
        constant.translate = parts[scale_idx + 1].parse().unwrap_or(0.0);
    }
    if parts.len() > scale_idx + 2 {
        constant.min_expr = deferred_expr(parts[scale_idx + 2]);
        constant.min = parts[scale_idx + 2].parse().unwrap_or(0.0);
    }
    if parts.len() > scale_idx + 3 {
        constant.max_expr = deferred_expr(parts[scale_idx + 3]);
        constant.max = parts[scale_idx + 3].parse().unwrap_or(255.0);
    }
    constant.range_resolved = constant.min_expr.is_none() && constant.max_expr.is_none();
    if parts.len() > scale_idx + 4 {
        constant.digits = parts[scale_idx + 4].parse().unwrap_or(0);
    }
}

/// Parse a PcVariable constant line (no offset field)
/// Format: name = class, type, units, scale, translate, min, max, digits
/// or: name = bits, U08, [bit_spec], "Option1", "Option2", ...
/// PcVariables are stored locally (not on ECU), so they use page 255 and offset 0
/// The help parameter is the extracted help text from the field name (if any).
#[cfg(test)]
pub fn parse_pc_variable_line(name: &str, value: &str, help: Option<String>) -> Option<Constant> {
    parse_pc_variable_line_with_defines(name, value, help, &HashMap::new())
}

/// [`parse_pc_variable_line`], expanding `$name` option lists from the INI's
/// `#define`s before indexed options are placed.
pub fn parse_pc_variable_line_with_defines(
    name: &str,
    value: &str,
    help: Option<String>,
    defines: &HashMap<String, Vec<String>>,
) -> Option<Constant> {
    let parts_vec = split_constant_fields(value);
    let parts: Vec<&str> = parts_vec.iter().map(|s| s.as_str()).collect();

    if parts.len() < 2 {
        return None;
    }

    // parts[0] = class (scalar, array, bits)
    // parts[1] = type (U08, S16, etc)
    // NO offset for PcVariables

    let class = parts[0].to_lowercase();
    let data_type = DataType::from_ini_str(parts[1])?;

    // Use page 255 to indicate PC variable (not stored on ECU)
    let mut constant = Constant::new(name, 255, 0, data_type);
    constant.is_pc_variable = true;
    constant.help = help;

    // Parse based on class
    if class == "bits" {
        constant.data_type = DataType::Bits;
        // Format: bits, U08, [start:end+display_offset], "Option1", ...
        if parts.len() > 2 {
            if let Some((start, size, display_offset)) = parse_bit_range_spec(parts[2]) {
                constant.bit_position = Some(start);
                constant.bit_size = Some(size);
                constant.display_offset = display_offset;
            }
        }
        // Collect bit options
        constant.bit_options =
            collect_bit_options(&parts[3.min(parts.len())..], constant.bit_size, defines);
        return Some(constant);
    } else if class == "array" && parts.len() > 2 {
        // Format: array, type, [shape], units, scale, ...
        let (shape, dyn_refs) = Shape::parse_with_dynamic(parts[2]);
        constant.shape = shape;
        constant.dynamic_size = dyn_refs;
        // Parse units starting at index 3
        if parts.len() > 3 {
            constant.units = parts[3].trim_matches('"').to_string();
        }
        apply_scale_and_range(&mut constant, &parts, 4);
        return Some(constant);
    }

    // Scalar format: scalar, type, units, scale, translate, min, max, digits
    if parts.len() > 2 {
        constant.units = parts[2].trim_matches('"').to_string();
    }
    apply_scale_and_range(&mut constant, &parts, 3);

    Some(constant)
}

/// Hole marker for values a bit field does not name. Positional INIs already
/// spell their gaps this way, so every consumer treats it as "not selectable".
const INVALID_OPTION: &str = "INVALID";

/// Most entries an indexed option list may expand to when the field's width
/// is unknown. Real enums (rusEFI pins, `engineType`) stay well under this.
const MAX_INDEXED_OPTIONS: usize = 1 << 12;

/// Split an indexed option `79="C6 CAM 2"` into `(79, "C6 CAM 2")`.
///
/// Only a bare integer before the `=` counts, so positional labels that
/// merely contain `=` (`"== (equal)"`) are left alone.
fn parse_indexed_option(part: &str) -> Option<(usize, String)> {
    let (index, label) = part.trim().split_once('=')?;
    let index = index.trim();
    if index.is_empty() || !index.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let label = label.trim();
    if !label.starts_with('"') {
        return None;
    }
    Some((index.parse().ok()?, label.trim_matches('"').to_string()))
}

/// Turn the option fields of a `bits` line into labels indexed by raw value.
///
/// Most INIs list labels positionally (`"Off", "On"`), where list position *is*
/// the value. rusEFI and FOME also emit `value="label"` pairs, listed in any
/// order (`engineType`: `0="DEFAULT_FRANKENSO",22="BMW_M52",...`). Storing
/// those positionally put `22="BMW_M52` at index 1: the dropdown showed raw
/// text, picking an entry wrote its list position instead of its value, and
/// MSQ load/save could not match the firmware's labels. Indexed entries are
/// now placed at their value, with [`INVALID_OPTION`] filling the gaps.
///
/// `$name` references are expanded from `defines` first, because indexed
/// entries count from the expanded list: MS3's `boost_feats_tsw` is
/// `$PIN_DIGIN_OFF, 14="Blend Curve(6)", 15="Gear"`, where value 14 is a hole
/// in the 64-entry pin list. Expanding afterwards pushed it to index 77.
fn collect_bit_options(
    parts: &[&str],
    bit_size: Option<u8>,
    defines: &HashMap<String, Vec<String>>,
) -> Vec<String> {
    let mut expanded: Vec<String> = Vec::new();
    for part in parts.iter().map(|p| p.trim()) {
        if part.is_empty() || part.starts_with('{') {
            continue;
        }
        match part
            .trim_matches('"')
            .strip_prefix('$')
            .and_then(|name| defines.get(name.trim()))
        {
            Some(items) => expanded.extend(items.iter().map(|i| i.trim().to_string())),
            None => expanded.push(part.to_string()),
        }
    }
    let parts: Vec<&str> = expanded.iter().map(String::as_str).collect();

    // A quoted `""` is a label like any other: it holds its value's place, and
    // the INI may show it (Speeduino's `boostByGearLabels = …, "", "%",
    // "Limit", ""` feeds `bitStringValue` for units). Only an unquoted empty
    // field (a stray comma) was skipped above.
    if !parts.iter().any(|p| parse_indexed_option(p).is_some()) {
        return parts
            .iter()
            .map(|p| p.trim_matches('"').to_string())
            .collect();
    }

    let limit = bit_size
        .filter(|&b| b < 32)
        .map(|b| (1usize << b).min(MAX_INDEXED_OPTIONS))
        .unwrap_or(MAX_INDEXED_OPTIONS);
    let mut options: Vec<String> = Vec::new();
    let mut next = 0usize;
    for part in parts {
        // A positional entry mixed into an indexed list takes the next value.
        let (index, label) = parse_indexed_option(part)
            .unwrap_or_else(|| (next, part.trim_matches('"').to_string()));
        next = index.saturating_add(1);
        if index >= limit {
            tracing::warn!(
                "ini: bit option {}={:?} outside the field - dropped",
                index,
                label
            );
            continue;
        }
        if options.len() <= index {
            options.resize(index + 1, INVALID_OPTION.to_string());
        }
        options[index] = label;
    }
    options
}

/// Widest bit index a TunerStudio bit field may name: bit fields are backed by
/// at most a 32-bit storage type, so `[0:31]` is the largest legal range.
const MAX_BIT_INDEX: u8 = 32;

/// Parse TunerStudio bit range `[start:end]` or `[start:end+N]` / `[start:end-N]`.
/// Returns `(start_bit, bit_count, display_offset)` where `bit_count = end - start + 1`.
fn parse_bit_range_spec(spec: &str) -> Option<(u8, u8, i8)> {
    let bit_spec = spec.trim().trim_matches(|c| c == '[' || c == ']');
    let bit_parts: Vec<&str> = bit_spec.split(':').collect();
    if bit_parts.is_empty() {
        return None;
    }
    let start: u8 = bit_parts[0].parse().ok()?;
    if bit_parts.len() < 2 {
        return Some((start, 1, 0));
    }

    let end_part = bit_parts[1];
    let (end, display_offset) = if let Some(plus_pos) = end_part.find('+') {
        let end: u8 = end_part[..plus_pos].parse().ok()?;
        let offset = end_part[plus_pos + 1..].parse().unwrap_or(0);
        (end, offset)
    } else if let Some(minus_pos) = end_part.rfind('-') {
        // rfind avoids treating a leading '-' on a negative index as an offset
        if minus_pos > 0 {
            let end: u8 = end_part[..minus_pos].parse().ok()?;
            let offset = -(end_part[minus_pos + 1..].parse::<i8>().unwrap_or(0));
            (end, offset)
        } else {
            (end_part.parse().ok()?, 0)
        }
    } else {
        (end_part.parse().ok()?, 0)
    };

    // `end - start + 1` on `u8` overflows for a range like `[0:255]`: a panic
    // under the default debug `overflow-checks`, a silent `bit_size = 0` in
    // release. Both bounds also have to fit the widest storage type a bit
    // field may use, which is 32 bits.
    if start >= MAX_BIT_INDEX || end >= MAX_BIT_INDEX {
        return None;
    }
    let size = if end >= start {
        (end - start).checked_add(1)?
    } else {
        1
    };
    Some((start, size, display_offset))
}

/// A quoted `""` option is a label and keeps its value's place. Registered TS
/// saves such a value as `""` (Speeduino 202103 `blankfield`).
#[cfg(test)]
mod empty_label_tests {
    use crate::ini::EcuDefinition;

    fn options(ini_line: &str) -> Vec<String> {
        let def = EcuDefinition::from_str(&format!("[Constants]\npage = 1\n{ini_line}\n")).unwrap();
        def.constants.values().next().unwrap().bit_options.clone()
    }

    /// Speeduino `reference/speeduino.ini` ([PcVariables]); the units of
    /// `boostByGear1..` are `bitStringValue(boostByGearLabels, boostByGearEnabled)`,
    /// so with "%" selected (1) the units must be "%", not "Limit".
    #[test]
    fn an_empty_label_holds_its_place() {
        let def = EcuDefinition::from_str(concat!(
            "[PcVariables]\n",
            "    boostByGearLabels   = bits,    U08,   [0:1], \"\", \"%\", \"Limit\", \"\"\n",
        ))
        .unwrap();
        assert_eq!(
            def.constants["boostByGearLabels"].bit_options,
            ["", "%", "Limit", ""]
        );
    }

    /// Speeduino 202103 and many MegaSquirt INIs bundled with registered TS.
    #[test]
    fn a_field_of_empty_labels_keeps_them() {
        assert_eq!(
            options("      blankfield          = bits,   U08,   153, [4:4], \"\",\"\""),
            ["", ""]
        );
    }

    /// rusEFI generated INIs: debug mode 3 is "Idle: Controller Output".
    #[test]
    fn later_labels_keep_their_values() {
        let opts = options(
            "\tdebugFieldF1List = bits,\tU08,\t0, [0:7], \"Alt: Controller Output\",  \"From TPS\",\t\t\t\"\",\t\t\t\"Idle: Controller Output\"",
        );
        assert_eq!(opts[3], "Idle: Controller Output");
    }

    #[test]
    fn a_stray_comma_is_not_a_label() {
        assert_eq!(
            options("      flag = bits, U08, 0, [0:0], \"Off\", \"On\","),
            ["Off", "On"]
        );
    }
}

/// MSQ text for `bits` values, as registered TS reads and writes it. Lines
/// verbatim from Speeduino release 202103 `reference/speeduino.ini`.
#[cfg(test)]
mod bit_label_tests {
    use crate::ini::EcuDefinition;

    fn speeduino_202103() -> EcuDefinition {
        EcuDefinition::from_str(concat!(
            "[MegaTune]\n",
            "signature = \"speeduino 202103\"\n",
            "#define DIGITAL_PIN = \"1\", \"2\", \"3\", \"4\", \"5\", \"6\", \"7\", \"8\", \"9\", \"10\", \"11\", \"12\", \"13\", \"14\", \"15\", \"16\", \"17\", \"18\", \"19\", \"20\", \"21\", \"22\", \"23\", \"24\", \"25\", \"26\", \"27\", \"28\", \"29\", \"30\", \"31\", \"32\", \"33\", \"34\", \"35\", \"36\", \"37\", \"38\", \"39\", \"40\", \"41\", \"42\", \"43\", \"44\", \"45\", \"46\", \"47\", \"48\", \"49\", \"50\", \"51\", \"52\", \"53\", \"INVALID\", \"INVALID\", \"INVALID\", \"INVALID\", \"INVALID\", \"INVALID\", \"INVALID\", \"INVALID\", \"INVALID\", \"INVALID\", \"INVALID\"\n",
            "[Constants]\n",
            "page = 10\n",
            "      wmiEmptyPin      = bits,   U08,     157, [1:6], \"Board Default\", $DIGITAL_PIN\n",
            "      unused_fan_bits = bits,   U08,    70, [3:4]\n",
        ))
        .unwrap()
    }

    /// A TS-saved Speeduino 202103 tune holds `wmiEmptyPin = "63"`: raw 63 is
    /// an INVALID slot, so TS wrote the number.
    #[test]
    fn a_number_that_is_not_a_label_is_the_raw_value() {
        let def = speeduino_202103();
        let pin = &def.constants["wmiEmptyPin"];
        assert_eq!(pin.bit_value_for_label("63"), Some(63));
        assert_eq!(pin.bit_value_for_label("Board Default"), Some(0));
        assert_eq!(pin.bit_value_for_label("board default"), Some(0));
        assert_eq!(pin.bit_value_for_label("53"), Some(53), "a label wins");
        assert_eq!(pin.bit_value_for_label("64"), None, "does not fit 6 bits");
        assert_eq!(pin.bit_value_for_label("Nonsense"), None);

        // Declared with no options at all; the same tune holds "2".
        let fan = &def.constants["unused_fan_bits"];
        assert_eq!(fan.bit_value_for_label("2"), Some(2));
    }

    #[test]
    fn an_invalid_slot_is_written_as_its_number_and_reads_back() {
        let def = speeduino_202103();
        let pin = &def.constants["wmiEmptyPin"];
        assert_eq!(pin.bit_label_for_value(0), "Board Default");
        assert_eq!(pin.bit_label_for_value(63), "63", "not \"INVALID\"");
        for raw in 0..64 {
            let text = pin.bit_label_for_value(raw);
            assert_eq!(pin.bit_value_for_label(&text), Some(raw), "{text:?}");
        }
        let fan = &def.constants["unused_fan_bits"];
        assert_eq!(fan.bit_label_for_value(2), "2");
    }
}

/// Verbatim lines from Speeduino release 202103 `reference/speeduino.ini`
/// (also 202012), each missing a comma. Registered TS reads them field by
/// field: a TS-saved tune for this INI records `units="RPM"` for
/// `iacRPMlimitHysteresis`, `units="% / Steps"` for `idleUpAdder`,
/// `units="bits"` for `unused12_1` and a value for `outputPin0`.
#[cfg(test)]
mod missing_comma_tests {
    use super::*;

    fn constant(line: &str) -> Option<Constant> {
        let (name, value) = line.split_once('=').unwrap();
        parse_constant_line(name.trim(), value, 1, 0, None)
    }

    /// msns-extra.29y.ini (bundled with registered TS), line 308.
    #[test]
    fn an_offset_glued_to_the_bit_range_still_separates_them() {
        let c = constant(
            "      TwoLambda    = bits, U08,     188[0:0], \"None*^(DT)\", \"Fitted (DT only)\"",
        )
        .expect("was dropped");
        assert_eq!(c.offset, 188);
        assert_eq!((c.bit_position, c.bit_size), (Some(0), Some(1)));
        assert_eq!(c.bit_options, ["None*^(DT)", "Fitted (DT only)"]);

        // Line 334: a two-bit field.
        let c = constant(
            "      Trig_plus  = bits,   U08,    173[0:1], \"0\", \"+22.5\", \"INVALID\", \"+45\"",
        )
        .expect("was dropped");
        assert_eq!((c.offset, c.bit_size), (173, Some(2)));
        assert_eq!(c.bit_options[3], "+45");
    }

    #[test]
    fn whitespace_between_units_and_scale_still_separates_them() {
        let c = constant(
            "iacRPMlimitHysteresis     = scalar, U08,  122,        \"RPM\"  10,        0      10      2500,     0",
        )
        .unwrap();
        assert_eq!(c.units, "RPM");
        assert_eq!((c.scale, c.translate), (10.0, 0.0));
        assert_eq!((c.min, c.max), (10.0, 2500.0));
        assert_eq!(c.digits, 0);

        let c = constant(
            "idleUpAdder   = scalar, U08,      58,        \"% / Steps\"  1.0,       0.0,   0.0,     250.0,    0",
        )
        .unwrap();
        assert_eq!(c.units, "% / Steps", "spaces inside quotes are kept");
        assert_eq!((c.scale, c.min, c.max), (1.0, 0.0, 250.0));

        let c = constant(
            "injAngRPM     = array,  U08,      95, [4],   \"RPM\"        100,       0.0,   100,    10000,    0",
        )
        .unwrap();
        assert_eq!(c.units, "RPM");
        assert_eq!((c.scale, c.translate), (100.0, 0.0), "was scale 0");
        assert_eq!((c.min, c.max), (100.0, 10000.0));
    }

    #[test]
    fn whitespace_after_the_class_or_shape_still_separates_them() {
        let c = constant("outputPin0  = bits      U08,    2,  [0:7],  \"Disabled\", \"INVALID\"")
            .expect("was dropped");
        assert_eq!(c.data_type, DataType::Bits);
        assert_eq!(
            (c.offset, c.bit_position, c.bit_size),
            (2, Some(0), Some(8))
        );
        assert_eq!(c.bit_options[0], "Disabled");

        let c = constant("unused12_1      = scalar    U08,    1, \"bits\", 1.000, 0.000")
            .expect("was dropped");
        assert_eq!((c.data_type, c.offset), (DataType::U08, 1));
        assert_eq!(c.units, "bits");

        let c = constant(
            "unused13_35_49  = array,    U08,   34,  [ 16] \"%\",        1.0,       0.0,   0.0,     100.0,    0",
        )
        .unwrap();
        assert_eq!(c.shape.element_count(), 16, "was 1");
        assert_eq!(c.units, "%");
    }

    #[test]
    fn well_formed_fields_are_not_split() {
        assert_eq!(
            crate::ini::split_constant_fields(
                "scalar, U08, 3, { bitStringValue(a , b) }, \"deg C\", [ 16], [0:7]"
            ),
            [
                "scalar",
                "U08",
                "3",
                "{ bitStringValue(a , b) }",
                "\"deg C\"",
                "[ 16]",
                "[0:7]"
            ]
        );
        assert_eq!(
            crate::ini::split_constant_fields("a, , b, \"\""),
            ["a", "b", "\"\""],
            "empty fields are skipped, a quoted empty string is kept"
        );
    }

    /// MS3 (e.g. MS3Format0434.01P.ini, bundled with registered TS).
    #[test]
    fn a_trailing_slash_comment_is_not_options() {
        let c = constant(
            "feature4_0VEtblsize=bits,  U08,    246,      [2:2], \"16x16\",\"12x12\" // not used",
        )
        .unwrap();
        assert_eq!(c.bit_options, ["16x16", "12x12"]);
    }

    /// AMPDBW 1.0.1 (bundled with registered TS): an empty field after the
    /// units. Read as registered TS must, it is a 1..6 gear count; keeping the
    /// empty field shifted it to translate 1, range 0..1.
    #[test]
    fn an_empty_field_is_skipped() {
        let c = constant("numGears = scalar, U08, 3, \"\", , 1, 0, 1, 6, 0").unwrap();
        assert_eq!((c.scale, c.translate, c.min, c.max), (1.0, 0.0, 1.0, 6.0));

        // rusEFI generated INIs (e.g. rusefi_t-b-g.ini): empty field before the offset.
        let c = constant("i2c1_speed = bits, U08, , 3812, [0:2], \"100\", \"400\"")
            .expect("was dropped");
        assert_eq!((c.offset, c.bit_size), (3812, Some(3)));
    }
}

/// Verbatim Speeduino lines (speeduino/speeduino@af8563d `reference/speeduino.ini`)
/// with both a scale and a translate: the translate is applied before scaling.
#[cfg(test)]
mod translate_before_scale_tests {
    use super::*;

    fn constant(line: &str) -> Constant {
        let (name, value) = line.split_once('=').unwrap();
        parse_constant_line(name.trim(), value, 4, 0, None).unwrap()
    }

    /// Firmware: `idleRPMdelta = (target - rpm) / 10 + 50`, constrained to
    /// 0..100 (`computeIdleAdvanceRpmDelta`, `corrections.cpp`). Raw 0..100
    /// must span the INI's declared -500..500 RPM.
    #[test]
    fn idle_advance_bins_are_an_rpm_delta_centred_on_raw_50() {
        let c = constant(
            "idleAdvBins     = array,  U08,      108, [6],    \"RPM\",    10.0,      -50,       -500,     500,         0",
        );
        assert_eq!(c.raw_to_display(0.0), -500.0);
        assert_eq!(c.raw_to_display(50.0), 0.0);
        assert_eq!(c.raw_to_display(100.0), 500.0);
        // The firmware's own default bin (updates.cpp: idleAdvBins[0] = 30).
        assert_eq!(c.raw_to_display(30.0), -200.0);
        // A tune value saved by registered TS (MX5 project): -300 RPM is raw 20.
        assert_eq!(c.display_to_raw(-300.0), 20.0);
    }

    /// Fahrenheit arm of a temperature setting. Raw is degC + 40 (the Celsius
    /// arm is `"C", 1.0, -40`), so degF = (raw - 22.23) * 1.8, and the INI's
    /// declared range -40..419 is exactly raw 0..255.
    #[test]
    fn fahrenheit_temperatures_convert_from_the_celsius_offset_raw() {
        let f = constant(
            "aeColdTaperMax = scalar, U08,       39,       \"F\", 1.8,    -22.23,    -40,    419,      0",
        );
        let c = constant(
            "aeColdTaperMax = scalar, U08,       39,       \"C\", 1.0,       -40,    -40,    215,      0",
        );
        for raw in [0.0, 40.0, 140.0, 255.0] {
            let celsius = c.raw_to_display(raw);
            let fahrenheit = f.raw_to_display(raw);
            // The INI rounds the exact -22.222 translate to -22.23.
            assert!(
                (fahrenheit - (celsius * 1.8 + 32.0)).abs() < 0.05,
                "raw {raw}: {celsius} degC should be {} degF, got {fahrenheit}",
                celsius * 1.8 + 32.0
            );
        }
        assert!((f.raw_to_display(0.0) - -40.0).abs() < 0.05, "declared min");
        assert!(
            (f.raw_to_display(255.0) - 419.0).abs() < 0.05,
            "declared max"
        );
        assert!(
            (f.display_to_raw(212.0) - 140.0).abs() < 0.05,
            "boiling is raw 140"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_constant_new() {
        let c = Constant::new("test", 0, 100, DataType::U16);
        assert_eq!(c.name, "test");
        assert_eq!(c.offset, 100);
        assert_eq!(c.data_type, DataType::U16);
    }

    #[test]
    fn test_raw_display_conversion() {
        let mut c = Constant::new("afr", 0, 0, DataType::U08);
        c.scale = 0.1;
        c.translate = 0.0;

        assert!((c.raw_to_display(147.0) - 14.7).abs() < 0.01);
        assert!((c.display_to_raw(14.7) - 147.0).abs() < 0.01);
    }

    #[test]
    fn test_parse_constant_line_scalar() {
        let c = parse_constant_line(
            "reqFuel",
            "scalar, U16, 0, \"ms\", 0.1, 0.0, 0, 25.5, 1",
            0,
            0,
            None,
        );
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.name, "reqFuel");
        assert_eq!(c.data_type, DataType::U16);
        assert_eq!(c.offset, 0);
        assert!((c.scale - 0.1).abs() < 0.001);
    }

    #[test]
    fn test_parse_array_constant_preserves_digits() {
        // Issue #331 reproducer: IAT volts need 0.001 resolution, digits = 3.
        let c = parse_constant_line(
            "IAT_X_Voltage",
            "array, U16, 19, [16], \"V\", 0.001, 0, 0, 5.000, 3",
            2,
            0,
            None,
        );
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.digits, 3);
        assert!((c.scale - 0.001).abs() < 1e-9);
    }

    #[test]
    fn test_parse_constant_line_lastoffset() {
        // Test the lastOffset keyword - should use the provided last_offset value
        let c = parse_constant_line(
            "afrTable",
            "array, U08, lastOffset, [16x16], \"AFR\", 0.1, 0.0, 7, 25.5, 1",
            0,
            1234,
            None,
        );
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.name, "afrTable");
        assert_eq!(c.data_type, DataType::U08);
        assert_eq!(c.offset, 1234); // Should use the last_offset value
        assert_eq!(c.shape, Shape::Array2D { rows: 16, cols: 16 });
    }

    #[test]
    fn test_parse_pc_variable_line_scalar() {
        // Test PC variable scalar parsing (no offset)
        let c = parse_pc_variable_line("rpmwarn", "scalar, U16, \"rpm\", 1, 0, 0, 30000, 0", None);
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.name, "rpmwarn");
        assert_eq!(c.data_type, DataType::U16);
        assert_eq!(c.page, 255); // PC variable marker
        assert_eq!(c.offset, 0);
        assert!(c.is_pc_variable);
        assert_eq!(c.units, "rpm");
        assert!((c.max - 30000.0).abs() < 0.01);
    }

    #[test]
    fn test_parse_pc_variable_line_bits() {
        // Test PC variable bits parsing
        let c = parse_pc_variable_line(
            "tsCanId",
            "bits, U08, [0:3], \"CAN ID 0\", \"CAN ID 1\", \"CAN ID 2\"",
            None,
        );
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.name, "tsCanId");
        assert_eq!(c.data_type, DataType::Bits);
        assert!(c.is_pc_variable);
        assert_eq!(c.bit_position, Some(0));
        assert_eq!(c.bit_size, Some(4)); // [0:3] inclusive → 4 bits
        assert_eq!(c.bit_options.len(), 3);
        assert_eq!(c.bit_options[0], "CAN ID 0");
        assert_eq!(c.display_offset, 0); // No offset
    }

    #[test]
    fn test_parse_bits_single_bit() {
        // consumeObdSensors-style flag: [6:6] is one bit at position 6
        let c = parse_constant_line(
            "consumeObdSensors",
            "bits, U08, 10, [6:6], \"false\", \"true\"",
            0,
            0,
            None,
        );
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.bit_position, Some(6));
        assert_eq!(c.bit_size, Some(1));
    }

    #[test]
    fn test_parse_bits_with_display_offset_positive() {
        // Test [4:7+1] notation - bits 4..=7 with display offset of +1
        let c = parse_constant_line("nCylinders", "bits, U08, 182, [4:7+1]", 0, 0, None);
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.name, "nCylinders");
        assert_eq!(c.data_type, DataType::Bits);
        assert_eq!(c.bit_position, Some(4));
        assert_eq!(c.bit_size, Some(4)); // [4:7] inclusive → 4 bits
        assert_eq!(c.display_offset, 1); // +1 display offset
    }

    #[test]
    fn test_parse_bits_with_display_offset_negative() {
        // Test [0:3-1] notation - bits 0..=3 with display offset of -1
        let c = parse_constant_line(
            "someField",
            "bits, U08, 100, [0:3-1], \"Val 0\", \"Val 1\"",
            0,
            0,
            None,
        );
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.name, "someField");
        assert_eq!(c.bit_position, Some(0));
        assert_eq!(c.bit_size, Some(4)); // [0:3] inclusive → 4 bits
        assert_eq!(c.display_offset, -1); // -1 display offset
        assert_eq!(c.bit_options.len(), 2);
    }

    #[test]
    fn test_parse_bits_without_display_offset() {
        // Test [0:7] notation - full byte, no display offset
        let c = parse_constant_line(
            "normalBits",
            "bits, U08, 50, [0:7], \"Off\", \"On\"",
            0,
            0,
            None,
        );
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.bit_position, Some(0));
        assert_eq!(c.bit_size, Some(8)); // [0:7] inclusive → 8 bits
        assert_eq!(c.display_offset, 0); // No offset
    }

    #[test]
    fn test_parse_bits_with_invalid_options() {
        // Test that INVALID options are still collected (filtering happens in frontend)
        let c = parse_constant_line(
            "strategy",
            "bits, U08, 10, [2:3], \"Basic\", \"INVALID\", \"INVALID\", \"Advanced\"",
            0,
            0,
            None,
        );
        assert!(c.is_some());
        let c = c.unwrap();
        assert_eq!(c.bit_options.len(), 4);
        assert_eq!(c.bit_options[0], "Basic");
        assert_eq!(c.bit_options[1], "INVALID");
        assert_eq!(c.bit_options[2], "INVALID");
        assert_eq!(c.bit_options[3], "Advanced");
    }
}

#[cfg(test)]
mod declared_range_tests {
    use super::*;

    fn spark_table() -> Constant {
        // advTable1 = array, U08, 0,[16x16], "deg", 1.0, -40, -40, 70.0, 0
        let mut c = Constant::new("advTable1", 2, 0, DataType::U08);
        c.scale = 1.0;
        c.translate = -40.0;
        c.min = -40.0;
        c.max = 70.0;
        c.range_resolved = true;
        c
    }

    /// Confirmed on a bench Speeduino before this clamp existed: 90 and 200
    /// degrees of advance were both written and read back intact, because
    /// (200 - -40) / 1.0 is 240 and a U08 holds that happily.
    #[test]
    fn an_out_of_range_value_cannot_reach_the_ecu() {
        let c = spark_table();
        assert_eq!(c.display_to_raw(200.0), c.display_to_raw(70.0));
        assert_eq!(c.display_to_raw(90.0), c.display_to_raw(70.0));
        assert_eq!(c.display_to_raw(-500.0), c.display_to_raw(-40.0));
        // The declared edges themselves must still pass through untouched.
        assert_eq!(c.display_to_raw(70.0), 110.0);
        assert_eq!(c.display_to_raw(-40.0), 0.0);
        assert_eq!(c.display_to_raw(20.0), 60.0);
    }

    /// `advTable2` declares `{ ign2ValuesMin }` / `{ ign2ValuesMax }`. Until
    /// those resolve, min/max hold the raw-byte fallback of 0..255 - clamping
    /// to that would refuse every retard value on a table whose real minimum is
    /// -40, while still allowing an advance well past the real maximum.
    #[test]
    fn an_unresolved_expression_range_does_not_clamp() {
        let mut c = spark_table();
        c.min_expr = Some("ign2ValuesMin".into());
        c.max_expr = Some("ign2ValuesMax".into());
        c.min = 0.0;
        c.max = 255.0;
        c.range_resolved = false;

        // -20 degrees of retard survives rather than being clamped up to 0.
        assert_eq!(c.display_to_raw(-20.0), 20.0);
    }

    /// A hand-edited INI can declare the bounds either way round, and
    /// f64::clamp panics when lo > hi.
    #[test]
    fn a_reversed_range_is_ordered_not_trusted() {
        let mut c = spark_table();
        c.min = 70.0;
        c.max = -40.0;
        assert_eq!(c.display_to_raw(200.0), c.display_to_raw(70.0));
        assert_eq!(c.display_to_raw(-500.0), c.display_to_raw(-40.0));
    }

    /// `[PcVariables]` scalars go through the same `{expr}` deferral as
    /// `[Constants]` ones. Without it a `{maxRpm}` min/max collapsed to the
    /// literal 0.0/255.0 fallback and `display_to_raw` clamped against a range
    /// the INI never declared.
    #[test]
    fn pc_variable_scalars_defer_brace_expressions_like_constants_do() {
        let c = parse_pc_variable_line(
            "rpmwarn",
            "scalar, U16, \"RPM\", {rpmScale}, {rpmOffset}, {rpmMin}, {rpmMax}, 0",
            None,
        )
        .expect("parses");

        assert_eq!(c.scale_expr.as_deref(), Some("rpmScale"));
        assert_eq!(c.translate_expr.as_deref(), Some("rpmOffset"));
        assert_eq!(c.min_expr.as_deref(), Some("rpmMin"));
        assert_eq!(c.max_expr.as_deref(), Some("rpmMax"));
        assert!(
            !c.range_resolved,
            "a deferred min/max must not be treated as resolved"
        );
    }

    /// Literal min/max still resolve immediately.
    #[test]
    fn pc_variable_scalars_with_literal_ranges_stay_resolved() {
        let c = parse_pc_variable_line("rpmwarn", "scalar, U16, \"RPM\", 1, 0, 100, 9000, 0", None)
            .expect("parses");

        assert!(c.range_resolved);
        assert!((c.min - 100.0).abs() < f64::EPSILON);
        assert!((c.max - 9000.0).abs() < f64::EPSILON);
    }

    /// `end - start + 1` on `u8` overflows for `[0:255]`: a panic under the
    /// default debug `overflow-checks`, a silent `bit_size = 0` in release.
    /// The spec caps a bit field at the 32 bits of its storage type.
    #[test]
    fn wide_bit_ranges_are_rejected_instead_of_overflowing() {
        let c = parse_constant_line("wide", "bits, U08, 0, [0:255], \"a\", \"b\"", 0, 0, None)
            .expect("parses");
        assert_eq!(c.bit_size, None, "an impossible bit range must be rejected");
        assert_eq!(c.bit_position, None);

        let pc =
            parse_pc_variable_line("widePc", "bits, U08, [0:255], \"a\"", None).expect("parses");
        assert_eq!(pc.bit_size, None);

        // A legal range is unaffected.
        let ok = parse_constant_line("narrow", "bits, U08, 0, [4:7], \"a\"", 0, 0, None)
            .expect("parses");
        assert_eq!(ok.bit_position, Some(4));
        assert_eq!(ok.bit_size, Some(4));
    }
}

#[cfg(test)]
mod indexed_bit_option_tests {
    use super::*;

    /// Verbatim from rusEFI `rusefi_uaefi.ini` (rusefi/rusefi@3613934): the
    /// options are `value="label"` pairs, not a positional list.
    const SENT_INPUT_PINS: &str =
        "bits, U16, 2048, [0:8], 0=\"NONE\",79=\"C6 CAM 2 / HALL2\",80=\"C7 HALL3\"";

    /// Head of rusEFI `rusefi_proteus_f4.ini` `engineType`: listed
    /// alphabetically, numbered by `engine_type_e` (`BMW_M52 = 22`,
    /// `DODGE_NEON_1995 = 2` in firmware/controllers/algo/engine_type_e.h).
    const ENGINE_TYPE: &str = "bits, U16, 0, [0:6], 0=\"DEFAULT_FRANKENSO\",22=\"BMW_M52\",\
                               50=\"BMW_M73_MRE\",2=\"DODGE_NEON_1995\"";

    #[test]
    fn indexed_options_land_at_their_declared_value() {
        let c = parse_constant_line("sentInputPins1", SENT_INPUT_PINS, 0, 0, None).unwrap();
        // Value 79 must read back as its own label, and the label must be clean.
        assert_eq!(c.bit_options.first().map(String::as_str), Some("NONE"));
        assert_eq!(
            c.bit_options.get(79).map(String::as_str),
            Some("C6 CAM 2 / HALL2")
        );
        assert_eq!(c.bit_options.get(80).map(String::as_str), Some("C7 HALL3"));
        // Undeclared values are holes, marked the way positional INIs already do.
        assert_eq!(c.bit_options.get(1).map(String::as_str), Some("INVALID"));
        assert_eq!(c.bit_options.len(), 81);
    }

    #[test]
    fn label_lookup_returns_the_firmware_enum_value() {
        // What load_tune does with an MSQ value such as "BMW_M52".
        let c = parse_constant_line("engineType", ENGINE_TYPE, 0, 0, None).unwrap();
        let pos = |label: &str| c.bit_options.iter().position(|o| o == label);
        assert_eq!(pos("BMW_M52"), Some(22));
        assert_eq!(pos("DODGE_NEON_1995"), Some(2));
        assert_eq!(pos("DEFAULT_FRANKENSO"), Some(0));
    }

    #[test]
    fn pc_variables_accept_the_indexed_form_too() {
        let c = parse_pc_variable_line("p", "bits, U08, [0:7], 0=\"Off\",5=\"On\"", None).unwrap();
        assert_eq!(c.bit_options.get(5).map(String::as_str), Some("On"));
        assert_eq!(c.bit_options.get(1).map(String::as_str), Some("INVALID"));
    }

    #[test]
    fn values_outside_the_bit_field_are_dropped_not_allocated() {
        // [0:1] holds 0..=3; a stray 4000000000 must not size the vector.
        let c = parse_constant_line(
            "x",
            "bits, U08, 0, [0:1], 0=\"A\",3=\"D\",4000000000=\"junk\"",
            0,
            0,
            None,
        )
        .unwrap();
        assert_eq!(c.bit_options, vec!["A", "INVALID", "INVALID", "D"]);
    }

    /// MS3 (MS3Format0600.12U.ini) appends indexed entries to a `$define`
    /// list. Value 14 is a hole in the expanded pin list, so the define must
    /// be expanded before the indexed entries are placed.
    #[test]
    fn indexed_options_after_a_define_count_from_the_expanded_list() {
        let ini = concat!(
            "[MegaTune]\n",
            "signature = \"MS3 Format 0600.12U\"\n",
            "#define PIN_DIGIN1 = \"Digital Switched In 3\", \"Digital Input 4\", \"Digital Input 5\", \"Digital Frequency In 2\", \"INVALID\", \"INVALID\", \"INVALID\", \"Digital Switched 12V In\", \"Digital Switched In 2\", \"Digital Frequency In 3\", \"Digital Frequency In 1\", \"CMP\", \"Digital Switched In 1\", \"INVALID\", \"INVALID\", \"CANIN1\"\n",
            "#define PIN_DIGIN_OFF = \"Off\", $PIN_DIGIN1\n",
            "[Constants]\n",
            "page = 1\n",
            "      boost_feats_tsw     = bits,    U08,    704,      [0:5], $PIN_DIGIN_OFF, 14=\"Blend Curve(6)\", 15=\"Gear\"\n",
        );
        let def = crate::ini::EcuDefinition::from_str(ini).expect("parses");
        let opts = &def.constants["boost_feats_tsw"].bit_options;
        assert_eq!(opts[0], "Off");
        assert_eq!(opts[13], "Digital Switched In 1");
        assert_eq!(opts[14], "Blend Curve(6)");
        assert_eq!(opts[15], "Gear");
        assert_eq!(opts.len(), 17, "{opts:?}");
    }

    #[test]
    fn positional_options_are_unchanged() {
        // Labels that merely contain '=' are not the indexed form.
        let c = parse_constant_line(
            "cmp",
            "bits, U08, 0, [0:1], \"== (equal)\", \"!= (different)\"",
            0,
            0,
            None,
        )
        .unwrap();
        assert_eq!(c.bit_options, vec!["== (equal)", "!= (different)"]);
    }
}
