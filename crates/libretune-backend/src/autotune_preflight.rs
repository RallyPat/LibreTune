//! Pre-start checks, surfaced to the user before a session is wasted.

use crate::start_autotune::{read_table_z_values, resolve_reference_tables};
use crate::{Backend, BackendResult};
use libretune_core::autotune::preflight::{check, has_blocker, Finding, PreflightInput};
use libretune_core::autotune::{AutoTuneAuthorityLimits, AutoTuneFilters, AutoTuneSettings};
use libretune_core::ini::TableRole;

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreflightReport {
    pub findings: Vec<Finding>,
    /// Delay model fitted to this session's own measurements, when there are
    /// enough of them. The UI offers it as the delay setting.
    pub delay_fit: Option<libretune_core::autotune::delay_measure::FlowDelayFit>,
    pub has_blocker: bool,
    /// Tables that could serve as an AFR target, so the UI can offer a choice
    /// rather than only a complaint.
    pub candidate_target_tables: Vec<String>,
    /// The table that resolved, if any.
    pub resolved_target_table: Option<String>,
    /// Its smallest and largest values, for saying what it aims for.
    #[serde(default)]
    pub target_range: Option<(f64, f64)>,
    /// What the definition calls each candidate table, by name.
    #[serde(default)]
    pub target_titles: std::collections::HashMap<String, String>,
    /// The definition reads temperatures in °C (the coolant filter's unit).
    #[serde(default)]
    pub celsius: bool,
}

impl Backend {
    /// Check a session before starting it.
    ///
    /// Takes the same arguments `start_autotune` will, so what is checked is what
    /// will run - a preflight against different values would be worse than none.
    #[allow(clippy::too_many_arguments)]
    pub async fn preflight_autotune(
        &self,
        table_name: String,
        settings: AutoTuneSettings,
        filters: AutoTuneFilters,
        authority_limits: AutoTuneAuthorityLimits,
        target_afr_table_name: Option<String>,
        lambda_delay_table_name: Option<String>,
        will_write_to_ecu: Option<bool>,
    ) -> BackendResult<PreflightReport> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let cache_guard = self.tune_cache.lock().await;
        let cache = cache_guard.as_ref();

        let (tables, source) = resolve_reference_tables(
            def,
            cache,
            &table_name,
            target_afr_table_name.as_deref(),
            lambda_delay_table_name.as_deref(),
        );

        let ve_shape = def
            .get_table_by_name_or_map(&table_name)
            .map(|t| (t.y_size, t.x_size))
            .unwrap_or((0, 0));
        let ve_values = def
            .get_table_by_name_or_map(&table_name)
            .and_then(|t| read_table_z_values(def, cache, t.map.as_str(), t.x_size, t.y_size))
            .unwrap_or_default();

        // Anything the INI marks as an AFR target, plus anything named like one -
        // the user may need to pick when the INI declares nothing.
        let mut candidates: Vec<String> = def
            .tables
            .values()
            .filter(|t| {
                t.role == TableRole::AfrTarget
                    || t.name.to_lowercase().contains("afr")
                    || t.name.to_lowercase().contains("lambda")
            })
            .map(|t| t.name.clone())
            .collect();
        candidates.sort();
        candidates.dedup();

        let celsius = crate::autotune_setup::reads_celsius(def);
        let target_titles = candidates
            .iter()
            .filter_map(|n| {
                let t = def.tables.get(n)?;
                let title = if t.title.trim().is_empty() {
                    n
                } else {
                    &t.title
                };
                Some((n.clone(), title.trim().to_string()))
            })
            .collect();
        let target_range = tables
            .target_afr_table
            .iter()
            .flatten()
            .copied()
            .filter(|v| *v > 0.0 && v.is_finite())
            .fold(None, |r: Option<(f64, f64)>, v| {
                Some(r.map_or((v, v), |(lo, hi)| (lo.min(v), hi.max(v))))
            });

        let input = PreflightInput {
            target_table: source.table_name(),
            target_values: &tables.target_afr_table,
            ve_shape,
            ve_values: &ve_values,
            celsius,
            candidate_target_tables: candidates.clone(),
            will_write_to_ecu: will_write_to_ecu.unwrap_or(false),
        };

        let mut findings = check(&input, &settings, &filters, &authority_limits);

        // Turn the generic "no delay set" warning into a number, when this session
        // has actually measured one. A recommendation drawn from the user's own
        // exhaust beats any default, and the model is what makes a handful of
        // scattered cells usable: it fits all of them at once instead of trusting
        // whichever cell they happen to be tuning in.
        // Live samples first; a model saved from previous sessions otherwise. The
        // delay is a property of the exhaust, not of today - once measured well it
        // should not have to be measured again, and requiring a fresh run every
        // session is why the setting sat at its useless default for so long.
        let live = libretune_core::autotune::delay_measure::fit_flow_delay(
            &crate::afr_delay_test::delay_samples_snapshot(),
        );
        let from_live = live.is_some();
        let fit = live.or_else(|| {
            let path = {
                let proj = self.current_project.try_lock().ok()?;
                proj.as_ref()?.path.join("afr_delay_model.json")
            };
            let text = std::fs::read_to_string(&path).ok()?;
            match serde_json::from_str::<libretune_core::autotune::delay_measure::FlowDelayFit>(
                &text,
            ) {
                Ok(f) => {
                    tracing::info!(?path, "delay model loaded from the project");
                    Some(f)
                }
                Err(e) => {
                    tracing::warn!(?path, error = %e, "saved delay model could not be read");
                    None
                }
            }
        });
        if let Some(f) = &fit {
            if let Some(entry) = findings
                .iter_mut()
                .find(|x| x.code == "delay_default_curve")
            {
                // Say where the model came from. "This session measured N" is
                // false for a model read off disk, and a preflight that misreports
                // its own evidence is worse than one that says nothing.
                let provenance = if from_live {
                    format!("Measured {} samples this session", f.samples)
                } else {
                    format!(
                        "Using the delay model saved with this project ({} measurements, \
                         no test run needed today)",
                        f.samples
                    )
                };
                entry.detail = format!(
                    "{provenance}. Fitted to flow (delay = floor + k/(rpm x load)): a floor \
                     of {:.0} ms and {:.0} ms at the idle anchor, RMS residual {:.0} ms. \
                     The built-in curve assumes 200 ms falling to 50 ms, far short of that, \
                     and credits each reading to a cell already left behind.",
                    f.floor_ms, f.anchor_ms, f.rms_ms
                );
                entry.suggested = Some(format!(
                    "flow-scaled, floor {:.0} ms, anchor {:.0} ms",
                    f.floor_ms, f.anchor_ms
                ));
                entry.fix = Some(libretune_core::autotune::preflight::Fix::FlowDelay {
                    anchor_ms: f.anchor_ms,
                    floor_ms: f.floor_ms,
                });
            }
        }
        tracing::info!(
            blockers = findings
                .iter()
                .filter(|f| f.severity == libretune_core::autotune::preflight::Severity::Blocker)
                .count(),
            total = findings.len(),
            target = source.table_name().unwrap_or("-"),
            "preflight_autotune"
        );

        Ok(PreflightReport {
            delay_fit: fit,
            has_blocker: has_blocker(&findings),
            findings,
            candidate_target_tables: candidates,
            resolved_target_table: source.table_name().map(str::to_string),
            target_range: source.table_name().and(target_range),
            target_titles,
            celsius,
        })
    }

    /// [`Self::preflight_autotune`] for a set-up as a UI keeps it. Nothing
    /// is written while the session is only collecting.
    pub async fn preflight_setup(
        &self,
        table_name: String,
        setup: crate::autotune_setup::AutoTuneSetup,
    ) -> BackendResult<PreflightReport> {
        self.preflight_autotune(
            table_name,
            setup.settings,
            setup.filters,
            setup.authority,
            setup.target_table,
            None,
            Some(false),
        )
        .await
    }

    /// Save the delay model fitted from this session's measurements into the
    /// project, so later sessions inherit it without re-running the test.
    ///
    /// The delay is a property of the exhaust and the sensor's position in it. It
    /// does not change between drives, and asking for it to be re-measured every
    /// session is why the setting sat at a useless default: the cost of getting it
    /// right was paid over and over, so it was not paid at all.
    pub async fn save_delay_model(
        &self,
        model: Option<libretune_core::autotune::delay_measure::FlowDelayFit>,
    ) -> BackendResult<String> {
        let fit = match model {
            Some(m) => m,
            None => libretune_core::autotune::delay_measure::fit_flow_delay(
                &crate::afr_delay_test::delay_samples_snapshot(),
            )
            .ok_or("No delay measurements this session, and no model supplied")?,
        };

        let path = {
            let proj = self.current_project.lock().await;
            proj.as_ref()
                .ok_or("No project open")?
                .path
                .join("afr_delay_model.json")
        };
        let text = serde_json::to_string_pretty(&fit).map_err(|e| e.to_string())?;
        std::fs::write(&path, text).map_err(|e| format!("write {path:?}: {e}"))?;
        tracing::info!(
            ?path,
            floor = fit.floor_ms,
            anchor = fit.anchor_ms,
            "delay model saved"
        );
        Ok(path.to_string_lossy().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::PreflightReport;
    use crate::afr_delay_test::delay_samples;
    use crate::test_fixtures::{
        autotune_session, parse, session_with_project, AUTOTUNE_INI, INI_SYMBOLS, TEST_INI,
    };
    use crate::Backend;
    use libretune_core::autotune::delay_measure::FlowDelayFit;

    /// Delay measurements a flow model fits exactly: a 100 ms floor plus
    /// 2 000 000 / (rpm x load).
    fn measured_delays() -> Vec<(f64, f64, f64)> {
        [
            (1000.0, 40.0),
            (2000.0, 50.0),
            (3000.0, 80.0),
            (4000.0, 100.0),
        ]
        .into_iter()
        .map(|(rpm, load)| (rpm, load, 100.0 + 2_000_000.0 / (rpm * load)))
        .collect()
    }

    fn set_delays(samples: Vec<(f64, f64, f64)>) {
        *delay_samples().lock().unwrap() = samples;
    }

    async fn preflight(session: &Backend, will_write: bool) -> PreflightReport {
        session
            .preflight_autotune(
                "veTable1Tbl".into(),
                Default::default(),
                Default::default(),
                Default::default(),
                None,
                None,
                Some(will_write),
            )
            .await
            .unwrap()
    }

    fn finding<'a>(report: &'a PreflightReport, code: &str) -> Option<&'a str> {
        report
            .findings
            .iter()
            .find(|f| f.code == code)
            .map(|f| f.detail.as_str())
    }

    #[tokio::test]
    async fn the_report_names_the_target_table_and_what_will_happen() {
        let _symbols = INI_SYMBOLS.lock().await;
        set_delays(Vec::new());
        let (session, _host, _simulator, _dir) = autotune_session().await;

        let report = preflight(&session, false).await;
        assert_eq!(
            report.resolved_target_table.as_deref(),
            Some("afrTable1Tbl")
        );
        assert_eq!(report.candidate_target_tables, ["afrTable1Tbl"]);
        assert!(finding(&report, "target_table_missing").is_none());
        assert!(finding(&report, "collect_only").is_some());
        assert!(
            report.delay_fit.is_none(),
            "nothing measured, nothing saved"
        );
        assert!(finding(&report, "delay_default_curve").is_some());

        let report = preflight(&session, true).await;
        assert!(finding(&report, "writes_live").is_some());
        assert_eq!(
            report.has_blocker,
            report
                .findings
                .iter()
                .any(|f| f.severity == libretune_core::autotune::preflight::Severity::Blocker)
        );
    }

    #[tokio::test]
    async fn a_definition_without_the_tables_is_reported_not_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        set_delays(Vec::new());
        let session = Backend::for_test();
        let err = session
            .preflight_autotune(
                "veTable1Tbl".into(),
                Default::default(),
                Default::default(),
                Default::default(),
                None,
                None,
                None,
            )
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Definition not loaded");

        *session.definition.lock().await = Some(parse(TEST_INI));
        let report = preflight(&session, false).await;
        assert_eq!(report.resolved_target_table, None);
        assert!(report.candidate_target_tables.is_empty());
        assert!(finding(&report, "target_table_missing").is_some());
        assert!(finding(&report, "ve_table_unreadable").is_some());
        assert!(report.has_blocker);
    }

    #[tokio::test]
    async fn this_sessions_measurements_become_the_suggested_delay() {
        let _symbols = INI_SYMBOLS.lock().await;
        set_delays(measured_delays());
        let (session, _host, _simulator, _dir) = autotune_session().await;

        let report = preflight(&session, false).await;
        set_delays(Vec::new());
        let fit = report.delay_fit.as_ref().expect("four samples fit");
        assert_eq!(fit.samples, 4);
        assert_eq!(fit.floor_ms, 100.0);
        let detail = finding(&report, "delay_default_curve").unwrap();
        assert!(
            detail.starts_with("Measured 4 samples this session. Fitted to flow"),
            "{detail}"
        );
        assert!(!detail.contains("  "), "no runs of spaces: {detail}");
        let suggested = report
            .findings
            .iter()
            .find(|f| f.code == "delay_default_curve")
            .and_then(|f| f.suggested.clone())
            .unwrap();
        assert!(
            suggested.starts_with("flow-scaled, floor 100 ms"),
            "{suggested}"
        );
    }

    #[tokio::test]
    async fn a_saved_model_is_used_when_nothing_was_measured_today() {
        let _symbols = INI_SYMBOLS.lock().await;
        set_delays(measured_delays());
        let (session, _host, dir) = session_with_project(AUTOTUNE_INI).await;

        // Saving with no model given fits this session's measurements.
        let message = session.save_delay_model(None).await.unwrap();
        set_delays(Vec::new());
        assert!(message.contains("afr_delay_model.json"), "{message}");
        let project = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .clone();
        assert!(project.starts_with(dir.path()));
        let saved: FlowDelayFit = serde_json::from_str(
            &std::fs::read_to_string(project.join("afr_delay_model.json")).unwrap(),
        )
        .unwrap();
        assert_eq!(saved.samples, 4);

        let report = preflight(&session, false).await;
        assert_eq!(report.delay_fit.as_ref().map(|f| f.samples), Some(4));
        let detail = finding(&report, "delay_default_curve").unwrap();
        assert!(
            detail.starts_with(
                "Using the delay model saved with this project (4 measurements, no test run \
                 needed today)"
            ),
            "{detail}"
        );

        // An unreadable model is ignored rather than trusted.
        std::fs::write(project.join("afr_delay_model.json"), "not json").unwrap();
        assert!(preflight(&session, false).await.delay_fit.is_none());
    }

    #[tokio::test]
    async fn saving_a_model_needs_one_and_a_project() {
        let _symbols = INI_SYMBOLS.lock().await;
        set_delays(Vec::new());
        let (session, _host, _dir) = session_with_project(AUTOTUNE_INI).await;
        let err = session.save_delay_model(None).await.unwrap_err();
        assert_eq!(
            err.to_string(),
            "No delay measurements this session, and no model supplied"
        );

        let given = libretune_core::autotune::delay_measure::fit_flow_delay(&measured_delays());
        session.save_delay_model(given.clone()).await.unwrap();

        let err = Backend::for_test()
            .save_delay_model(given)
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "No project open");
    }
}
