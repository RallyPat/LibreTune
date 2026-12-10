//! The app's state is a shared [`libretune_backend::Backend`]. Commands still
//! name it `AppState` while they move into `libretune-backend` one by one.
//!
//! It is an `Arc` so the session can start background tasks (the metrics
//! sampler, the realtime stream) that outlive the command which started them.

pub use libretune_backend::state::*;
pub use libretune_backend::Backend;

pub type AppState = std::sync::Arc<Backend>;
