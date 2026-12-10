//! Menu tree and searchable index commands.

use crate::constant_values::collect_scalar_constant_values;
use crate::string_context::build_string_context;
use crate::{Backend, BackendResult};
use libretune_core::ini::expression::StringContext;
use libretune_core::ini::{Menu, MenuItem};
use std::collections::HashMap;

/// Recursively add visibility/enabled flags to menu items without filtering them out
fn add_visibility_flags(
    items: &[MenuItem],
    context: &HashMap<String, f64>,
    string_ctx: &StringContext,
) -> Vec<MenuItem> {
    items
        .iter()
        .map(|item| {
            match item {
                MenuItem::Dialog {
                    label,
                    target,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => {
                    let visible = evaluate_visibility(visibility_condition, context, string_ctx);
                    let enabled = evaluate_visibility(enabled_condition, context, string_ctx);
                    MenuItem::Dialog {
                        label: label.clone(),
                        target: target.clone(),
                        visibility_condition: visibility_condition.clone(),
                        enabled_condition: enabled_condition.clone(),
                        visible,
                        enabled,
                    }
                }
                MenuItem::Table {
                    label,
                    target,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => {
                    let visible = evaluate_visibility(visibility_condition, context, string_ctx);
                    let enabled = evaluate_visibility(enabled_condition, context, string_ctx);
                    MenuItem::Table {
                        label: label.clone(),
                        target: target.clone(),
                        visibility_condition: visibility_condition.clone(),
                        enabled_condition: enabled_condition.clone(),
                        visible,
                        enabled,
                    }
                }
                MenuItem::SubMenu {
                    label,
                    items: sub_items,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => {
                    let visible = evaluate_visibility(visibility_condition, context, string_ctx);
                    let enabled = evaluate_visibility(enabled_condition, context, string_ctx);
                    // Recursively process children
                    let children_with_flags = add_visibility_flags(sub_items, context, string_ctx);
                    MenuItem::SubMenu {
                        label: label.clone(),
                        items: children_with_flags,
                        visibility_condition: visibility_condition.clone(),
                        enabled_condition: enabled_condition.clone(),
                        visible,
                        enabled,
                    }
                }
                MenuItem::Std {
                    label,
                    target,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => {
                    let visible = evaluate_visibility(visibility_condition, context, string_ctx);
                    let enabled = evaluate_visibility(enabled_condition, context, string_ctx);
                    MenuItem::Std {
                        label: label.clone(),
                        target: target.clone(),
                        visibility_condition: visibility_condition.clone(),
                        enabled_condition: enabled_condition.clone(),
                        visible,
                        enabled,
                    }
                }
                MenuItem::Help {
                    label,
                    target,
                    visibility_condition,
                    enabled_condition,
                    ..
                } => {
                    let visible = evaluate_visibility(visibility_condition, context, string_ctx);
                    let enabled = evaluate_visibility(enabled_condition, context, string_ctx);
                    MenuItem::Help {
                        label: label.clone(),
                        target: target.clone(),
                        visibility_condition: visibility_condition.clone(),
                        enabled_condition: enabled_condition.clone(),
                        visible,
                        enabled,
                    }
                }
                MenuItem::Separator => MenuItem::Separator,
            }
        })
        .collect()
}

/// Evaluate visibility condition - returns true if visible (or on error/missing condition)
pub fn evaluate_visibility(
    condition: &Option<String>,
    context: &HashMap<String, f64>,
    string_ctx: &StringContext,
) -> bool {
    if let Some(cond) = condition {
        let mut parser = libretune_core::ini::expression::Parser::new(cond);
        if let Ok(expr) = parser.parse() {
            if let Ok(val) =
                libretune_core::ini::expression::evaluate(&expr, context, Some(string_ctx))
            {
                return val.as_bool();
            }
        }
    }
    true // Default to visible
}

impl Backend {
    pub async fn get_menu_tree(
        &self,
        filter_context: Option<HashMap<String, f64>>,
    ) -> BackendResult<Vec<Menu>> {
        let string_ctx = build_string_context(self).await;
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        // Always return all menu items - visibility conditions are evaluated but items are never filtered out
        // This allows the frontend to show all items (grayed out if disabled) and enables search to find everything
        let cache_guard = self.tune_cache.lock().await;
        let tune_guard = self.current_tune.lock().await;
        let mut context =
            collect_scalar_constant_values(def, tune_guard.as_ref(), cache_guard.as_ref());
        if let Some(extra) = filter_context {
            for (k, v) in extra {
                if !def
                    .output_channels
                    .get(&k)
                    .is_some_and(|ch| ch.is_computed())
                {
                    context.insert(k, v);
                }
            }
            def.fold_computed_output_channels(&mut context);
        }
        let mut all_menus = Vec::new();
        for menu in &def.menus {
            let items_with_flags = add_visibility_flags(&menu.items, &context, &string_ctx);
            all_menus.push(Menu {
                name: menu.name.clone(),
                title: menu.title.clone(),
                items: items_with_flags,
            });
        }
        Ok(all_menus)
    }

    /// Builds a searchable index of all menu targets and their content.
    /// Maps target names to searchable terms (field labels, panel titles, etc.)
    /// This enables deep search - finding dialogs by their field contents.
    pub async fn get_searchable_index(&self) -> BackendResult<HashMap<String, Vec<String>>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let mut index: HashMap<String, Vec<String>> = HashMap::new();

        // Recursively collect searchable terms from a dialog and its nested panels
        fn collect_dialog_terms(
            dialog_name: &str,
            dialogs: &HashMap<String, libretune_core::ini::DialogDefinition>,
            visited: &mut std::collections::HashSet<String>,
            terms: &mut Vec<String>,
        ) {
            if !visited.insert(dialog_name.to_string()) {
                return; // Already visited, avoid cycles
            }
            let dialog = match dialogs.get(dialog_name) {
                Some(d) => d,
                None => return,
            };

            terms.push(dialog.title.clone());

            for component in &dialog.components {
                match component {
                    libretune_core::ini::DialogComponent::Label { text } => {
                        terms.push(text.clone());
                    }
                    libretune_core::ini::DialogComponent::Field { label, name, .. } => {
                        terms.push(label.clone());
                        terms.push(name.clone());
                    }
                    libretune_core::ini::DialogComponent::Checkbox { label, name, .. } => {
                        terms.push(label.clone());
                        terms.push(name.clone());
                    }
                    libretune_core::ini::DialogComponent::Slider { label, name, .. } => {
                        terms.push(label.clone());
                        terms.push(name.clone());
                    }
                    libretune_core::ini::DialogComponent::DisplayOnlyField {
                        label, name, ..
                    } => {
                        terms.push(label.clone());
                        if let Some(name) = name {
                            terms.push(name.clone());
                        }
                    }
                    libretune_core::ini::DialogComponent::RuntimeValue { label, name, .. } => {
                        terms.push(label.clone());
                        terms.push(name.clone());
                    }
                    libretune_core::ini::DialogComponent::Panel { name, .. } => {
                        // Recurse into the referenced sub-dialog
                        collect_dialog_terms(name, dialogs, visited, terms);
                    }
                    libretune_core::ini::DialogComponent::Table { name } => {
                        terms.push(name.clone());
                    }
                    libretune_core::ini::DialogComponent::LiveGraph { title, .. } => {
                        terms.push(title.clone());
                    }
                    libretune_core::ini::DialogComponent::Indicator {
                        label_off,
                        label_on,
                        ..
                    } => {
                        terms.push(label_off.clone());
                        terms.push(label_on.clone());
                    }
                    libretune_core::ini::DialogComponent::CommandButton { label, .. } => {
                        terms.push(label.clone());
                    }
                    libretune_core::ini::DialogComponent::Gauge { name, .. } => {
                        terms.push(name.clone());
                    }
                    libretune_core::ini::DialogComponent::SettingSelector { label, .. } => {
                        terms.push(label.clone());
                    }
                }
            }
        }

        // Index dialogs - collect field labels, panel titles, and nested panel content
        for dialog_name in def.dialogs.keys() {
            let mut terms: Vec<String> = Vec::new();
            let mut visited = std::collections::HashSet::new();
            collect_dialog_terms(dialog_name, &def.dialogs, &mut visited, &mut terms);

            if !terms.is_empty() {
                index.insert(dialog_name.clone(), terms);
            }
        }

        // Index tables - collect title, axis labels
        for (table_name, table) in &def.tables {
            let mut terms: Vec<String> = Vec::new();

            terms.push(table.title.clone());
            terms.push(table.x_bins.clone());

            if let Some(map_name) = &table.map_name {
                terms.push(map_name.clone());
            }
            if let Some(y_bins) = &table.y_bins {
                terms.push(y_bins.clone());
            }
            // Add the table's map constant name
            terms.push(table.map.clone());

            if !terms.is_empty() {
                index.insert(table_name.clone(), terms);
            }
        }

        // Index curves - collect title, axis labels
        for (curve_name, curve) in &def.curves {
            let mut terms: Vec<String> = Vec::new();

            terms.push(curve.title.clone());
            terms.push(curve.column_labels.0.clone()); // X label
            terms.push(curve.column_labels.1.clone()); // Y label

            // Add constant names
            terms.push(curve.x_bins.clone());
            terms.push(curve.y_bins.clone());

            if !terms.is_empty() {
                index.insert(curve_name.clone(), terms);
            }
        }

        Ok(index)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::ini_meta::tests::session_with;
    use crate::test_fixtures::INI_SYMBOLS;
    use libretune_core::tune::{TuneFile, TuneValue};

    /// An INI with a menu of each kind of item: a dialog whose panel nests
    /// another dialog, a separator, a dialog shown by a condition, one whose
    /// condition can't be parsed, a table, and a group holding a child.
    pub(crate) const MENU_INI: &str = r#"
[MegaTune]
signature = "menu test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 32

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
nCylinders = bits, U08, 1, [0:3], "1", "2", "3", "4", "5", "6", "7", "8"
idleMode = bits, U08, 2, [0:1], "Off", "On"
veTable = array, U08, 8, [2x2], "%", 1, 0, 0, 255, 0
rpmBins = array, U08, 12, [2], "rpm", 100, 0, 0, 25500, 0
mapBins = array, U08, 14, [2], "kPa", 1, 0, 0, 255, 0
tuneName = string, ASCII, 16, 8
warmBins = array, U08, 24, [2], "C", 1, -40, -40, 215, 0
warmVals = array, U08, 26, [2], "%", 1, 0, 0, 255, 0

[TableEditor]
table = veTable1Tbl, veTable1Map, "VE Table", 1
   xBins = rpmBins, rpm
   yBins = mapBins, map
   zBins = veTable

[CurveEditor]
curve = warmupCurve, "Warmup Enrichment"
   columnLabel = "Coolant", "Enrichment"
   xBins = warmBins, coolant
   yBins = warmVals

[Menu]
menu = "&Fuel"
   subMenu = engineSetup, "Engine Setup"
   subMenu = std_separator
   subMenu = idleSettings, "Idle", { idleMode == 1 }, {}
   subMenu = brokenDialog, "Broken", { (( }, {}
   subMenu = veTable1Tbl, "VE Table"
   groupMenu = "Advanced"
   groupChildMenu = engineSetup, "Engine Setup again"
   subMenu = std_realtime, "Dashboard", { idleMode == 1 }, {}

[UserDefined]
dialog = injectorPanel, "Injectors"
   field = "Required fuel", reqFuel
dialog = engineSetup, "Engine Setup"
   field = "Cylinders", nCylinders
   panel = injectorPanel
dialog = idleSettings, "Idle settings"
   field = "Idle mode", idleMode
dialog = loopA, "Loop A"
   field = "Fuel A", reqFuel
   panel = loopB
dialog = loopB, "Loop B"
   panel = loopA
"#;

    /// `(visible, enabled)` of the first item labelled `label`, at any depth.
    fn flags(items: &[MenuItem], label: &str) -> Option<(bool, bool)> {
        items.iter().find_map(|item| match item {
            MenuItem::Dialog {
                label: l,
                visible,
                enabled,
                ..
            }
            | MenuItem::Table {
                label: l,
                visible,
                enabled,
                ..
            }
            | MenuItem::Std {
                label: l,
                visible,
                enabled,
                ..
            }
            | MenuItem::Help {
                label: l,
                visible,
                enabled,
                ..
            } if l == label => Some((*visible, *enabled)),
            MenuItem::SubMenu {
                label: l,
                items,
                visible,
                enabled,
                ..
            } => {
                if l == label {
                    Some((*visible, *enabled))
                } else {
                    flags(items, label)
                }
            }
            _ => None,
        })
    }

    async fn session_with_idle_mode(mode: &str) -> Backend {
        let session = session_with(MENU_INI).await;
        let mut tune = TuneFile::new("menu test 1");
        tune.constants
            .insert("idleMode".into(), TuneValue::String(mode.into()));
        *session.current_tune.lock().await = Some(tune);
        session
    }

    #[tokio::test]
    async fn the_menu_tree_keeps_every_item_and_flags_its_visibility() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with_idle_mode("Off").await;

        let menus = session.get_menu_tree(None).await.unwrap();
        assert_eq!(menus.len(), 1);
        let items = &menus[0].items;
        // Nothing is filtered out: hidden items stay, so search finds them.
        assert_eq!(items.len(), 7, "{items:?}");
        assert!(matches!(items[1], MenuItem::Separator));
        assert!(matches!(items[4], MenuItem::Table { .. }));
        assert_eq!(flags(items, "Engine Setup"), Some((true, true)));
        assert_eq!(flags(items, "Idle"), Some((false, true)));
        assert_eq!(flags(items, "VE Table"), Some((true, true)));
        // A group's children are flagged too.
        assert_eq!(flags(items, "Advanced"), Some((true, true)));
        assert_eq!(flags(items, "Engine Setup again"), Some((true, true)));
        // Built-in targets are flagged like the rest.
        assert!(matches!(items[6], MenuItem::Std { .. }));
        assert_eq!(flags(items, "Dashboard"), Some((false, true)));
    }

    #[tokio::test]
    async fn a_condition_is_evaluated_against_the_tune() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with_idle_mode("On").await;

        let menus = session.get_menu_tree(None).await.unwrap();
        assert_eq!(flags(&menus[0].items, "Idle"), Some((true, true)));
    }

    #[tokio::test]
    async fn a_condition_that_cannot_be_parsed_leaves_the_item_visible() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with_idle_mode("Off").await;

        let menus = session.get_menu_tree(None).await.unwrap();
        assert_eq!(flags(&menus[0].items, "Broken"), Some((true, true)));
    }

    #[tokio::test]
    async fn values_from_the_caller_join_the_condition_context() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with_idle_mode("Off").await;

        let extra = HashMap::from([("idleMode".to_string(), 1.0)]);
        let menus = session.get_menu_tree(Some(extra)).await.unwrap();
        assert_eq!(flags(&menus[0].items, "Idle"), Some((true, true)));
    }

    #[tokio::test]
    async fn the_menu_tree_and_index_need_a_definition() {
        let session = Backend::for_test();
        assert!(session.get_menu_tree(None).await.is_err());
        assert!(session.get_searchable_index().await.is_err());
    }

    #[test]
    fn a_missing_condition_is_visible_and_a_false_one_is_not() {
        let strings = StringContext::default();
        let context = HashMap::from([("idleMode".to_string(), 0.0)]);
        assert!(evaluate_visibility(&None, &context, &strings));
        assert!(!evaluate_visibility(
            &Some("idleMode == 1".into()),
            &context,
            &strings
        ));
        assert!(evaluate_visibility(
            &Some("idleMode == 0".into()),
            &context,
            &strings
        ));
    }

    #[tokio::test]
    async fn the_search_index_reaches_into_nested_panels() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(MENU_INI).await;

        let index = session.get_searchable_index().await.unwrap();
        let engine = &index["engineSetup"];
        for term in [
            "Engine Setup",
            "Cylinders",
            "nCylinders",
            "Injectors",
            "Required fuel",
            "reqFuel",
        ] {
            assert!(engine.iter().any(|t| t == term), "{term} in {engine:?}");
        }
        // The nested panel is also indexed on its own.
        assert!(index["injectorPanel"].iter().any(|t| t == "reqFuel"));
    }

    #[tokio::test]
    async fn the_search_index_lists_tables_by_title_and_constants() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(MENU_INI).await;

        let index = session.get_searchable_index().await.unwrap();
        let mut terms = index["veTable1Tbl"].clone();
        terms.sort();
        assert_eq!(
            terms,
            ["VE Table", "mapBins", "rpmBins", "veTable", "veTable1Map"]
        );
    }

    #[tokio::test]
    async fn the_search_index_lists_curves_by_title_labels_and_constants() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(MENU_INI).await;

        let index = session.get_searchable_index().await.unwrap();
        let mut terms = index["warmupCurve"].clone();
        terms.sort();
        assert_eq!(
            terms,
            [
                "Coolant",
                "Enrichment",
                "Warmup Enrichment",
                "warmBins",
                "warmVals"
            ]
        );
    }

    #[tokio::test]
    async fn panels_that_include_each_other_are_indexed_once() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(MENU_INI).await;

        let index = session.get_searchable_index().await.unwrap();
        let a = &index["loopA"];
        assert_eq!(a.iter().filter(|t| *t == "Loop A").count(), 1, "{a:?}");
        assert_eq!(a.iter().filter(|t| *t == "Loop B").count(), 1, "{a:?}");
    }
}
