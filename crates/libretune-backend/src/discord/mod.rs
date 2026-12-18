//! Discord Rich Presence: show what LibreTune is doing on the user's
//! Discord profile.
//!
//! Opt-in and local. The desktop Discord client exposes a pipe; this module
//! connects to it and hands it a `SET_ACTIVITY` frame every few seconds
//! while the status text changed. No bot, no token, no internet API.
//!
//! - [`ipc`]: the wire format and a blocking client.
//! - [`presence`]: turning live channels into the two status lines.
//! - [`task`]: the background task that owns the connection.
//! - [`control`]: the `Backend` methods the Settings dialog drives.

pub mod control;
pub mod ipc;
pub mod presence;
pub mod task;
