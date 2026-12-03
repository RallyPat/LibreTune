//! Tune values outside the limits the INI declares.
//!
//! A tune file can hold values outside a constant's `min`/`max`: written by
//! another app, made with an older INI, or set by firmware defaults. Registered
//! TS keeps such values as they are when it loads and sends a tune, so loading
//! does not clamp them either (only an edit is held to the limits). This lists
//! them, so the user can be told rather than have them changed silently.

use serde::Serialize;

use super::{TuneFile, TuneValue};
use crate::ini::{DataType, EcuDefinition};

/// A constant whose stored value lies outside its declared range.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct OutOfRangeValue {
    pub name: String,
    pub min: f64,
    pub max: f64,
    /// The stored value furthest outside the range.
    pub value: f64,
    /// How many cells are outside (1 for a scalar).
    pub cells: usize,
}

/// Numeric constants in `tune` with stored values outside their INI range,
/// sorted by name. Constants whose range is not resolved (see
/// [`crate::ini::Constant::range_resolved`]) are not judged.
pub fn values_outside_range(def: &EcuDefinition, tune: &TuneFile) -> Vec<OutOfRangeValue> {
    let mut found: Vec<OutOfRangeValue> = tune
        .constants
        .iter()
        .filter_map(|(name, value)| {
            let c = def.constants.get(name)?;
            if !c.range_resolved || matches!(c.data_type, DataType::Bits | DataType::String) {
                return None;
            }
            let (lo, hi) = (c.min.min(c.max), c.min.max(c.max));
            let values: &[f64] = match value {
                TuneValue::Scalar(v) => std::slice::from_ref(v),
                TuneValue::Array(a) => a,
                _ => return None,
            };
            let distance = |v: f64| if v < lo { lo - v } else { v - hi };
            let outside: Vec<f64> = values
                .iter()
                .copied()
                .filter(|v| v.is_finite() && (*v < lo || *v > hi))
                .collect();
            let worst = outside
                .iter()
                .copied()
                .max_by(|a, b| distance(*a).total_cmp(&distance(*b)))?;
            Some(OutOfRangeValue {
                name: name.clone(),
                min: lo,
                max: hi,
                value: worst,
                cells: outside.len(),
            })
        })
        .collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines verbatim from Speeduino release 202103 `reference/speeduino.ini`;
    /// values from a TS-saved tune for it.
    fn def() -> EcuDefinition {
        EcuDefinition::from_str(concat!(
            "[MegaTune]\n",
            "signature = \"speeduino 202103\"\n",
            "[Constants]\n",
            "page = 6\n",
            "      knock_threshold     = scalar, U08,      94,      \"Volts\",    0.1,    0.0,  0.0,  5.0,          1\n",
            "page = 10\n",
            "      vvtCLmaxDuty        = scalar, U08,     172,        \"%\",        1.0,       0.0,   0.0,     100.0,    0\n",
            "page = 9\n",
            "      candID          = array,    U16,   90,  [  8], \"\",         1.0,     0.0,   0.0,    255.0,      0\n",
            "page = 11\n",
            "      fanFreq          = scalar, U08,     61,   \"Hz\",  2.0,   0.0,   10,     511,    0\n",
            "      fanPin          = bits ,  U08,      2, [0:5], \"Board Default\", \"1\", \"2\"\n",
        ))
        .unwrap()
    }

    #[test]
    fn values_outside_the_ini_limits_are_listed() {
        let mut tune = TuneFile::new("speeduino 202103");
        let c = &mut tune.constants;
        c.insert("knock_threshold".into(), TuneValue::Scalar(7.5));
        c.insert("vvtCLmaxDuty".into(), TuneValue::Scalar(255.0));
        c.insert("fanFreq".into(), TuneValue::Scalar(6.0));
        c.insert(
            "candID".into(),
            TuneValue::Array(vec![15711.0, 15711.0, 300.0, 0.0, 0.0, 0.0, 0.0, 0.0]),
        );
        c.insert("fanPin".into(), TuneValue::String("63".into()));

        let found = values_outside_range(&def(), &tune);

        let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(
            names,
            ["candID", "fanFreq", "knock_threshold", "vvtCLmaxDuty"]
        );
        assert_eq!(found[0].cells, 3);
        assert_eq!(found[0].value, 15711.0, "the worst cell");
        assert_eq!((found[1].min, found[1].value), (10.0, 6.0));
    }

    #[test]
    fn values_inside_the_limits_are_not_listed() {
        let mut tune = TuneFile::new("speeduino 202103");
        tune.constants
            .insert("knock_threshold".into(), TuneValue::Scalar(5.0));
        tune.constants
            .insert("candID".into(), TuneValue::Array(vec![0.0, 255.0]));
        assert!(values_outside_range(&def(), &tune).is_empty());
    }
}
