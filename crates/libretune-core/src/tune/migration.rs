//! Tune migration detection and handling
//!
//! Compares tune file constant manifests with current INI definitions
//! to detect version differences and suggest migrations.

use serde::{Deserialize, Serialize};

use super::ConstantManifestEntry;
use crate::ini::{Constant, EcuDefinition};

/// A report of differences between a tune's saved manifest and current INI
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
pub struct MigrationReport {
    /// Constants in the new INI that weren't in the tune
    pub missing_in_tune: Vec<String>,

    /// Constants in the tune that aren't in the new INI
    pub missing_in_ini: Vec<String>,

    /// Constants whose type or shape changed
    pub type_changed: Vec<ConstantChange>,

    /// Constants whose scale/translate changed (may affect values)
    pub scale_changed: Vec<ConstantChange>,

    /// Constants whose page/offset moved but type and scale/translate are
    /// unchanged. The app already applies constants by name against the
    /// current definition's page/offset, so this doesn't affect the values
    /// that get written — it's purely informational.
    pub location_changed: Vec<ConstantChange>,

    /// True if all changes can be auto-migrated safely
    pub can_auto_migrate: bool,

    /// True if user should review changes before applying
    pub requires_user_review: bool,

    /// Overall severity: "none", "low", "medium", "high"
    pub severity: String,
}

/// Details about a constant that changed between INI versions
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConstantChange {
    /// Constant name
    pub name: String,

    /// Old value (from tune manifest)
    pub old_type: String,
    pub old_page: u8,
    pub old_offset: u16,
    pub old_scale: f64,
    pub old_translate: f64,

    /// New value (from current INI)
    pub new_type: String,
    pub new_page: u8,
    pub new_offset: u16,
    pub new_scale: f64,
    pub new_translate: f64,

    /// Description of what changed
    pub change_description: String,
}

impl ConstantChange {
    pub(crate) fn new(old: &ConstantManifestEntry, new: &Constant, what: String) -> Self {
        Self {
            name: old.name.clone(),
            old_type: old.data_type.clone(),
            old_page: old.page,
            old_offset: old.offset,
            old_scale: old.scale,
            old_translate: old.translate,
            new_type: format!("{:?}", new.data_type),
            new_page: new.page,
            new_offset: new.offset,
            new_scale: new.scale,
            new_translate: new.translate,
            change_description: what,
        }
    }
}

impl MigrationReport {
    /// Add options the definition calls something else now
    /// ([`super::layout::rename_options`]), for the user to check.
    pub fn add_renamed_options(&mut self, options: Vec<ConstantChange>) {
        if options.is_empty() {
            return;
        }
        self.type_changed.extend(options);
        self.requires_user_review = true;
        self.can_auto_migrate = false;
        self.severity = "high".to_string();
    }

    /// Create an empty report (no changes detected)
    pub fn empty() -> Self {
        Self {
            missing_in_tune: Vec::new(),
            missing_in_ini: Vec::new(),
            type_changed: Vec::new(),
            scale_changed: Vec::new(),
            location_changed: Vec::new(),
            can_auto_migrate: true,
            requires_user_review: false,
            severity: "none".to_string(),
        }
    }

    /// Check if there are any differences
    pub fn has_changes(&self) -> bool {
        !self.missing_in_tune.is_empty()
            || !self.missing_in_ini.is_empty()
            || !self.type_changed.is_empty()
            || !self.scale_changed.is_empty()
            || !self.location_changed.is_empty()
    }

    /// Get a summary of the changes
    pub fn summary(&self) -> String {
        let mut parts = Vec::new();

        if !self.missing_in_tune.is_empty() {
            parts.push(format!("{} new constants", self.missing_in_tune.len()));
        }
        if !self.missing_in_ini.is_empty() {
            parts.push(format!("{} removed constants", self.missing_in_ini.len()));
        }
        if !self.type_changed.is_empty() {
            parts.push(format!("{} type changes", self.type_changed.len()));
        }
        if !self.scale_changed.is_empty() {
            parts.push(format!("{} scale changes", self.scale_changed.len()));
        }
        if !self.location_changed.is_empty() {
            parts.push(format!("{} location changes", self.location_changed.len()));
        }

        if parts.is_empty() {
            "No changes detected".to_string()
        } else {
            parts.join(", ")
        }
    }
}

/// Compare a tune's saved manifest against current INI definition
pub fn compare_manifests(
    saved_manifest: &[ConstantManifestEntry],
    current_ini: &EcuDefinition,
) -> MigrationReport {
    let mut report = MigrationReport::empty();

    // Build lookup from manifest entries
    let saved_map: std::collections::HashMap<&str, &ConstantManifestEntry> = saved_manifest
        .iter()
        .map(|e| (e.name.as_str(), e))
        .collect();

    // Check for constants in INI but not in tune (new constants)
    for (name, constant) in &current_ini.constants {
        if !saved_map.contains_key(name.as_str()) {
            // Skip PC variables (they're local-only)
            if constant.is_pc_variable {
                continue;
            }
            report.missing_in_tune.push(name.clone());
        }
    }

    // Check each saved constant against current INI
    for entry in saved_manifest {
        if let Some(current) = current_ini.constants.get(&entry.name) {
            // Constant exists in both - check for changes
            let current_type = format!("{:?}", current.data_type);
            let current_extent = super::layout::extent(current);
            let resized = entry.extent.is_some() && entry.extent != current_extent;

            // Check if type changed
            if entry.data_type != current_type || resized {
                report.type_changed.push(ConstantChange {
                    name: entry.name.clone(),
                    old_type: entry.data_type.clone(),
                    old_page: entry.page,
                    old_offset: entry.offset,
                    old_scale: entry.scale,
                    old_translate: entry.translate,
                    new_type: current_type.clone(),
                    new_page: current.page,
                    new_offset: current.offset,
                    new_scale: current.scale,
                    new_translate: current.translate,
                    change_description: if entry.data_type != current_type {
                        format!("Type changed from {} to {}", entry.data_type, current_type)
                    } else {
                        format!(
                            "Size changed from {} to {}",
                            entry.extent.as_deref().unwrap_or("one value"),
                            current_extent.as_deref().unwrap_or("one value")
                        )
                    },
                });
            }
            // Check if scale/translate changed (affects display values)
            else if (entry.scale - current.scale).abs() > 1e-9
                || (entry.translate - current.translate).abs() > 1e-9
            {
                report.scale_changed.push(ConstantChange {
                    name: entry.name.clone(),
                    old_type: entry.data_type.clone(),
                    old_page: entry.page,
                    old_offset: entry.offset,
                    old_scale: entry.scale,
                    old_translate: entry.translate,
                    new_type: current_type,
                    new_page: current.page,
                    new_offset: current.offset,
                    new_scale: current.scale,
                    new_translate: current.translate,
                    change_description: format!(
                        "Scale changed from {}*x+{} to {}*x+{}",
                        entry.scale, entry.translate, current.scale, current.translate
                    ),
                });
            }
            // Check if page/offset moved (type and scale/translate unchanged)
            else if entry.page != current.page || entry.offset != current.offset {
                report.location_changed.push(ConstantChange {
                    name: entry.name.clone(),
                    old_type: entry.data_type.clone(),
                    old_page: entry.page,
                    old_offset: entry.offset,
                    old_scale: entry.scale,
                    old_translate: entry.translate,
                    new_type: current_type,
                    new_page: current.page,
                    new_offset: current.offset,
                    new_scale: current.scale,
                    new_translate: current.translate,
                    change_description: format!(
                        "Moved from page {} offset {} to page {} offset {}",
                        entry.page, entry.offset, current.page, current.offset
                    ),
                });
            }
        } else {
            // Constant was in tune but not in current INI
            report.missing_in_ini.push(entry.name.clone());
        }
    }

    // Determine severity and migration flags
    if !report.type_changed.is_empty() || !report.missing_in_ini.is_empty() {
        report.requires_user_review = true;
        report.can_auto_migrate = false;
        report.severity = "high".to_string();
    } else if !report.scale_changed.is_empty() {
        report.requires_user_review = true;
        report.can_auto_migrate = true;
        report.severity = "medium".to_string();
    } else if !report.missing_in_tune.is_empty() || !report.location_changed.is_empty() {
        // Only new constants and/or page/offset moves - values are either
        // defaulted or already applied correctly by name, so this can
        // auto-migrate without review.
        report.can_auto_migrate = true;
        report.requires_user_review = false;
        report.severity = "low".to_string();
    }

    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_empty_manifest_comparison() {
        // Empty manifest should report all INI constants as missing
        let manifest = vec![];
        let def = EcuDefinition::default();

        let report = compare_manifests(&manifest, &def);
        assert!(!report.has_changes());
        assert_eq!(report.severity, "none");
    }

    #[test]
    fn test_migration_report_summary() {
        let mut report = MigrationReport::empty();
        report.missing_in_tune = vec!["const1".to_string(), "const2".to_string()];
        report.missing_in_ini = vec!["old_const".to_string()];

        let summary = report.summary();
        assert!(summary.contains("2 new constants"));
        assert!(summary.contains("1 removed constants"));
    }

    #[test]
    fn test_location_change_detected_when_type_and_scale_unchanged() {
        // Regression test: a constant whose page/offset moved between INI
        // versions, with type and scale/translate unchanged, must not be
        // silently invisible to the report.
        use crate::ini::Constant;

        let manifest = vec![ConstantManifestEntry {
            name: "egoCorrection".to_string(),
            data_type: "U08".to_string(),
            page: 3,
            offset: 50,
            scale: 1.0,
            translate: 0.0,
            extent: None,
        }];

        let mut def = EcuDefinition::default();
        def.constants.insert(
            "egoCorrection".to_string(),
            Constant {
                name: "egoCorrection".to_string(),
                page: 5,
                offset: 100,
                ..Constant::default()
            },
        );

        let report = compare_manifests(&manifest, &def);

        assert!(report.has_changes());
        assert_eq!(report.location_changed.len(), 1);
        assert!(report.type_changed.is_empty());
        assert!(report.scale_changed.is_empty());
        assert_eq!(report.severity, "low");
        assert!(report.can_auto_migrate);
        assert!(!report.requires_user_review);

        let change = &report.location_changed[0];
        assert_eq!(change.old_page, 3);
        assert_eq!(change.old_offset, 50);
        assert_eq!(change.new_page, 5);
        assert_eq!(change.new_offset, 100);
    }

    #[test]
    fn test_type_change_takes_precedence_over_location_change() {
        // If type AND location both changed, the constant should be
        // classified as a type change (higher severity), not a location
        // change — matching the existing type-vs-scale precedence.
        use crate::ini::{Constant, DataType};

        let manifest = vec![ConstantManifestEntry {
            name: "rpmLimit".to_string(),
            data_type: "U08".to_string(),
            page: 3,
            offset: 50,
            scale: 1.0,
            translate: 0.0,
            extent: None,
        }];

        let mut def = EcuDefinition::default();
        def.constants.insert(
            "rpmLimit".to_string(),
            Constant {
                name: "rpmLimit".to_string(),
                page: 5,
                offset: 100,
                data_type: DataType::U16,
                ..Constant::default()
            },
        );

        let report = compare_manifests(&manifest, &def);

        assert_eq!(report.type_changed.len(), 1);
        assert!(report.location_changed.is_empty());
        assert_eq!(report.severity, "high");
    }
}
