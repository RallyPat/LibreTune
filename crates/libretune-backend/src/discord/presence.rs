//! Turning live channel values into the two lines of a Rich Presence.
//!
//! Pure: a channel map, the project name, and the detail level go in; the
//! `details` and `state` strings come out. Nothing here knows about Discord's
//! pipe — only about its limits.
//!
//! ## What is shown, and what never is
//!
//! The status is visible to anyone who can see the user's profile, so the
//! content is deliberately narrow. [`DetailLevel::Modest`] (the default)
//! names the project and the RPM and nothing else; [`DetailLevel::Rich`]
//! adds MAP, AFR and coolant temperature. File paths and serial port names
//! are never included — both leak a username or a machine name.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

/// Discord caps `details` and `state` at 128 bytes each and silently
/// truncates (or drops) anything longer, so the cut is made here, on a
/// character boundary.
pub const MAX_FIELD_BYTES: usize = 128;

/// How much of the live data the status shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DetailLevel {
    /// Project name and engine speed only.
    #[default]
    Modest,
    /// Project name, engine speed, load, air-fuel ratio and coolant.
    Rich,
}

impl DetailLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            DetailLevel::Modest => "modest",
            DetailLevel::Rich => "rich",
        }
    }

    /// Parse the saved setting; anything unknown is the default.
    pub fn parse(s: &str) -> Self {
        match s {
            "rich" => DetailLevel::Rich,
            _ => DetailLevel::Modest,
        }
    }
}

/// What the status says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    /// The top line: what the user is doing (Discord calls it `details`).
    pub details: String,
    /// The bottom line: the live numbers (Discord calls it `state`).
    pub state: String,
}

/// The key the first channel matching any of these names is found under.
fn pick(channels: &HashMap<String, f64>, names: &[&str]) -> Option<f64> {
    for name in names {
        if let Some(v) = channels.get(*name) {
            if v.is_finite() {
                return Some(*v);
            }
        }
    }
    // Channel names are INI-defined and case is not consistent across
    // definitions (`rpm` on Speeduino, `RPM` on some MegaSquirt INIs).
    let lower: Vec<String> = names.iter().map(|n| n.to_ascii_lowercase()).collect();
    channels
        .iter()
        .find(|(k, _)| lower.iter().any(|n| n == &k.to_ascii_lowercase()))
        .map(|(_, v)| *v)
        .filter(|v| v.is_finite())
}

/// The headline: the project name, or what stands in for one.
///
/// Demo mode closes the open project on purpose (so the demo INI is never
/// overlaid on a real tune), which would otherwise read as "No project" —
/// as if something had failed. Saying "Demo mode" instead tells a viewer
/// what the user is doing and tells the user why the name went away.
fn headline(project: Option<&str>, demo: bool) -> String {
    if demo {
        return "Demo mode".to_string();
    }
    let project = match project {
        Some(name) if !name.trim().is_empty() => name.trim().to_string(),
        _ => "No project".to_string(),
    };
    truncate(&format!("Tuning {project}"))
}

/// Build the status for the live channels.
///
/// `connected` is whether an ECU (or the simulator) is streaming: when it is
/// not, the status says so rather than showing frozen numbers. `demo` is
/// whether demo mode is on, which replaces the project in the headline.
pub fn build(
    channels: Option<&HashMap<String, f64>>,
    project: Option<&str>,
    level: DetailLevel,
    connected: bool,
    demo: bool,
) -> Status {
    let headline = headline(project, demo);

    if !connected {
        return Status {
            details: headline,
            state: "ECU disconnected".to_string(),
        };
    }

    let Some(channels) = channels else {
        return Status {
            details: headline,
            state: "ECU disconnected".to_string(),
        };
    };

    let rpm = pick(channels, &["rpm", "rpm0", "engineSpeed"]);
    let parts: Vec<String> = match level {
        DetailLevel::Modest => rpm
            .iter()
            .map(|r| format!("{} rpm", r.round() as i64))
            .collect(),
        DetailLevel::Rich => {
            let mut parts = Vec::new();
            if let Some(r) = rpm {
                parts.push(format!("{} rpm", r.round() as i64));
            }
            if let Some(map) = pick(channels, &["map", "mapkpa", "mapKpa", "engineLoad"]) {
                parts.push(format!("{map:.0} kPa"));
            }
            if let Some(afr) = pick(channels, &["afr", "lambda", "widebandAfr", "afr1"]) {
                parts.push(format!("AFR {afr:.1}"));
            }
            if let Some(clt) = pick(channels, &["clt", "coolant", "coolantTemp", "cts"]) {
                parts.push(format!("{clt:.0}°C"));
            }
            parts
        }
    };

    let state = if parts.is_empty() {
        // Connected, but nothing we recognise: say so instead of showing a
        // blank line.
        "Connected".to_string()
    } else {
        parts.join(" · ")
    };

    Status {
        details: headline,
        state: truncate(&state),
    }
}

/// Cut `s` to at most [`MAX_FIELD_BYTES`] bytes on a character boundary.
pub fn truncate(s: &str) -> String {
    if s.len() <= MAX_FIELD_BYTES {
        return s.to_string();
    }
    let mut end = MAX_FIELD_BYTES;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    // Prefer to cut at a separator than mid-word.
    let cut = s[..end].rfind(" · ").unwrap_or(end);
    s[..cut].trim_end().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channels(pairs: &[(&str, f64)]) -> HashMap<String, f64> {
        pairs.iter().map(|(k, v)| (k.to_string(), *v)).collect()
    }

    #[test]
    fn modest_shows_project_and_rpm_only() {
        let status = build(
            Some(&channels(&[("rpm", 3240.4), ("map", 85.0), ("afr", 14.2)])),
            Some("Miata NA6"),
            DetailLevel::Modest,
            true,
            false,
        );
        assert_eq!(status.details, "Tuning Miata NA6");
        assert_eq!(status.state, "3240 rpm");
    }

    #[test]
    fn rich_shows_the_live_numbers() {
        let status = build(
            Some(&channels(&[
                ("rpm", 3240.4),
                ("map", 85.2),
                ("afr", 14.23),
                ("clt", 88.6),
            ])),
            Some("Miata NA6"),
            DetailLevel::Rich,
            true,
            false,
        );
        assert_eq!(status.state, "3240 rpm · 85 kPa · AFR 14.2 · 89°C");
    }

    #[test]
    fn rich_skips_channels_that_are_absent() {
        let status = build(
            Some(&channels(&[("rpm", 900.0), ("afr", 14.9)])),
            Some("X"),
            DetailLevel::Rich,
            true,
            false,
        );
        assert_eq!(status.state, "900 rpm · AFR 14.9");
    }

    #[test]
    fn disconnected_says_so_rather_than_showing_stale_numbers() {
        let status = build(
            Some(&channels(&[("rpm", 3240.0)])),
            Some("X"),
            DetailLevel::Rich,
            false,
            false,
        );
        assert_eq!(status.state, "ECU disconnected");
        let status = build(None, Some("X"), DetailLevel::Modest, false, false);
        assert_eq!(status.state, "ECU disconnected");
    }

    #[test]
    fn connected_with_nothing_recognised_is_not_blank() {
        let status = build(
            Some(&channels(&[])),
            Some("X"),
            DetailLevel::Rich,
            true,
            false,
        );
        assert_eq!(status.state, "Connected");
        let status = build(
            Some(&channels(&[("wbo", 2.1)])),
            Some("X"),
            DetailLevel::Modest,
            true,
            false,
        );
        assert_eq!(status.state, "Connected");
    }

    #[test]
    fn channel_names_match_case_insensitively() {
        let status = build(
            Some(&channels(&[("RPM", 1200.0)])),
            Some("X"),
            DetailLevel::Modest,
            true,
            false,
        );
        assert_eq!(status.state, "1200 rpm");
    }

    #[test]
    fn no_project_is_named_as_such() {
        assert_eq!(
            build(None, None, DetailLevel::Modest, false, false).details,
            "Tuning No project"
        );
        assert_eq!(
            build(None, Some("  "), DetailLevel::Modest, false, false).details,
            "Tuning No project"
        );
    }

    /// Demo mode closes the open project by design, so with it on the
    /// headline must name the demo rather than read as a missing project —
    /// even if a project name were somehow still in the snapshot.
    #[test]
    fn demo_mode_replaces_the_project_in_the_headline() {
        // Disconnected demo: no channels yet, so the state line says so.
        let status = build(None, None, DetailLevel::Modest, false, true);
        assert_eq!(status.details, "Demo mode");
        assert_eq!(status.state, "ECU disconnected");

        let status = build(
            Some(&channels(&[("rpm", 850.0)])),
            None,
            DetailLevel::Rich,
            true,
            true,
        );
        assert_eq!(status.details, "Demo mode");
        assert_eq!(status.state, "850 rpm");

        let status = build(None, Some("Stale Name"), DetailLevel::Modest, true, true);
        assert_eq!(
            status.details, "Demo mode",
            "a leftover project name never leaks through"
        );
    }

    #[test]
    fn long_fields_are_cut_to_the_byte_cap_on_a_boundary() {
        let long_name = "Nürburgring".repeat(20);
        let status = build(None, Some(&long_name), DetailLevel::Modest, false, false);
        assert!(status.details.len() <= MAX_FIELD_BYTES);
        assert!(status.details.is_char_boundary(status.details.len()));
        assert!(!status.details.contains('\u{FFFD}'));
    }

    #[test]
    fn a_long_state_is_cut_at_a_separator_when_it_can() {
        let mut many = Vec::new();
        for i in 0..20 {
            many.push((format!("x{i}"), 1.0));
        }
        let state = "word · ".repeat(40);
        assert!(truncate(&state).len() <= MAX_FIELD_BYTES);
        assert!(truncate(&state).ends_with("word"));
    }

    #[test]
    fn detail_level_round_trips_through_its_setting_value() {
        assert_eq!(DetailLevel::parse("rich"), DetailLevel::Rich);
        assert_eq!(DetailLevel::parse("modest"), DetailLevel::Modest);
        assert_eq!(DetailLevel::parse("anything else"), DetailLevel::Modest);
        assert_eq!(DetailLevel::Rich.as_str(), "rich");
        assert_eq!(
            serde_json::to_string(&DetailLevel::Modest).unwrap(),
            "\"modest\""
        );
    }
}
