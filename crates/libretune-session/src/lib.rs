//! LibreTune's application layer: the state of a running session and the
//! operations on it, with no UI toolkit underneath.
//!
//! `libretune-core` does the ECU work (INI parsing, protocols, tunes,
//! AutoTune). This crate holds what an app adds on top: the open project and
//! connection, settings, background tasks, and the events that tell the UI
//! something changed. The Tauri app is a thin shell over it, and the planned
//! GPUI app will be another. The shell implements [`Host`].

pub mod error;
pub mod events;
pub mod git;
pub mod host;
pub mod hotkeys;
pub mod keychain;
pub mod load_audit;
pub mod settings;
pub mod state;
#[cfg(feature = "test-support")]
pub mod testing;

pub use error::{SessionError, SessionResult};
pub use events::Event;
pub use host::Host;
pub use state::Session;
