//! The filters an INI declares for VE Analyze, and how the session compares.
//!
//! `[VeAnalyze]` states its own filters, already resolved for the project's unit
//! system by the preprocessor:
//!
//! ```text
//! #if CELSIUS
//!      filter = minCltFilter, "Minimum CLT", coolant, <, 71,  , true
//! #else
//!      filter = minCltFilter, "Minimum CLT", coolant, <, 160, , true
//! #endif
//!      filter = accelFilter, "Accel Flag", engine, &, 16, , false
//!      filter = overrunFilter, "Overrun", pulseWidth, =, 0, , false
//! ```
//!
//! LibreTune ignored all of it and used hardcoded defaults — 160 in the Rust
//! struct, 60 in the UI — which is how a Celsius project ended up with a
//! coolant threshold above boiling that rejected every sample of a session.
//! The INI had the right number the whole time.
//!
//! Note the operators: `<` and `>` and `=` are what you would expect, but `&`
//! is a **bitmask test** against a status byte, which is how the accel and ASE
//! flags are read. A filter engine that treats `&` as equality silently accepts
//! every sample those filters exist to reject.

use crate::{Session, SessionResult};
use libretune_core::ini::{AnalysisFilter, FilterOperator};
use serde::Serialize;

/// One declared filter, plus what the session is currently doing about it.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeclaredFilter {
    /// Identifier from the INI, e.g. `minCltFilter`.
    pub name: String,
    /// Label the INI gives it, for the UI.
    pub display_name: String,
    /// Output channel it tests.
    pub channel: String,
    /// `<`, `>`, `=` or `&` (bitmask).
    pub operator: String,
    /// The value the INI declares — already unit-correct.
    pub ini_value: f64,
    /// Whether the INI lets the user change it.
    pub user_adjustable: bool,
    /// What this session is using, where the setting maps onto one of ours.
    pub session_value: Option<f64>,
    /// True when the two disagree and the INI's should probably win.
    pub differs: bool,
}

fn op_str(op: &FilterOperator) -> &'static str {
    match op {
        FilterOperator::LessThan => "<",
        FilterOperator::GreaterThan => ">",
        FilterOperator::Equal => "=",
        FilterOperator::BitwiseAnd => "&",
        _ => "?",
    }
}

/// Map an INI filter onto the session setting that implements it, if any.
///
/// Deliberately narrow: only filters LibreTune actually applies are paired up.
/// Claiming a pairing that does not exist would report agreement where the
/// filter is in truth being ignored.
fn session_value_for(
    name: &str,
    filters: &libretune_core::autotune::AutoTuneFilters,
) -> Option<f64> {
    match name {
        "minCltFilter" => Some(filters.min_clt),
        "minRPMFilter" => Some(filters.min_rpm),
        _ => None,
    }
}

impl Session {
    /// List the INI's declared VE Analyze filters against the session's settings.
    pub async fn get_declared_analyze_filters(
        &self,
        filters: Option<libretune_core::autotune::AutoTuneFilters>,
    ) -> SessionResult<Vec<DeclaredFilter>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let cfg = def
            .ve_analyze
            .as_ref()
            .ok_or("This INI declares no [VeAnalyze] section")?;

        let session = filters.unwrap_or_default();
        let out = cfg
            .filters
            .iter()
            .map(|f: &AnalysisFilter| {
                let session_value = session_value_for(&f.name, &session);
                DeclaredFilter {
                    name: f.name.clone(),
                    display_name: if f.display_name.is_empty() {
                        f.name.clone()
                    } else {
                        f.display_name.clone()
                    },
                    channel: f.channel.clone(),
                    operator: op_str(&f.operator).to_string(),
                    ini_value: f.default_value,
                    user_adjustable: f.user_adjustable,
                    session_value,
                    differs: session_value
                        .map(|v| (v - f.default_value).abs() > 0.5)
                        .unwrap_or(false),
                }
            })
            .collect();
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{autotune_session, parse, INI_SYMBOLS, TEST_INI};
    use crate::Session;
    use libretune_core::autotune::AutoTuneFilters;

    #[tokio::test]
    async fn the_ini_filters_are_listed_against_the_session_settings() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;

        let filters = session
            .get_declared_analyze_filters(Some(AutoTuneFilters {
                min_clt: 160.0,
                ..Default::default()
            }))
            .await
            .unwrap();

        let names: Vec<_> = filters.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["minCltFilter", "accelFilter", "overrunFilter"]);

        let clt = &filters[0];
        assert_eq!(clt.display_name, "Minimum CLT");
        assert_eq!(clt.channel, "coolant");
        assert_eq!(clt.operator, "<");
        assert_eq!(clt.ini_value, 71.0);
        assert!(clt.user_adjustable);
        assert_eq!(clt.session_value, Some(160.0));
        assert!(clt.differs, "160 against the INI's 71");

        // A bitmask test is reported as one, and LibreTune has no setting
        // of its own for it, so there is nothing to disagree with.
        let accel = &filters[1];
        assert_eq!(accel.operator, "&");
        assert_eq!(accel.session_value, None);
        assert!(!accel.differs);

        // A filter with no label falls back to its name.
        assert_eq!(filters[2].display_name, "overrunFilter");
        assert_eq!(filters[2].operator, "=");
    }

    #[tokio::test]
    async fn matching_settings_do_not_differ() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        let filters = session
            .get_declared_analyze_filters(Some(AutoTuneFilters {
                min_clt: 71.3,
                ..Default::default()
            }))
            .await
            .unwrap();
        assert!(!filters[0].differs, "within half a unit");
    }

    #[tokio::test]
    async fn no_definition_or_no_section_is_an_error() {
        let session = Session::for_test();
        let err = session
            .get_declared_analyze_filters(None)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Definition not loaded");

        let _symbols = INI_SYMBOLS.lock().await;
        *session.definition.lock().await = Some(parse(TEST_INI));
        let err = session
            .get_declared_analyze_filters(None)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "This INI declares no [VeAnalyze] section");
    }
}
