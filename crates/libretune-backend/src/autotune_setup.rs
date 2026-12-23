//! What a new AutoTune session starts with, and the set-up kept for each
//! table between sessions.
//!
//! A set-up is kept per table: in the project (`autotune.json`) when one is
//! open, otherwise in the settings under the definition's signature (the
//! demo has no project). It is read back against the definition loaded now,
//! so the definition's own filters follow it, with the user's choices about
//! them kept by name.

use std::collections::HashMap;
use std::path::PathBuf;

use crate::table_internals::get_table_data_internal;
use crate::{Backend, BackendResult};
use libretune_core::autotune::declared_filters::{DeclaredFilterSpec, DeclaredOp};
use libretune_core::autotune::preflight::Fix;
use libretune_core::autotune::{AutoTuneAuthorityLimits, AutoTuneFilters, AutoTuneSettings};
use libretune_core::ini::{AnalysisFilter, EcuDefinition};
use serde::{Deserialize, Serialize};

/// The project file the set-ups are kept in.
const PROJECT_FILE: &str = "autotune.json";

/// Channels the session reads the coolant temperature from.
const COOLANT: [&str; 4] = ["coolant", "clt", "CLT", "coolantTemperature"];

/// Everything `start_autotune` and `preflight_autotune` take besides the
/// tables, as one value a UI can keep and edit.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoTuneSetup {
    pub settings: AutoTuneSettings,
    pub filters: AutoTuneFilters,
    pub authority: AutoTuneAuthorityLimits,
    /// The AFR target table picked; `None` goes by the definition (its
    /// `[VeAnalyze]` target, else one named like a target).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_table: Option<String>,
    /// Cells AutoTune leaves alone, (column, row). Kept by
    /// [`Backend::set_autotune_locks`] only: saving a set-up keeps them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<(usize, usize)>,
}

impl AutoTuneSetup {
    /// Make the change a preflight finding offers.
    pub fn apply(&mut self, fix: &Fix) {
        match fix {
            Fix::MinClt { value } => self.filters.min_clt = *value,
            Fix::RpmWindow { min, max } => {
                self.filters.min_rpm = *min;
                self.filters.max_rpm = *max;
            }
            Fix::TpsRate { value } => self.filters.max_tps_rate = *value,
            Fix::Authority { abs, pct } => {
                self.authority.max_cell_value_change = *abs;
                self.authority.max_cell_percentage_change = *pct;
            }
            Fix::SwapRails => std::mem::swap(
                &mut self.authority.min_cell_value,
                &mut self.authority.max_cell_value,
            ),
            Fix::TargetTable { name } => self.target_table = Some(name.clone()),
            Fix::FlowDelay {
                anchor_ms,
                floor_ms,
            } => {
                self.settings.lambda_delay_flow_scaled = true;
                self.settings.lambda_delay_ms = anchor_ms.round();
                self.settings.lambda_delay_floor_ms = floor_ms.round();
            }
        }
    }
}

/// The set-up change that takes `fit`'s delay.
fn flow_delay(fit: &libretune_core::autotune::delay_measure::FlowDelayFit) -> Fix {
    Fix::FlowDelay {
        anchor_ms: fit.anchor_ms,
        floor_ms: fit.floor_ms,
    }
}

/// Is this the definition's coolant floor (`coolant < 71`)? That one is the
/// session's own coolant filter, so it sets it instead of being a second.
fn is_coolant_floor(f: &DeclaredFilterSpec) -> bool {
    f.operator == DeclaredOp::LessThan && COOLANT.contains(&f.channel.as_str())
}

/// The defaults for a session on a table with the values `lo..=hi`, on a
/// definition that reads temperatures in °C when `celsius` and declares
/// `declared` filters: the coolant floor in that unit (the definition's own
/// when it declares one), the cells kept within the table's own range rather
/// than the generic 0–255, and the definition's other filters, on.
pub fn defaults_for(celsius: bool, lo: f64, hi: f64, declared: &[AnalysisFilter]) -> AutoTuneSetup {
    let mut authority = AutoTuneAuthorityLimits::default();
    if lo.is_finite() && hi.is_finite() && lo < hi {
        authority.min_cell_value = lo;
        authority.max_cell_value = hi;
    }
    let mut filters = AutoTuneFilters::for_units(celsius);
    for f in declared
        .iter()
        .filter_map(DeclaredFilterSpec::from_definition)
    {
        if is_coolant_floor(&f) {
            filters.min_clt = f.value;
        } else {
            filters.declared.push(f);
        }
    }
    AutoTuneSetup {
        settings: AutoTuneSettings::default(),
        filters,
        authority,
        target_table: None,
        locked: Vec::new(),
    }
}

/// `kept` read back against what the definition declares now: its filters
/// as declared, each with the user's on/off and value kept by name; a
/// filter it no longer declares is dropped.
pub fn with_declared(mut kept: AutoTuneSetup, declared: &[AnalysisFilter]) -> AutoTuneSetup {
    let before: HashMap<String, DeclaredFilterSpec> = kept
        .filters
        .declared
        .drain(..)
        .map(|f| (f.name.clone(), f))
        .collect();
    kept.filters.declared = declared
        .iter()
        .filter_map(DeclaredFilterSpec::from_definition)
        .filter(|f| !is_coolant_floor(f))
        .map(|mut f| {
            if let Some(old) = before.get(&f.name) {
                f.enabled = old.enabled;
                if f.adjustable {
                    f.value = old.value;
                }
            }
            f
        })
        .collect();
    kept
}

/// Does the definition read the coolant in °C? One that tests `CELSIUS`
/// (Speeduino, MegaSquirt) says so through it. One that never does (the
/// rusEFI family) reads whatever its coolant channel's units say, and those
/// are °C: treating them as °F put the coolant floor at 160 "°F", which no
/// sample of a warm engine at 80 °C passes.
pub fn reads_celsius(def: &EcuDefinition) -> bool {
    if def.tests_symbol("CELSIUS") {
        return def.symbol_is_active("CELSIUS");
    }
    let units = COOLANT
        .iter()
        .find_map(|n| def.output_channels.get(*n))
        .map(|c| c.units.to_lowercase());
    !matches!(units, Some(u) if u.contains('f') && !u.contains('c'))
}

fn declared_filters(def: &EcuDefinition) -> &[AnalysisFilter] {
    def.ve_analyze
        .as_ref()
        .map(|v| v.filters.as_slice())
        .unwrap_or(&[])
}

/// Where the set-ups are kept.
enum Shelf {
    Project(PathBuf),
    Signature(String),
}

impl Backend {
    /// What a new session on `table_name` starts with (see [`defaults_for`]).
    pub async fn autotune_defaults(&self, table_name: String) -> BackendResult<AutoTuneSetup> {
        let (celsius, declared) = {
            let def = self.definition.lock().await;
            let def = def.as_ref().ok_or("Definition not loaded")?;
            (reads_celsius(def), declared_filters(def).to_vec())
        };
        let table = get_table_data_internal(self, &table_name).await?;
        let mut setup = defaults_for(celsius, table.z_format.min, table.z_format.max, &declared);
        // The delay measured on this engine, when the project keeps one.
        if let Some(fit) = self.saved_delay_model().await {
            setup.apply(&flow_delay(&fit));
        }
        Ok(setup)
    }

    /// Set every kept set-up to a delay that falls with flow, as `fit`
    /// models it (the AFR delay test's "Use in AutoTune").
    pub(crate) async fn put_delay_in_setups(
        &self,
        fit: &libretune_core::autotune::delay_measure::FlowDelayFit,
    ) -> BackendResult<()> {
        let (shelf, mut kept) = self.kept_setups().await?;
        if kept.is_empty() {
            return Ok(());
        }
        for setup in kept.values_mut() {
            setup.apply(&flow_delay(fit));
        }
        self.keep_setups(shelf, kept)
    }

    async fn setup_shelf(&self) -> BackendResult<Shelf> {
        if let Some(p) = self.current_project.lock().await.as_ref() {
            return Ok(Shelf::Project(p.path.join(PROJECT_FILE)));
        }
        let def = self.definition.lock().await;
        let def = def.as_ref().ok_or("Definition not loaded")?;
        Ok(Shelf::Signature(def.signature.clone()))
    }

    async fn kept_setups(&self) -> BackendResult<(Shelf, HashMap<String, AutoTuneSetup>)> {
        let shelf = self.setup_shelf().await?;
        let kept = match &shelf {
            Shelf::Project(path) => match std::fs::read_to_string(path) {
                Ok(text) => serde_json::from_str(&text).unwrap_or_else(|e| {
                    tracing::warn!(?path, "the AutoTune set-ups could not be read: {e}");
                    HashMap::new()
                }),
                Err(_) => HashMap::new(),
            },
            Shelf::Signature(sig) => self
                .load_settings()
                .autotune_setups
                .remove(sig)
                .unwrap_or_default(),
        };
        Ok((shelf, kept))
    }

    /// The set-up a session on `table_name` starts with: the one kept for
    /// it, else the defaults.
    pub async fn autotune_setup(&self, table_name: String) -> BackendResult<AutoTuneSetup> {
        let (_, mut kept) = self.kept_setups().await?;
        let Some(setup) = kept.remove(&table_name) else {
            return self.autotune_defaults(table_name).await;
        };
        let def = self.definition.lock().await;
        let def = def.as_ref().ok_or("Definition not loaded")?;
        Ok(with_declared(setup, declared_filters(def)))
    }

    /// Keep `setup` for `table_name`, for the next session on it. Its
    /// locked cells stay as they were kept: a set-up being edited may
    /// have been read before a cell was locked.
    pub async fn save_autotune_setup(
        &self,
        table_name: String,
        mut setup: AutoTuneSetup,
    ) -> BackendResult<()> {
        let (shelf, mut kept) = self.kept_setups().await?;
        setup.locked = kept
            .get(&table_name)
            .map(|k| k.locked.clone())
            .unwrap_or_default();
        kept.insert(table_name, setup);
        self.keep_setups(shelf, kept)
    }

    /// The cells AutoTune leaves alone on `table_name`, kept with its
    /// set-up, and the running session's if it is tuning that table.
    pub async fn set_autotune_locks(
        &self,
        table_name: String,
        mut cells: Vec<(usize, usize)>,
    ) -> BackendResult<()> {
        cells.sort_unstable();
        cells.dedup();
        if let Some(state) = self.autotune_state_of(&table_name).await {
            state.lock().await.locked_cells = cells.iter().copied().collect();
        }
        let mut setup = self.autotune_setup(table_name.clone()).await?;
        setup.locked = cells;
        let (shelf, mut kept) = self.kept_setups().await?;
        kept.insert(table_name, setup);
        self.keep_setups(shelf, kept)
    }

    fn keep_setups(&self, shelf: Shelf, kept: HashMap<String, AutoTuneSetup>) -> BackendResult<()> {
        match shelf {
            Shelf::Project(path) => {
                let text = serde_json::to_string_pretty(&kept).map_err(|e| e.to_string())?;
                let tmp = path.with_extension("json.tmp");
                std::fs::write(&tmp, text)
                    .and_then(|_| std::fs::rename(&tmp, &path))
                    .map_err(|e| format!("The AutoTune set-up wasn't saved: {e}"))?;
            }
            Shelf::Signature(sig) => self.with_settings(|s| {
                s.autotune_setups.insert(sig, kept);
            }),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{defaults_for, with_declared, AutoTuneSetup};
    use libretune_core::autotune::preflight::Fix;
    use libretune_core::ini::{AnalysisFilter, FilterOperator};

    fn filter(
        name: &str,
        label: &str,
        channel: &str,
        operator: FilterOperator,
        value: f64,
        adjustable: bool,
    ) -> AnalysisFilter {
        AnalysisFilter {
            name: name.into(),
            display_name: label.into(),
            channel: channel.into(),
            operator,
            default_value: value,
            user_adjustable: adjustable,
        }
    }

    fn speeduino() -> Vec<AnalysisFilter> {
        use FilterOperator::*;
        vec![
            filter("std_xAxisMin", "std_xAxisMin", "", Equal, 0.0, false),
            filter(
                "minCltFilter",
                "Minimum CLT",
                "coolant",
                LessThan,
                71.0,
                true,
            ),
            filter(
                "accelFilter",
                "Accel Flag",
                "engine",
                BitwiseAnd,
                16.0,
                false,
            ),
            filter("aseFilter", "ASE Flag", "engine", BitwiseAnd, 4.0, false),
            filter("overrunFilter", "Overrun", "pulseWidth", Equal, 0.0, false),
        ]
    }

    #[test]
    fn defaults_follow_the_definitions_unit_and_the_tables_range() {
        let c = defaults_for(true, 0.0, 120.0, &[]);
        assert_eq!(c.filters.min_clt, 71.0);
        assert_eq!(
            (c.authority.min_cell_value, c.authority.max_cell_value),
            (0.0, 120.0)
        );
        let f = defaults_for(false, 0.0, 255.0, &[]);
        assert_eq!(f.filters.min_clt, 160.0);
        // A range that says nothing leaves the generic rails.
        let none = defaults_for(false, f64::NAN, 1.0, &[]);
        assert_eq!(none.authority.max_cell_value, 255.0);
    }

    /// The definition's coolant floor is the session's own; its other
    /// filters come along, on.
    #[test]
    fn the_definitions_filters_are_taken_its_coolant_floor_as_the_sessions() {
        let mut declared = speeduino();
        declared[1].default_value = 65.0;
        let s = defaults_for(true, 0.0, 255.0, &declared);
        assert_eq!(s.filters.min_clt, 65.0);
        let names: Vec<(&str, bool)> = s
            .filters
            .declared
            .iter()
            .map(|f| (f.label.as_str(), f.enabled))
            .collect();
        assert_eq!(
            names,
            [("Accel Flag", true), ("ASE Flag", true), ("Overrun", true)]
        );
    }

    /// A kept set-up follows the definition loaded now, the user's choices
    /// about its filters kept by name.
    #[test]
    fn a_kept_set_up_follows_the_definition_keeping_the_users_choices() {
        let mut kept = defaults_for(true, 0.0, 255.0, &speeduino());
        kept.filters.declared[0].enabled = false; // Accel Flag
        kept.filters.declared[0].value = 99.0; // not adjustable: ignored
        let mut now = speeduino();
        now.remove(3); // ASE Flag gone
        now.push(filter(
            "dfcoFilter",
            "DFCO",
            "DFCOOn",
            FilterOperator::Equal,
            1.0,
            false,
        ));
        let back = with_declared(kept, &now);
        let got: Vec<(&str, bool, f64)> = back
            .filters
            .declared
            .iter()
            .map(|f| (f.label.as_str(), f.enabled, f.value))
            .collect();
        assert_eq!(
            got,
            [
                ("Accel Flag", false, 16.0),
                ("Overrun", true, 0.0),
                ("DFCO", true, 1.0)
            ]
        );
    }

    /// Kept per table and per definition (no project open): the next read
    /// is what was saved, with the definition's filters as declared now.
    #[tokio::test]
    async fn a_saved_set_up_is_read_back_for_its_table() {
        let _symbols = crate::test_fixtures::INI_SYMBOLS.lock().await;
        let ini = |signature: &str| {
            format!(
                "{}\n[VeAnalyze]\nveAnalyzeMap = veTable1Tbl, afrTable1Tbl, afr, egoCorrection\n\
                 filter = accelFilter, \"Accel Flag\", engine, &, 16, , false\n",
                crate::test_fixtures::TEST_INI.replace("loader test 1", signature)
            )
        };
        let session = crate::Backend::for_test();
        *session.definition.lock().await = Some(crate::test_fixtures::parse(&ini("a 1")));
        let mut setup = defaults_for(true, 0.0, 100.0, &[]);
        setup.filters.min_rpm = 1234.0;
        setup.target_table = Some("afrTable2Tbl".into());
        session
            .save_autotune_setup("veTable1Tbl".into(), setup.clone())
            .await
            .unwrap();
        let back = session.autotune_setup("veTable1Tbl".into()).await.unwrap();
        assert_eq!(back.filters.min_rpm, 1234.0);
        assert_eq!(back.target_table.as_deref(), Some("afrTable2Tbl"));
        let labels: Vec<&str> = back
            .filters
            .declared
            .iter()
            .map(|f| f.label.as_str())
            .collect();
        assert_eq!(
            labels,
            ["Accel Flag"],
            "the definition's, though none was saved"
        );

        // Another definition keeps its own.
        *session.definition.lock().await = Some(crate::test_fixtures::parse(&ini("b 1")));
        let (_, kept) = session.kept_setups().await.unwrap();
        assert!(kept.is_empty());
    }

    /// A definition that never tests `CELSIUS` reads its coolant channel's
    /// units; one that does goes by the symbol.
    #[tokio::test]
    async fn the_coolant_unit_follows_the_definition() {
        let _symbols = crate::test_fixtures::INI_SYMBOLS.lock().await;
        let channels = |units: &str| {
            format!(
                "[MegaTune]\nsignature = \"u 1\"\n[OutputChannels]\nochBlockSize = 2\n\
                 coolant = scalar, U08, 0, \"{units}\", 1, 0\n"
            )
        };
        let parse = crate::test_fixtures::parse;
        assert!(super::reads_celsius(&parse(&channels("C"))));
        assert!(super::reads_celsius(&parse(&channels("deg C"))));
        assert!(!super::reads_celsius(&parse(&channels("°F"))));
        let speeduino = parse(crate::test_fixtures::CELSIUS_INI);
        assert_eq!(
            super::reads_celsius(&speeduino),
            speeduino.symbol_is_active("CELSIUS")
        );
    }

    #[test]
    fn each_fix_lands_in_the_set_up() {
        let mut s: AutoTuneSetup = defaults_for(true, 0.0, 255.0, &[]);
        s.authority.min_cell_value = 200.0;
        s.authority.max_cell_value = 20.0;
        for fix in [
            Fix::MinClt { value: 71.0 },
            Fix::RpmWindow {
                min: 900.0,
                max: 6500.0,
            },
            Fix::TpsRate { value: 40.0 },
            Fix::Authority {
                abs: 8.0,
                pct: 12.0,
            },
            Fix::SwapRails,
            Fix::TargetTable {
                name: "afrTable1Tbl".into(),
            },
            Fix::FlowDelay {
                anchor_ms: 236.4,
                floor_ms: 74.2,
            },
        ] {
            s.apply(&fix);
        }
        assert_eq!(s.filters.min_clt, 71.0);
        assert_eq!((s.filters.min_rpm, s.filters.max_rpm), (900.0, 6500.0));
        assert_eq!(s.filters.max_tps_rate, 40.0);
        assert_eq!(
            (
                s.authority.max_cell_value_change,
                s.authority.max_cell_percentage_change
            ),
            (8.0, 12.0)
        );
        assert_eq!(
            (s.authority.min_cell_value, s.authority.max_cell_value),
            (20.0, 200.0)
        );
        assert_eq!(s.target_table.as_deref(), Some("afrTable1Tbl"));
        assert!(s.settings.lambda_delay_flow_scaled);
        assert_eq!(
            (s.settings.lambda_delay_ms, s.settings.lambda_delay_floor_ms),
            (236.0, 74.0)
        );
    }
}
