//! INI Definition File Parser
//!
//! Parses standard ECU INI definition files that define ECU configurations.
//! These files describe:
//! - ECU signature and version info
//! - Constants (editable parameters)
//! - Output channels (real-time data)
//! - Table editor definitions
//! - Gauge configurations
//! - Menu structure

mod constants;
pub mod diagnostic_logger;
pub mod encoding;
mod error;
pub mod expression;
mod gauges;
pub mod inc_tables;
pub mod include_dirs;
mod output_channels;
mod parser;
pub mod signature;
mod tables;
mod types;

pub use constants::Constant;
pub use error::IniError;
pub use gauges::{parse_gauge_line, GaugeConfig};
pub use inc_tables::{IncTable, IncTableCache};
pub use include_dirs::{detect_ts_include_dirs, include_dirs, set_include_dirs};
pub use output_channels::OutputChannel;
/// Seed preprocessor symbols (e.g. `CELSIUS`) applied to every parse — see
/// [`parser::set_default_symbols`].
pub use parser::set_default_symbols;
pub use tables::{CurveDefinition, TableDefinition, TableRole, TableType};
pub use types::*;

use std::collections::HashMap;
use std::path::Path;

/// Split an INI line value by commas, respecting quotes and braces.
/// Handles expressions like `{ bitStringValue(algorithmUnits , algorithm) }`.
pub fn split_ini_line(value: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    let mut in_braces = 0;

    for ch in value.chars() {
        match ch {
            '"' => {
                in_quotes = !in_quotes;
                current.push(ch);
            }
            '{' if !in_quotes => {
                in_braces += 1;
                current.push(ch);
            }
            '}' if !in_quotes => {
                in_braces -= 1;
                current.push(ch);
            }
            ',' if !in_quotes && in_braces == 0 => {
                parts.push(current.trim().to_string());
                current = String::new();
            }
            _ => {
                current.push(ch);
            }
        }
    }
    parts.push(current.trim().to_string());
    parts
}

/// Split a `[Constants]` / `[PcVariables]` line into fields, accepting
/// whitespace where a comma is missing.
///
/// Real INIs ship such lines, and registered TS reads them field by field.
/// Speeduino 202103 has `iacRPMlimitHysteresis = scalar, U08, 122, "RPM"  10,
/// 0  10  2500, 0` and `outputPin0 = bits      U08, 2, [0:7], $comp_IO_Pins`;
/// a TS-saved tune records `units="RPM"` for the first and a value for the
/// second. Comma-only splitting made `"RPM"  10` one units string (scale lost)
/// and dropped `outputPin0` entirely.
///
/// A well-formed field never has bare whitespace outside quotes, braces or
/// brackets (`"% / Steps"`, `{ a + b }`, `[ 16]` stay whole), so only fields
/// that are malformed today are split further.
///
/// Empty fields are skipped, as registered TS does; a quoted `""` is still a
/// field. AMPDBW (bundled with registered TS) declares `numGears = scalar,
/// U08, 3, "", , 1, 0, 1, 6, 0`, which only reads as units "", scale 1,
/// translate 0, range 1..6 with the empty field skipped; rusEFI emits
/// `i2c1_speed = bits, U08, , 3864, [0:2], ...`.
pub fn split_constant_fields(value: &str) -> Vec<String> {
    split_ini_line(strip_slash_comment(value))
        .into_iter()
        .flat_map(|field| split_on_bare_whitespace(&field))
        .flat_map(split_glued_offset)
        .filter(|field| !field.is_empty())
        .collect()
}

/// Split an offset glued to the bit range that follows it: four MSExtra INIs
/// bundled with registered TS write 154 `bits` lines as
/// `TwoLambda = bits, U08, 188[0:0], "None*^(DT)", "Fitted (DT only)"`.
fn split_glued_offset(field: String) -> Vec<String> {
    let digits = field.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 && field[digits..].starts_with('[') {
        vec![field[..digits].to_string(), field[digits..].to_string()]
    } else {
        vec![field]
    }
}

/// Cut a trailing `// comment` (outside quotes and braces). Eleven MS3 INIs
/// end `feature4_0VEtblsize` with `"16x16","12x12" // not used`; once
/// whitespace separates fields, the comment would become three more options.
fn strip_slash_comment(value: &str) -> &str {
    let (mut in_quotes, mut braces) = (false, 0i32);
    let bytes = value.as_bytes();
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'"' => in_quotes = !in_quotes,
            b'{' if !in_quotes => braces += 1,
            b'}' if !in_quotes => braces -= 1,
            b'/' if !in_quotes && braces <= 0 && bytes.get(i + 1) == Some(&b'/') => {
                return &value[..i];
            }
            _ => {}
        }
    }
    value
}

/// Split `field` on whitespace outside quotes, braces and brackets. A field
/// without such whitespace comes back unchanged.
fn split_on_bare_whitespace(field: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let (mut in_quotes, mut braces, mut brackets) = (false, 0i32, 0i32);
    for ch in field.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            '{' if !in_quotes => braces += 1,
            '}' if !in_quotes => braces -= 1,
            '[' if !in_quotes => brackets += 1,
            ']' if !in_quotes => brackets -= 1,
            c if c.is_whitespace() && !in_quotes && braces <= 0 && brackets <= 0 => {
                if !current.is_empty() {
                    parts.push(std::mem::take(&mut current));
                }
                continue;
            }
            _ => {}
        }
        current.push(ch);
    }
    if !current.is_empty() || parts.is_empty() {
        parts.push(current);
    }
    parts
}

/// Complete ECU definition parsed from an INI file
#[derive(Debug, Clone)]
pub struct EcuDefinition {
    /// ECU type detected from signature
    pub ecu_type: EcuType,

    /// ECU signature string (e.g., "speeduino 202310")
    pub signature: String,

    /// Optional `signaturePrefix` declared by the INI (msEnvelope_1.0 spec §3.4).
    /// If present, an ECU signature whose leading bytes match this prefix is
    /// considered compatible even when the trailing build/version differs.
    pub signature_prefix: Option<String>,

    /// Query command to retrieve signature
    pub query_command: String,

    /// Display version info
    pub version_info: String,

    /// INI spec version
    pub ini_spec_version: String,

    /// #define macros (name -> list of values)
    /// Used to expand $references in bits field options
    pub defines: HashMap<String, Vec<String>>,

    /// Preprocessor symbols that were active when THIS definition was parsed.
    ///
    /// `#if CELSIUS` picks whole channel definitions - Speeduino's coolant is
    /// `coolantRaw - 40` in one arm and `(coolantRaw - 40) * 1.8 + 32` in the
    /// other - and the choice is baked in here at parse time. Anything that
    /// renders or compares a temperature has to ask which arm this definition
    /// took, and the honest answer travels with the definition rather than
    /// living in a global that a later settings change can move underneath it.
    /// Reading such a global is what let a units change relabel every gauge to
    /// degC while the arithmetic stayed Fahrenheit.
    pub active_symbols: std::collections::HashSet<String>,
    /// Every symbol the INI tests in an `#if`, regardless of the arm taken.
    ///
    /// `active_symbols` says which way a conditional went; this says whether
    /// the question was ever asked. An INI with no `#if CELSIUS` anywhere has
    /// no temperature-unit choice to make, and prompting for one would be noise.
    pub tested_symbols: std::collections::HashSet<String>,

    /// What the parser could not read, or read in a way worth reviewing, with
    /// the line it came from. Shown to the user after a project load.
    pub load_issues: Vec<crate::load_audit::LoadIssue>,

    /// Endianness of ECU data
    pub endianness: Endianness,

    /// Page sizes for ECU memory
    pub page_sizes: Vec<u16>,

    /// Total number of pages
    pub n_pages: u8,

    /// Protocol settings for ECU communication
    pub protocol: ProtocolSettings,

    /// Editable constants/parameters
    pub constants: HashMap<String, Constant>,

    /// Real-time output channels
    pub output_channels: HashMap<String, OutputChannel>,

    /// Table editor definitions
    pub tables: HashMap<String, TableDefinition>,

    /// Lookup map from table map_name to table name
    /// This allows finding tables by either their name or map_name
    pub table_map_to_name: HashMap<String, String>,

    /// Curve editor definitions (2D curves)
    pub curves: HashMap<String, CurveDefinition>,

    /// Lookup map from curve map_name to curve name (if curves have map names)
    /// Similar to table_map_to_name for consistent lookup patterns
    pub curve_map_to_name: HashMap<String, String>,

    /// Gauge configurations
    pub gauges: HashMap<String, GaugeConfig>,

    /// Setting groups for UI organization
    pub setting_groups: HashMap<String, SettingGroup>,

    /// Menu definitions
    pub menus: Vec<Menu>,

    /// Dialog/layout definitions
    pub dialogs: HashMap<String, DialogDefinition>,

    /// Help topic definitions
    pub help_topics: HashMap<String, HelpTopic>,

    /// Datalog output channel selections
    pub datalog_entries: Vec<DatalogEntry>,

    /// PC Variables (like tsCanId) used for variable substitution in commands
    /// Maps variable name -> byte value (e.g., "tsCanId" -> 0x00 for CAN ID 0)
    pub pc_variables: HashMap<String, u8>,

    /// Default values for constants (from [Defaults] / [ConstantsExtensions])
    /// Maps constant name -> default value
    pub default_values: HashMap<String, f64>,

    /// Cell budget for dynamically sized 2D arrays (`maximumElements` in ConstantsExtensions).
    pub maximum_elements: HashMap<String, usize>,

    /// FrontPage configuration for default dashboard layout
    pub frontpage: Option<FrontPageConfig>,

    /// Indicator panels (groups of boolean indicators)
    pub indicator_panels: HashMap<String, IndicatorPanel>,

    /// Live numeric readout panels (TunerStudio readoutPanel)
    pub readout_panels: HashMap<String, ReadoutPanel>,

    /// Controller commands
    pub controller_commands: HashMap<String, ControllerCommand>,

    /// Logger definitions
    pub logger_definitions: HashMap<String, LoggerDefinition>,
    /// Diagnostic loggers (tooth, composite) with the commands to drive them.
    ///
    /// Separate from `logger_definitions`, which describes `[Datalog]`-style
    /// channel logging. These are blocks with their own start/stop/read
    /// commands and record layout, and were not parsed at all - the app sent
    /// invented command bytes instead.
    pub diagnostic_loggers: Vec<crate::ini::diagnostic_logger::DiagnosticLogger>,

    /// Port editor configurations
    pub port_editors: HashMap<String, PortEditorConfig>,

    /// Reference tables (sensor calibration spaces), keyed by block name.
    pub reference_tables: HashMap<String, ReferenceTable>,

    /// `[ReferenceTables] tableWriteCommand` — the command template for a
    /// calibration write, e.g. Speeduino's `"t\$tsCanId%2i%2o%2c%v"`.
    ///
    /// Worth keeping verbatim because it is the INI's own statement of the
    /// wire layout, and it is where the `t` command's surprising byte order
    /// comes from: `%2i`/`%2o`/`%2c` are TunerStudio's *big-endian* two-byte
    /// fields, whereas the page commands (`M`, `p`) use little-endian ones.
    pub table_write_command: Option<String>,

    /// `[ReferenceTables] tableBlockingFactor` — the maximum calibration
    /// chunk size in bytes (256 on a stock Speeduino, 64 on STM32 or in
    /// COMMS_COMPAT builds). The INI declares this so clients need not
    /// hardcode the chunking.
    pub table_blocking_factor: Option<usize>,

    /// FTP browser configurations
    pub ftp_browsers: HashMap<String, FTPBrowserConfig>,

    /// Datalog views
    pub datalog_views: HashMap<String, DatalogView>,

    /// Key actions (keyboard shortcuts)
    pub key_actions: Vec<KeyAction>,

    /// VE Analysis configuration (from [VeAnalyze] section)
    pub ve_analyze: Option<VeAnalyzeConfig>,

    /// WUE Analysis configuration (from [WueAnalyze] section)
    pub wue_analyze: Option<WueAnalyzeConfig>,

    /// Gamma Enrichment configuration (from [GammaE] section)
    pub gamma_e: Option<GammaEConfig>,

    /// maintainConstantValue entries (from [ConstantsExtensions] section)
    /// These define expressions that auto-update constants
    pub maintain_constant_values: Vec<MaintainConstantValue>,

    /// Constants that require ECU power cycle after change
    pub requires_power_cycle: Vec<String>,
}

impl EcuDefinition {
    /// Whether a preprocessor symbol was active when this definition was
    /// parsed, e.g. `CELSIUS`. See [`EcuDefinition::active_symbols`].
    pub fn symbol_is_active(&self, symbol: &str) -> bool {
        self.active_symbols.contains(symbol)
    }

    /// Whether the INI tests `symbol` in an `#if` at all.
    pub fn tests_symbol(&self, symbol: &str) -> bool {
        self.tested_symbols.contains(symbol)
    }

    /// Parse an ECU definition from an INI file
    ///
    /// Handles various encodings (UTF-8, Windows-1252, Latin-1) by using
    /// lossy conversion for non-UTF-8 files.
    ///
    /// This method supports the `#include` directive, allowing INI files
    /// to include other INI files with relative path resolution.
    pub fn from_file<P: AsRef<Path>>(path: P) -> Result<Self, IniError> {
        parser::parse_ini_from_path(path.as_ref())
    }

    /// Parse an ECU definition from a string
    ///
    /// Note: This method does not support `#include` directives since there
    /// is no file path context for resolving relative includes. Use `from_file`
    /// if you need `#include` support.
    #[allow(clippy::should_implement_trait)]
    pub fn from_str(content: &str) -> Result<Self, IniError> {
        parser::parse_ini(content)
    }

    /// Get a constant by name
    pub fn get_constant(&self, name: &str) -> Option<&Constant> {
        self.constants.get(name)
    }

    /// Get an output channel by name
    pub fn get_output_channel(&self, name: &str) -> Option<&OutputChannel> {
        self.output_channels.get(name)
    }

    /// Get a table definition by name
    pub fn get_table(&self, name: &str) -> Option<&TableDefinition> {
        self.tables.get(name)
    }

    /// The one table a dialog is built around, such as `veTableDialog`'s
    /// `panel = veTableTbl` beside a mode selector: the table its panels
    /// name, if exactly one of them names a table. `None` for a dialog
    /// with no table panel or with several.
    pub fn dialog_table(&self, dialog: &str) -> Option<&TableDefinition> {
        let dialog = self.dialogs.get(dialog)?;
        let mut tables = dialog.components.iter().filter_map(|c| match c {
            DialogComponent::Panel { name, .. } => self.get_table_by_name_or_map(name),
            _ => None,
        });
        let table = tables.next()?;
        tables.next().is_none().then_some(table)
    }

    /// The table a dialog is nothing but: [`dialog_table`](Self::dialog_table),
    /// when everything else in the dialog is blank spacing. A dialog with
    /// settings beside its table (a name, a mode) is `None`: it's a page with
    /// the table in it.
    pub fn table_only_dialog(&self, dialog: &str) -> Option<&TableDefinition> {
        let table = self.dialog_table(dialog)?;
        let blank = |c: &DialogComponent| match c {
            DialogComponent::Panel { name, .. } => self.get_table_by_name_or_map(name).is_some(),
            DialogComponent::Label { text } => text.trim().is_empty(),
            DialogComponent::Field { label, name, .. } => {
                name.is_empty() && label.trim().is_empty()
            }
            _ => false,
        };
        self.dialogs[dialog]
            .components
            .iter()
            .all(blank)
            .then_some(table)
    }

    /// Get a table definition by name or map_name
    /// Menus often reference tables by map_name (e.g., "veTable1Map"),
    /// but tables are indexed by name (e.g., "veTable1Tbl")
    pub fn get_table_by_name_or_map(&self, name_or_map: &str) -> Option<&TableDefinition> {
        // First try direct lookup by name
        if let Some(table) = self.tables.get(name_or_map) {
            return Some(table);
        }
        // Then try lookup by map_name
        if let Some(table_name) = self.table_map_to_name.get(name_or_map) {
            return self.tables.get(table_name);
        }
        None
    }

    /// Populate [`TableDefinition::role`] for every table in this definition,
    /// using the INI's `[VeAnalyze]` and `[WueAnalyze]` configuration as the
    /// source of truth.
    ///
    /// This is the recommended way to attach machine-readable roles so that
    /// automation (e.g. the AI assistant) can tell a VE table from an ignition
    /// table without guessing from names. Should be called once after the INI
    /// is fully parsed (both `[TableEditor]` and the analyze sections). Safe
    /// to call more than once. Tables not referenced by any analyze config
    /// are left as [`TableRole::Other`] (their default), with a name-based
    /// heuristic for ignition tables as a fallback. A numbered sibling of a
    /// referenced table (`veTable2Tbl` of `veTable1Tbl`) inherits its role —
    /// see [`is_digit_sibling`].
    pub fn infer_table_roles(&mut self) {
        let mut ve_names: Vec<String> = Vec::new();
        let mut afr_target_names: Vec<String> = Vec::new();
        let mut wue_names: Vec<String> = Vec::new();

        if let Some(cfg) = &self.ve_analyze {
            ve_names.push(cfg.ve_table_name.clone());
            afr_target_names.push(cfg.target_table_name.clone());
            afr_target_names.extend(cfg.lambda_target_tables.iter().cloned());
        }
        if let Some(cfg) = &self.wue_analyze {
            wue_names.push(cfg.wue_curve_name.clone());
            afr_target_names.push(cfg.target_table_name.clone());
            afr_target_names.extend(cfg.lambda_target_tables.iter().cloned());
        }

        // Assign roles, taking care not to overwrite a VE role with a weaker
        // AFR-target role if a name appears in both lists (shouldn't happen
        // in practice, but be defensive).
        for table in self.tables.values_mut() {
            let canonical_name = &table.name;
            let map_name = table.map_name.as_deref();

            // A table matches a candidate name if either its canonical name
            // or its map_name equals the candidate — or if it is a numbered
            // sibling of the candidate, so `veTable2Tbl` rides along with a
            // config that names only `veTable1Tbl`.
            let matches_any = |names: &[String]| {
                names.iter().any(|n| {
                    n == canonical_name
                        || map_name == Some(n.as_str())
                        || is_digit_sibling(n, canonical_name)
                        || map_name.is_some_and(|m| is_digit_sibling(n, m))
                })
            };

            if matches_any(&ve_names) {
                table.role = TableRole::Ve;
            } else if matches_any(&afr_target_names) {
                table.role = TableRole::AfrTarget;
            } else if matches_any(&wue_names) {
                table.role = TableRole::WarmupEnrichment;
            } else if let Some(cylinder) = fuel_trim_cylinder(canonical_name) {
                // Strict whole-name match on the table's own name. Every INI
                // seen declares the cylinder in that name
                // (`fuelTrimTable3Tbl`), so the map name is not consulted.
                table.role = TableRole::FuelTrim { cylinder };
            } else {
                // Name-based fallback for ignition tables, since most INIS do
                // not have an ignition analyze section. Conservative: only
                // match obvious names so we don't mislabel.
                let lname = canonical_name.to_lowercase();
                if lname.contains("ign") || lname.contains("spark") || lname.contains("advance") {
                    table.role = TableRole::Ignition;
                } else {
                    table.role = TableRole::Other;
                }
            }
        }
    }

    /// Synthesize a [`DialogDefinition`] for a built-in TunerStudio `std_*`
    /// panel name that the INI references via `panel = std_injection` (or
    /// similar) but does not itself define as a `dialog = ...`.
    ///
    /// These are standard panels that TunerStudio ships natively. LibreTune
    /// does not carry TunerStudio's implementation, so we rebuild them from
    /// the constants actually present in the loaded INI. Only constants that
    /// exist in `[Constants]` are emitted, so the same panel adapts across
    /// Speeduino / MegaSquirt / MS2 / MS3 despite small naming differences.
    ///
    /// Returns `None` for names we do not synthesize, so the caller can fall
    /// back to a friendly placeholder (or an error).
    pub fn std_panel_definition(&self, name: &str) -> Option<DialogDefinition> {
        // (constant name, human label). Ordered to match the layout a user
        // expects in the corresponding TunerStudio standard panel.
        let (title, candidates): (&str, &[(&str, &str)]) = match name {
            // TunerStudio's native panel also carries the fuel `algorithm`
            // selector ("Control Algorithm": MAP / TPS / IMAP-EMAP). The
            // Speeduino INI never declares it as a dialog field — it is only
            // reachable through this panel — so omitting it left Alpha-N (ITB)
            // users with no way to see or change the fuel algorithm, and kept
            // the VE table's load-axis scale (fuelLoadRes) stuck on its MAP
            // resolution (issue #132). twoStroke / engineType ride along for
            // the same reason: TS lists them in Engine Constants but the INI
            // defines no field for them either.
            "std_injection" => (
                "Injection Setup",
                &[
                    ("algorithm", "Control Algorithm"),
                    ("reqFuel", "Required Fuel"),
                    ("nCylinders", "Number of Cylinders"),
                    ("twoStroke", "Engine Stroke"),
                    ("engineType", "Engine Type"),
                    ("injType", "Injector Type"),
                    ("divider", "Injector Divider"),
                    ("alternate", "Injection Timing"),
                    ("nInjectors", "Number of Injectors"),
                    ("injOpen", "Injector Open Time"),
                ],
            ),
            // MS3-style real-time-clock panel, referenced by Speeduino as
            // `panel = std_ms3Rtc {rtc_mode}`. The native TunerStudio panel
            // also offers a "set clock to PC time" action; we surface the
            // editable calibration constant (rtc_trim) instead. rtc_mode is
            // intentionally omitted — it is the panel's own enable gate and
            // is already rendered as a field in the enclosing dialog.
            "std_ms3Rtc" => ("Real Time Clock", &[("rtc_trim", "RTC Trim (ppm)")]),
            _ => return None,
        };

        // Build a Field component for every candidate that exists as a
        // constant in this definition. Skipping missing ones keeps the panel
        // correct per-ECU without erroring on optional fields.
        let mut components: Vec<DialogComponent> = Vec::new();
        for (const_name, label) in candidates {
            if self.constants.contains_key(*const_name) {
                components.push(DialogComponent::Field {
                    label: (*label).to_string(),
                    name: (*const_name).to_string(),
                    visibility_condition: None,
                    enabled_condition: None,
                });
            }
        }

        // If none of the expected constants are present this almost certainly
        // is not the panel we think it is — bail out so the caller shows the
        // generic placeholder instead of an empty dialog.
        if components.is_empty() {
            return None;
        }

        Some(DialogDefinition {
            name: name.to_string(),
            title: title.to_string(),
            components,
            layout_hint: None,
            topic_help: None,
        })
    }

    /// Get a curve definition by name or map_name
    /// Similar to get_table_by_name_or_map for consistent lookup patterns
    pub fn get_curve_by_name_or_map(&self, name_or_map: &str) -> Option<&CurveDefinition> {
        // First try direct lookup by name
        if let Some(curve) = self.curves.get(name_or_map) {
            return Some(curve);
        }
        // Then try lookup by map_name
        if let Some(curve_name) = self.curve_map_to_name.get(name_or_map) {
            return self.curves.get(curve_name);
        }
        None
    }

    /// Get the total ECU memory size across all pages
    pub fn total_memory_size(&self) -> usize {
        self.page_sizes.iter().map(|s| *s as usize).sum()
    }

    /// Compute a structural hash of the INI definition
    ///
    /// This hash is based on constant names, types, pages, offsets, and scales.
    /// It changes when the INI structure changes, but not for cosmetic changes
    /// like label updates or help text.
    pub fn compute_structural_hash(&self) -> String {
        use std::collections::hash_map::DefaultHasher;
        use std::collections::BTreeMap;
        use std::hash::{Hash, Hasher};

        let mut hasher = DefaultHasher::new();

        // Hash signature
        self.signature.hash(&mut hasher);

        // Hash page configuration
        self.n_pages.hash(&mut hasher);
        for size in &self.page_sizes {
            size.hash(&mut hasher);
        }

        // Sort constants by name for deterministic ordering
        let sorted_constants: BTreeMap<_, _> = self
            .constants
            .iter()
            .filter(|(_, c)| !c.is_pc_variable)
            .collect();

        for (name, constant) in sorted_constants {
            // Hash structural properties only
            name.hash(&mut hasher);
            format!("{:?}", constant.data_type).hash(&mut hasher);
            constant.page.hash(&mut hasher);
            constant.offset.hash(&mut hasher);
            // Convert floats to bits for hashing
            constant.scale.to_bits().hash(&mut hasher);
            constant.translate.to_bits().hash(&mut hasher);
        }

        format!("{:016x}", hasher.finish())
    }

    /// Whether the constant `name` feeds any `{expression}`-valued scale or
    /// translate field, either directly or through an output-channel helper.
    ///
    /// Speeduino's load axes scale by `{fuelLoadRes}`, whose value is the
    /// output-channel expression `((algorithm == 0) || (algorithm == 2)) ?
    /// 2.000 : 0.500` — so the `algorithm` constant feeds every load axis
    /// even though no scale expression mentions it by name. Used to decide
    /// whether an edit must re-run [`Self::resolve_dynamic_scales`]:
    /// switching the fuel algorithm (e.g. MAP → TPS for Alpha-N/ITB setups)
    /// has to re-scale the VE table's load axis immediately (issue #132).
    pub fn constant_feeds_dynamic_scale(&self, name: &str) -> bool {
        // Identifiers reachable from any scale/translate expression.
        let mut frontier: Vec<String> = self
            .constants
            .values()
            .filter_map(|c| c.scale_expr.as_ref().or(c.translate_expr.as_ref()))
            .flat_map(|e| expression::identifiers(e).into_iter())
            .collect();
        if frontier.iter().any(|i| i == name) {
            return true; // direct mention
        }

        // Follow output-channel helper expressions (fuelLoadRes → algorithm).
        // Bounded depth: these chains are short in practice, and
        // resolve_dynamic_scales itself only unfolds two helper passes.
        let mut seen: std::collections::HashSet<String> = frontier.iter().cloned().collect();
        for _ in 0..3 {
            let mut next: Vec<String> = Vec::new();
            for ident in &frontier {
                let Some(channel) = self.output_channels.get(ident) else {
                    continue;
                };
                let Some(expr) = channel.expression.as_ref() else {
                    continue;
                };
                for id in expression::identifiers(expr) {
                    if id == name {
                        return true;
                    }
                    if seen.insert(id.clone()) {
                        next.push(id);
                    }
                }
            }
            if next.is_empty() {
                break;
            }
            frontier = next;
        }
        false
    }

    /// Evaluate computed `[OutputChannels]` formulas into `values`.
    /// Constants and measured channels already in `values` are inputs; computed
    /// names are always rewritten so a stale `0` cannot stick.
    pub fn fold_computed_output_channels(&self, values: &mut HashMap<String, f64>) {
        for _ in 0..3 {
            for (name, channel) in &self.output_channels {
                if !channel.is_computed() {
                    continue;
                }
                if let Some(val) = channel.parse_with_context(&[], self.endianness, values) {
                    if val.is_finite() {
                        values.insert(name.clone(), val);
                    }
                }
            }
        }
    }

    /// Resolve `scale`/`translate` fields that the INI expresses as
    /// `{expression}` rather than a literal.
    ///
    /// These cannot be resolved while parsing because they depend on tune
    /// values: Speeduino's load axes use `{fuelLoadRes}`, which is
    /// `((algorithm == 0) || (algorithm == 2)) ? 2.000 : 0.500` — the correct
    /// factor is only known once `algorithm` has been read from the ECU or
    /// tune file. Until then the field falls back to its literal default of
    /// 1.0, which renders a speed-density load axis in raw storage units (8-50
    /// instead of 16-100 kPa) and mis-bins anything that looks a cell up by
    /// load.
    ///
    /// `values` maps constant name to current value (display units). Call
    /// after a tune is loaded, and again if a constant that feeds one of these
    /// expressions changes. Returns the number of constants updated.
    pub fn resolve_dynamic_scales(
        &mut self,
        values: &std::collections::HashMap<String, f64>,
    ) -> usize {
        // A scale expression usually names a computed helper rather than a
        // constant (`{fuelLoadRes}`), and those helpers live among the output
        // channels, so evaluate them into the context first. Two passes let a
        // helper depend on another helper without ordering assumptions.
        let mut context = values.clone();
        self.fold_computed_output_channels(&mut context);

        /// Which deferred field an expression resolves into.
        enum Field {
            Scale,
            Translate,
            Min,
            Max,
        }

        let mut updated = 0;
        for constant in self.constants.values_mut() {
            let mut min_done = constant.min_expr.is_none();
            let mut max_done = constant.max_expr.is_none();
            for (source, target) in [
                (constant.scale_expr.clone(), Field::Scale),
                (constant.translate_expr.clone(), Field::Translate),
                (constant.min_expr.clone(), Field::Min),
                (constant.max_expr.clone(), Field::Max),
            ] {
                let Some(src) = source else { continue };
                let mut parser = expression::Parser::new(&src);
                let Ok(ast) = parser.parse() else { continue };
                let Ok(value) = expression::evaluate(&ast, &context, None) else {
                    continue;
                };
                let v = value.as_f64();
                if !v.is_finite() {
                    continue;
                }
                match target {
                    Field::Scale => {
                        // A zero scale would render every value as 0; treat it
                        // as an unresolved expression rather than trusting it.
                        if v != 0.0 && constant.scale != v {
                            constant.scale = v;
                            updated += 1;
                        }
                    }
                    Field::Translate => {
                        if constant.translate != v {
                            constant.translate = v;
                            updated += 1;
                        }
                    }
                    Field::Min => {
                        if constant.min != v {
                            constant.min = v;
                            updated += 1;
                        }
                        min_done = true;
                    }
                    Field::Max => {
                        if constant.max != v {
                            constant.max = v;
                            updated += 1;
                        }
                        max_done = true;
                    }
                }
            }
            // Only trust the range for clamping once every declared bound has
            // actually produced a number. A half-resolved range is the raw-byte
            // fallback wearing the INI's clothes.
            constant.range_resolved = min_done && max_done;
        }
        updated
    }

    /// Generate a constant manifest for saving with tune files
    pub fn generate_constant_manifest(&self) -> Vec<crate::tune::ConstantManifestEntry> {
        let mut manifest = Vec::new();

        for (name, constant) in &self.constants {
            // Skip PC variables
            if constant.is_pc_variable {
                continue;
            }

            manifest.push(crate::tune::ConstantManifestEntry {
                name: name.clone(),
                data_type: format!("{:?}", constant.data_type),
                page: constant.page,
                offset: constant.offset,
                scale: constant.scale,
                translate: constant.translate,
                extent: crate::tune::layout::extent(constant),
            });
        }

        // Sort by name for consistent ordering
        manifest.sort_by(|a, b| a.name.cmp(&b.name));

        manifest
    }

    /// Generate INI metadata for saving with tune files
    pub fn generate_ini_metadata(&self, ini_filename: &str) -> crate::tune::IniMetadata {
        crate::tune::IniMetadata {
            signature: self.signature.clone(),
            name: ini_filename.to_string(),
            hash: self.compute_structural_hash(),
            spec_version: self.ini_spec_version.clone(),
            saved_at: chrono::Utc::now().to_rfc3339(),
        }
    }

    /// Derive INI-driven feature capabilities for UI gating.
    pub fn capabilities(&self) -> IniCapabilities {
        IniCapabilities {
            has_constants: !self.constants.is_empty(),
            has_output_channels: !self.output_channels.is_empty(),
            has_tables: !self.tables.is_empty(),
            has_curves: !self.curves.is_empty(),
            has_gauges: !self.gauges.is_empty(),
            has_frontpage: self.frontpage.is_some(),
            has_dialogs: !self.dialogs.is_empty(),
            has_help_topics: !self.help_topics.is_empty(),
            has_setting_groups: !self.setting_groups.is_empty(),
            has_pc_variables: !self.pc_variables.is_empty(),
            has_default_values: !self.default_values.is_empty(),
            has_datalog_entries: !self.datalog_entries.is_empty(),
            has_datalog_views: !self.datalog_views.is_empty(),
            has_logger_definitions: !self.logger_definitions.is_empty(),
            has_controller_commands: !self.controller_commands.is_empty(),
            has_port_editors: !self.port_editors.is_empty(),
            has_reference_tables: !self.reference_tables.is_empty(),
            has_key_actions: !self.key_actions.is_empty(),
            has_ve_analyze: self.ve_analyze.is_some(),
            has_wue_analyze: self.wue_analyze.is_some(),
            has_gamma_e: self.gamma_e.is_some(),
            supports_console: self.ecu_type.supports_console()
                && !self.controller_commands.is_empty(),
            dfu_command_name: self
                .controller_commands
                .keys()
                .find(|k| k.eq_ignore_ascii_case("cmd_dfu"))
                .cloned(),
            openblt_command_name: self
                .controller_commands
                .keys()
                .find(|k| k.eq_ignore_ascii_case("cmd_openblt"))
                .cloned(),
            lua_script_constant: self
                .constants
                .iter()
                .find(|(name, c)| {
                    name.eq_ignore_ascii_case("luaScript") && c.data_type == DataType::String
                })
                .map(|(name, _)| name.clone()),
        }
    }
}

impl Default for EcuDefinition {
    fn default() -> Self {
        Self {
            ecu_type: EcuType::Unknown,
            signature: String::new(),
            signature_prefix: None,
            query_command: "Q".to_string(),
            version_info: String::new(),
            ini_spec_version: "3.64".to_string(),
            defines: HashMap::new(),
            active_symbols: std::collections::HashSet::new(),
            tested_symbols: std::collections::HashSet::new(),
            load_issues: Vec::new(),
            endianness: Endianness::default(),
            page_sizes: Vec::new(),
            n_pages: 0,
            protocol: ProtocolSettings::default(),
            constants: HashMap::new(),
            output_channels: HashMap::new(),
            tables: HashMap::new(),
            table_map_to_name: HashMap::new(),
            curves: HashMap::new(),
            curve_map_to_name: HashMap::new(),
            gauges: HashMap::new(),
            setting_groups: HashMap::new(),
            menus: Vec::new(),
            dialogs: HashMap::new(),
            datalog_entries: Vec::new(),
            help_topics: HashMap::new(),
            pc_variables: HashMap::new(),
            default_values: HashMap::new(),
            maximum_elements: HashMap::new(),
            frontpage: None,
            indicator_panels: HashMap::new(),
            readout_panels: HashMap::new(),
            controller_commands: HashMap::new(),
            logger_definitions: HashMap::new(),
            diagnostic_loggers: Vec::new(),
            port_editors: HashMap::new(),
            reference_tables: HashMap::new(),
            table_write_command: None,
            table_blocking_factor: None,
            ftp_browsers: HashMap::new(),
            datalog_views: HashMap::new(),
            key_actions: Vec::new(),
            ve_analyze: None,
            wue_analyze: None,
            gamma_e: None,
            maintain_constant_values: Vec::new(),
            requires_power_cycle: Vec::new(),
        }
    }
}

/// Split a table name around its last digit run: `veTable1Tbl` becomes
/// (`veTable`, `1`, `Tbl`). Returns `None` when the name contains no digits.
fn split_digit_run(name: &str) -> Option<(String, String, String)> {
    let digits_end = name.rfind(|c: char| c.is_ascii_digit())? + 1;
    let digits_start = name[..digits_end]
        .rfind(|c: char| !c.is_ascii_digit())
        .map_or(0, |i| i + 1);
    Some((
        name[..digits_start].to_string(),
        name[digits_start..digits_end].to_string(),
        name[digits_end..].to_string(),
    ))
}

/// True when two table names differ only in their digit run — `veTable1Tbl`
/// and `veTable2Tbl` are siblings; `veTable1Tbl` and `afrTable1Tbl` are not
/// (different prefixes), nor is `veTableMafTbl` (no number to vary).
///
/// `[VeAnalyze]` names exactly one VE table because the analyzer runs one
/// at a time, but dual-table INIs (Speeduino's second fuel algorithm, MS3
/// table sets) define a whole numbered family. Without this, every sibling
/// fell through to [`TableRole::Other`], the fuel-tune guard refused it, and
/// the AutoTune pickers — which offer only guard-approved tables — stopped
/// listing the second VE table at all (issue #132).
fn is_digit_sibling(labeled: &str, candidate: &str) -> bool {
    let (Some((lp, ld, ls)), Some((cp, cd, cs))) =
        (split_digit_run(labeled), split_digit_run(candidate))
    else {
        return false;
    };
    lp == cp && ls == cs && ld != cd
}

/// Cylinder number of a per-cylinder fuel-trim table, or `None` if `name` is
/// not one.
///
/// Two shapes exist, and they belong to different platforms:
///
/// * Speeduino: `fuelTrimTable1Tbl` .. `fuelTrimTable8Tbl` (map names
///   `fuelTrimTable1Map`, also accepted). The number is the cylinder the table
///   trims: the INI itself only shows `fuelTrimTable3Tbl` when
///   `nCylinders >= 3`.
/// * MegaSquirt 3: `inj_trimaTbl` .. `inj_trimhTbl`, lettered rather than
///   numbered. The INI titles them "Cyl 1 fuel trim" .. "Cyl 8 fuel trim", so
///   `a` is cylinder 1 and `h` is cylinder 8.
///
/// The whole name must match, prefix and suffix alike. A loose "contains
/// fueltrim" test is not safe: rusEFI INIs define a scalar constant named
/// `noFuelTrimAfterDfcoTime`, which has the substring but is no trim table.
/// Cylinder numbers start at 1, so `0` is rejected.
pub(crate) fn fuel_trim_cylinder(name: &str) -> Option<u8> {
    // MegaSquirt 3: inj_trim<a..h>Tbl / inj_trim<a..h>Map. One letter, a..h.
    let lower = name.to_ascii_lowercase();
    if let Some(rest) = lower.strip_prefix("inj_trim") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 {
            let letter = bytes[0];
            let suffix = &rest[1..];
            if (b'a'..=b'h').contains(&letter) && (suffix == "tbl" || suffix == "map") {
                return Some(1 + (letter - b'a'));
            }
        }
    }

    // Speeduino: fuelTrimTable<n>Tbl / Map.
    let (prefix, digits, suffix) = split_digit_run(name)?;
    let is_tbl_or_map = suffix.eq_ignore_ascii_case("tbl") || suffix.eq_ignore_ascii_case("map");
    if !prefix.eq_ignore_ascii_case("fueltrimtable") || !is_tbl_or_map {
        return None;
    }
    digits.parse::<u8>().ok().filter(|&n| n >= 1)
}

/// The output channel that measures cylinder `cylinder`'s own AFR, if the
/// definition has one.
///
/// A per-cylinder fuel trim can only be tuned from a sensor that sees that
/// cylinder's exhaust. MegaSquirt 3 declares `afr1` .. `afr8`; Speeduino has
/// just `afr` and `afr2` for the whole engine, however many cylinders it has,
/// so there the honest answer is `None`.
///
/// Returns the channel name and whether its unit is AFR (`false` means it is
/// lambda and must be normalised before it is compared with an AFR target).
/// Matching is by the INI's declared units, not by guesswork in the name.
pub fn cylinder_afr_channel(def: &EcuDefinition, cylinder: u8) -> Option<(String, bool)> {
    if cylinder == 0 {
        return None;
    }
    let candidates = [
        format!("afr{cylinder}"),    // MegaSquirt 3
        format!("lambda{cylinder}"), // a per-cylinder lambda, where declared
    ];
    for name in candidates {
        if let Some(ch) = def.output_channels.get(&name) {
            let unit = ch.units.trim().to_ascii_lowercase();
            if unit.contains("lambda") {
                return Some((name, false));
            }
            if unit.contains("afr") {
                return Some((name, true));
            }
            // A channel with that name but some other unit (volts, ADC) is
            // not an AFR reading; keep looking rather than treat it as one.
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dialog_built_around_one_table_names_it() {
        let mut def = EcuDefinition::default();
        def.tables.insert(
            "veTableTbl".to_string(),
            TableDefinition {
                name: "veTableTbl".to_string(),
                map: "veTable".to_string(),
                ..Default::default()
            },
        );
        def.table_map_to_name
            .insert("veTableMap".to_string(), "veTableTbl".to_string());
        def.tables.insert(
            "ignTbl".to_string(),
            TableDefinition {
                name: "ignTbl".to_string(),
                ..Default::default()
            },
        );
        let panel = |name: &str| DialogComponent::Panel {
            name: name.to_string(),
            position: None,
            enabled_condition: None,
            visibility_condition: None,
        };
        for (name, panels) in [
            ("veDialog", vec![panel("modeSelector"), panel("veTableTbl")]),
            ("byMap", vec![panel("veTableMap")]),
            ("two", vec![panel("veTableTbl"), panel("ignTbl")]),
            ("none", vec![panel("modeSelector")]),
        ] {
            def.dialogs.insert(
                name.to_string(),
                DialogDefinition {
                    name: name.to_string(),
                    title: String::new(),
                    components: panels,
                    layout_hint: None,
                    topic_help: None,
                },
            );
        }
        let table = |d: &str| def.dialog_table(d).map(|t| t.name.as_str());
        assert_eq!(table("veDialog"), Some("veTableTbl"));
        assert_eq!(
            table("byMap"),
            Some("veTableTbl"),
            "a panel may name the map"
        );
        assert_eq!(table("two"), None, "which one would it be?");
        assert_eq!(table("none"), None);
        assert_eq!(table("missing"), None);

        // Only the table (and spacing) makes a table-only dialog.
        fn only(def: &EcuDefinition, d: &str) -> Option<String> {
            def.table_only_dialog(d).map(|t| t.name.clone())
        }
        assert_eq!(only(&def, "byMap"), Some("veTableTbl".into()));
        assert_eq!(only(&def, "veDialog"), None, "it has a mode selector too");
        def.dialogs.get_mut("byMap").unwrap().components.extend([
            DialogComponent::Label { text: " ".into() },
            DialogComponent::Field {
                label: String::new(),
                name: String::new(),
                visibility_condition: None,
                enabled_condition: None,
            },
        ]);
        assert_eq!(
            only(&def, "byMap"),
            Some("veTableTbl".into()),
            "spacing is fine"
        );
        def.dialogs
            .get_mut("byMap")
            .unwrap()
            .components
            .push(DialogComponent::Field {
                label: "Name".into(),
                name: "scriptTableName1".into(),
                visibility_condition: None,
                enabled_condition: None,
            });
        assert_eq!(only(&def, "byMap"), None, "a setting makes it a page");
        assert_eq!(only(&def, "missing"), None);
    }

    /// The names Speeduino really declares in `[TableEditor]`: the table and
    /// its map, with the cylinder number in the middle.
    #[test]
    fn fuel_trim_names_resolve_to_their_cylinder() {
        assert_eq!(fuel_trim_cylinder("fuelTrimTable1Tbl"), Some(1));
        assert_eq!(fuel_trim_cylinder("fuelTrimTable3Tbl"), Some(3));
        assert_eq!(fuel_trim_cylinder("fuelTrimTable8Tbl"), Some(8));
        assert_eq!(fuel_trim_cylinder("fuelTrimTable2Map"), Some(2));
        // Name matching is case-insensitive.
        assert_eq!(fuel_trim_cylinder("fueltrimtable4tbl"), Some(4));
    }

    /// Cylinder numbers start at 1, so there is no valid cylinder 0, and a
    /// number too large for a cylinder count is not accepted either.
    #[test]
    fn fuel_trim_rejects_impossible_cylinder_numbers() {
        assert_eq!(fuel_trim_cylinder("fuelTrimTable0Tbl"), None);
        assert_eq!(fuel_trim_cylinder("fuelTrimTable999Tbl"), None);
    }

    /// The whole name must match. A loose "contains fueltrim" rule would
    /// mislabel these, and rusEFI INIs really do define the first one (as a
    /// scalar, but the rule only ever sees names).
    #[test]
    fn fuel_trim_requires_the_whole_name_to_match() {
        // rusEFI scalar constant that merely has the substring.
        assert_eq!(fuel_trim_cylinder("noFuelTrimAfterDfcoTime"), None);
        // Right prefix, wrong suffix / trailing digits are not a cylinder.
        assert_eq!(fuel_trim_cylinder("fuelTrimTable1"), None);
        assert_eq!(fuel_trim_cylinder("fuelTrimTable1TblX"), None);
        assert_eq!(fuel_trim_cylinder("fuelTrimTableTbl"), None);
        // Right suffix, wrong prefix.
        assert_eq!(fuel_trim_cylinder("ignitionTable1Tbl"), None);
        assert_eq!(fuel_trim_cylinder("veTable1Tbl"), None);
        // A different kind of trim table is not a per-cylinder fuel trim.
        assert_eq!(fuel_trim_cylinder("ignTrimTable1Tbl"), None);
        assert_eq!(fuel_trim_cylinder("fuelTrimCurve1Tbl"), None);
    }

    #[test]
    fn fuel_trim_handles_names_with_no_digits() {
        assert_eq!(fuel_trim_cylinder("fuelTrimTable"), None);
        assert_eq!(fuel_trim_cylinder(""), None);
    }

    /// MegaSquirt 3 lettered form: `inj_trimaTbl` is "Cyl 1 fuel trim" and
    /// `inj_trimhTbl` is "Cyl 8 fuel trim".
    #[test]
    fn ms3_lettered_trim_names_resolve_to_their_cylinder() {
        assert_eq!(fuel_trim_cylinder("inj_trimaTbl"), Some(1));
        assert_eq!(fuel_trim_cylinder("inj_trimbTbl"), Some(2));
        assert_eq!(fuel_trim_cylinder("inj_trimdMap"), Some(4));
        assert_eq!(fuel_trim_cylinder("inj_trimhTbl"), Some(8));
        assert_eq!(fuel_trim_cylinder("INJ_TRIMCTBL"), Some(3));
    }

    /// There is no ninth cylinder letter, and the whole name must match.
    #[test]
    fn ms3_lettered_form_rejects_i_and_malformed_names() {
        assert_eq!(fuel_trim_cylinder("inj_trimiTbl"), None); // i = 9, does not exist
        assert_eq!(fuel_trim_cylinder("inj_trimTbl"), None); // no letter
        assert_eq!(fuel_trim_cylinder("inj_trimabTbl"), None); // two letters
        assert_eq!(fuel_trim_cylinder("inj_trim"), None);
        assert_eq!(fuel_trim_cylinder("inj_trim_curve"), None);
        assert_eq!(fuel_trim_cylinder("ign_trimaTbl"), None); // not fuel trim
    }

    fn def_with_channels(list: &[(&str, &str)]) -> EcuDefinition {
        let mut def = EcuDefinition::default();
        for (name, units) in list {
            def.output_channels.insert(
                (*name).to_string(),
                crate::ini::OutputChannel {
                    name: (*name).to_string(),
                    units: (*units).to_string(),
                    ..Default::default()
                },
            );
        }
        def
    }

    /// The channel that measures one cylinder's own AFR. MegaSquirt 3 has one
    /// per cylinder.
    #[test]
    fn cylinder_afr_channel_finds_megasquirt_per_cylinder_sensors() {
        let def = def_with_channels(&[("afr1", "AFR"), ("afr2", "AFR"), ("afr3", "AFR")]);
        assert_eq!(cylinder_afr_channel(&def, 1), Some(("afr1".into(), true)));
        assert_eq!(cylinder_afr_channel(&def, 3), Some(("afr3".into(), true)));
        // Cylinder 4 has no sensor of its own.
        assert_eq!(cylinder_afr_channel(&def, 4), None);
        // Cylinder zero is not a cylinder.
        assert_eq!(cylinder_afr_channel(&def, 0), None);
    }

    /// Speeduino's real case: a shared `afr` and an optional second bank,
    /// `afr2`, with trim tables for up to eight cylinders. `afr2` is a bank
    /// sensor, NOT "cylinder 2's sensor", so it must not be mistaken for one
    /// unless it is what this definition actually calls per-cylinder.
    #[test]
    fn cylinder_afr_channel_on_speeduino_is_none_beyond_what_is_declared() {
        let def = def_with_channels(&[("afr", "AFR"), ("afr2", "AFR")]);
        // There is an `afr2` channel and it is named like "cylinder 2".
        assert_eq!(cylinder_afr_channel(&def, 2), Some(("afr2".into(), true)));
        // No afr1, and nothing for 3..8.
        assert_eq!(cylinder_afr_channel(&def, 1), None);
        assert_eq!(cylinder_afr_channel(&def, 5), None);
    }

    /// The unit decides how the value is read. A lambda channel must be
    /// flagged so the caller normalises it before comparing with an AFR.
    #[test]
    fn cylinder_afr_channel_reports_lambda_channels_as_lambda() {
        let def = def_with_channels(&[("lambda3", "Lambda")]);
        assert_eq!(
            cylinder_afr_channel(&def, 3),
            Some(("lambda3".into(), false))
        );
    }

    /// A channel with the right name but the wrong unit is not an AFR reading.
    /// MegaSquirt declares `afrtgt1` twice (volts and AFR) under different
    /// conditions; a volts channel must never be used as a mixture reading.
    #[test]
    fn cylinder_afr_channel_ignores_a_same_named_channel_in_the_wrong_unit() {
        let def = def_with_channels(&[("afr2", "Volts")]);
        assert_eq!(cylinder_afr_channel(&def, 2), None);
    }

    /// The real Speeduino case: a load axis whose scale is `{fuelLoadRes}`,
    /// itself `((algorithm == 0) || (algorithm == 2)) ? 2.000 : 0.500`. Before
    /// deferred resolution the scale silently stayed 1.0 and the axis read in
    /// raw storage units (8-50 instead of 16-100 kPa).
    #[test]
    fn resolves_expression_scale_from_tune_values() {
        let mut def = EcuDefinition::default();

        let mut bins = Constant::new("fuelLoadBins", 1, 272, DataType::U08);
        bins.shape = Shape::Array1D(16);
        bins.scale_expr = Some("fuelLoadRes".to_string());
        bins.scale = 1.0; // parse-time fallback
        def.constants.insert(bins.name.clone(), bins);

        def.output_channels.insert(
            "fuelLoadRes".to_string(),
            OutputChannel {
                name: "fuelLoadRes".to_string(),
                expression: Some(
                    "((algorithm == 0) || (algorithm == 2)) ? 2.000 : 0.500".to_string(),
                ),
                ..Default::default()
            },
        );

        // algorithm 0 = MAP / speed density -> 2.0
        let mut values = std::collections::HashMap::new();
        values.insert("algorithm".to_string(), 0.0);
        assert_eq!(def.resolve_dynamic_scales(&values), 1);
        assert_eq!(def.constants["fuelLoadBins"].scale, 2.0);

        // algorithm 1 = TPS / alpha-N -> 0.5 (the else branch)
        values.insert("algorithm".to_string(), 1.0);
        assert_eq!(def.resolve_dynamic_scales(&values), 1);
        assert_eq!(def.constants["fuelLoadBins"].scale, 0.5);

        // Idempotent: re-resolving with unchanged inputs updates nothing.
        assert_eq!(def.resolve_dynamic_scales(&values), 0);
    }

    /// A literal scale must never be treated as a deferred expression.
    #[test]
    fn literal_scale_is_not_deferred() {
        assert_eq!(constants::deferred_expr("1.0"), None);
        assert_eq!(constants::deferred_expr(" 0.5 "), None);
        assert_eq!(
            constants::deferred_expr("{fuelLoadRes}").as_deref(),
            Some("fuelLoadRes")
        );
        assert_eq!(constants::deferred_expr("{}"), None);
    }

    /// The real Speeduino dependency chain: the VE load-axis scale expression
    /// names the `fuelLoadRes` output-channel helper, and only that helper's
    /// expression mentions `algorithm`. Detection must follow the chain or
    /// editing `algorithm` would not re-resolve the axis scale (issue #132).
    #[test]
    fn constant_feeds_dynamic_scale_follows_helper_chain() {
        let mut def = EcuDefinition::default();

        let mut bins = Constant::new("fuelLoadBins", 1, 272, DataType::U08);
        bins.scale_expr = Some("fuelLoadRes".to_string());
        def.constants.insert(bins.name.clone(), bins);

        def.output_channels.insert(
            "fuelLoadRes".to_string(),
            OutputChannel {
                name: "fuelLoadRes".to_string(),
                expression: Some(
                    "((algorithm == 0) || (algorithm == 2)) ? 2.000 : 0.500".to_string(),
                ),
                ..Default::default()
            },
        );

        assert!(def.constant_feeds_dynamic_scale("algorithm"));
        assert!(!def.constant_feeds_dynamic_scale("rpm"));
        // `fuelLoadRes` is named directly by the scale expression.
        assert!(def.constant_feeds_dynamic_scale("fuelLoadRes"));
    }

    /// A constant named directly inside a scale/translate expression is the
    /// simple (no-helper) case.
    #[test]
    fn constant_feeds_dynamic_scale_direct_mention() {
        let mut def = EcuDefinition::default();
        let mut bins = Constant::new("someBins", 1, 0, DataType::U08);
        bins.translate_expr = Some("mapOffset * 2".to_string());
        def.constants.insert(bins.name.clone(), bins);

        assert!(def.constant_feeds_dynamic_scale("mapOffset"));
        assert!(!def.constant_feeds_dynamic_scale("algorithm"));
    }

    /// INIs with no expression-valued scales must answer false for anything
    /// without touching output channels.
    #[test]
    fn constant_feeds_dynamic_scale_without_dynamic_scales() {
        let mut def = EcuDefinition::default();
        def.constants
            .insert("plain".to_string(), scalar_const("plain"));
        assert!(!def.constant_feeds_dynamic_scale("plain"));
        assert!(!def.constant_feeds_dynamic_scale("algorithm"));
    }

    #[test]
    fn test_default_definition() {
        let def = EcuDefinition::default();
        assert_eq!(def.query_command, "Q");
        assert!(def.constants.is_empty());
    }

    /// Helper: build a minimal `Constant` with just a name (enough for the
    /// std-panel synthesizer, which only checks for key presence).
    fn scalar_const(name: &str) -> Constant {
        Constant::new(name, 0, 0, DataType::U08)
    }

    #[test]
    fn std_panel_injection_synthesizes_from_constants() {
        // Mimic a Speeduino-like [Constants] block: a subset of the candidate
        // names exists, the rest (nInjectors) is absent.
        let mut def = EcuDefinition::default();
        for n in [
            "algorithm",
            "reqFuel",
            "divider",
            "alternate",
            "injOpen",
            "nCylinders",
            "injType",
        ] {
            def.constants.insert(n.to_string(), scalar_const(n));
        }

        let d = def
            .std_panel_definition("std_injection")
            .expect("std_injection should synthesize");

        assert_eq!(d.name, "std_injection");
        // nInjectors was not in constants, so it must be dropped. Every other
        // candidate should be present in declaration order — algorithm first,
        // matching TunerStudio's native panel layout.
        let field_names: Vec<String> = d
            .components
            .iter()
            .filter_map(|c| match c {
                DialogComponent::Field { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            field_names,
            vec![
                "algorithm".to_string(),
                "reqFuel".to_string(),
                "nCylinders".to_string(),
                "injType".to_string(),
                "divider".to_string(),
                "alternate".to_string(),
                "injOpen".to_string(),
            ]
        );
    }

    /// The fuel `algorithm` constant is a `bits` field whose options come from
    /// a `#define` ($loadSourceNames). Options are resolved at parse time, so
    /// the synthesized panel only needs to emit the field; the dialog renderer
    /// turns it into a dropdown. This test pins the contract the renderer
    /// relies on: the field is present and named `algorithm`.
    #[test]
    fn std_panel_injection_includes_algorithm_when_present() {
        let mut def = EcuDefinition::default();
        let mut algorithm = scalar_const("algorithm");
        algorithm.data_type = DataType::Bits;
        algorithm.bit_options = vec![
            "MAP".to_string(),
            "TPS".to_string(),
            "IMAP/EMAP".to_string(),
            "INVALID".to_string(),
        ];
        def.constants.insert("algorithm".to_string(), algorithm);

        let d = def
            .std_panel_definition("std_injection")
            .expect("std_injection should synthesize");

        let field = d
            .components
            .iter()
            .find(|c| matches!(c, DialogComponent::Field { name, .. } if name == "algorithm"))
            .expect("algorithm field must be synthesized when the constant exists");
        match field {
            DialogComponent::Field { label, .. } => {
                assert_eq!(label, "Control Algorithm");
            }
            _ => panic!("expected a Field component"),
        }
        // The bit options live on the constant itself (resolved from
        // $loadSourceNames at parse time); the renderer reads them from there.
        assert_eq!(
            def.constants["algorithm"].bit_options,
            vec![
                "MAP".to_string(),
                "TPS".to_string(),
                "IMAP/EMAP".to_string(),
                "INVALID".to_string()
            ]
        );
    }

    /// A definition without an `algorithm` constant (e.g. an INI that predates
    /// it) must still synthesize the panel from the remaining candidates.
    #[test]
    fn std_panel_injection_without_algorithm_still_synthesizes() {
        let mut def = EcuDefinition::default();
        def.constants
            .insert("reqFuel".to_string(), scalar_const("reqFuel"));

        let d = def
            .std_panel_definition("std_injection")
            .expect("std_injection should synthesize from reqFuel alone");
        assert!(!d.components.is_empty());
        assert!(d.components.iter().all(|c| match c {
            DialogComponent::Field { name, .. } => name != "algorithm",
            _ => true,
        }));
    }

    #[test]
    fn std_panel_injection_none_when_no_candidates_present() {
        // Constants exist, but none of the injection candidates — bail out so
        // the caller shows the generic placeholder instead of an empty dialog.
        let mut def = EcuDefinition::default();
        def.constants
            .insert("unrelatedConst".to_string(), scalar_const("unrelatedConst"));
        assert!(def.std_panel_definition("std_injection").is_none());
    }

    #[test]
    fn std_panel_unknown_name_returns_none() {
        // Only std_injection / std_ms3Rtc are synthesized today; other std_*
        // names (calibration tables, wizards) fall through to the generic
        // placeholder path.
        let mut def = EcuDefinition::default();
        def.constants
            .insert("reqFuel".to_string(), scalar_const("reqFuel"));
        assert!(def.std_panel_definition("std_ms2gentherm").is_none());
    }

    #[test]
    fn std_panel_ms3rtc_synthesizes_trim() {
        // Speeduino references `panel = std_ms3Rtc {rtc_mode}` inside its
        // rtc_settings dialog. The panel surfaces the rtc_trim calibration
        // constant (rtc_mode is the enclosing dialog's own enable field).
        let mut def = EcuDefinition::default();
        def.constants
            .insert("rtc_trim".to_string(), scalar_const("rtc_trim"));

        let d = def
            .std_panel_definition("std_ms3Rtc")
            .expect("std_ms3Rtc should synthesize when rtc_trim exists");

        assert_eq!(d.name, "std_ms3Rtc");
        assert_eq!(d.title, "Real Time Clock");
        let field_names: Vec<String> = d
            .components
            .iter()
            .filter_map(|c| match c {
                DialogComponent::Field { name, .. } => Some(name.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(field_names, vec!["rtc_trim".to_string()]);
    }

    #[test]
    fn std_panel_ms3rtc_none_without_trim() {
        // MS3 itself does not define rtc_trim and does not reference the panel
        // via `panel = std_ms3Rtc`; if somehow requested it should bail out.
        let mut def = EcuDefinition::default();
        def.constants
            .insert("rtc_mode".to_string(), scalar_const("rtc_mode"));
        assert!(def.std_panel_definition("std_ms3Rtc").is_none());
    }

    #[test]
    fn fold_computed_channels_enables_etb_menu_formula() {
        let mut def = EcuDefinition::default();
        def.output_channels.insert(
            "isEtb1Enabled".into(),
            OutputChannel {
                name: "isEtb1Enabled".into(),
                expression: Some("etbFunctions1 == 1 || etbFunctions2 == 1".into()),
                ..Default::default()
            },
        );
        def.output_channels.insert(
            "isEtb2Enabled".into(),
            OutputChannel {
                name: "isEtb2Enabled".into(),
                expression: Some("etbFunctions1 == 2 || etbFunctions2 == 2".into()),
                ..Default::default()
            },
        );
        def.output_channels.insert(
            "isEtbEnabled".into(),
            OutputChannel {
                name: "isEtbEnabled".into(),
                expression: Some("isEtb1Enabled || isEtb2Enabled".into()),
                ..Default::default()
            },
        );

        let mut values = HashMap::new();
        values.insert("etbFunctions1".into(), 1.0);
        values.insert("etbFunctions2".into(), 0.0);
        def.fold_computed_output_channels(&mut values);
        assert_eq!(values.get("isEtbEnabled").copied(), Some(1.0));

        values.insert("etbFunctions1".into(), 0.0);
        def.fold_computed_output_channels(&mut values);
        assert_eq!(values.get("isEtbEnabled").copied(), Some(0.0));
    }
}
