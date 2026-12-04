//! Events a session sends to the UI.
//!
//! Each variant is one event the Tauri frontend listens for. [`Event::name`]
//! and [`Event::payload`] are exactly what the frontend has always received,
//! so the Tauri shell forwards them unchanged; the GPUI shell will match on
//! the variants instead. Variants are added as the code that sends them moves
//! into this crate.

use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    /// The hotkey bindings in the settings changed.
    HotkeysChanged,
    /// A project finished loading; how many problems its audit found.
    LoadAudit(LoadAuditSummary),
}

/// How many problems the project-load audit found.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LoadAuditSummary {
    pub errors: usize,
    pub warnings: usize,
}

impl Event {
    /// The event name the frontend listens on.
    pub fn name(&self) -> &'static str {
        match self {
            Event::HotkeysChanged => "settings:hotkeys_changed",
            Event::LoadAudit(_) => "project:load_audit",
        }
    }

    /// The event's payload as the frontend receives it.
    pub fn payload(&self) -> Value {
        match self {
            Event::HotkeysChanged => Value::Null,
            Event::LoadAudit(summary) => to_value(summary),
        }
    }
}

fn to_value(payload: &impl Serialize) -> Value {
    // Payloads are plain structs of numbers and strings; serialising them
    // cannot fail.
    serde_json::to_value(payload).unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The frontend's `listen(...)` calls depend on these exact names and
    /// payload shapes.
    #[test]
    fn events_keep_the_names_and_payloads_the_frontend_listens_for() {
        let cases = [
            (
                Event::HotkeysChanged,
                "settings:hotkeys_changed",
                json!(null),
            ),
            (
                Event::LoadAudit(LoadAuditSummary {
                    errors: 2,
                    warnings: 5,
                }),
                "project:load_audit",
                json!({ "errors": 2, "warnings": 5 }),
            ),
        ];
        for (event, name, payload) in cases {
            assert_eq!(event.name(), name);
            assert_eq!(event.payload(), payload, "{name}");
        }
    }
}
