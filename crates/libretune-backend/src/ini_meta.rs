//! INI metadata commands (tables, curves, frontpage, gauges).

use crate::string_context::{build_string_context, numeric_context_from_tune_def};
use crate::{Backend, BackendResult};
use libretune_core::ini::expression::evaluate_display_string;
use serde::Serialize;

#[derive(Serialize)]
pub struct TableInfo {
    pub name: String,
    pub title: String,
}

#[derive(Serialize)]
pub struct CurveInfo {
    pub name: String,
    pub title: String,
}

/// Gauge configuration info returned to frontend
#[derive(Serialize, Debug, Clone, PartialEq)]
pub struct GaugeInfo {
    pub name: String,
    pub channel: String,
    pub title: String,
    pub units: String,
    pub lo: f64,
    pub hi: f64,
    pub low_warning: f64,
    pub high_warning: f64,
    pub low_danger: f64,
    pub high_danger: f64,
    pub digits: u8,
}

/// FrontPage indicator info returned to frontend
#[derive(Serialize)]
pub struct FrontPageIndicatorInfo {
    pub expression: String,
    pub label_off: String,
    pub label_on: String,
    pub bg_off: String,
    pub fg_off: String,
    pub bg_on: String,
    pub fg_on: String,
}

/// FrontPage configuration info returned to frontend
#[derive(Serialize)]
pub struct FrontPageInfo {
    /// Gauge names for gauge1-gauge8 (references to [GaugeConfigurations])
    pub gauges: Vec<String>,
    /// Status indicators
    pub indicators: Vec<FrontPageIndicatorInfo>,
}

/// Get all gauge configurations from the INI file.
///
/// Returns complete gauge definitions including channel bindings,
/// min/max ranges, warning thresholds, and display settings.
/// Used to configure dashboard gauges.
///
/// Returns: Vector of GaugeInfo for all defined gauges
/// Resolve one gauge numeric field: literal value, or its `{expression}`
/// evaluated against the current tune/default values. An expression that
/// cannot be resolved yields NaN (serialized as `null`), NOT the parser's
/// placeholder fallback — a bogus 100 here is what pegged RPM gauges at 100
/// after a range sync. The frontend treats non-finite as "keep the
/// dashboard's own value".
fn resolve_gauge_field(
    literal: f64,
    expr: Option<&str>,
    ctx: &std::collections::HashMap<String, f64>,
) -> f64 {
    let Some(expr) = expr else {
        return literal;
    };
    let parsed = match libretune_core::ini::expression::Parser::new(expr).parse() {
        Ok(p) => p,
        Err(_) => return f64::NAN,
    };
    match libretune_core::ini::expression::evaluate(&parsed, ctx, None) {
        Ok(v) => {
            let f = v.as_f64();
            if f.is_finite() {
                f
            } else {
                f64::NAN
            }
        }
        Err(_) => f64::NAN,
    }
}

/// Build the expression context for gauge ranges: scalar constant values from
/// the tune/cache, plus INI `defaultValue` entries (PcVariables like
/// `rpmhigh` live there) filling any gaps.
pub(crate) fn gauge_expr_context(
    def: &libretune_core::ini::EcuDefinition,
    tune: Option<&libretune_core::tune::TuneFile>,
    cache: Option<&libretune_core::tune::TuneCache>,
) -> std::collections::HashMap<String, f64> {
    let mut ctx = super::constant_values::collect_scalar_constant_values(def, tune, cache);
    // PC variables are not in the page bytes that collection reads, so it
    // gives them 0, which used to shadow the default below: a tune without
    // `rpmhigh` drew the tachometer from 0 to 0. Take them from where the
    // session keeps them (the cache's local values, which loading a tune
    // fills), then the tune, then the INI default.
    for (name, constant) in &def.constants {
        if !constant.is_pc_variable {
            continue;
        }
        let value = cache
            .and_then(|c| c.local_values.get(name).copied())
            .or_else(|| match tune?.get_value(name)? {
                libretune_core::tune::TuneValue::Scalar(v) => Some(*v),
                _ => None,
            })
            .or_else(|| def.default_values.get(name).copied());
        if let Some(value) = value {
            ctx.insert(name.clone(), value);
        }
    }
    for (name, value) in &def.default_values {
        ctx.entry(name.clone()).or_insert(*value);
    }
    ctx
}

fn gauge_to_info(
    g: &libretune_core::ini::GaugeConfig,
    ctx: &std::collections::HashMap<String, f64>,
    string_ctx: &libretune_core::ini::expression::StringContext,
) -> GaugeInfo {
    let display = |text: &str| evaluate_display_string(text, ctx, Some(string_ctx));
    gauge_info(g, ctx, display(&g.title), display(&g.units))
}

/// A gauge with its range and limits worked out in `ctx`, under a title and
/// units already made ready to show.
pub(crate) fn gauge_info(
    g: &libretune_core::ini::GaugeConfig,
    ctx: &std::collections::HashMap<String, f64>,
    title: String,
    units: String,
) -> GaugeInfo {
    GaugeInfo {
        name: g.name.clone(),
        channel: g.channel.clone(),
        title,
        units,
        lo: resolve_gauge_field(g.lo, g.lo_expr.as_deref(), ctx),
        hi: resolve_gauge_field(g.hi, g.hi_expr.as_deref(), ctx),
        low_warning: resolve_gauge_field(g.low_warning, g.low_warning_expr.as_deref(), ctx),
        high_warning: resolve_gauge_field(g.high_warning, g.high_warning_expr.as_deref(), ctx),
        low_danger: resolve_gauge_field(g.low_danger, g.low_danger_expr.as_deref(), ctx),
        high_danger: resolve_gauge_field(g.high_danger, g.high_danger_expr.as_deref(), ctx),
        digits: g.digits,
    }
}

impl Backend {
    /// Lists all available tables from the loaded INI definition.
    ///
    /// Returns basic info (name and title) for all tables defined in the INI.
    /// Used to populate menus and table selection UI.
    ///
    /// Returns: Sorted vector of TableInfo with name and title
    pub async fn get_tables(&self) -> BackendResult<Vec<TableInfo>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let mut tables: Vec<TableInfo> = def
            .tables
            .values()
            .map(|t| TableInfo {
                name: t.name.clone(),
                title: t.title.clone(),
            })
            .collect();
        tables.sort_by(|a, b| a.title.cmp(&b.title));
        Ok(tables)
    }

    /// Names of the tables a fuel tune may legitimately be applied to.
    ///
    /// [`get_tables`] returns every table in the INI, which is right for a table
    /// browser and wrong for a tuning picker: it put the ignition table two clicks
    /// from being scaled by measured/target AFR. Pickers use this instead, and the
    /// backend refuses the rest regardless of what the UI sends.
    pub async fn list_tunable_tables(&self) -> BackendResult<Vec<String>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        Ok(libretune_core::autotune::fuel_tunable_tables(def))
    }

    /// Names of the per-cylinder fuel trims among the tunable tables.
    ///
    /// A trim is tuned differently from a VE table (added to, from its own
    /// cylinder's sensor) and only as the primary, so the picker needs to know
    /// which entries are trims: to label them, and to keep them out of the
    /// secondary slot, which `start_autotune` refuses anyway. Uses the same
    /// admissibility test as [`list_tunable_tables`], so the two never disagree.
    pub async fn list_trim_tables(&self) -> BackendResult<Vec<String>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let mut names: Vec<String> = libretune_core::autotune::fuel_tunable_tables(def)
            .into_iter()
            .filter(|name| {
                def.get_table_by_name_or_map(name).is_some_and(|t| {
                    matches!(t.role, libretune_core::ini::TableRole::FuelTrim { .. })
                })
            })
            .collect();
        names.sort();
        Ok(names)
    }

    /// Lists all available curves from the loaded INI definition.
    ///
    /// Returns basic info (name and title) for all curves defined in the INI.
    /// Used to populate sidebar curve list and search UI.
    ///
    /// Returns: Sorted vector of CurveInfo with name and title
    pub async fn get_curves(&self) -> BackendResult<Vec<CurveInfo>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let mut curves: Vec<CurveInfo> = def
            .curves
            .values()
            .map(|c| CurveInfo {
                name: c.name.clone(),
                title: c.title.clone(),
            })
            .collect();
        curves.sort_by(|a, b| a.title.cmp(&b.title));
        Ok(curves)
    }

    /// Get the FrontPage definition from the INI file.
    ///
    /// FrontPage defines the default dashboard layout including which gauges
    /// and status indicators to show when the app first loads.
    ///
    /// Returns: Optional FrontPageInfo with gauge references and indicators
    pub async fn get_frontpage(&self) -> BackendResult<Option<FrontPageInfo>> {
        let string_ctx = build_string_context(self).await;
        let numeric = {
            let def = self.definition.lock().await;
            let tune = self.current_tune.lock().await;
            numeric_context_from_tune_def(tune.as_ref(), def.as_ref())
        };

        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        Ok(def.frontpage.as_ref().map(|fp| FrontPageInfo {
            gauges: fp.gauges.clone(),
            indicators: fp
                .indicators
                .iter()
                .map(|ind| FrontPageIndicatorInfo {
                    expression: ind.expression.clone(),
                    label_off: evaluate_display_string(&ind.label_off, &numeric, Some(&string_ctx)),
                    label_on: evaluate_display_string(&ind.label_on, &numeric, Some(&string_ctx)),
                    bg_off: libretune_core::ini::FrontPageIndicator::color_to_css(&ind.bg_off),
                    fg_off: libretune_core::ini::FrontPageIndicator::color_to_css(&ind.fg_off),
                    bg_on: libretune_core::ini::FrontPageIndicator::color_to_css(&ind.bg_on),
                    fg_on: libretune_core::ini::FrontPageIndicator::color_to_css(&ind.fg_on),
                })
                .collect(),
        }))
    }

    pub async fn get_gauge_configs(&self) -> BackendResult<Vec<GaugeInfo>> {
        let string_ctx = build_string_context(self).await;

        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        // Same lock order as get_all_constant_values: definition → cache → tune.
        let cache_guard = self.tune_cache.lock().await;
        let tune_guard = self.current_tune.lock().await;
        let ctx = gauge_expr_context(def, tune_guard.as_ref(), cache_guard.as_ref());

        let gauges: Vec<GaugeInfo> = def
            .gauges
            .values()
            .map(|g| gauge_to_info(g, &ctx, &string_ctx))
            .collect();
        Ok(gauges)
    }

    /// Get a single gauge configuration by name
    pub async fn get_gauge_config(&self, gauge_name: String) -> BackendResult<GaugeInfo> {
        let string_ctx = build_string_context(self).await;

        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let gauge = def
            .gauges
            .get(&gauge_name)
            .ok_or_else(|| format!("Gauge {} not found", gauge_name))?;

        // Same lock order as get_all_constant_values: definition → cache → tune.
        let cache_guard = self.tune_cache.lock().await;
        let tune_guard = self.current_tune.lock().await;
        let ctx = gauge_expr_context(def, tune_guard.as_ref(), cache_guard.as_ref());

        Ok(gauge_to_info(gauge, &ctx, &string_ctx))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::test_fixtures::{parse, INI_SYMBOLS};

    /// An INI with one of each thing the metadata commands list: a table, a
    /// curve, two gauges (one ranged by a PC variable's expression), a front
    /// page, a string constant and a constant that needs a power cycle.
    pub(crate) const META_INI: &str = r#"
[MegaTune]
signature = "meta test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 64

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
nCylinders = bits, U08, 1, [0:3], "1", "2", "3", "4", "5", "6", "7", "8"
veTable = array, U08, 8, [4x4], "%", 1, 0, 0, 255, 0
rpmBins = array, U08, 24, [4], "rpm", 100, 0, 0, 25500, 0
mapBins = array, U08, 28, [4], "kPa", 1, 0, 0, 255, 0
crankBins = array, U08, 32, [4], "C", 1, -40, -40, 215, 0
crankVals = array, U08, 36, [4], "%", 1, 0, 0, 255, 0
tuneName = string, ASCII, 40, 8

[PcVariables]
rpmhigh = scalar, U16, "rpm", 1, 0, 0, 30000, 0

[ConstantsExtensions]
requiresPowerCycle = nCylinders
defaultValue = rpmhigh, 7000

[TableEditor]
table = veTable1Tbl, veTable1Map, "VE Table", 1
   xBins = rpmBins, rpm
   yBins = mapBins, map
   zBins = veTable

[CurveEditor]
curve = crankCurve, "Cranking Enrichment"
   xBins = crankBins, coolant
   yBins = crankVals

[GaugeConfigurations]
tachometer = rpm, "Engine Speed", "RPM", 0, {rpmhigh}, 300, 600, 3000, 5000, 0, 0
mapGauge = map, "MAP", "kPa", 0, 255, 0, 20, 200, 245, 0, 0

[FrontPage]
gauge1 = tachometer
gauge2 = mapGauge
indicator = { running }, "Not Running", "Running", white, black, green, black
"#;

    /// A session with [`META_INI`] loaded and no project. The caller holds
    /// [`INI_SYMBOLS`].
    pub(crate) async fn session_with(ini: &str) -> Backend {
        let session = Backend::for_test();
        *session.definition.lock().await = Some(parse(ini));
        session
    }

    #[tokio::test]
    async fn tables_and_curves_are_listed_by_title() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;

        let tables = session.get_tables().await.unwrap();
        assert_eq!(
            tables
                .iter()
                .map(|t| (t.name.as_str(), t.title.as_str()))
                .collect::<Vec<_>>(),
            [("veTable1Tbl", "VE Table")]
        );
        let curves = session.get_curves().await.unwrap();
        assert_eq!(
            curves
                .iter()
                .map(|c| (c.name.as_str(), c.title.as_str()))
                .collect::<Vec<_>>(),
            [("crankCurve", "Cranking Enrichment")]
        );
        assert_eq!(
            session.list_tunable_tables().await.unwrap(),
            ["veTable1Tbl"]
        );
        assert!(session.list_trim_tables().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_front_page_lists_its_gauges_and_indicators() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;

        let fp = session.get_frontpage().await.unwrap().expect("front page");
        assert_eq!(fp.gauges, ["tachometer", "mapGauge"]);
        assert_eq!(fp.indicators.len(), 1);
        let ind = &fp.indicators[0];
        assert_eq!(ind.expression, "running");
        assert_eq!(
            (ind.label_off.as_str(), ind.label_on.as_str()),
            ("Not Running", "Running")
        );
        assert_eq!(
            ind.bg_on,
            libretune_core::ini::FrontPageIndicator::color_to_css("green")
        );
    }

    #[tokio::test]
    async fn an_ini_without_a_front_page_has_none() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(crate::test_fixtures::TEST_INI).await;
        assert!(session.get_frontpage().await.unwrap().is_none());
        assert!(session.get_gauge_configs().await.unwrap().is_empty());
    }

    /// `{rpmhigh}` is a PC variable: with no tune it is the INI's default, and
    /// the tune's value wins once one is loaded.
    #[tokio::test]
    async fn gauge_ranges_resolve_their_expressions() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;

        let tach = session.get_gauge_config("tachometer".into()).await.unwrap();
        assert_eq!(
            (tach.channel.as_str(), tach.title.as_str()),
            ("rpm", "Engine Speed")
        );
        assert_eq!(tach.hi, 7000.0);
        assert_eq!(
            (
                tach.low_danger,
                tach.low_warning,
                tach.high_warning,
                tach.high_danger
            ),
            (300.0, 600.0, 3000.0, 5000.0)
        );

        let mut tune = libretune_core::tune::TuneFile::new("meta test 1");
        tune.constants.insert(
            "rpmhigh".into(),
            libretune_core::tune::TuneValue::Scalar(6500.0),
        );
        *session.current_tune.lock().await = Some(tune);
        let gauges = session.get_gauge_configs().await.unwrap();
        assert_eq!(gauges.len(), 2);
        let tach = gauges.iter().find(|g| g.name == "tachometer").unwrap();
        assert_eq!(tach.hi, 6500.0);
        let map = gauges.iter().find(|g| g.name == "mapGauge").unwrap();
        assert_eq!((map.lo, map.hi), (0.0, 255.0));
    }

    /// Editing a PC variable changes the cache's local value, which then wins
    /// over the tune it was loaded from.
    #[tokio::test]
    async fn a_pc_variable_in_the_cache_ranges_the_gauge() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        let mut cache = {
            let def = session.definition.lock().await;
            libretune_core::tune::TuneCache::from_definition(def.as_ref().unwrap())
        };
        cache.local_values.insert("rpmhigh".into(), 8000.0);
        *session.tune_cache.lock().await = Some(cache);
        let tach = session.get_gauge_config("tachometer".into()).await.unwrap();
        assert_eq!(tach.hi, 8000.0);
    }

    #[tokio::test]
    async fn an_unknown_gauge_is_an_error() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = session_with(META_INI).await;
        let err = session.get_gauge_config("nope".into()).await.err().unwrap();
        assert!(err.to_string().contains("nope"), "{err}");
    }

    /// An expression that cannot be resolved is NaN (the frontend keeps its
    /// own value), never a made-up placeholder.
    #[test]
    fn an_unresolvable_gauge_field_is_nan_and_a_literal_is_kept() {
        let ctx = std::collections::HashMap::from([("x".to_string(), 2.0)]);
        assert_eq!(resolve_gauge_field(5.0, None, &ctx), 5.0);
        assert_eq!(resolve_gauge_field(5.0, Some("x * 3"), &ctx), 6.0);
        assert!(resolve_gauge_field(5.0, Some("!@#"), &ctx).is_nan());
    }

    #[tokio::test]
    async fn every_listing_needs_a_definition() {
        let session = Backend::for_test();
        assert!(session.get_tables().await.is_err());
        assert!(session.get_curves().await.is_err());
        assert!(session.list_tunable_tables().await.is_err());
        assert!(session.list_trim_tables().await.is_err());
        assert!(session.get_frontpage().await.is_err());
        assert!(session.get_gauge_configs().await.is_err());
        assert!(session.get_gauge_config("tachometer".into()).await.is_err());
    }
}
