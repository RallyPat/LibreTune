//! The app's state is a [`libretune_session::Session`]. Commands still name it
//! `AppState` while they move into `libretune-session` one by one.

pub use libretune_session::state::*;
pub use libretune_session::Session as AppState;
