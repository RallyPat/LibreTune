//! Per-table generator command.
//!
//! TunerStudio exposes a "generate table" action inside each table editor: with
//! a VE, ignition, or AFR/lambda table open you can (re)seed it from basic
//! engine parameters. LibreTune already had these generators, but only behind
//! the one-shot base-map wizard ([`super::base_map`] / [`super::apply_base_map`]).
//!
//! This command lets the table editor regenerate values for a **single** open
//! table, over that table's **current axes** (the frontend passes the live
//! `rpm_bins`/`load_bins`), and returns the new Z grid. The frontend then
//! applies the grid through the normal edit pipeline (undo history + explicit
//! burn), so nothing is written to the ECU behind the user's back.

use crate::{Backend, BackendResult};
use libretune_core::ini::TableRole;

/// The kinds of table this command can generate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GeneratableKind {
    Ve,
    Ignition,
    Afr,
}

impl GeneratableKind {
    fn as_str(self) -> &'static str {
        match self {
            GeneratableKind::Ve => "ve",
            GeneratableKind::Ignition => "ignition",
            GeneratableKind::Afr => "afr",
        }
    }
}

/// Name-based fallback classifier, mirroring [`super::apply_base_map`]'s lists.
///
/// Used only when the INI-derived [`TableRole`] is unavailable (`Other`). The
/// role is the authoritative source when populated.
fn classify_by_name(name: &str) -> Option<GeneratableKind> {
    const VE: [&str; 4] = ["veTable1Tbl", "veTableTbl", "fuelTable1Tbl", "fuelTableTbl"];
    const IGN: [&str; 5] = [
        "sparkTbl",
        "ignitionTableTbl",
        "advTable1Tbl",
        "ignitionTbl",
        "spark1Tbl",
    ];
    const AFR: [&str; 4] = [
        "afrTable1Tbl",
        "lambdaTableTbl",
        "afrTableTbl",
        "lambdaTable1Tbl",
    ];

    if VE.contains(&name) {
        Some(GeneratableKind::Ve)
    } else if IGN.contains(&name) {
        Some(GeneratableKind::Ignition)
    } else if AFR.contains(&name) {
        Some(GeneratableKind::Afr)
    } else {
        None
    }
}

fn role_to_kind(role: TableRole) -> Option<GeneratableKind> {
    match role {
        TableRole::Ve => Some(GeneratableKind::Ve),
        TableRole::Ignition => Some(GeneratableKind::Ignition),
        TableRole::AfrTarget => Some(GeneratableKind::Afr),
        _ => None,
    }
}

impl Backend {
    /// Which generator `table_name` can be seeded with ("ve", "ignition" or
    /// "afr"), the same choice `generate_table_values` makes; `None` when it
    /// has none.
    pub async fn table_generator(&self, table_name: String) -> BackendResult<Option<&'static str>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("No ECU definition loaded")?;
        Ok(def.get_table_by_name_or_map(&table_name).and_then(|table| {
            role_to_kind(table.role)
                .or_else(|| classify_by_name(&table.name))
                .or_else(|| classify_by_name(&table.map))
                .map(GeneratableKind::as_str)
        }))
    }

    /// Generate a fresh Z grid for a single table from engine specs.
    ///
    /// Returns `{ "table_type": "ve"|"ignition"|"afr", "z_values": [[f64; cols]; rows] }`.
    /// `rows == load_bins.len()`, `cols == rpm_bins.len()` (matching the core
    /// generators and the table editor's row/column orientation).
    #[allow(clippy::too_many_arguments)]
    pub async fn generate_table_values(
        &self,
        table_name: String,
        rpm_bins: Vec<f64>,
        load_bins: Vec<f64>,
        cylinder_count: u8,
        displacement_cc: f64,
        injector_size_cc: f64,
        fuel_type: String,
        aspiration: String,
        stroke_type: String,
        injection_mode: String,
        ignition_mode: String,
        idle_rpm: u16,
        redline_rpm: u16,
        boost_target_kpa: Option<f64>,
        target_wot_afr: Option<f64>,
        octane: Option<f64>,
        compression_ratio: Option<f64>,
        combustion_chamber: Option<String>,
        rebuild_axes: Option<bool>,
    ) -> BackendResult<serde_json::Value> {
        use libretune_core::basemap::generator::{
            generate_afr_table, generate_ignition_table, generate_load_bins, generate_rpm_bins,
            generate_ve_table,
        };
        use libretune_core::basemap::{
            Aspiration, CombustionChamber, EngineSpec, FuelType, IgnitionMode, InjectionMode,
            StrokeType,
        };

        if rpm_bins.is_empty() || load_bins.is_empty() {
            return Err("Table axes are empty — cannot generate values"
                .to_string()
                .into());
        }

        // Classify the open table. Prefer the INI-derived role; fall back to
        // name matching (which is what apply_base_map relies on today).
        let kind = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("No ECU definition loaded")?;
            let table = def.get_table_by_name_or_map(&table_name).ok_or_else(|| {
                format!("Table '{}' not found in the loaded definition", table_name)
            })?;

            role_to_kind(table.role)
                .or_else(|| classify_by_name(&table.name))
                .or_else(|| classify_by_name(&table.map))
                .ok_or_else(|| {
                    format!(
                        "No generator is available for '{}'. Generation is supported for VE, \
                         ignition and AFR/lambda target tables.",
                        table_name
                    )
                })?
        };

        let fuel = match fuel_type.to_lowercase().as_str() {
            "gasoline" | "petrol" => FuelType::Gasoline,
            "e85" => FuelType::E85,
            "e100" => FuelType::E100,
            "methanol" => FuelType::Methanol,
            "lpg" | "propane" => FuelType::LPG,
            _ => return Err(format!("Unknown fuel type: {}", fuel_type).into()),
        };

        let asp = match aspiration.to_lowercase().as_str() {
            "na" | "naturally_aspirated" => Aspiration::NA,
            "turbo" | "turbocharged" => Aspiration::Turbo,
            "supercharged" => Aspiration::Supercharged,
            _ => return Err(format!("Unknown aspiration: {}", aspiration).into()),
        };

        let stroke = match stroke_type.to_lowercase().as_str() {
            "four_stroke" | "4stroke" | "4" => StrokeType::FourStroke,
            "two_stroke" | "2stroke" | "2" => StrokeType::TwoStroke,
            _ => return Err(format!("Unknown stroke type: {}", stroke_type).into()),
        };

        let inj = match injection_mode.to_lowercase().as_str() {
            "sequential" => InjectionMode::Sequential,
            "batch" => InjectionMode::Batch,
            "simultaneous" => InjectionMode::Simultaneous,
            "throttle_body" | "tbi" => InjectionMode::ThrottleBody,
            _ => return Err(format!("Unknown injection mode: {}", injection_mode).into()),
        };

        let ign = match ignition_mode.to_lowercase().as_str() {
            "wasted_spark" | "wastedspark" => IgnitionMode::WastedSpark,
            "coil_on_plug" | "cop" => IgnitionMode::CoilOnPlug,
            "distributor" => IgnitionMode::Distributor,
            _ => return Err(format!("Unknown ignition mode: {}", ignition_mode).into()),
        };

        let chamber = match combustion_chamber
            .as_deref()
            .map(str::to_lowercase)
            .as_deref()
        {
            Some("open_chamber") | Some("open") => Some(CombustionChamber::OpenChamber),
            Some("quench_two_valve") | Some("quench") => Some(CombustionChamber::QuenchTwoValve),
            Some("swirl_multi_valve") | Some("swirl") => Some(CombustionChamber::SwirlMultiValve),
            Some(other) if !other.is_empty() => {
                return Err(format!("Unknown combustion chamber: {}", other).into())
            }
            _ => None,
        };

        let spec = EngineSpec {
            cylinder_count,
            displacement_cc,
            injector_size_cc,
            fuel_type: fuel,
            aspiration: asp,
            stroke_type: stroke,
            injection_mode: inj,
            ignition_mode: ign,
            idle_rpm,
            redline_rpm,
            boost_target_kpa,
            target_wot_afr,
            octane,
            compression_ratio,
            combustion_chamber: chamber,
        };

        // Optionally rebuild the axes from idle/redline (and load range) so the RPM
        // span reflects the engine spec — otherwise generate over the table's
        // existing bins. Bin counts always match the current table dimensions.
        let (x_bins, y_bins) = if rebuild_axes.unwrap_or(false) {
            (
                generate_rpm_bins(spec.idle_rpm, spec.redline_rpm, rpm_bins.len()),
                generate_load_bins(spec.max_load_kpa(), load_bins.len()),
            )
        } else {
            (rpm_bins, load_bins)
        };

        let z_values = match kind {
            GeneratableKind::Ve => generate_ve_table(&spec, &x_bins, &y_bins),
            GeneratableKind::Ignition => generate_ignition_table(&spec, &x_bins, &y_bins),
            GeneratableKind::Afr => generate_afr_table(&spec, &x_bins, &y_bins),
        };

        Ok(serde_json::json!({
            "table_type": kind.as_str(),
            "z_values": z_values,
            "x_bins": x_bins,
            "y_bins": y_bins,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_classifier_matches_known_tables() {
        assert_eq!(classify_by_name("veTable1Tbl"), Some(GeneratableKind::Ve));
        assert_eq!(classify_by_name("veTableTbl"), Some(GeneratableKind::Ve));
        assert_eq!(
            classify_by_name("sparkTbl"),
            Some(GeneratableKind::Ignition)
        );
        assert_eq!(
            classify_by_name("ignitionTableTbl"),
            Some(GeneratableKind::Ignition)
        );
        assert_eq!(classify_by_name("afrTable1Tbl"), Some(GeneratableKind::Afr));
        assert_eq!(
            classify_by_name("lambdaTableTbl"),
            Some(GeneratableKind::Afr)
        );
        assert_eq!(classify_by_name("boostTbl"), None);
    }

    #[test]
    fn role_takes_precedence_over_name() {
        assert_eq!(role_to_kind(TableRole::Ve), Some(GeneratableKind::Ve));
        assert_eq!(
            role_to_kind(TableRole::Ignition),
            Some(GeneratableKind::Ignition)
        );
        assert_eq!(
            role_to_kind(TableRole::AfrTarget),
            Some(GeneratableKind::Afr)
        );
        assert_eq!(role_to_kind(TableRole::WarmupEnrichment), None);
        assert_eq!(role_to_kind(TableRole::Other), None);
    }

    use crate::ini_meta::tests::{session_with, META_INI};
    use crate::test_fixtures::INI_SYMBOLS;

    /// The engine options a test changes; everything else is a 2.0 L
    /// four-cylinder petrol engine idling at 800 and revving to 7000.
    struct Options {
        table: &'static str,
        rpm: Vec<f64>,
        load: Vec<f64>,
        fuel: &'static str,
        chamber: Option<&'static str>,
        rebuild_axes: bool,
    }

    impl Default for Options {
        fn default() -> Self {
            Options {
                table: "veTable1Tbl",
                rpm: vec![1000.0, 2500.0, 4000.0, 6000.0],
                load: vec![30.0, 60.0, 80.0, 100.0],
                fuel: "gasoline",
                chamber: None,
                rebuild_axes: false,
            }
        }
    }

    async fn generate(session: &Backend, o: Options) -> BackendResult<serde_json::Value> {
        session
            .generate_table_values(
                o.table.into(),
                o.rpm,
                o.load,
                4,
                2000.0,
                440.0,
                o.fuel.into(),
                "na".into(),
                "four_stroke".into(),
                "sequential".into(),
                "cop".into(),
                800,
                7000,
                None,
                None,
                None,
                None,
                o.chamber.map(Into::into),
                Some(o.rebuild_axes),
            )
            .await
    }

    fn grid(value: &serde_json::Value) -> Vec<Vec<f64>> {
        serde_json::from_value(value["z_values"].clone()).unwrap()
    }

    #[tokio::test]
    async fn the_generator_a_table_gets_is_named() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        let ve = session.table_generator("veTable1Tbl".into()).await.unwrap();
        assert_eq!(ve, Some("ve"));
        let none = session.table_generator("noSuchTable".into()).await.unwrap();
        assert_eq!(none, None);
    }

    #[tokio::test]
    async fn a_ve_table_is_generated_over_its_own_axes() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;

        let out = generate(&session, Options::default()).await.unwrap();

        assert_eq!(out["table_type"], "ve");
        assert_eq!(
            out["x_bins"],
            serde_json::json!([1000.0, 2500.0, 4000.0, 6000.0])
        );
        let z = grid(&out);
        // One row per load bin, one column per RPM bin.
        assert_eq!((z.len(), z[0].len()), (4, 4));
        assert!(z.iter().flatten().all(|v| *v > 0.0 && *v <= 150.0), "{z:?}");
        // More load fills the cylinder better.
        assert!(z[3][2] > z[0][2], "{z:?}");
    }

    #[tokio::test]
    async fn rebuilt_axes_span_idle_to_redline_at_the_tables_size() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;

        let out = generate(
            &session,
            Options {
                rebuild_axes: true,
                ..Options::default()
            },
        )
        .await
        .unwrap();

        let x: Vec<f64> = serde_json::from_value(out["x_bins"].clone()).unwrap();
        let y: Vec<f64> = serde_json::from_value(out["y_bins"].clone()).unwrap();
        assert_eq!((x.len(), y.len()), (4, 4));
        assert!(x.windows(2).all(|w| w[0] < w[1]), "{x:?}");
        assert!(x[0] <= 800.0 + 1.0 && x[3] >= 7000.0 - 1.0, "{x:?}");
        assert!(y.windows(2).all(|w| w[0] < w[1]), "{y:?}");
    }

    #[tokio::test]
    async fn only_ve_ignition_and_afr_tables_can_be_generated() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(crate::table_internals::table_tests::TABLE_INI).await;
        let err = generate(
            &session,
            Options {
                table: "veTbl",
                ..Options::default()
            },
        )
        .await
        .err()
        .unwrap();
        assert!(
            err.to_string()
                .contains("No generator is available for 'veTbl'"),
            "{err}"
        );

        let err = generate(
            &session,
            Options {
                table: "nope",
                ..Options::default()
            },
        )
        .await
        .err()
        .unwrap();
        assert!(err.to_string().contains("'nope' not found"), "{err}");
    }

    #[tokio::test]
    async fn empty_axes_and_unknown_options_are_refused() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;

        let err = generate(
            &session,
            Options {
                rpm: vec![],
                ..Options::default()
            },
        )
        .await
        .err()
        .unwrap();
        assert!(err.to_string().contains("axes are empty"), "{err}");
        let err = generate(
            &session,
            Options {
                fuel: "diesel",
                ..Options::default()
            },
        )
        .await
        .err()
        .unwrap();
        assert!(
            err.to_string().contains("Unknown fuel type: diesel"),
            "{err}"
        );
        let err = generate(
            &session,
            Options {
                chamber: Some("hemi"),
                ..Options::default()
            },
        )
        .await
        .err()
        .unwrap();
        assert!(
            err.to_string().contains("Unknown combustion chamber: hemi"),
            "{err}"
        );
        // A known chamber is accepted.
        generate(
            &session,
            Options {
                chamber: Some("quench"),
                ..Options::default()
            },
        )
        .await
        .unwrap();

        let err = generate(&Backend::for_test(), Options::default())
            .await
            .err()
            .unwrap();
        assert!(
            err.to_string().contains("No ECU definition loaded"),
            "{err}"
        );
    }
}
