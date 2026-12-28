//! Holds the assistant's changes to the limits, against the tune as it is.
//!
//! Twice: when they are proposed, so the review shows the values that will
//! be written, and again when they are applied, because the tune may have
//! changed in between. A change that would then write something else than the
//! review showed is not made.

use std::collections::HashMap;

use libretune_core::action_scripting::{Action, ActionMetadata, ActionPlayer, ActionSet};
use libretune_core::agent::orchestrator::{Proposal, ProposedAction, ValidationResult};
use libretune_core::agent::safety::{
    limit_constant, limit_table_action, same_stored, value_range, CellChange,
};
use libretune_core::agent::{setting_safety_tier, ConstantSafetyTier};
use libretune_core::autotune::AutoTuneAuthorityLimits;
use libretune_core::ini::{Constant, EcuDefinition};

use crate::agent::ApplyProposalsRequest;
use crate::Backend;

/// What approved table changes make of one table.
pub(crate) struct TableWrite {
    pub table: String,
    /// The changes (by their place in the request) it holds.
    pub indexes: Vec<usize>,
    pub before: Vec<Vec<f64>>,
    pub after: Vec<Vec<f64>>,
}

/// Check `action` against the definition: its warnings, or why it can't be.
pub(crate) fn check(
    action: &Action,
    def: Option<&EcuDefinition>,
) -> Result<Vec<String>, Vec<String>> {
    let now = chrono::Utc::now().to_rfc3339();
    let set = ActionSet {
        id: "ai".into(),
        name: "ai".into(),
        description: "One change from the assistant".into(),
        version: "1".into(),
        actions: vec![action.clone()],
        metadata: ActionMetadata {
            created_by: "ai-assistant".into(),
            created_at: now.clone(),
            modified_at: now,
            tags: Vec::new(),
            compatible_ecus: Vec::new(),
        },
    };
    // The checker numbers the actions of a set; here there is only one.
    let plain = |lines: Vec<String>| -> Vec<String> {
        lines
            .into_iter()
            .map(|l| {
                l.strip_prefix("Action 0: ")
                    .map(str::to_string)
                    .unwrap_or(l)
            })
            .collect()
    };
    ActionPlayer::validate_action_set(&set, def)
        .map(plain)
        .map_err(plain)
}

/// Whether applying `action` now writes what the review showed.
fn as_shown(action: &Action, now: &[CellChange], shown: &[CellChange], z: &Constant) -> bool {
    match action {
        // None left to change: the cell already has the value.
        Action::TableEdit { new_value, .. } => {
            now.iter().all(|c| same_stored(z, c.new, *new_value))
        }
        _ => {
            now.len() == shown.len()
                && now
                    .iter()
                    .zip(shown)
                    .all(|(a, b)| (a.x, a.y) == (b.x, b.y) && same_stored(z, a.new, b.new))
        }
    }
}

impl Backend {
    /// The constant holding `table`'s values.
    async fn table_values_constant(&self, table: &str) -> Result<Constant, String> {
        let def = self.definition.lock().await;
        let def = def.as_ref().ok_or("Definition not loaded")?;
        def.get_table_by_name_or_map(table)
            .and_then(|t| def.constants.get(&t.map))
            .cloned()
            .ok_or_else(|| format!("Table '{table}' not found"))
    }

    /// Hold each of a turn's proposals to the limits, and fill in the values
    /// it changes, and say how risky each setting is by the definition. One
    /// that can't be held to the limits can't be accepted.
    pub(crate) async fn limit_proposal(&self, proposal: &mut Proposal) {
        self.judge_risk(&mut proposal.proposed).await;
        let mut grids: HashMap<String, Vec<Vec<f64>>> = HashMap::new();
        for pa in &mut proposal.proposed {
            if matches!(pa.validation, ValidationResult::Failed { .. }) {
                continue;
            }
            let held = match self.limit_one(pa, &mut grids).await {
                Ok(()) => check(&pa.action, self.definition.lock().await.as_ref()),
                Err(e) => Err(vec![e]),
            };
            match (held, &mut pa.validation) {
                (Err(errors), v) => *v = ValidationResult::Failed { errors },
                (Ok(more), ValidationResult::Ok { warnings }) => {
                    for w in more {
                        if !warnings.contains(&w) {
                            warnings.push(w);
                        }
                    }
                }
                _ => {}
            }
        }
        proposal.all_valid = proposal
            .proposed
            .iter()
            .all(|p| matches!(p.validation, ValidationResult::Ok { .. }));
    }

    /// How risky each setting is, by what the definition says about it.
    pub(crate) async fn judge_risk(&self, proposed: &mut [ProposedAction]) {
        let def = self.definition.lock().await;
        for pa in proposed {
            if let Action::ConstantChange { constant_name, .. } = &pa.action {
                pa.safety_tier = match def.as_ref() {
                    Some(def) => setting_safety_tier(def, constant_name),
                    None => ConstantSafetyTier::Dangerous,
                };
            }
        }
    }

    async fn limit_one(
        &self,
        pa: &mut ProposedAction,
        grids: &mut HashMap<String, Vec<Vec<f64>>>,
    ) -> Result<(), String> {
        let limits = AutoTuneAuthorityLimits::default();
        match pa.action.clone() {
            Action::TableEdit { table_name, .. } | Action::BulkOperation { table_name, .. } => {
                let z = self.table_values_constant(&table_name).await?;
                if !grids.contains_key(&z.name) {
                    let t =
                        crate::table_internals::get_table_data_internal(self, &table_name).await?;
                    grids.insert(z.name.clone(), t.z_values);
                }
                let grid = &grids[&z.name];
                let done = limit_table_action(grid, &pa.action, &limits, value_range(&z))?;
                pa.clamp_reason = done.reason;
                match &mut pa.action {
                    Action::TableEdit {
                        x_index,
                        y_index,
                        new_value,
                        old_value,
                        ..
                    } => {
                        *old_value = Some(grid[*y_index as usize][*x_index as usize]);
                        if let Some(cell) = done.cells.first() {
                            if pa.clamp_reason.is_some() {
                                pa.clamped_from = Some(*new_value);
                            }
                            *new_value = cell.new;
                        }
                    }
                    _ => pa.cells = done.cells,
                }
            }
            Action::ConstantChange {
                constant_name,
                new_value: asked,
                ..
            } => {
                let (constant, current) = self.setting_now(&constant_name).await?;
                let done = limit_constant(&constant, current, asked, &limits)?;
                if done.reason.is_some() {
                    pa.clamped_from = Some(asked);
                }
                pa.clamp_reason = done.reason;
                pa.action = Action::ConstantChange {
                    constant_name,
                    new_value: done.value,
                    old_value: Some(current),
                };
            }
            _ => {}
        }
        Ok(())
    }

    async fn setting_now(&self, name: &str) -> Result<(Constant, f64), String> {
        let constant = {
            let def = self.definition.lock().await;
            let def = def.as_ref().ok_or("Definition not loaded")?;
            def.constants
                .get(name)
                .cloned()
                .ok_or_else(|| format!("Setting '{name}' not found"))?
        };
        let value = self
            .get_constant_value(name.to_string())
            .await
            .map_err(|e| e.to_string())?;
        Ok((constant, value))
    }

    /// Check the approved changes once more against the tune as it is now.
    ///
    /// Each is worked out from the values before the batch, so two changes to
    /// one value can't add up past the limits, and each writes what its own
    /// row in the review showed. Refused ones get their reason in `refused`;
    /// the tables to write come back.
    pub(crate) async fn recheck_approved(
        &self,
        request: &ApplyProposalsRequest,
        refused: &mut [Option<String>],
    ) -> Vec<TableWrite> {
        let limits = AutoTuneAuthorityLimits::default();
        // By the constant that holds the values: a table goes by two names.
        let mut writes: Vec<(String, TableWrite)> = Vec::new();
        for (i, action) in request.actions.iter().enumerate() {
            if refused[i].is_some() {
                continue;
            }
            let outcome: Result<(), String> = async {
                match action {
                    Action::TableEdit { table_name, .. }
                    | Action::BulkOperation { table_name, .. } => {
                        let z = self.table_values_constant(table_name).await?;
                        let at = match writes.iter().position(|(n, _)| *n == z.name) {
                            Some(at) => at,
                            None => {
                                let t = crate::table_internals::get_table_data_internal(
                                    self, table_name,
                                )
                                .await?;
                                let write = TableWrite {
                                    table: table_name.clone(),
                                    indexes: Vec::new(),
                                    before: t.z_values.clone(),
                                    after: t.z_values,
                                };
                                writes.push((z.name.clone(), write));
                                writes.len() - 1
                            }
                        };
                        let write = &mut writes[at].1;
                        let done =
                            limit_table_action(&write.before, action, &limits, value_range(&z))?;
                        let shown = request.cells.get(i).map_or(&[][..], Vec::as_slice);
                        if !as_shown(action, &done.cells, shown, &z) {
                            return Err(NOT_AS_SHOWN.into());
                        }
                        for c in &done.cells {
                            write.after[c.y as usize][c.x as usize] = c.new;
                        }
                        write.indexes.push(i);
                    }
                    Action::ConstantChange {
                        constant_name,
                        new_value,
                        ..
                    } => {
                        let (constant, current) = self.setting_now(constant_name).await?;
                        let done = limit_constant(&constant, current, *new_value, &limits)?;
                        if done.reason.is_some() && !same_stored(&constant, done.value, *new_value)
                        {
                            return Err(NOT_AS_SHOWN.into());
                        }
                    }
                    _ => {}
                }
                Ok(())
            }
            .await;
            refused[i] = outcome.err();
        }
        writes
            .into_iter()
            .map(|(_, w)| w)
            .filter(|w| !w.indexes.is_empty())
            .collect()
    }
}

/// The tune moved on since the review, or the change never went through it.
const NOT_AS_SHOWN: &str =
    "the tune has changed since this was proposed, and it would now go past \
                            the limits or write other values than you saw. Ask the assistant again";
