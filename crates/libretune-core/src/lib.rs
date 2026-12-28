//! # LibreTune Core Library
//!
//! Core functionality for the LibreTune ECU tuning software.

#![warn(missing_docs)]
#![cfg_attr(docsrs, feature(doc_cfg))]

//!
//! This library provides:
//! - INI definition file parsing (standard ECU INI format)
//! - Serial protocol communication with ECUs
//! - ECU memory model and value management
//! - Data logging and playback
//! - Tune file management
//!
//! ## Supported ECUs
//!
//! - Speeduino
//! - epicEFI
//! - Other INI-compatible ECUs
//!
//! ## Example
//!
//! ```rust,ignore
//! use libretune_core::{ini::EcuDefinition, protocol::Connection};
//!
//! // Load ECU definition from INI file
//! let definition = EcuDefinition::from_file("speeduino.ini")?;
//!
//! // Connect to ECU
//! let mut conn = Connection::open("/dev/ttyUSB0", 115200)?;
//! conn.handshake(&definition)?;
//!
//! // Read real-time data
//! let data = conn.get_realtime_data()?;
//! println!("RPM: {}", data.get("rpm")?);
//! ```

// Allow missing docs on internal/test modules
#![allow(missing_docs)]

// What is printed goes to the log: a packaged app has no console.
// Tests print as usual.
#[cfg(not(test))]
macro_rules! eprintln {
    ($($arg:tt)*) => {
        $crate::printed::line(module_path!(), format_args!($($arg)*))
    };
}

pub mod action_scripting;
pub mod agent;
pub mod autotune;
pub mod basemap;
pub mod calibration;
pub mod curve_plot;
pub mod dash;
pub mod datalog;
pub mod demo;
pub mod diagnostics;
pub mod display_units;
pub mod dynamic_table;
pub mod ecu;
pub mod find_anything;
pub mod firmware_image;
pub mod fuzzy;
pub mod hotkeys;
pub mod i18n;
pub mod ini;
pub mod llm;
pub mod load_audit;
pub mod lua;
pub mod lua_assist;
pub mod lua_bundle;
pub mod lua_reference;
pub mod lua_source;
pub mod manual;
pub mod pin_conflict;
pub mod plugin_api;
pub mod plugin_system;
pub mod printed;
pub mod project;
pub mod protocol;
pub mod realtime;
pub mod sensor_check;
pub mod sidebar_icons;
pub mod simulator;
pub mod table_file;
pub mod table_grid;
pub mod table_ops;
pub mod table_slice;
pub mod table_surface;
pub mod tools_menu;
pub mod tune;
pub mod tune_view;
pub mod unit_conversion;
pub mod updates;

/// Re-export commonly used types
pub mod prelude {
    pub use crate::autotune::{
        AutoTuneAuthorityLimits, AutoTuneFilters, AutoTuneRecommendation, AutoTuneSettings,
        AutoTuneState,
    };
    pub use crate::dash::{DashFile, GaugeConfig, GaugePainter, IndicatorConfig};
    pub use crate::datalog::{DataLogger, LogEntry};
    pub use crate::ecu::{EcuMemory, Value};
    pub use crate::ini::{Constant, EcuDefinition, OutputChannel, TableDefinition};
    pub use crate::project::{IniEntry, IniRepository, Project, ProjectConfig};
    pub use crate::protocol::{Connection, ConnectionState};
    pub use crate::tune::{PageState, TuneCache, TuneFile};
}

/// Library version
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
