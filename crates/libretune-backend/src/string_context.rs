//! Build a snapshot-based [`StringContext`] for INI expression evaluation.

use crate::Backend;
use libretune_core::ini::expression::StringContext;
use libretune_core::ini::{DataType, EcuDefinition, IncTableCache};
use libretune_core::protocol::ConnectionState;
use libretune_core::tune::{TuneFile, TuneValue};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// Refresh `.inc` search paths from the current project + definitions dirs.
pub fn refresh_inc_table_paths(
    cache: &Mutex<IncTableCache>,
    project_path: Option<&PathBuf>,
    definitions_dir: Option<PathBuf>,
) {
    let Ok(mut cache) = cache.lock() else {
        return;
    };
    cache.clear();
    if let Some(path) = project_path {
        cache.add_search_path(path.clone());
    }
    if let Some(dir) = definitions_dir {
        cache.add_search_path(dir);
    }
    for dir in libretune_core::ini::include_dirs() {
        cache.add_search_path(dir);
    }
}

/// Build a numeric evaluation context from tune scalar/bool/bits constants.
/// A tune holds a bitfield as its option's label: `def` turns it into the
/// index, and without one it is left out, which an expression reads as 0.
pub fn numeric_context_from_tune_def(
    tune: Option<&TuneFile>,
    def: Option<&EcuDefinition>,
) -> HashMap<String, f64> {
    let mut context = HashMap::new();
    let Some(tune) = tune else {
        return context;
    };
    let resolve = |name: &str, value: &TuneValue, dest: &mut HashMap<String, f64>| match value {
        TuneValue::Scalar(n) => {
            dest.insert(name.to_string(), *n);
        }
        TuneValue::Bool(b) => {
            dest.insert(name.to_string(), if *b { 1.0 } else { 0.0 });
        }
        TuneValue::Array(arr) if !arr.is_empty() => {
            dest.insert(name.to_string(), arr[0]);
        }
        TuneValue::String(s) => {
            if let Some(idx) = def
                .and_then(|d| d.constants.get(name))
                .and_then(|c| c.bit_value_for_label(s))
            {
                dest.insert(name.to_string(), idx as f64);
            }
        }
        _ => {}
    };
    for (name, value) in &tune.pc_variables {
        resolve(name, value, &mut context);
    }
    // An edited PC variable is here as well, and newer.
    for (name, value) in &tune.constants {
        resolve(name, value, &mut context);
    }
    context
}

/// Identifiers an expression mentions.
///
/// Used to build only the lookup maps an expression can actually reach. The
/// scan is deliberately over-inclusive - it returns every bare word, including
/// function names and keywords - because a spurious extra entry costs one map
/// insertion while a missing one would change the result.
pub fn referenced_identifiers(expression: &str) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut word = String::new();
    // A name cannot start with a digit, so a run beginning with one is a
    // numeric literal and is dropped rather than inserted as junk.
    let keep = |w: &str| w.starts_with(|c: char| c.is_alphabetic() || c == '_');
    for ch in expression.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            word.push(ch);
        } else if !word.is_empty() {
            let w = std::mem::take(&mut word);
            if keep(&w) {
                out.insert(w);
            }
        }
    }
    if !word.is_empty() && keep(&word) {
        out.insert(word);
    }
    out
}

type NameFilter<'a> = Option<&'a std::collections::HashSet<String>>;

fn wanted(filter: NameFilter, name: &str) -> bool {
    filter.is_none_or(|f| f.contains(name))
}

fn string_map_from_tune(
    tune: Option<&TuneFile>,
    def: Option<&EcuDefinition>,
    filter: NameFilter,
) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let Some(tune) = tune else {
        return map;
    };
    for (name, value) in tune.pc_variables.iter().chain(&tune.constants) {
        if !wanted(filter, name) {
            continue;
        }
        if let TuneValue::String(s) = value {
            let is_string_const = def
                .and_then(|d| d.constants.get(name))
                .map(|c| c.data_type == DataType::String)
                .unwrap_or(false);
            if is_string_const {
                map.insert(name.clone(), s.clone());
            }
        }
    }
    map
}

fn bit_options_map(
    def: Option<&EcuDefinition>,
    filter: NameFilter,
) -> HashMap<String, Vec<String>> {
    let mut map = HashMap::new();
    let Some(def) = def else {
        return map;
    };
    for (name, constant) in &def.constants {
        if !wanted(filter, name) {
            continue;
        }
        if !constant.bit_options.is_empty() {
            map.insert(name.clone(), constant.bit_options.clone());
        }
    }
    map
}

fn array_map_from_tune(tune: Option<&TuneFile>, filter: NameFilter) -> HashMap<String, Vec<f64>> {
    let mut map = HashMap::new();
    let Some(tune) = tune else {
        return map;
    };
    for (name, value) in tune.pc_variables.iter().chain(&tune.constants) {
        if !wanted(filter, name) {
            continue;
        }
        if let TuneValue::Array(arr) = value {
            map.insert(name.clone(), arr.clone());
        }
    }
    map
}

fn interpolate_array(values: &[f64], index: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    if index <= 0.0 {
        return Some(values[0]);
    }
    let max_idx = (values.len() - 1) as f64;
    if index >= max_idx {
        return Some(values[values.len() - 1]);
    }
    let lo = index.floor() as usize;
    let hi = lo + 1;
    let t = index - lo as f64;
    Some(values[lo] + t * (values[hi] - values[lo]))
}

/// Snapshot Backend into a [`StringContext`] (closures hold owned data / Arcs).
pub async fn build_string_context(state: &Backend) -> StringContext {
    build_string_context_filtered(state, None).await
}

/// As [`build_string_context`], but only populating entries an expression can
/// reach.
///
/// The unfiltered build clones every string constant, every array, and the
/// option list of every bitfield: on a real Speeduino INI that is 910
/// constants, 507 of them bitfields and 144 arrays, rebuilt on every call.
/// Measured against a live ECU it costs ~100 ms per call, and it is CPU rather
/// than lock contention (100.6 ms with the realtime stream stopped, 115.7 ms
/// with it running). The dashboard evaluates a visibility expression every
/// 250 ms per conditioned gauge, so a handful of them saturates the backend -
/// which is what made raising the realtime poll rate unusable.
///
/// An expression names a few identifiers, so building the rest is pure waste.
pub async fn build_string_context_filtered(
    state: &Backend,
    filter: NameFilter<'_>,
) -> StringContext {
    let def_guard = state.definition.lock().await;
    let tune_guard = state.current_tune.lock().await;
    let project_guard = state.current_project.lock().await;
    let demo = *state.demo_mode.lock().await;
    let streaming = state.streaming_task.lock().await.is_some();

    // The connection is consulted for exactly one boolean, so never wait on
    // its mutex here. This context builds while table writes hold the
    // connection for seconds (paced, verified serial I/O), and blocking on it
    // with `current_tune` held deadlocks those writes — they hold the
    // connection and then take `current_tune` — until something tears one
    // side down. A busy connection mutex means serial I/O is in flight,
    // which is itself proof of "online".
    let conn_online = match state.connection.try_lock() {
        Ok(g) => g
            .as_ref()
            .map(|c| c.state() == ConnectionState::Connected)
            .unwrap_or(false),
        Err(_) => true,
    };

    let string_values = string_map_from_tune(tune_guard.as_ref(), def_guard.as_ref(), filter);
    let bit_options = bit_options_map(def_guard.as_ref(), filter);
    let arrays = array_map_from_tune(tune_guard.as_ref(), filter);

    let projects_dir = state.projects_dir().display().to_string();
    let working_dir = project_guard
        .as_ref()
        .map(|p| p.path.display().to_string())
        .unwrap_or_default();

    let is_online = demo && streaming || conn_online;

    let start_time = state.app_start_epoch;
    let cache = Arc::clone(&state.inc_table_cache);

    drop(project_guard);
    drop(tune_guard);
    drop(def_guard);

    let mut ctx = StringContext {
        start_time: Some(start_time),
        ..Default::default()
    };

    ctx.get_string_value = Some(Box::new(move |name| string_values.get(name).cloned()));
    ctx.get_bit_options = Some(Box::new(move |name| bit_options.get(name).cloned()));
    ctx.get_projects_dir = Some(Box::new(move || projects_dir.clone()));
    ctx.get_working_dir = Some(Box::new(move || working_dir.clone()));
    ctx.is_online = Some(Box::new(move || is_online));
    ctx.array_value = Some(Box::new(move |name, index| {
        arrays.get(name).and_then(|v| interpolate_array(v, index))
    }));
    ctx.table_lookup = Some(Box::new(move |filename, lookup| {
        let Ok(mut cache) = cache.lock() else {
            return None;
        };
        cache
            .get_or_load(filename)
            .and_then(|table| table.lookup(lookup))
    }));

    ctx
}

#[cfg(test)]
mod filter_tests {
    use super::referenced_identifiers;

    /// The filter decides which of the INI's ~910 constants get cloned into the
    /// evaluation context, so it must never miss a name the expression can
    /// reach. Being over-inclusive is free; being under-inclusive changes the
    /// answer.
    #[test]
    fn finds_every_name_an_expression_can_reach() {
        let ids = referenced_identifiers("{ nCylinders > 4 && injType == 1 }");
        assert!(ids.contains("nCylinders"));
        assert!(ids.contains("injType"));

        // Underscores and digits are part of a name, not separators.
        let ids = referenced_identifiers("std_injection + rtc_trim * page2Value");
        assert!(ids.contains("std_injection"));
        assert!(ids.contains("rtc_trim"));
        assert!(ids.contains("page2Value"));

        // Names butted against punctuation must still be seen.
        let ids = referenced_identifiers("table(fuelLoadBins,rpm)>=veTable1Tbl");
        for want in ["table", "fuelLoadBins", "rpm", "veTable1Tbl"] {
            assert!(ids.contains(want), "missed {want}");
        }
    }

    #[test]
    fn an_expression_naming_nothing_yields_nothing() {
        assert!(referenced_identifiers("1 + 2 * (3 - 4)").is_empty());
    }
}

#[cfg(test)]
mod numeric_context_tests {
    use super::numeric_context_from_tune_def;
    use libretune_core::ini::{Constant, DataType, EcuDefinition};
    use libretune_core::tune::{TuneFile, TuneValue};

    #[test]
    fn bits_string_becomes_option_index() {
        let mut etb = Constant::new("etbFunctions1", 0, 0, DataType::Bits);
        etb.bit_options = vec!["None".into(), "Throttle 1".into()];
        let mut def = EcuDefinition::default();
        def.constants.insert("etbFunctions1".into(), etb);

        let mut tune = TuneFile::new("test");
        tune.constants.insert(
            "etbFunctions1".into(),
            TuneValue::String("Throttle 1".into()),
        );

        assert!(
            !super::numeric_context_from_tune_def(Some(&tune), None).contains_key("etbFunctions1")
        );
        assert_eq!(
            numeric_context_from_tune_def(Some(&tune), Some(&def)).get("etbFunctions1"),
            Some(&1.0)
        );
    }
}

#[cfg(test)]
mod context_tests {
    use super::*;
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS};
    use std::collections::HashSet;

    const STRING_INI: &str = r#"
[MegaTune]
signature = "context test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 32

page = 1
nCylinders = bits, U08, 0, [0:3], "1", "2", "3", "4", "5", "6", "7", "8"
veRow = array, U08, 1, [4], "%", 1, 0, 0, 255, 0
vehicleName = string, ASCII, 8, 16
"#;

    fn sample_tune() -> TuneFile {
        let mut tune = TuneFile::new("context test 1");
        let values = [
            ("vehicleName", TuneValue::String("Miata".into())),
            // A label stored for a bits constant is not a string value.
            ("nCylinders", TuneValue::String("4".into())),
            ("veRow", TuneValue::Array(vec![10.0, 20.0, 30.0, 40.0])),
        ];
        for (name, value) in values {
            tune.constants.insert(name.into(), value);
        }
        tune
    }

    #[tokio::test]
    async fn the_context_reads_the_open_projects_tune_and_definition() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(STRING_INI).await;
        *session.current_tune.lock().await = Some(sample_tune());
        let project_path = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .clone();

        let ctx = build_string_context(&session).await;

        let string = ctx.get_string_value.as_ref().unwrap();
        assert_eq!(string("vehicleName").as_deref(), Some("Miata"));
        assert_eq!(string("nCylinders"), None);
        let options = ctx.get_bit_options.as_ref().unwrap();
        assert_eq!(options("nCylinders").unwrap()[3], "4");
        let array = ctx.array_value.as_ref().unwrap();
        assert_eq!(array("veRow", 1.5), Some(25.0));
        assert_eq!(array("missing", 0.0), None);
        assert_eq!(
            (ctx.get_projects_dir.as_ref().unwrap())(),
            session.projects_dir().display().to_string()
        );
        assert_eq!(
            (ctx.get_working_dir.as_ref().unwrap())(),
            project_path.display().to_string()
        );
        assert!(!(ctx.is_online.as_ref().unwrap())());
        assert_eq!(ctx.start_time, Some(session.app_start_epoch));
    }

    #[tokio::test]
    async fn a_filtered_context_holds_only_the_names_asked_for() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(STRING_INI).await;
        *session.current_tune.lock().await = Some(sample_tune());
        let names: HashSet<String> = ["veRow".to_string()].into();

        let ctx = build_string_context_filtered(&session, Some(&names)).await;

        assert_eq!(
            (ctx.array_value.as_ref().unwrap())("veRow", 0.0),
            Some(10.0)
        );
        assert_eq!(
            (ctx.get_string_value.as_ref().unwrap())("vehicleName"),
            None
        );
        assert_eq!((ctx.get_bit_options.as_ref().unwrap())("nCylinders"), None);
    }

    #[tokio::test]
    async fn demo_mode_streaming_counts_as_online() {
        let session = crate::Backend::for_test();
        *session.demo_mode.lock().await = true;
        *session.streaming_task.lock().await = Some(tokio::spawn(async {}));

        let ctx = build_string_context(&session).await;

        assert!((ctx.is_online.as_ref().unwrap())());
    }

    #[test]
    fn arrays_are_interpolated_and_clamped_to_their_ends() {
        let v = [10.0, 20.0, 40.0];
        assert_eq!(interpolate_array(&[], 1.0), None);
        assert_eq!(interpolate_array(&v, -3.0), Some(10.0));
        assert_eq!(interpolate_array(&v, 0.5), Some(15.0));
        assert_eq!(interpolate_array(&v, 1.25), Some(25.0));
        assert_eq!(interpolate_array(&v, 2.0), Some(40.0));
        assert_eq!(interpolate_array(&v, 9.0), Some(40.0));
    }

    #[test]
    fn numeric_context_takes_scalars_bools_first_elements_and_pc_variables() {
        let mut tune = TuneFile::new("x");
        tune.constants.insert("a".into(), TuneValue::Scalar(2.5));
        tune.constants.insert("b".into(), TuneValue::Bool(true));
        tune.constants
            .insert("c".into(), TuneValue::Array(vec![7.0, 8.0]));
        tune.constants.insert("d".into(), TuneValue::Array(vec![]));
        tune.constants
            .insert("e".into(), TuneValue::String("label".into()));
        tune.pc_variables
            .insert("pc".into(), TuneValue::Scalar(42.0));

        let ctx = numeric_context_from_tune_def(Some(&tune), None);

        assert_eq!(ctx.get("a"), Some(&2.5));
        assert_eq!(ctx.get("b"), Some(&1.0));
        assert_eq!(ctx.get("c"), Some(&7.0));
        assert_eq!(ctx.get("pc"), Some(&42.0));
        assert!(!ctx.contains_key("d"));
        assert!(
            !ctx.contains_key("e"),
            "a label needs the INI to become a number"
        );
        assert!(numeric_context_from_tune_def(None, None).is_empty());
    }

    /// Every table and constant writer holds the connection through seconds
    /// of paced serial I/O, then takes `current_tune`. Building the context
    /// used to take them the other way round, which deadlocked; it now only
    /// tries the connection.
    #[tokio::test]
    async fn the_context_builds_while_a_writer_holds_the_connection() {
        use std::time::Duration;
        let session = std::sync::Arc::new(crate::Backend::for_test());
        *session.definition.lock().await =
            Some(crate::test_fixtures::parse(crate::test_fixtures::TEST_INI));
        *session.connection.lock().await = Some(libretune_core::protocol::Connection::new(
            libretune_core::protocol::ConnectionConfig::default(),
        ));

        let (held, holding) = tokio::sync::oneshot::channel();
        let s = session.clone();
        let writer = tokio::spawn(async move {
            let _conn = s.connection.lock().await;
            held.send(()).unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
            let _tune = s.current_tune.lock().await;
        });
        holding.await.unwrap();

        let built = tokio::time::timeout(
            Duration::from_secs(5),
            super::build_string_context_filtered(&session, None),
        )
        .await;
        assert!(built.is_ok(), "deadlocked against a writer");
        writer.await.unwrap();
    }
}
