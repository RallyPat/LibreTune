//! What a new AutoTune session starts with.

use crate::table_internals::get_table_data_internal;
use crate::{Backend, BackendResult};
use libretune_core::autotune::{AutoTuneAuthorityLimits, AutoTuneFilters, AutoTuneSettings};
use serde::{Deserialize, Serialize};

/// Everything `start_autotune` and `preflight_autotune` take besides the
/// tables, as one value a UI can keep and edit.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoTuneSetup {
    pub settings: AutoTuneSettings,
    pub filters: AutoTuneFilters,
    pub authority: AutoTuneAuthorityLimits,
}

/// The defaults for a session on a table with the values `lo..=hi`, on a
/// definition that reads temperatures in °C when `celsius`: the coolant
/// floor in that unit, and the cells kept within the table's own range
/// rather than the generic 0–255.
pub fn defaults_for(celsius: bool, lo: f64, hi: f64) -> AutoTuneSetup {
    let mut authority = AutoTuneAuthorityLimits::default();
    if lo.is_finite() && hi.is_finite() && lo < hi {
        authority.min_cell_value = lo;
        authority.max_cell_value = hi;
    }
    AutoTuneSetup {
        settings: AutoTuneSettings::default(),
        filters: AutoTuneFilters::for_units(celsius),
        authority,
    }
}

impl Backend {
    /// What a new session on `table_name` starts with (see [`defaults_for`]).
    pub async fn autotune_defaults(&self, table_name: String) -> BackendResult<AutoTuneSetup> {
        let celsius = {
            let def = self.definition.lock().await;
            def.as_ref()
                .ok_or("Definition not loaded")?
                .symbol_is_active("CELSIUS")
        };
        let table = get_table_data_internal(self, &table_name).await?;
        Ok(defaults_for(
            celsius,
            table.z_format.min,
            table.z_format.max,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::defaults_for;

    #[test]
    fn defaults_follow_the_definitions_unit_and_the_tables_range() {
        let c = defaults_for(true, 0.0, 120.0);
        assert_eq!(c.filters.min_clt, 71.0);
        assert_eq!(
            (c.authority.min_cell_value, c.authority.max_cell_value),
            (0.0, 120.0)
        );
        let f = defaults_for(false, 0.0, 255.0);
        assert_eq!(f.filters.min_clt, 160.0);
        // A range that says nothing leaves the generic rails.
        let none = defaults_for(false, f64::NAN, 1.0);
        assert_eq!(none.authority.max_cell_value, 255.0);
    }
}
