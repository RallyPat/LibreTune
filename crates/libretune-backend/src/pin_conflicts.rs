//! Pin assignment conflict checks (pre-burn / before pin constant writes).

use crate::cache_read::read_constant_from_cache_or_tune;
use crate::{Backend, BackendResult};
use libretune_core::ini::expression::{evaluate, Parser};
use libretune_core::ini::{Constant, DialogComponent, EcuDefinition};
use libretune_core::pin_conflict::{
    conflict_if_assigning, detect_pin_conflicts, pins_in_use, PinConflictReport,
};
use libretune_core::tune::TuneFile;
use std::collections::{BTreeMap, HashMap};

/// Constants the INI itself says are switched off, and whose pin therefore
/// means nothing.
///
/// A pin selector holds a value whether or not its feature is enabled, and the
/// unused ones sit on defaults that collide by construction: on a stock
/// Speeduino tune the sixteen `Auxin*` selectors share two analog pins, and
/// `knock_pin` sits on the same pin as `ignBypassPin` while knock detection is
/// off. Reporting those as conflicts made the pre-burn check cry wolf on every
/// burn of an unmodified tune — which teaches people to click through the one
/// warning that might be real.
///
/// The INI already knows: each pin field carries the condition under which it
/// applies (`field = "Knock Pin", knock_pin, { knock_mode }`). A constant whose
/// condition evaluates false is not claiming its pin.
///
/// An unparseable or unevaluatable condition keeps the constant in the scan:
/// a missed conflict is worse than a spurious one.
fn disabled_pin_constants(def: &EcuDefinition, tune: Option<&TuneFile>) -> HashMap<String, bool> {
    let context = crate::string_context::numeric_context_from_tune_def(tune, Some(def));
    let mut out = HashMap::new();

    for dialog in def.dialogs.values() {
        for component in &dialog.components {
            let DialogComponent::Field {
                name,
                visibility_condition,
                enabled_condition,
                ..
            } = component
            else {
                continue;
            };
            let Some(cond) = enabled_condition.as_ref().or(visibility_condition.as_ref()) else {
                continue;
            };
            let enabled = Parser::new(cond)
                .parse()
                .ok()
                .and_then(|expr| evaluate(&expr, &context, None).ok())
                .map(|v| v.as_bool())
                .unwrap_or(true);
            // A constant can appear in more than one dialog; enabled anywhere
            // means it is live.
            *out.entry(name.clone()).or_insert(false) |= enabled;
        }
    }

    out
}

/// Scan the loaded tune for pins claimed by more than one constant.
pub async fn scan_pin_conflicts(state: &crate::Backend) -> Result<PinConflictReport, String> {
    scan_pins(state, |def, value| detect_pin_conflicts(def, value)).await
}

/// Every pin the loaded tune assigns, with the constants assigned to it.
pub async fn scan_pins_in_use(
    state: &crate::Backend,
) -> Result<BTreeMap<String, Vec<String>>, String> {
    scan_pins(state, |def, value| pins_in_use(def, value)).await
}

/// Run `scan` over the loaded tune's pins, leaving out switched-off features.
async fn scan_pins<R>(
    state: &crate::Backend,
    scan: impl FnOnce(&EcuDefinition, &mut dyn FnMut(&str, &Constant) -> Option<usize>) -> R,
) -> Result<R, String> {
    let def_guard = state.definition.lock().await;
    let def = def_guard.as_ref().ok_or("Definition not loaded")?;
    let cache_guard = state.tune_cache.lock().await;
    let tune_guard = state.current_tune.lock().await;
    let endianness = def.endianness;
    let live = disabled_pin_constants(def, tune_guard.as_ref());

    Ok(scan(def, &mut |name, constant| {
        // `None` drops the constant from the scan entirely.
        if live.get(name) == Some(&false) {
            return None;
        }
        let v = read_constant_from_cache_or_tune(
            name,
            constant,
            endianness,
            tune_guard.as_ref(),
            cache_guard.as_ref(),
        );
        Some(v as usize)
    }))
}

/// Shared helper: reject assigning `name` to bits index `value` when that pin is taken.
pub async fn deny_if_pin_conflict(
    state: &crate::Backend,
    name: &str,
    value: f64,
) -> Result<(), String> {
    match pin_conflict_warning(state, name, value).await {
        Some(w) => Err(w),
        None => Ok(()),
    }
}

/// Non-blocking variant of [`deny_if_pin_conflict`]: returns the pin
/// conflict (if any) as a human-readable warning instead of an error. Used
/// by the AI proposal queue, where a risky-but-reviewable proposal is
/// surfaced with a warning rather than silently dropped.
pub async fn pin_conflict_warning(
    state: &crate::Backend,
    name: &str,
    value: f64,
) -> Option<String> {
    let def_guard = state.definition.lock().await;
    let def = def_guard.as_ref().ok_or("Definition not loaded").ok()?;
    let cache_guard = state.tune_cache.lock().await;
    let tune_guard = state.current_tune.lock().await;
    let endianness = def.endianness;
    let new_index = value as usize;
    let live = disabled_pin_constants(def, tune_guard.as_ref());

    let conflict = conflict_if_assigning(def, name, new_index, |other_name, constant| {
        if other_name == name {
            return None;
        }
        // A switched-off feature does not hold its pin against a new
        // assignment, for the same reason it is not a conflict at burn time.
        if live.get(other_name) == Some(&false) {
            return None;
        }
        let v = read_constant_from_cache_or_tune(
            other_name,
            constant,
            endianness,
            tune_guard.as_ref(),
            cache_guard.as_ref(),
        );
        Some(v as usize)
    })?;

    Some(format!(
        "Pin '{}' is already used by {}. Clear that assignment first.",
        conflict.pin_label,
        conflict
            .constants
            .iter()
            .filter(|c| c.as_str() != name)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ")
    ))
}

impl Backend {
    /// Scan the loaded tune for pins claimed by more than one constant.
    pub async fn check_pin_conflicts(&self) -> BackendResult<PinConflictReport> {
        Ok(scan_pin_conflicts(self).await?)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use libretune_core::ini::{Constant, DataType, DialogDefinition, Shape};

    fn pin_const(name: &str) -> Constant {
        let mut c = Constant::new(name, 0, 0, DataType::Bits);
        c.shape = Shape::Scalar;
        c.bit_position = Some(0);
        c.bit_size = Some(8);
        c.bit_options = ["Board Default", "INVALID", "3", "4"]
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        c
    }

    fn field(name: &str, cond: Option<&str>) -> DialogComponent {
        DialogComponent::Field {
            label: name.to_string(),
            name: name.to_string(),
            visibility_condition: None,
            enabled_condition: cond.map(|c| c.to_string()),
        }
    }

    /// `knock_pin` and `ignBypassPin` both sit on pin 3 in a stock Speeduino
    /// tune, and the INI gates the knock field on `{ knock_mode }`. With knock
    /// off that is not a conflict — reporting it made every burn of an
    /// unmodified tune raise a warning, which is how a real one gets clicked
    /// through.
    #[test]
    fn a_switched_off_feature_does_not_claim_its_pin() {
        let mut def = EcuDefinition::default();
        for n in ["knock_pin", "ignBypassPin"] {
            def.constants.insert(n.to_string(), pin_const(n));
        }
        def.dialogs.insert(
            "ignitionSettings".to_string(),
            DialogDefinition {
                name: "ignitionSettings".to_string(),
                title: "Ignition".to_string(),
                components: vec![
                    field("knock_pin", Some("knock_mode")),
                    field("ignBypassPin", None),
                ],
                layout_hint: None,
                topic_help: None,
            },
        );

        // knock_mode absent from the tune => 0 => the field is off.
        let live = disabled_pin_constants(&def, None);
        assert_eq!(live.get("knock_pin"), Some(&false));

        let report = detect_pin_conflicts(&def, |name, _| {
            if live.get(name) == Some(&false) {
                return None;
            }
            Some(2usize) // both would select pin "3"
        });
        assert!(
            !report.has_conflicts(),
            "gated-off pin must not conflict: {}",
            report.summary()
        );
    }

    /// The gate must not swallow real conflicts: an ungated pin field still
    /// collides, and a condition that cannot be evaluated keeps its constant
    /// in the scan rather than silently dropping it.
    #[test]
    fn live_and_unparseable_fields_still_conflict() {
        let mut def = EcuDefinition::default();
        for n in ["fuelPumpPin", "fanPin"] {
            def.constants.insert(n.to_string(), pin_const(n));
        }
        def.dialogs.insert(
            "outputs".to_string(),
            DialogDefinition {
                name: "outputs".to_string(),
                title: "Outputs".to_string(),
                components: vec![
                    field("fuelPumpPin", Some("!@#$ not an expression")),
                    field("fanPin", None),
                ],
                layout_hint: None,
                topic_help: None,
            },
        );

        let live = disabled_pin_constants(&def, None);
        assert_ne!(
            live.get("fuelPumpPin"),
            Some(&false),
            "an unevaluatable condition must not disable the check"
        );

        let report = detect_pin_conflicts(&def, |name, _| {
            if live.get(name) == Some(&false) {
                return None;
            }
            Some(2usize)
        });
        assert!(report.has_conflicts(), "a real conflict must still fire");
    }

    /// A session whose INI has the fuel pump, fan and knock pins, the knock
    /// field gated on `knock_mode`, and a tune putting all three on pin "3".
    pub(crate) async fn session_with_pins(knock_mode: f64) -> crate::Backend {
        use libretune_core::tune::{TuneFile, TuneValue};
        let mut def = EcuDefinition::default();
        for n in ["fuelPumpPin", "fanPin", "knock_pin"] {
            def.constants.insert(n.to_string(), pin_const(n));
        }
        def.dialogs.insert(
            "outputs".to_string(),
            DialogDefinition {
                name: "outputs".to_string(),
                title: "Outputs".to_string(),
                components: vec![
                    field("fuelPumpPin", None),
                    field("fanPin", None),
                    field("knock_pin", Some("knock_mode")),
                ],
                layout_hint: None,
                topic_help: None,
            },
        );
        let mut tune = TuneFile::new("pins");
        for n in ["fuelPumpPin", "fanPin", "knock_pin"] {
            tune.constants.insert(n.into(), TuneValue::Scalar(2.0));
        }
        tune.constants
            .insert("knock_mode".into(), TuneValue::Scalar(knock_mode));
        let session = crate::Backend::for_test();
        *session.definition.lock().await = Some(def);
        *session.current_tune.lock().await = Some(tune);
        session
    }

    fn conflicting(report: &PinConflictReport) -> Vec<Vec<String>> {
        let mut sets: Vec<Vec<String>> = report
            .conflicts
            .iter()
            .map(|c| {
                let mut names = c.constants.clone();
                names.sort();
                names
            })
            .collect();
        sets.sort();
        sets
    }

    #[tokio::test]
    async fn the_pre_burn_check_finds_pins_used_twice() {
        let report = session_with_pins(1.0)
            .await
            .check_pin_conflicts()
            .await
            .unwrap();
        assert_eq!(
            conflicting(&report),
            [["fanPin", "fuelPumpPin", "knock_pin"]]
        );

        // Knock detection off: its pin is not claimed.
        let report = session_with_pins(0.0)
            .await
            .check_pin_conflicts()
            .await
            .unwrap();
        assert_eq!(conflicting(&report), [["fanPin", "fuelPumpPin"]]);
    }

    #[tokio::test]
    async fn assigning_a_taken_pin_is_refused_with_who_holds_it() {
        let session = session_with_pins(0.0).await;
        let err = deny_if_pin_conflict(&session, "fanPin", 2.0)
            .await
            .unwrap_err();
        assert!(
            err.contains("Pin '3'") && err.contains("fuelPumpPin"),
            "{err}"
        );
        assert!(
            !err.contains("knock_pin"),
            "a switched-off feature holds no pin: {err}"
        );

        // A free pin, and "Board Default", are fine.
        assert!(deny_if_pin_conflict(&session, "fanPin", 3.0).await.is_ok());
        assert!(deny_if_pin_conflict(&session, "fanPin", 0.0).await.is_ok());
    }

    #[tokio::test]
    async fn with_no_definition_there_is_nothing_to_check() {
        let session = crate::Backend::for_test();
        assert!(session.check_pin_conflicts().await.is_err());
        assert_eq!(pin_conflict_warning(&session, "fanPin", 2.0).await, None);
    }
}
