//! LibreTune's application layer: the state of a running session and the
//! operations on it, with no UI toolkit underneath.
//!
//! `libretune-core` does the ECU work (INI parsing, protocols, tunes,
//! AutoTune). This crate holds what an app adds on top: the open project and
//! connection, settings, background tasks, and the events that tell the UI
//! something changed. The desktop app (`libretune-gpui`) draws it, and
//! implements [`Host`].

// What is printed goes to the log: a packaged app has no console.
// Tests print as usual.
#[cfg(not(test))]
macro_rules! eprintln {
    ($($arg:tt)*) => {
        libretune_core::printed::line(module_path!(), format_args!($($arg)*))
    };
}
#[cfg(not(test))]
macro_rules! println {
    ($($arg:tt)*) => {
        eprintln!($($arg)*)
    };
}

pub mod adaptive_timing;
pub mod afr_delay_test;
pub mod agent;
pub mod agent_review;
pub mod ai_setup;
pub mod analyse_log;
pub mod analyze_filters;
pub mod annotations;
pub mod apply_base_map;
pub mod autosave;
pub mod autotune_export;
pub mod autotune_log;
pub mod autotune_misc;
pub mod autotune_preflight;
pub mod autotune_review;
pub mod autotune_setup;
pub mod available_inis;
pub mod base_map;
pub mod cache_read;
pub mod cache_status;
pub mod channels;
pub mod chatgpt;
pub mod connect_to_ecu;
pub mod connection;
pub mod console;
pub mod constant_update;
pub mod constant_values;
pub mod constants_read;
pub mod csv_io;
pub mod curve_ops;
pub mod dash_files;
pub mod dash_layout;
pub mod data_logging;
pub mod debug_realtime;
pub mod definition_change;
pub mod demo;
pub mod dialog_page;
pub mod discord;
pub mod dyno;
pub mod ecu_backup;
pub mod error;
pub mod events;
pub mod file_io;
pub mod find_inis;
pub mod firmware_update;
pub mod generate_table;
pub mod get_table_data;
pub mod git;
pub mod guide;
pub mod history;
pub mod host;
pub mod hotkeys;
pub mod identify;
pub mod ini_dialogs;
pub mod ini_meta;
pub mod ini_metadata;
pub mod ini_repository;
pub mod keychain;
pub mod load_audit;
pub mod load_ini;
pub mod load_pages;
pub mod load_tune;
pub mod log_analysis;
pub mod log_file;
pub mod log_lens;
pub mod lua;
pub mod lua_agent;
pub mod lua_source;
pub mod math_channels;
pub mod mcp;
pub mod menu;
pub mod metrics;
pub mod online_ini;
pub mod pin_conflicts;
pub mod port_editor;
pub mod project_lifecycle;
pub mod project_listing;
pub mod project_mgmt;
pub mod project_misc;
pub mod project_tune_sync;
pub mod realtime_get;
pub mod realtime_stream;
mod remote_file;
pub mod restore_points;
pub mod save_tune;
pub mod search_index;
pub mod sensor_calibration;
pub mod settings;
pub mod signature;
pub mod slcan;
pub mod start_autotune;
pub mod state;
pub mod string_context;
pub mod sync_ecu_data;
pub mod system;
pub mod table_compare;
pub mod table_file_io;
pub mod table_internals;
pub mod table_ops;
pub mod table_update;
pub mod temperature_units;
#[cfg(test)]
mod test_fixtures;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod tooth_logger;
pub mod tps_calibration;
pub mod ts_import;
pub mod tune_apply;
pub mod tune_compare;
pub mod tune_health;
pub mod tune_info;
pub mod tune_io;
pub mod tune_migration;
pub mod tune_misc;
pub mod tune_mismatch_view;
pub mod types;
pub mod update_check;
pub mod update_install;
pub mod update_project_ini;
pub mod wasm_plugin;

pub use error::{BackendError, BackendResult};
pub use events::Event;
pub use host::Host;
pub use state::Backend;
