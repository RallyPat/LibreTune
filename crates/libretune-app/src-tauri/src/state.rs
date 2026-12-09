//! The app's state is a shared [`libretune_session::Session`]. Commands still
//! name it `AppState` while they move into `libretune-session` one by one.
//!
//! It is an `Arc` so the session can start background tasks (the metrics
//! sampler, the realtime stream) that outlive the command which started them.

pub use libretune_session::state::*;
pub use libretune_session::Session;

pub type AppState = std::sync::Arc<Session>;
