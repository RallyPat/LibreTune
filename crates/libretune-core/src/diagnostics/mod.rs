//! What the diagnostic loggers capture, made readable: a tooth log's
//! statistics and odd teeth, a composite or scope capture as lanes, and a
//! CAN bus's frames grouped by ID.
//!
//! The loggers themselves (commands, records) are the INI's
//! [`DiagnosticLogger`](crate::ini::diagnostic_logger::DiagnosticLogger);
//! the backend runs a capture and hands its records here.

pub mod can;
pub mod capture;
pub mod tooth;
