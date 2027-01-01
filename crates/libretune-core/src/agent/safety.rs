//! The limits on how far one proposed change may move a value.
//!
//! A change is held to [`AutoTuneAuthorityLimits`]' two change limits (10
//! units and 20 % by default, whichever is less) from the value now in the
//! tune, and to the range the definition gives the table or setting. What
//! goes past a limit is cut back to it, with the reason, so the review can
//! show both. The caller supplies the values now in the tune; without one
//! there is nothing to hold a change to, so there is no way to ask for that.

use crate::action_scripting::Action;
use crate::agent::apply::apply_table_actions_to_grid;
use crate::autotune::AutoTuneAuthorityLimits;
use crate::ini::{Constant, DataType, Shape};
use serde::{Deserialize, Serialize};

/// One cell a table change writes: its value now, and the one it gets.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CellChange {
    pub x: u16,
    pub y: u16,
    pub old: f64,
    pub new: f64,
}

/// A value held to the limits, and why it was cut back (if it was).
#[derive(Debug, Clone, PartialEq)]
pub struct Limited {
    pub value: f64,
    pub reason: Option<String>,
}

/// A table change held to the limits.
#[derive(Debug, Clone)]
pub struct LimitedTable {
    /// Every cell it changes, with the limited values.
    pub cells: Vec<CellChange>,
    /// Why cells were cut back, if any were.
    pub reason: Option<String>,
}

/// The values `constant` may hold: what the definition declares, within what
/// its storage can. A part that isn't known (an unresolved `{expression}`)
/// sets no bound, because its fallback is not the real range.
pub fn value_range(constant: &Constant) -> (f64, f64) {
    let (mut lo, mut hi) = (f64::NEG_INFINITY, f64::INFINITY);
    if constant.range_resolved {
        lo = constant.min.min(constant.max);
        hi = constant.min.max(constant.max);
    }
    let scale_known = constant.scale_expr.is_none() && constant.translate_expr.is_none();
    if let (true, Some((a, b))) = (scale_known, constant.data_type.raw_range_bounds()) {
        let (a, b) = (constant.raw_to_display(a), constant.raw_to_display(b));
        lo = lo.max(a.min(b));
        // A declared range outside the storage's leaves the declared one.
        hi = hi.min(a.max(b)).max(lo);
    }
    (lo, hi)
}

/// Two values the ECU can't tell apart: half a storage step, or the float's
/// own noise.
pub fn same_stored(constant: &Constant, a: f64, b: f64) -> bool {
    let step = match constant.data_type {
        DataType::F32 | DataType::F64 => 0.0,
        _ => constant.scale.abs() / 2.0,
    };
    (a - b).abs() <= step + 1e-6 * a.abs().max(1.0)
}

/// Hold a change from `current` to `asked` to the limits and `range`.
pub fn limit_value(
    asked: f64,
    current: f64,
    limits: &AutoTuneAuthorityLimits,
    range: (f64, f64),
) -> Limited {
    let noise = 1e-9 * current.abs().max(1.0);
    let mut value = asked;
    let mut reason = None;
    let mut most = limits.max_cell_value_change;
    let mut why = format!("kept to {} units per change", short(most));
    // A share of zero is no change at all, so there only the units count.
    let share = current.abs() * limits.max_cell_percentage_change / 100.0;
    if current != 0.0 && share < most {
        most = share;
        why = format!(
            "kept to {} % per change",
            short(limits.max_cell_percentage_change)
        );
    }
    if (value - current).abs() > most + noise {
        value = current + most * (value - current).signum();
        reason = Some(why);
    }
    // The range last: the limits above only bound one change from where the
    // value is, so a run of changes could otherwise walk out of it.
    let (lo, hi) = range;
    if value < lo || value > hi {
        value = value.max(lo).min(hi);
        reason = Some(format!("kept to the range {} to {}", short(lo), short(hi)));
    }
    Limited { value, reason }
}

/// Work out what `action` (a cell edit or a bulk operation) does to `grid`,
/// each cell held to the limits.
pub fn limit_table_action(
    grid: &[Vec<f64>],
    action: &Action,
    limits: &AutoTuneAuthorityLimits,
    range: (f64, f64),
) -> Result<LimitedTable, String> {
    let mut asked = grid.to_vec();
    apply_table_actions_to_grid(&mut asked, std::slice::from_ref(action))?;
    let mut cells = Vec::new();
    let (mut cut, mut reason) = (0, None);
    // Every cell, not only the listed ones: interpolating fills the whole
    // block between them.
    for (y, (before, after)) in grid.iter().zip(&asked).enumerate() {
        for (x, (&old, &new)) in before.iter().zip(after).enumerate() {
            if old == new {
                continue;
            }
            if !new.is_finite() {
                return Err("the result is not a number".into());
            }
            let limited = limit_value(new, old, limits, range);
            if limited.reason.is_some() {
                cut += 1;
                reason = limited.reason;
            }
            let at = |n: usize| u16::try_from(n).map_err(|_| "the table is too big".to_string());
            cells.push(CellChange {
                x: at(x)?,
                y: at(y)?,
                old,
                new: limited.value,
            });
        }
    }
    if let (Action::BulkOperation { .. }, Some(why)) = (action, &mut reason) {
        // Different cells can meet different limits.
        *why = format!("{cut} of {} cells kept to the limits", cells.len());
    }
    Ok(LimitedTable { cells, reason })
}

/// Hold a setting's change to the limits. A choice from a list has no size
/// to limit; a text or a list of values can't be changed this way at all.
pub fn limit_constant(
    constant: &Constant,
    current: f64,
    asked: f64,
    limits: &AutoTuneAuthorityLimits,
) -> Result<Limited, String> {
    if constant.data_type == DataType::Bits {
        return Ok(Limited {
            value: asked,
            reason: None,
        });
    }
    if constant.data_type == DataType::String || constant.shape != Shape::Scalar {
        return Err(format!(
            "'{}' is not a single number, so it can't be set this way",
            constant.name
        ));
    }
    if !asked.is_finite() {
        return Err("the value is not a number".into());
    }
    Ok(limit_value(asked, current, limits, value_range(constant)))
}

/// A limit in as few digits as it needs.
fn short(v: f64) -> String {
    format!("{}", (v * 100.0).round() / 100.0)
}

#[cfg(test)]
mod tests {
    use super::{
        limit_constant, limit_table_action, limit_value, same_stored, value_range, CellChange,
    };
    use crate::action_scripting::Action;
    use crate::autotune::AutoTuneAuthorityLimits;
    use crate::ini::{Constant, DataType, Shape};

    const ANY: (f64, f64) = (f64::NEG_INFINITY, f64::INFINITY);

    fn limited(asked: f64, current: f64, range: (f64, f64)) -> (f64, Option<String>) {
        let l = limit_value(asked, current, &AutoTuneAuthorityLimits::default(), range);
        ((l.value * 1e6).round() / 1e6, l.reason)
    }

    fn bulk(operation: &str, cells: &[(u16, u16)], key: &str, value: f64) -> Action {
        Action::BulkOperation {
            operation: operation.into(),
            table_name: "t".into(),
            cells: cells.to_vec(),
            parameters: [(key.to_string(), value)].into(),
            old_values: None,
        }
    }

    #[test]
    fn a_change_is_held_to_ten_units_or_a_fifth_whichever_is_less() {
        assert_eq!(limited(105.0, 100.0, ANY), (105.0, None));
        let units = Some("kept to 10 units per change".to_string());
        assert_eq!(limited(200.0, 100.0, ANY), (110.0, units.clone()));
        assert_eq!(limited(0.0, 100.0, ANY), (90.0, units.clone()));
        let share = Some("kept to 20 % per change".to_string());
        assert_eq!(limited(40.0, 20.0, ANY), (24.0, share.clone()));
        assert_eq!(limited(1.2, 0.9, ANY), (1.08, share.clone()));
        // Below zero the limit is as far either way.
        assert_eq!(limited(10.0, -20.0, ANY), (-16.0, share.clone()));
        assert_eq!(limited(-40.0, -20.0, ANY), (-24.0, share));
        // From zero there is no share to take.
        assert_eq!(limited(50.0, 0.0, ANY), (10.0, units));
        // Exactly the limit is within it, whatever the float says.
        assert_eq!(limited(0.7 * 1.2, 0.7, ANY).1, None);
    }

    #[test]
    fn the_definitions_range_is_the_rail_not_0_to_255() {
        assert_eq!(limited(-11.0, -10.0, (-40.0, 70.0)), (-11.0, None));
        assert_eq!(limited(6505.0, 6500.0, (0.0, 25500.0)), (6505.0, None));
        assert_eq!(
            limited(75.0, 68.0, (-40.0, 70.0)),
            (70.0, Some("kept to the range -40 to 70".into()))
        );
    }

    #[test]
    fn a_range_that_isnt_known_sets_no_bound() {
        let mut c = Constant::new("advTable2", 1, 0, DataType::U08);
        (c.translate, c.min, c.max) = (-40.0, 0.0, 255.0);
        c.range_resolved = false;
        // Only what the byte can hold.
        assert_eq!(value_range(&c), (-40.0, 215.0));
        c.scale_expr = Some("res".into());
        assert_eq!(value_range(&c), ANY);
        (c.range_resolved, c.min, c.max) = (true, 70.0, -40.0);
        assert_eq!(value_range(&c), (-40.0, 70.0));
    }

    #[test]
    fn every_cell_of_a_bulk_operation_is_limited() {
        let grid = vec![vec![20.0, 50.0], vec![80.0, 100.0]];
        let limits = AutoTuneAuthorityLimits::default();
        let done = limit_table_action(
            &grid,
            &bulk("scale", &[(0, 0), (1, 0), (1, 1)], "factor", 2.0),
            &limits,
            (0.0, 105.0),
        )
        .unwrap();
        let cell = |x, y, old, new| CellChange { x, y, old, new };
        assert_eq!(
            done.cells,
            [
                cell(0, 0, 20.0, 24.0),
                cell(1, 0, 50.0, 60.0),
                cell(1, 1, 100.0, 105.0)
            ]
        );
        assert_eq!(
            done.reason.as_deref(),
            Some("3 of 3 cells kept to the limits")
        );

        // Filling a block changes cells that weren't listed: they count too.
        let mut grid = vec![vec![50.0; 3]; 3];
        grid[1][1] = 90.0;
        let corners = [(0, 0), (2, 0), (0, 2), (2, 2)];
        let done = limit_table_action(&grid, &bulk("interpolate", &corners, "", 0.0), &limits, ANY)
            .unwrap();
        assert_eq!(done.cells, [cell(1, 1, 90.0, 80.0)]);

        let endless = bulk("scale", &[(0, 0)], "factor", f64::INFINITY);
        assert!(limit_table_action(&grid, &endless, &limits, ANY).is_err());
    }

    #[test]
    fn a_setting_is_limited_but_a_choice_is_not() {
        let limits = AutoTuneAuthorityLimits::default();
        let mut c = Constant::new("reqFuel", 1, 0, DataType::U08);
        (c.scale, c.max) = (0.1, 25.5);
        let l = limit_constant(&c, 10.0, 20.0, &limits).unwrap();
        assert_eq!(l.value, 12.0);
        assert!(l.reason.is_some());
        assert!(same_stored(&c, 12.0, 12.04) && !same_stored(&c, 12.0, 12.1));

        // One number written to a list would zero the rest of it.
        c.shape = Shape::Array1D(4);
        assert!(limit_constant(&c, 10.0, 11.0, &limits).is_err());

        let bits = Constant::new("sparkMode", 1, 0, DataType::Bits);
        let l = limit_constant(&bits, 1.0, 7.0, &limits).unwrap();
        assert_eq!((l.value, l.reason), (7.0, None));
    }
}
