//! TPS calibration commands.
//!
//! Unlike the AFR/thermistor calibrations (which live in Speeduino's
//! dedicated calibration space and go through the `t` protocol), TPS min/max
//! are ordinary tune-page constants — `tpsMin`/`tpsMax` on Speeduino, U08
//! "ADC" units, range 0–255. The calibration flow is a live capture: with
//! ignition on and engine off, sweep the throttle while watching the raw
//! `tpsADC` output channel, capture the closed/WOT endpoints, then write the
//! two constants through the normal constant-write path (which already
//! handles tune state, ECU RAM sync, and burn semantics).
//!
//! All names are resolved from the loaded INI with fallbacks; when an INI
//! declares none of them the dialog explains that there is nowhere to write
//! rather than guessing at an offset.

use crate::{Backend, BackendResult};

/// What the dialog needs to run a TPS calibration against the loaded INI.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TpsCalibrationInfo {
    /// Name of the raw TPS ADC output channel, when the INI declares one
    /// (Speeduino: `tpsADC`). Null when absent — manual entry mode.
    pub adc_channel: Option<String>,
    /// Name of the closed-throttle constant (`tpsMin` on Speeduino).
    pub min_constant: Option<String>,
    /// Name of the full-throttle constant (`tpsMax` on Speeduino).
    pub max_constant: Option<String>,
    /// Currently stored endpoint values, as a baseline for the dialog.
    pub current_min: Option<f64>,
    pub current_max: Option<f64>,
    /// The INI-declared valid range for both constants (ADC counts).
    pub min_allowed: f64,
    pub max_allowed: f64,
    /// Units label from the INI ("ADC" on Speeduino) for display.
    pub units: Option<String>,
}

/// Candidate names, Speeduino first. MegaSquirt-family INIs declare
/// variations; anything unmatched degrades to manual entry.
const ADC_CHANNEL_CANDIDATES: [&str; 4] = ["tpsADC", "tpsAdc", "tpsRaw", "tps"];
const MIN_CONSTANT_CANDIDATES: [&str; 3] = ["tpsMin", "tpsMinValue", "tpsmin"];
const MAX_CONSTANT_CANDIDATES: [&str; 3] = ["tpsMax", "tpsMaxValue", "tpsmax"];

/// Below this many ADC counts between closed and WOT the sensor is presumed
/// miswired or not sweeping; a healthy one covers nearly the full range.
const MIN_HEALTHY_SPAN: f64 = 20.0;

/// Validate a captured pair against the INI's declared range and the sensor
/// sanity rules. Shared by the write command and unit tests.
fn validate_span(
    min_value: f64,
    max_value: f64,
    min_allowed: f64,
    max_allowed: f64,
) -> Result<(), String> {
    for (label, v) in [("Closed-throttle", min_value), ("Full-throttle", max_value)] {
        if !v.is_finite() {
            return Err(format!("{label} value is not a number."));
        }
        if v < min_allowed || v > max_allowed {
            return Err(format!(
                "{label} ADC ({v:.0}) is outside the INI's allowed range \
                 {min_allowed:.0}–{max_allowed:.0}."
            ));
        }
    }
    if min_value >= max_value {
        return Err(format!(
            "Closed-throttle ADC ({min_value:.0}) must be below full-throttle ADC ({max_value:.0}). \
             If the sensor reads backwards, swap which capture is which."
        ));
    }
    let span = max_value - min_value;
    if span < MIN_HEALTHY_SPAN {
        return Err(format!(
            "TPS span is only {span:.0} ADC counts — a healthy sensor sweeps nearly the full \
             range. Check the sensor wiring/signal before saving."
        ));
    }
    Ok(())
}

impl Backend {
    /// Resolve the INI-declared names and current values for the TPS calibration
    /// dialog. Read-only; reads current values from the loaded tune (already
    /// synced while connected), so no extra ECU traffic.
    pub async fn get_tps_calibration_info(&self) -> BackendResult<TpsCalibrationInfo> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let adc_channel = ADC_CHANNEL_CANDIDATES
            .iter()
            .copied()
            .find(|c| def.output_channels.contains_key(*c))
            .map(|c| c.to_string());

        // The cache before the tune, as every edit takes them.
        let cache_guard = self.tune_cache.lock().await;
        let tune_guard = self.current_tune.lock().await;
        let read_scalar = |name: &str| -> Option<f64> {
            let named = tune_guard
                .as_ref()
                .and_then(|t| t.get_value(name))
                .and_then(|v| match v {
                    libretune_core::tune::TuneValue::Scalar(f) => Some(*f),
                    libretune_core::tune::TuneValue::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
                    _ => None,
                });
            // Tunes kept as page bytes (and the demo) carry no named value:
            // read the constant from its loaded page instead.
            named.or_else(|| {
                let constant = def.constants.get(name)?;
                let cache = cache_guard.as_ref()?;
                cache.get_page(constant.page)?;
                Some(crate::cache_read::read_constant_from_cache(
                    constant,
                    def.endianness,
                    cache,
                ))
            })
        };

        let min_constant = MIN_CONSTANT_CANDIDATES
            .iter()
            .copied()
            .find(|c| def.constants.contains_key(*c))
            .map(|c| c.to_string());
        let max_constant = MAX_CONSTANT_CANDIDATES
            .iter()
            .copied()
            .find(|c| def.constants.contains_key(*c))
            .map(|c| c.to_string());

        // Both constants share the same ADC span on every INI that declares
        // them; take the declared range from whichever resolved.
        let declared = min_constant
            .as_ref()
            .or(max_constant.as_ref())
            .and_then(|n| def.constants.get(n));
        let (min_allowed, max_allowed) = declared.map(|c| (c.min, c.max)).unwrap_or((0.0, 255.0));
        let units = declared.map(|c| c.units.clone()).filter(|u| !u.is_empty());

        let current_min = min_constant.as_deref().and_then(read_scalar);
        let current_max = max_constant.as_deref().and_then(read_scalar);

        Ok(TpsCalibrationInfo {
            adc_channel,
            min_constant,
            max_constant,
            current_min,
            current_max,
            min_allowed,
            max_allowed,
            units,
        })
    }

    /// Write the captured endpoints. Sanity is checked here as well as in the
    /// dialog, so a stale UI can never write an inverted or implausible span.
    /// Goes through `update_constant_internal` — the same path a manual field
    /// edit uses.
    pub async fn write_tps_calibration(
        &self,
        min_constant: String,
        min_value: f64,
        max_constant: String,
        max_value: f64,
    ) -> BackendResult<()> {
        // Range comes from the INI for whichever constant was named, so the
        // backend never trusts a range the frontend computed.
        let (min_allowed, max_allowed) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let declared = def
                .constants
                .get(&min_constant)
                .or_else(|| def.constants.get(&max_constant))
                .ok_or_else(|| {
                    format!("Neither '{min_constant}' nor '{max_constant}' is declared by this INI")
                })?;
            (declared.min, declared.max)
        };
        validate_span(min_value, max_value, min_allowed, max_allowed)?;

        // Both, also when the ECU misses the first: a new low end with the
        // old high one is no span at all.
        let mut both = crate::ecu_write::Together::default();
        for (name, value) in [(min_constant, min_value), (max_constant, max_value)] {
            both.step(
                crate::constant_update::update_constant_internal(self, name, value.round()).await,
            )?;
        }
        Ok(both.done(self).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_a_normal_sweep() {
        assert!(validate_span(0.0, 252.0, 0.0, 255.0).is_ok());
    }

    #[test]
    fn rejects_an_inverted_span() {
        let err = validate_span(200.0, 10.0, 0.0, 255.0).unwrap_err();
        assert!(err.contains("must be below"), "{err}");
    }

    #[test]
    fn rejects_a_too_narrow_span() {
        let err = validate_span(100.0, 110.0, 0.0, 255.0).unwrap_err();
        assert!(err.contains("only"), "{err}");
    }

    #[test]
    fn rejects_values_outside_the_ini_range() {
        let err = validate_span(-5.0, 200.0, 0.0, 255.0).unwrap_err();
        assert!(err.contains("outside the INI's allowed range"), "{err}");
        assert!(validate_span(0.0, 300.0, 0.0, 255.0).is_err());
    }

    #[test]
    fn rejects_non_finite_input() {
        assert!(validate_span(f64::NAN, 200.0, 0.0, 255.0).is_err());
        assert!(validate_span(0.0, f64::INFINITY, 0.0, 255.0).is_err());
    }

    use crate::test_fixtures::{
        connect_simulator, ecu_page, parse, CALIBRATION_INI, INI_SYMBOLS, TEST_INI,
    };
    use libretune_core::tune::{TuneFile, TuneValue};
    use std::sync::Arc;

    fn message<T>(result: crate::BackendResult<T>) -> String {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(e) => e.to_string(),
        }
    }

    #[tokio::test]
    async fn the_info_names_the_ini_s_channel_and_constants_and_the_tune_s_values() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        *session.definition.lock().await = Some(parse(CALIBRATION_INI));

        let info = session.get_tps_calibration_info().await.unwrap();
        assert_eq!(info.adc_channel.as_deref(), Some("tpsADC"));
        assert_eq!(info.min_constant.as_deref(), Some("tpsMin"));
        assert_eq!(info.max_constant.as_deref(), Some("tpsMax"));
        assert_eq!((info.min_allowed, info.max_allowed), (0.0, 250.0));
        assert_eq!(info.units.as_deref(), Some("ADC"));
        assert_eq!(
            (info.current_min, info.current_max),
            (None, None),
            "no tune"
        );

        let mut tune = TuneFile::new("calibration test 1");
        tune.constants
            .insert("tpsMin".into(), TuneValue::Scalar(31.0));
        tune.constants
            .insert("tpsMax".into(), TuneValue::Bool(true));
        *session.current_tune.lock().await = Some(tune);
        let info = session.get_tps_calibration_info().await.unwrap();
        assert_eq!(
            (info.current_min, info.current_max),
            (Some(31.0), Some(1.0))
        );

        // Without named values, a loaded page gives them.
        *session.current_tune.lock().await = None;
        let def = parse(CALIBRATION_INI);
        let min = def.constants["tpsMin"].clone();
        let mut cache = libretune_core::tune::TuneCache::from_definition(&def);
        let mut page = vec![0u8; 4096];
        page[min.offset as usize] = 42;
        cache.load_page(min.page, page);
        *session.tune_cache.lock().await = Some(cache);
        let info = session.get_tps_calibration_info().await.unwrap();
        assert_eq!(info.current_min, Some(42.0));
        *session.tune_cache.lock().await = None;

        // An INI with none of these gets the byte range and no names.
        *session.definition.lock().await = Some(parse(TEST_INI));
        let info = session.get_tps_calibration_info().await.unwrap();
        assert_eq!(info.adc_channel, None);
        assert_eq!(info.min_constant, None);
        assert_eq!((info.min_allowed, info.max_allowed), (0.0, 255.0));
        assert_eq!(info.units, None);

        assert_eq!(
            message(Backend::for_test().get_tps_calibration_info().await),
            "Definition not loaded"
        );
    }

    #[tokio::test]
    async fn a_capture_is_checked_then_written_to_the_ecu_rounded() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        *session.definition.lock().await = Some(parse(CALIBRATION_INI));
        let _simulator = connect_simulator(&session).await;

        session
            .write_tps_calibration("tpsMin".into(), 30.4, "tpsMax".into(), 219.6)
            .await
            .unwrap();
        assert_eq!(ecu_page(&session, 0).await[..2], [30, 220]);

        let refused = message(
            session
                .write_tps_calibration("tpsMin".into(), 30.0, "tpsMax".into(), 251.0)
                .await,
        );
        assert!(
            refused.contains("outside the INI's allowed range 0–250"),
            "{refused}"
        );
        assert_eq!(
            message(
                session
                    .write_tps_calibration("a".into(), 30.0, "b".into(), 200.0)
                    .await
            ),
            "Neither 'a' nor 'b' is declared by this INI"
        );
        assert_eq!(ecu_page(&session, 0).await[..2], [30, 220], "unchanged");
        session.disconnect_ecu().await.unwrap();

        assert_eq!(
            message(
                Backend::for_test()
                    .write_tps_calibration("tpsMin".into(), 30.0, "tpsMax".into(), 200.0)
                    .await
            ),
            "Definition not loaded"
        );
    }

    /// Half of it would be the new low end with the old high one.
    #[tokio::test]
    async fn both_ends_are_kept_when_the_ecu_misses_the_first() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        let def = parse(CALIBRATION_INI);
        *session.tune_cache.lock().await =
            Some(libretune_core::tune::TuneCache::from_definition(&def));
        *session.definition.lock().await = Some(def);
        let ecu = connect_simulator(&session).await;
        session.sync_ecu_data().await.unwrap();
        ecu.set_link_dropped(true);

        let err = message(
            session
                .write_tps_calibration("tpsMin".into(), 210.0, "tpsMax".into(), 250.0)
                .await,
        );

        assert!(crate::ecu_write::kept(&err), "{err}");
        let cache = session.tune_cache.lock().await;
        assert_eq!(
            cache.as_ref().unwrap().read_bytes(0, 0, 2).unwrap(),
            [210, 250]
        );
    }
}
