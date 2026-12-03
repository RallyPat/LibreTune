//! Problems found while loading a project, for the user to review.
//!
//! Registered TS ends a project load with "There were N errors and M warnings
//! during Project load. Would you like to review them now?" and lists each one
//! with the INI file, line and text it came from. LibreTune collects the same
//! kind of list: the INI parser records what it could not read or had to
//! interpret (see [`crate::ini::EcuDefinition::load_issues`]), and
//! [`tune_issues`] adds what the tune holds that the INI does not expect.

use serde::{Deserialize, Serialize};

use crate::ini::EcuDefinition;
use crate::tune::{values_outside_range, TuneFile};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    /// Something the definition or tune declares could not be used.
    Error,
    /// Loaded, but not exactly as written; worth a look.
    Warning,
}

/// Where in an INI an issue comes from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceLocation {
    /// File name as parsed (an `#include`d file names itself).
    pub file: String,
    /// 1-based line number.
    pub line: usize,
    /// The line as written, trimmed.
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoadIssue {
    pub severity: Severity,
    pub message: String,
    pub location: Option<SourceLocation>,
}

impl LoadIssue {
    pub fn error(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            message: message.into(),
            location: None,
        }
    }

    pub fn warning(message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            message: message.into(),
            location: None,
        }
    }

    pub fn at(mut self, location: SourceLocation) -> Self {
        self.location = Some(location);
        self
    }
}

/// `(errors, warnings)` in `issues`.
pub fn counts(issues: &[LoadIssue]) -> (usize, usize) {
    let errors = issues
        .iter()
        .filter(|i| i.severity == Severity::Error)
        .count();
    (errors, issues.len() - errors)
}

/// Issues with a tune as loaded against `def`: values outside the INI's limits
/// (kept as saved, as registered TS keeps them).
pub fn tune_issues(def: &EcuDefinition, tune: &TuneFile) -> Vec<LoadIssue> {
    values_outside_range(def, tune)
        .into_iter()
        .map(|v| {
            let units = def
                .constants
                .get(&v.name)
                .map(|c| c.units.trim())
                .filter(|u| !u.is_empty())
                .map(|u| format!(" {u}"))
                .unwrap_or_default();
            let range = format!("{} to {}{units}", v.min, v.max);
            let message = if v.cells == 1
                && def
                    .constants
                    .get(&v.name)
                    .is_some_and(|c| matches!(c.shape, crate::ini::Shape::Scalar))
            {
                format!(
                    "{} = {} is outside its INI range ({range}); kept as saved",
                    v.name, v.value
                )
            } else {
                format!(
                    "{}: {} cell(s) outside its INI range ({range}), furthest {}; kept as saved",
                    v.name, v.cells, v.value
                )
            };
            LoadIssue::warning(message)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tune::TuneValue;

    fn issues(ini: &str) -> Vec<LoadIssue> {
        EcuDefinition::from_str(ini).unwrap().load_issues
    }

    /// Registered TS reports `pinLayout` (Speeduino 202103 line 256, 132 of
    /// 256 options) with its file, line and text; it does not report narrower
    /// fields such as `displayB1` (8 options of 16).
    #[test]
    fn a_byte_wide_bits_field_with_few_options_is_a_warning_with_its_line() {
        let found = issues(concat!(
            "[Constants]\n",
            "page = 1\n",
            "      pinLayout     = bits,   U08,      15, [0:7],  \"INVALID\", \"Speeduino v0.2\", \"Speeduino v0.3\"\n",
            "      displayB1   = bits,   U08,   2, [0:3], \"RPM\", \"PW\", \"Fuel\", \"Gego\", \"Gair\", \"Gwarm\", \"Gbaro\", \"Gammae\"\n",
        ));
        assert_eq!(counts(&found), (0, 1));
        assert_eq!(
            found[0].message,
            "bits constant pinLayout has 3 options for 256 possible values; the rest show as numbers"
        );
        let at = found[0].location.as_ref().unwrap();
        assert_eq!((at.file.as_str(), at.line), ("<ini>", 3));
        assert!(at.text.starts_with("pinLayout     = bits,"));
    }

    /// Every rusEFI and FOME INI sets this in `[TunerStudio]`.
    #[test]
    fn ignore_missing_bit_options_turns_the_warning_off() {
        let found = issues(concat!(
            "[TunerStudio]\n",
            "\tignoreMissingBitOptions = true\n",
            "[Constants]\n",
            "page = 1\n",
            "\tcanTxPin = bits, U16, 60, [0:8], \"NONE\", \"INVALID\", \"PA0\"\n",
        ));
        assert!(found.is_empty(), "{found:?}");
    }

    #[test]
    fn a_constant_that_cannot_be_read_is_an_error() {
        let found = issues(concat!(
            "[Constants]\n",
            "page = 1\n",
            "  blockingFactor = 2048\n",
            "  broken = scalar, U08\n",
        ));
        assert_eq!(
            counts(&found),
            (1, 0),
            "a protocol setting is not a constant"
        );
        assert_eq!(
            found[0].message,
            "could not read constant broken; it is left out"
        );
        assert_eq!(found[0].location.as_ref().unwrap().line, 4);
    }

    #[test]
    fn out_of_range_tune_values_are_reported_as_warnings() {
        // Speeduino 202103, verbatim; the value from a TS-saved tune.
        let def = EcuDefinition::from_str(concat!(
            "[Constants]\n",
            "page = 6\n",
            "      knock_threshold     = scalar, U08,      94,      \"Volts\",    0.1,    0.0,  0.0,  5.0,          1\n",
            "page = 9\n",
            "      candID          = array,    U16,   90,  [  8], \"\",         1.0,     0.0,   0.0,    255.0,      0\n",
        ))
        .unwrap();
        let mut tune = TuneFile::new("speeduino 202103");
        tune.constants
            .insert("knock_threshold".into(), TuneValue::Scalar(7.5));
        tune.constants
            .insert("candID".into(), TuneValue::Array(vec![15711.0, 0.0]));

        let issues = tune_issues(&def, &tune);

        assert_eq!(counts(&issues), (0, 2));
        assert_eq!(
            issues[1].message,
            "knock_threshold = 7.5 is outside its INI range (0 to 5 Volts); kept as saved"
        );
        assert_eq!(
            issues[0].message,
            "candID: 1 cell(s) outside its INI range (0 to 255), furthest 15711; kept as saved"
        );
    }
}
