//! LibreTune's application layer: the state of a running session and the
//! operations on it, with no UI toolkit underneath.
//!
//! `libretune-core` does the ECU work (INI parsing, protocols, tunes,
//! AutoTune). This crate holds what an app adds on top: the open project and
//! connection, settings, background tasks, and the events that tell the UI
//! something changed. The Tauri app is a thin shell over it, and the planned
//! GPUI app will be another. The shell implements [`Host`].

pub mod available_inis;
pub mod cache_read;
pub mod definition_change;
pub mod error;
pub mod events;
pub mod find_inis;
pub mod git;
pub mod host;
pub mod hotkeys;
pub mod ini_repository;
pub mod keychain;
pub mod load_audit;
pub mod load_ini;
pub mod project_lifecycle;
pub mod project_listing;
pub mod project_mgmt;
pub mod project_misc;
pub mod settings;
pub mod signature;
pub mod state;
pub mod string_context;
pub mod temperature_units;
#[cfg(test)]
mod test_fixtures;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod ts_import;
pub mod tune_apply;
pub mod types;
pub mod update_project_ini;

pub use error::{SessionError, SessionResult};
pub use events::Event;
pub use host::Host;
pub use state::Session;
