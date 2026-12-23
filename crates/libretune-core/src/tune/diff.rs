//! Tune comparison / diff
//!
//! Compare two tune files to find differences.

use super::file::{TuneFile, TuneValue};
use serde::Serialize;

/// A difference between two tune files
#[derive(Debug, Clone, Serialize)]
pub struct TuneDifference {
    /// Name of the constant
    pub name: String,
    /// Value in the first tune (None if not present)
    pub value_a: Option<TuneValue>,
    /// Value in the second tune (None if not present)
    pub value_b: Option<TuneValue>,
    /// Numeric difference (for scalar values)
    pub numeric_diff: Option<f64>,
    /// Percentage difference (for scalar values)
    pub percent_diff: Option<f64>,
}

/// Result of comparing two tune files
#[derive(Debug, Serialize)]
pub struct TuneDiff {
    /// Differences found
    pub differences: Vec<TuneDifference>,
    /// Whether the signatures match
    pub signature_match: bool,
    /// Signature of tune A
    pub signature_a: String,
    /// Signature of tune B
    pub signature_b: String,
    /// Total constants in tune A
    pub total_constants_a: usize,
    /// Total constants in tune B
    pub total_constants_b: usize,
}

impl TuneDiff {
    /// Compare two tune files
    pub fn compare(tune_a: &TuneFile, tune_b: &TuneFile) -> Self {
        let mut differences = Vec::new();

        // Check signature
        let signature_match = tune_a.signature == tune_b.signature;

        // Find all unique constant names
        let mut all_names: Vec<&String> = tune_a
            .constants
            .keys()
            .chain(tune_b.constants.keys())
            .collect();
        all_names.sort();
        all_names.dedup();

        // Compare each constant
        for name in all_names {
            let value_a = tune_a.constants.get(name);
            let value_b = tune_b.constants.get(name);

            let is_different = match (value_a, value_b) {
                (None, None) => false,
                (Some(_), None) | (None, Some(_)) => true,
                (Some(a), Some(b)) => !values_equal(a, b),
            };

            if is_different {
                // Compute numeric diffs for scalars
                let (numeric_diff, percent_diff) = match (value_a, value_b) {
                    (Some(TuneValue::Scalar(a)), Some(TuneValue::Scalar(b))) => {
                        let diff = b - a;
                        let pct = if a.abs() > 1e-9 {
                            Some((diff / a) * 100.0)
                        } else {
                            None
                        };
                        (Some(diff), pct)
                    }
                    _ => (None, None),
                };

                differences.push(TuneDifference {
                    name: name.clone(),
                    value_a: value_a.cloned(),
                    value_b: value_b.cloned(),
                    numeric_diff,
                    percent_diff,
                });
            }
        }

        Self {
            differences,
            signature_match,
            signature_a: tune_a.signature.clone(),
            signature_b: tune_b.signature.clone(),
            total_constants_a: tune_a.constants.len(),
            total_constants_b: tune_b.constants.len(),
        }
    }

    /// Check if the tunes are identical
    pub fn is_identical(&self) -> bool {
        self.differences.is_empty() && self.signature_match
    }

    /// Get the number of differences
    pub fn difference_count(&self) -> usize {
        self.differences.len()
    }

    /// Apply selected changes from source tune to target tune (cherry-pick merge)
    /// `constant_names` is the list of constants to apply from the "B" side
    /// Returns the number of constants merged
    pub fn merge_selected(
        target: &mut TuneFile,
        source: &TuneFile,
        constant_names: &[String],
    ) -> usize {
        let mut merged = 0;
        for name in constant_names {
            if let Some(value) = source.constants.get(name) {
                target.set_constant(name.clone(), value.clone());
                // Preserve the page mapping from source if available
                if let Some(page) = source.constant_pages.get(name) {
                    target.constant_pages.insert(name.clone(), *page);
                }
                merged += 1;
            }
        }
        if merged > 0 {
            target.touch();
        }
        merged
    }
}

/// Check if two TuneValues are equal
fn values_equal(a: &TuneValue, b: &TuneValue) -> bool {
    match (a, b) {
        (TuneValue::Scalar(x), TuneValue::Scalar(y)) => (x - y).abs() < 1e-9,
        (TuneValue::Bool(x), TuneValue::Bool(y)) => x == y,
        (TuneValue::String(x), TuneValue::String(y)) => x == y,
        (TuneValue::Array(x), TuneValue::Array(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y.iter())
                    .all(|(a, b): (&f64, &f64)| (a - b).abs() < 1e-9)
        }
        _ => false,
    }
}

/// How a difference reads at a glance (main's colours: ≥ 20 % high,
/// ≥ 5 % medium, else low; a setting only one tune has is added or
/// removed; a change with no percentage, a list or a word, is "changed").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Severity {
    High,
    Medium,
    Low,
    Changed,
    Added,
    Removed,
}

/// Which differences to show (main's All / Scalar / Added / Removed).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffFilter {
    #[default]
    All,
    /// Single numbers that changed.
    Scalar,
    /// Only in the second tune.
    Added,
    /// Only in the first tune.
    Removed,
}

/// The order to list them in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffSort {
    #[default]
    Name,
    /// By the size of the change.
    Change,
    /// By the size of the change in percent.
    Percent,
}

impl TuneDifference {
    pub fn severity(&self) -> Severity {
        match (&self.value_a, &self.value_b, self.percent_diff) {
            (None, Some(_), _) => Severity::Added,
            (Some(_), None, _) => Severity::Removed,
            (_, _, Some(p)) if p.abs() >= 20.0 => Severity::High,
            (_, _, Some(p)) if p.abs() >= 5.0 => Severity::Medium,
            (_, _, Some(_)) => Severity::Low,
            _ => Severity::Changed,
        }
    }

    /// For two lists of the same length: how many entries changed, of how
    /// many, and the biggest change (signed, B − A).
    pub fn list_change(&self) -> Option<(usize, usize, f64)> {
        let (Some(TuneValue::Array(a)), Some(TuneValue::Array(b))) = (&self.value_a, &self.value_b)
        else {
            return None;
        };
        if a.len() != b.len() {
            return None;
        }
        let mut changed = 0;
        let mut biggest = 0.0f64;
        for (x, y) in a.iter().zip(b) {
            let d = y - x;
            if d.abs() > 1e-9 {
                changed += 1;
                if d.abs() > biggest.abs() {
                    biggest = d;
                }
            }
        }
        Some((changed, a.len(), biggest))
    }
}

/// A value as the diff shows it: a number to two places, a word in
/// quotes, a short list in full, a long one as its length.
pub fn show_value(value: Option<&TuneValue>) -> String {
    match value {
        None => "—".into(),
        Some(TuneValue::Scalar(v)) => format!("{v:.2}"),
        Some(TuneValue::Bool(b)) => if *b { "On" } else { "Off" }.into(),
        Some(TuneValue::String(s)) => format!("\"{s}\""),
        Some(TuneValue::Array(a)) if a.len() <= 8 => format!(
            "[{}]",
            a.iter()
                .map(|v| format!("{v:.1}"))
                .collect::<Vec<_>>()
                .join(", ")
        ),
        Some(TuneValue::Array(a)) => format!("{} values", a.len()),
    }
}

impl TuneDiff {
    /// The differences to list: those `filter` keeps whose name has
    /// `search` in it (any case), in `sort` order (`ascending` or not).
    pub fn listed(
        &self,
        filter: DiffFilter,
        search: &str,
        sort: DiffSort,
        ascending: bool,
    ) -> Vec<&TuneDifference> {
        let search = search.trim().to_lowercase();
        let mut out: Vec<&TuneDifference> = self
            .differences
            .iter()
            .filter(|d| match filter {
                DiffFilter::All => true,
                DiffFilter::Scalar => d.numeric_diff.is_some(),
                DiffFilter::Added => d.value_a.is_none(),
                DiffFilter::Removed => d.value_b.is_none(),
            })
            .filter(|d| search.is_empty() || d.name.to_lowercase().contains(&search))
            .collect();
        let size = |d: &TuneDifference, by: DiffSort| match by {
            DiffSort::Change => d
                .numeric_diff
                .or_else(|| d.list_change().map(|c| c.2))
                .unwrap_or(0.0)
                .abs(),
            _ => d.percent_diff.unwrap_or(0.0).abs(),
        };
        out.sort_by(|a, b| {
            let order = match sort {
                DiffSort::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
                by => size(a, by)
                    .partial_cmp(&size(b, by))
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.name.cmp(&b.name)),
            };
            if ascending {
                order
            } else {
                order.reverse()
            }
        });
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_diff_identical() {
        let tune_a = TuneFile::new("test");
        let tune_b = TuneFile::new("test");

        let diff = TuneDiff::compare(&tune_a, &tune_b);
        assert!(diff.is_identical());
    }

    #[test]
    fn test_diff_different() {
        let mut tune_a = TuneFile::new("test");
        let mut tune_b = TuneFile::new("test");

        tune_a.set_constant("reqFuel", TuneValue::Scalar(10.0));
        tune_b.set_constant("reqFuel", TuneValue::Scalar(12.0));

        let diff = TuneDiff::compare(&tune_a, &tune_b);
        assert!(!diff.is_identical());
        assert_eq!(diff.difference_count(), 1);
        // Should have numeric diff
        assert!((diff.differences[0].numeric_diff.unwrap() - 2.0).abs() < 1e-9);
        assert!((diff.differences[0].percent_diff.unwrap() - 20.0).abs() < 1e-9);
    }

    #[test]
    fn test_merge_selected() {
        let mut target = TuneFile::new("test");
        let mut source = TuneFile::new("test");

        target.set_constant("reqFuel", TuneValue::Scalar(10.0));
        target.set_constant("advance", TuneValue::Scalar(15.0));
        source.set_constant("reqFuel", TuneValue::Scalar(12.0));
        source.set_constant("advance", TuneValue::Scalar(20.0));
        source.set_constant("newConst", TuneValue::Scalar(5.0));

        // Only merge reqFuel and newConst, leave advance alone
        let merged = TuneDiff::merge_selected(
            &mut target,
            &source,
            &["reqFuel".to_string(), "newConst".to_string()],
        );
        assert_eq!(merged, 2);

        // reqFuel should be updated
        if let Some(TuneValue::Scalar(v)) = target.get_constant("reqFuel") {
            assert!((v - 12.0).abs() < 1e-9);
        } else {
            panic!("reqFuel not found");
        }

        // advance should remain unchanged
        if let Some(TuneValue::Scalar(v)) = target.get_constant("advance") {
            assert!((v - 15.0).abs() < 1e-9);
        } else {
            panic!("advance not found");
        }

        // newConst should be added
        assert!(target.get_constant("newConst").is_some());
    }

    #[test]
    fn differences_are_filtered_searched_sorted_and_graded() {
        use super::{show_value, DiffFilter, DiffSort, Severity};
        let mut a = TuneFile::new("sig");
        let mut b = TuneFile::new("sig");
        a.constants
            .insert("reqFuel".into(), TuneValue::Scalar(10.0));
        b.constants
            .insert("reqFuel".into(), TuneValue::Scalar(13.0));
        a.constants.insert("dwell".into(), TuneValue::Scalar(3.0));
        b.constants.insert("dwell".into(), TuneValue::Scalar(3.06));
        a.constants.insert("crank".into(), TuneValue::Scalar(100.0));
        b.constants.insert("crank".into(), TuneValue::Scalar(107.0));
        a.constants.insert("old".into(), TuneValue::Bool(true));
        b.constants
            .insert("new".into(), TuneValue::String("x".into()));
        a.constants
            .insert("ve".into(), TuneValue::Array(vec![1.0, 2.0, 3.0]));
        b.constants
            .insert("ve".into(), TuneValue::Array(vec![1.0, -2.0, 3.5]));
        let diff = TuneDiff::compare(&a, &b);
        let names = |l: Vec<&TuneDifference>| l.iter().map(|d| d.name.clone()).collect::<Vec<_>>();

        assert_eq!(
            names(diff.listed(DiffFilter::All, "", DiffSort::Name, true)),
            ["crank", "dwell", "new", "old", "reqFuel", "ve"]
        );
        assert_eq!(
            names(diff.listed(DiffFilter::Added, "", DiffSort::Name, true)),
            ["new"]
        );
        assert_eq!(
            names(diff.listed(DiffFilter::Removed, "", DiffSort::Name, true)),
            ["old"]
        );
        assert_eq!(
            names(diff.listed(DiffFilter::Scalar, "", DiffSort::Percent, false)),
            ["reqFuel", "crank", "dwell"]
        );
        assert_eq!(
            names(diff.listed(DiffFilter::All, "REQ", DiffSort::Name, true)),
            ["reqFuel"]
        );
        // A list sorts by its biggest change: ve's −4 is between crank's +7
        // and reqFuel's +3.
        assert_eq!(
            names(diff.listed(DiffFilter::All, "", DiffSort::Change, false))[..3],
            ["crank", "ve", "reqFuel"]
        );

        let by = |n: &str| diff.differences.iter().find(|d| d.name == n).unwrap();
        assert_eq!(by("reqFuel").severity(), Severity::High);
        assert_eq!(by("crank").severity(), Severity::Medium);
        assert_eq!(by("dwell").severity(), Severity::Low);
        assert_eq!(by("new").severity(), Severity::Added);
        assert_eq!(by("old").severity(), Severity::Removed);
        assert_eq!(by("ve").severity(), Severity::Changed);
        assert_eq!(by("ve").list_change(), Some((2, 3, -4.0)));
        assert_eq!(show_value(by("ve").value_a.as_ref()), "[1.0, 2.0, 3.0]");
        assert_eq!(show_value(by("new").value_a.as_ref()), "—");
        assert_eq!(show_value(by("old").value_a.as_ref()), "On");
        assert_eq!(
            show_value(Some(&TuneValue::Array(vec![0.0; 16]))),
            "16 values"
        );
    }
}
