//! Sensor calibration commands (Speeduino calibration space).
//!
//! These drive the dedicated `t` calibration command implemented in
//! `libretune_core::protocol::calibration` — the CLT/IAT thermistor curves
//! and the O2/AFR transfer table live outside the tune pages, so ordinary
//! page writes can never reach them.
//!
//! What the UI can do through here:
//!
//! * list the calibration presets the loaded INI declares, and preview any of
//!   them as a curve ([`list_calibration_presets`], [`preview_afr_calibration`]);
//! * write a calibration and get the CRC read-back result
//!   ([`write_afr_calibration`], [`write_temperature_calibration`]).

use crate::{Backend, BackendResult};
use libretune_core::calibration::{self, adc_to_volts, LinearWideband, ThermistorFit};
use libretune_core::ini::{CalibrationSolution, IncTableCache};
use libretune_core::protocol::calibration::{
    temperature_calibration_bins, O2_CALIBRATION_WIRE_BYTES, TEMP_CALIBRATION_POINTS,
};
use libretune_core::protocol::CalibrationTable;

/// Firmware table id for the O2/AFR curve.
const O2_TABLE_ID: u8 = 2;

fn parse_temperature_sensor(sensor: &str) -> Result<CalibrationTable, String> {
    match sensor.to_ascii_lowercase().as_str() {
        "clt" => Ok(CalibrationTable::Clt),
        "iat" => Ok(CalibrationTable::Iat),
        other => Err(format!(
            "unknown temperature sensor '{other}' (expected 'clt' or 'iat')"
        )),
    }
}

/// Refuse a calibration write while the engine is turning.
///
/// The firmware's `t` handler flushes serial and blocks in a receive loop,
/// writing EEPROM as it goes — `receiveCalibration()` on the legacy path
/// issues a full EEPROM write *inside* its 32-iteration loop. On a running
/// engine that stalls the main loop long enough to matter, which is why the
/// firmware assumes the engine is stopped.
async fn require_engine_stopped(state: &Backend) -> Result<(), String> {
    // No live stream means there is nothing running to protect; a quiet ECU
    // is the normal case for a calibration write.
    let Ok(snapshot) = state.get_realtime_data().await else {
        return Ok(());
    };
    let rpm = snapshot
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case("rpm"))
        .map(|(_, v)| *v);
    match rpm {
        Some(rpm) if rpm > 0.0 => Err(format!(
            "The engine is running ({rpm:.0} rpm). A calibration write blocks \
             the ECU's main loop while it burns EEPROM, so it must be done \
             with the engine stopped (ignition on is fine)."
        )),
        _ => Ok(()),
    }
}

/// Outcome of a calibration write, including the read-back verification that
/// TunerStudio does not surface.
#[derive(serde::Serialize)]
pub struct CalibrationWriteResult {
    /// Which table was written.
    pub table: String,
    /// True when the ECU's stored CRC32 matched the bytes we sent.
    pub verified: bool,
    /// Why verification was not possible, when `verified` is false without an
    /// outright error — the legacy protocol has no calibration read-back.
    pub verify_note: Option<String>,
    /// The effective transfer function, stored so logs are self-describing.
    pub transfer_function: Option<String>,
}

/// The ADC bins the connected ECU will assign to a 32-point temperature
/// calibration, so the frontend can sample its sensor curve at exactly the
/// points the firmware will use.
///
/// The two protocol paths genuinely differ at firmware 202501 — the legacy
/// receiver assigns `x*32` and the CRC one `x*33` — so this is reported per
/// connection rather than assumed. Disconnected callers get the legacy bins
/// for preview purposes.
#[derive(serde::Serialize)]
pub struct CalibrationBinsInfo {
    pub bins: Vec<u16>,
    pub modern_protocol: bool,
    pub connected: bool,
}

/// One selectable wideband preset from the INI.
#[derive(serde::Serialize)]
pub struct AfrPreset {
    pub label: String,
    /// The formula, when the preset has one.
    pub expression: Option<String>,
    /// The generator name, when the preset defers to an interactive editor.
    pub generator: Option<String>,
    /// False when the preset cannot currently be turned into a curve (its
    /// `.inc` lookup file is missing, or it needs a generator). The UI can
    /// still list it, but must not offer a one-click write.
    pub usable: bool,
    /// Why it is unusable, for a tooltip.
    pub note: Option<String>,
}

/// A thermistor preset from the INI, ready for the wizard.
#[derive(serde::Serialize)]
pub struct ThermPreset {
    pub name: String,
    pub bias_resistor: f64,
    pub points: Vec<(f64, f64)>,
}

/// Everything the calibration dialog needs from the INI.
#[derive(serde::Serialize)]
pub struct CalibrationPresets {
    /// Menu label of the AFR block, e.g. "Calibrate AFR Table...".
    pub afr_label: Option<String>,
    pub afr_presets: Vec<AfrPreset>,
    /// Default two points for the custom-linear editor, from the INI's
    /// `linearGenerator` bounds when it declares them.
    pub linear_defaults: Option<(f64, f64, f64, f64)>,
    pub therm_label: Option<String>,
    pub therm_presets: Vec<ThermPreset>,
}

/// Build an `.inc` lookup cache rooted at the current project, so the
/// non-linear presets resolve when their files are present.
async fn inc_table_cache(state: &Backend) -> IncTableCache {
    let mut paths = Vec::new();
    if let Some(project) = state.current_project.lock().await.as_ref() {
        paths.push(project.path.clone());
        paths.push(project.path.join("projectCfg"));
    }
    IncTableCache::new(paths)
}

/// A thermistor fit and the 32-point curve it gives on this connection.
#[derive(serde::Serialize)]
pub struct ThermistorPreview {
    /// Steinhart–Hart A, B and C.
    pub a: f64,
    pub b: f64,
    pub c: f64,
    /// The three points the fit went through.
    pub chosen: [(f64, f64); 3],
    /// Fitted minus given temperature at each point, °C, in the order given.
    pub errors: Vec<f64>,
    /// Mean of the errors' sizes, °C.
    pub mean_error: f64,
    /// One row per ADC bin the firmware uses: (ADC count, volts, sensor
    /// resistance Ω, temperature °C). The temperatures are what a write
    /// sends.
    pub curve: Vec<(u16, f64, f64, f64)>,
    /// Bins for the CRC protocol (else the legacy ones); a guess of legacy
    /// when not connected.
    pub modern_protocol: bool,
    pub connected: bool,
}

/// A calibration curve for preview and for writing.
#[derive(serde::Serialize)]
pub struct AfrCurve {
    /// AFR at each of the 1024 ADC counts.
    pub afr: Vec<f64>,
    /// Sparse `(volts, afr)` points for plotting.
    pub preview: Vec<(f64, f64)>,
    /// Human-readable transfer function.
    pub transfer_function: String,
    /// True when the curve would clip against the 0.0–25.5 AFR the wire
    /// format can carry.
    pub clips: bool,
}

fn describe_curve(afr: &[f64]) -> AfrCurve {
    let preview = (0..=32)
        .map(|i| {
            let adc = (i * 1023 / 32) as u16;
            (adc_to_volts(adc), afr[adc as usize])
        })
        .collect();
    let (lo, hi) = (afr[0], afr[afr.len() - 1]);
    AfrCurve {
        clips: afr.iter().any(|a| *a < 0.0 || *a > 25.5),
        preview,
        transfer_function: format!("{lo:.2}–{hi:.2} AFR over 0–5 V"),
        afr: afr.to_vec(),
    }
}

impl Backend {
    pub async fn get_temperature_calibration_bins(&self) -> BackendResult<CalibrationBinsInfo> {
        let conn_guard = self.connection.lock().await;
        let modern = conn_guard
            .as_ref()
            .map(|c| c.is_modern_protocol())
            .unwrap_or(false);
        Ok(CalibrationBinsInfo {
            bins: temperature_calibration_bins(modern).to_vec(),
            modern_protocol: modern,
            connected: conn_guard.is_some(),
        })
    }

    /// List the calibration presets the loaded INI declares.
    ///
    /// Read from the INI's `[ReferenceTables]` blocks rather than hardcoded, so a
    /// different Speeduino build — or a MegaSquirt INI, which declares different
    /// tables entirely — brings its own list.
    pub async fn list_calibration_presets(&self) -> BackendResult<CalibrationPresets> {
        let mut cache = inc_table_cache(self).await;

        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let afr_block = def
            .reference_tables
            .values()
            .find(|t| t.has_identifier(O2_TABLE_ID));
        let therm_block = def
            .reference_tables
            .values()
            .find(|t| t.has_identifier(0) || t.has_identifier(1));

        let afr_presets = afr_block
            .map(|block| {
                block
                    .solutions
                    .iter()
                    .map(|(label, solution)| match solution {
                        CalibrationSolution::Expression { expression } => {
                            // Evaluate now so a preset whose lookup file is
                            // missing shows as unusable, rather than failing at
                            // the moment the user clicks Write.
                            let err =
                                calibration::evaluate_solution_with_tables(expression, &mut cache)
                                    .err();
                            AfrPreset {
                                label: label.clone(),
                                expression: Some(expression.clone()),
                                generator: None,
                                usable: err.is_none(),
                                note: err.map(|e| e.to_string()),
                            }
                        }
                        CalibrationSolution::Generator { generator } => AfrPreset {
                            label: label.clone(),
                            expression: None,
                            generator: Some(generator.clone()),
                            usable: false,
                            note: Some(format!("uses the '{generator}' editor")),
                        },
                    })
                    .collect()
            })
            .unwrap_or_default();

        let linear_defaults = afr_block
            .and_then(|b| b.generators.iter().find(|g| g.kind == "linearGenerator"))
            .and_then(|g| g.bounds);

        let therm_presets = therm_block
            .map(|block| {
                block
                    .therm_options
                    .iter()
                    .map(|o| ThermPreset {
                        name: o.name.clone(),
                        bias_resistor: o.bias_resistor,
                        points: o.points.to_vec(),
                    })
                    .collect()
            })
            .unwrap_or_default();

        Ok(CalibrationPresets {
            afr_label: afr_block.map(|b| b.label.clone()),
            afr_presets,
            linear_defaults,
            therm_label: therm_block.map(|b| b.label.clone()),
            therm_presets,
        })
    }

    /// Evaluate an INI preset, or a two-point custom linear calibration, into a
    /// previewable curve. Exactly one of `preset` / `linear` should be given.
    pub async fn preview_afr_calibration(
        &self,
        preset: Option<String>,
        linear: Option<((f64, f64), (f64, f64))>,
        correction: Option<Vec<(f64, f64)>>,
    ) -> BackendResult<AfrCurve> {
        // The base curve: the INI preset, or the manual two-point line.
        let (mut afr, mut transfer): (Vec<f64>, Option<String>) = if let Some((p1, p2)) = linear {
            let cal = LinearWideband::new(p1, p2).map_err(|e| e.to_string())?;
            (cal.curve(), Some(cal.describe()))
        } else {
            let label = preset.ok_or("no preset or custom linear points given")?;
            let mut cache = inc_table_cache(self).await;

            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let block = def
                .reference_tables
                .values()
                .find(|t| t.has_identifier(O2_TABLE_ID))
                .ok_or("this INI declares no AFR calibration table")?;

            let curve = calibration::solution_curve(block, &label, &mut cache)
                .ok_or_else(|| format!("no calibration preset named '{label}'"))?
                .map_err(|e| e.to_string())?;
            (curve, None)
        };

        // An optional reference correction over the base: one (measured, expected)
        // pair shifts offset, two solve gain and offset. Applied HERE rather than
        // in the dialog so the plotted curve and the written curve cannot drift
        // apart - the dialog writes exactly what this returns.
        if let Some(points) = correction.filter(|p| !p.is_empty()) {
            let corr =
                calibration::AfrCorrection::from_points(&points).map_err(|e| e.to_string())?;
            corr.apply(&mut afr);
            let suffix = corr.describe();
            transfer = Some(match transfer {
                Some(t) => format!("{t}; {suffix}"),
                None => suffix,
            });
        }

        let mut curve = describe_curve(&afr);
        if let Some(t) = transfer {
            curve.transfer_function = t;
        }
        Ok(curve)
    }

    /// Write the 1024-entry O2/AFR transfer curve (AFR per 10-bit ADC count).
    ///
    /// The write is followed by a CRC read-back on the CRC protocol, so the
    /// returned `verified` flag means the ECU's stored table really matches what
    /// was sent — not merely that the frames were acknowledged.
    pub async fn write_afr_calibration(
        &self,
        afr_values: Vec<f64>,
        transfer_function: Option<String>,
    ) -> BackendResult<CalibrationWriteResult> {
        let afr: Box<[f64; O2_CALIBRATION_WIRE_BYTES]> = afr_values
            .into_boxed_slice()
            .try_into()
            .map_err(|v: Box<[f64]>| {
            format!(
                "expected {O2_CALIBRATION_WIRE_BYTES} AFR values, got {}",
                v.len()
            )
        })?;

        require_engine_stopped(self).await?;

        let mut conn_guard = self.connection.lock().await;
        let conn = conn_guard.as_mut().ok_or("Not connected to ECU")?;
        let modern = conn.is_modern_protocol();
        conn.write_o2_calibration(&afr).map_err(|e| e.to_string())?;
        tracing::info!("AFR sensor calibration written (1024 points, verified={modern})");

        Ok(CalibrationWriteResult {
            table: "o2".to_string(),
            verified: modern,
            verify_note: (!modern).then(|| {
                "This ECU is on the legacy protocol, which has no calibration \
                 read-back, so the write could not be verified. Firmware newer \
                 than 202501 ignores legacy calibration writes entirely."
                    .to_string()
            }),
            transfer_function,
        })
    }

    /// Write a 32-point CLT or IAT calibration curve to the ECU.
    ///
    /// `temps_c` are °C at the bins reported by
    /// [`get_temperature_calibration_bins`].
    pub async fn write_temperature_calibration(
        &self,
        sensor: String,
        temps_c: Vec<f64>,
    ) -> BackendResult<CalibrationWriteResult> {
        let table = parse_temperature_sensor(&sensor)?;
        let temps: [f64; TEMP_CALIBRATION_POINTS] = temps_c.try_into().map_err(|v: Vec<f64>| {
            format!(
                "expected {TEMP_CALIBRATION_POINTS} temperatures, got {}",
                v.len()
            )
        })?;

        require_engine_stopped(self).await?;

        let mut conn_guard = self.connection.lock().await;
        let conn = conn_guard.as_mut().ok_or("Not connected to ECU")?;
        let modern = conn.is_modern_protocol();
        conn.write_temperature_calibration(table, &temps)
            .map_err(|e| e.to_string())?;
        tracing::info!("sensor calibration written: {sensor} (32 points)");

        let lo = temps.iter().cloned().fold(f64::INFINITY, f64::min);
        let hi = temps.iter().cloned().fold(f64::NEG_INFINITY, f64::max);
        Ok(CalibrationWriteResult {
            table: sensor.to_ascii_lowercase(),
            verified: modern,
            verify_note: (!modern).then(|| {
                "This ECU is on the legacy protocol, which has no calibration \
                 read-back, so the write could not be verified."
                    .to_string()
            }),
            transfer_function: Some(format!("{lo:.1}–{hi:.1} °C across 32 ADC bins")),
        })
    }

    /// Fit a thermistor through three or more (temperature °C, resistance Ω)
    /// points and a bias resistor, and sample it at the bins this connection
    /// uses: what the temperature calibration page shows and writes.
    pub async fn thermistor_preview(
        &self,
        bias_resistor: f64,
        points: Vec<(f64, f64)>,
    ) -> BackendResult<ThermistorPreview> {
        let (fit, chosen) =
            ThermistorFit::from_many(bias_resistor, &points).map_err(|e| e.to_string())?;
        let errors = fit.errors(&points);
        let mean_error = errors.iter().map(|e| e.abs()).sum::<f64>() / errors.len() as f64;
        let (modern, connected) = {
            let conn = self.connection.lock().await;
            (
                conn.as_ref().is_some_and(|c| c.is_modern_protocol()),
                conn.is_some(),
            )
        };
        let bins = temperature_calibration_bins(modern);
        let temps = fit.sample_at_bins(&bins);
        let curve = bins
            .iter()
            .zip(temps)
            .map(|(&adc, t)| (adc, adc_to_volts(adc), fit.resistance_at_adc(adc), t))
            .collect();
        Ok(ThermistorPreview {
            a: fit.a,
            b: fit.b,
            c: fit.c,
            chosen,
            errors,
            mean_error,
            curve,
            modern_protocol: modern,
            connected,
        })
    }

    /// Build a 32-point temperature curve from three (temperature °C,
    /// resistance Ω) points and a bias resistor, sampled at the bins this
    /// connection's protocol will use.
    ///
    /// This is the back end for the thermistor wizard: its Steinhart–Hart fit and
    /// the firmware's bin assignment have to agree, or the curve is written to
    /// the wrong ADC points.
    pub async fn build_thermistor_curve(
        &self,
        bias_resistor: f64,
        points: Vec<(f64, f64)>,
    ) -> BackendResult<Vec<f64>> {
        let points: [(f64, f64); 3] = points.try_into().map_err(|v: Vec<(f64, f64)>| {
            format!("expected 3 calibration points, got {}", v.len())
        })?;
        let fit = ThermistorFit::from_points(bias_resistor, points).map_err(|e| e.to_string())?;

        let modern = self
            .connection
            .lock()
            .await
            .as_ref()
            .map(|c| c.is_modern_protocol())
            .unwrap_or(false);
        let bins = temperature_calibration_bins(modern);
        Ok(fit.sample_at_bins(&bins).to_vec())
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{
        connect_simulator, parse, session_with_project, CALIBRATION_INI, INI_SYMBOLS, TEST_INI,
    };
    use crate::Backend;
    use libretune_core::protocol::calibration::{
        encode_o2_calibration, encode_temperature_calibration, temperature_calibration_bins,
    };
    use std::sync::Arc;

    fn err<T>(result: crate::BackendResult<T>) -> String {
        match result {
            Ok(_) => panic!("expected an error"),
            Err(e) => e.to_string(),
        }
    }

    /// A session on [`CALIBRATION_INI`] connected to the simulator, with the
    /// rpm channel taken out of the definition: the simulated engine always
    /// runs, and a calibration write refuses a running engine.
    async fn stopped_engine() -> (Arc<Backend>, libretune_core::simulator::EcuSimulator) {
        let session = Arc::new(Backend::for_test());
        *session.definition.lock().await = Some(parse(CALIBRATION_INI));
        let simulator = connect_simulator(&session).await;
        session
            .definition
            .lock()
            .await
            .as_mut()
            .unwrap()
            .output_channels
            .remove("rpm");
        (session, simulator)
    }

    #[tokio::test]
    async fn the_presets_come_from_the_ini_s_reference_tables() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(CALIBRATION_INI).await;
        let presets = session.list_calibration_presets().await.unwrap();

        assert_eq!(presets.afr_label.as_deref(), Some("Calibrate AFR Table..."));
        assert_eq!(presets.linear_defaults, Some((1.0, 4.0, 9.7, 18.7)));
        let afr: Vec<_> = presets
            .afr_presets
            .iter()
            .map(|p| (p.label.as_str(), p.usable))
            .collect();
        assert_eq!(
            afr,
            [
                ("Narrowband", false),
                ("14Point7", true),
                ("Custom inc File", false)
            ]
        );
        // The narrowband curve reads an .inc file the project does not have.
        assert!(presets.afr_presets[0].note.is_some());
        assert_eq!(
            presets.afr_presets[2].note.as_deref(),
            Some("uses the 'fileBrowseGenerator' editor")
        );

        assert_eq!(
            presets.therm_label.as_deref(),
            Some("Calibrate Thermistor Tables.")
        );
        assert_eq!(presets.therm_presets.len(), 1);
        assert_eq!(presets.therm_presets[0].name, "GM");
        assert_eq!(presets.therm_presets[0].bias_resistor, 2490.0);
        assert_eq!(presets.therm_presets[0].points[0], (-40.0, 100700.0));

        // An INI with no reference tables offers none.
        *session.definition.lock().await = Some(parse(TEST_INI));
        let none = session.list_calibration_presets().await.unwrap();
        assert!(none.afr_label.is_none() && none.afr_presets.is_empty());
        assert!(none.therm_presets.is_empty() && none.linear_defaults.is_none());
        assert_eq!(
            err(Backend::for_test().list_calibration_presets().await),
            "Definition not loaded"
        );
    }

    #[tokio::test]
    async fn an_afr_curve_is_previewed_from_a_preset_or_two_points_and_corrected() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        *session.definition.lock().await = Some(parse(CALIBRATION_INI));

        let linear = session
            .preview_afr_calibration(None, Some(((0.0, 10.0), (5.0, 20.0))), None)
            .await
            .unwrap();
        assert_eq!(linear.afr.len(), 1024);
        assert!((linear.afr[0] - 10.0).abs() < 1e-9);
        assert_eq!(linear.preview.len(), 33);
        assert!(!linear.clips);
        assert!(
            linear.transfer_function.starts_with("10.00–"),
            "{}",
            linear.transfer_function
        );

        let preset = session
            .preview_afr_calibration(Some("14Point7".into()), None, Some(Vec::new()))
            .await
            .unwrap();
        assert!((preset.afr[0] - 10.0001).abs() < 1e-9);
        assert_eq!(preset.transfer_function, "10.00–20.00 AFR over 0–5 V");

        // A one-point correction shifts the curve and says so.
        let corrected = session
            .preview_afr_calibration(Some("14Point7".into()), None, Some(vec![(14.0, 14.7)]))
            .await
            .unwrap();
        assert!((corrected.afr[0] - preset.afr[0] - 0.7).abs() < 1e-9);
        assert!(corrected
            .transfer_function
            .starts_with("corrected +0.70 AFR"));
        let both = session
            .preview_afr_calibration(
                None,
                Some(((0.0, 10.0), (5.0, 30.0))),
                Some(vec![(14.0, 14.7)]),
            )
            .await
            .unwrap();
        assert!(both.clips, "30 AFR does not fit in a byte at 0.1");
        assert!(
            both.transfer_function.contains("; corrected"),
            "{}",
            both.transfer_function
        );

        for (preset, linear, correction, expected) in [
            (None, None, None, "no preset or custom linear points given"),
            (
                Some("nope"),
                None,
                None,
                "no calibration preset named 'nope'",
            ),
        ] {
            assert_eq!(
                err(session
                    .preview_afr_calibration(preset.map(Into::into), linear, correction)
                    .await),
                expected
            );
        }
        assert!(!err(session
            .preview_afr_calibration(None, Some(((1.0, 10.0), (1.0, 20.0))), None)
            .await)
        .is_empty());
        assert!(!err(session
            .preview_afr_calibration(Some("14Point7".into()), None, Some(vec![(1.0, 2.0); 3]))
            .await)
        .is_empty());
        // A preset whose .inc file is missing cannot be drawn.
        assert!(!err(session
            .preview_afr_calibration(Some("Narrowband".into()), None, None)
            .await)
        .is_empty());

        *session.definition.lock().await = Some(parse(TEST_INI));
        assert_eq!(
            err(session
                .preview_afr_calibration(Some("14Point7".into()), None, None)
                .await),
            "this INI declares no AFR calibration table"
        );
        assert_eq!(
            err(Backend::for_test()
                .preview_afr_calibration(Some("14Point7".into()), None, None)
                .await),
            "Definition not loaded"
        );
    }

    #[tokio::test]
    async fn the_bins_and_a_thermistor_curve_follow_the_connected_protocol() {
        let _symbols = INI_SYMBOLS.lock().await;
        let gm = vec![(-40.0, 100700.0), (30.0, 2238.0), (99.0, 177.0)];

        let offline = Backend::for_test();
        let bins = offline.get_temperature_calibration_bins().await.unwrap();
        assert!(!bins.connected && !bins.modern_protocol);
        assert_eq!(bins.bins, temperature_calibration_bins(false));
        let curve = offline
            .build_thermistor_curve(2490.0, gm.clone())
            .await
            .unwrap();
        assert_eq!(curve.len(), 32);
        assert!(curve[0] > curve[31], "low ADC is a cold sensor");

        let (session, _simulator) = stopped_engine().await;
        let bins = session.get_temperature_calibration_bins().await.unwrap();
        assert!(bins.connected && bins.modern_protocol);
        assert_eq!(bins.bins, temperature_calibration_bins(true));
        assert_ne!(
            session
                .build_thermistor_curve(2490.0, gm.clone())
                .await
                .unwrap(),
            curve,
            "the modern protocol samples different ADC bins"
        );

        // The preview fits the same curve, with the rows the page lists.
        let preview = offline
            .thermistor_preview(2490.0, gm.clone())
            .await
            .unwrap();
        assert_eq!(preview.curve.iter().map(|r| r.3).collect::<Vec<_>>(), curve);
        assert_eq!(preview.curve.len(), 32);
        assert!(preview.mean_error < 1e-6, "three points: an exact fit");
        assert!(!preview.connected);
        let first = preview.curve[0];
        assert_eq!(first.0, temperature_calibration_bins(false)[0]);
        assert!(first.2 > 0.0 && first.1 >= 0.0);
        let live = session
            .thermistor_preview(2490.0, gm.clone())
            .await
            .unwrap();
        assert!(live.connected && live.modern_protocol);
        assert!(offline
            .thermistor_preview(2490.0, gm[..2].to_vec())
            .await
            .is_err());

        assert_eq!(
            err(offline
                .build_thermistor_curve(2490.0, gm[..2].to_vec())
                .await),
            "expected 3 calibration points, got 2"
        );
        assert!(!err(offline
            .build_thermistor_curve(2490.0, vec![(20.0, 1000.0); 3])
            .await)
        .is_empty());
        session.disconnect_ecu().await.unwrap();
    }

    #[tokio::test]
    async fn calibrations_are_written_to_the_ecu_and_verified() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, simulator) = stopped_engine().await;

        let afr: Vec<f64> = (0..1024).map(|i| 10.0 + i as f64 / 102.3).collect();
        let result = session
            .write_afr_calibration(afr.clone(), Some("10–20 AFR".into()))
            .await
            .unwrap();
        assert_eq!(result.table, "o2");
        assert!(result.verified && result.verify_note.is_none());
        assert_eq!(result.transfer_function.as_deref(), Some("10–20 AFR"));
        let wire = encode_o2_calibration(&afr.clone().try_into().unwrap());
        assert_eq!(simulator.calibration_table(2), Some(wire));

        let temps: Vec<f64> = (0..32).map(|i| 120.0 - i as f64 * 5.0).collect();
        let result = session
            .write_temperature_calibration("IAT".into(), temps.clone())
            .await
            .unwrap();
        assert_eq!(result.table, "iat");
        assert!(result.verified);
        assert_eq!(
            result.transfer_function.as_deref(),
            Some("-35.0–120.0 °C across 32 ADC bins")
        );
        let wire = encode_temperature_calibration(&temps.clone().try_into().unwrap());
        assert_eq!(simulator.calibration_table(1), Some(wire));
        session
            .write_temperature_calibration("clt".into(), temps.clone())
            .await
            .unwrap();
        assert!(simulator.calibration_table(0).is_some());

        assert_eq!(
            err(session.write_afr_calibration(vec![14.7; 3], None).await),
            "expected 1024 AFR values, got 3"
        );
        assert_eq!(
            err(session
                .write_temperature_calibration("egt".into(), temps.clone())
                .await),
            "unknown temperature sensor 'egt' (expected 'clt' or 'iat')"
        );
        assert_eq!(
            err(session
                .write_temperature_calibration("clt".into(), temps[..4].to_vec())
                .await),
            "expected 32 temperatures, got 4"
        );

        session.disconnect_ecu().await.unwrap();
        assert_eq!(
            err(session.write_afr_calibration(afr, None).await),
            "Not connected to ECU"
        );
        assert_eq!(
            err(session
                .write_temperature_calibration("clt".into(), temps)
                .await),
            "Not connected to ECU"
        );
    }

    #[tokio::test]
    async fn a_running_engine_is_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        *session.definition.lock().await = Some(parse(CALIBRATION_INI));
        let simulator = connect_simulator(&session).await;
        simulator.tick_engine(std::time::Duration::from_secs(2));
        let rpm = session.get_realtime_data().await.unwrap()["rpm"];
        assert!(rpm > 0.0);

        let refusal = err(session
            .write_temperature_calibration("clt".into(), vec![20.0; 32])
            .await);
        assert!(
            refusal.starts_with(&format!(
                "The engine is running ({rpm:.0} rpm). A calibration write blocks the"
            )),
            "{refusal}"
        );
        assert!(
            err(session.write_afr_calibration(vec![14.7; 1024], None).await)
                .starts_with("The engine is running")
        );
        assert_eq!(simulator.calibration_table(0), None);
        session.disconnect_ecu().await.unwrap();
    }
}
