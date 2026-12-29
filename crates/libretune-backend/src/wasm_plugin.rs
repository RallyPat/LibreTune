//! WASM plugins.
//!
//! Frontend interface to the sandboxed WebAssembly plugin runtime
//! (see `libretune_core::plugin_system`).

use crate::{Backend, BackendResult};
use libretune_core::plugin_system::{
    Permission as WasmPermission, PluginConfig as WasmPluginConfig, PluginDataSnapshot,
    PluginManager as WasmPluginManager, PluginManifest as WasmPluginManifest,
    PluginProposal as WasmPluginProposal, TableSnapshot as WasmTableSnapshot,
};
use libretune_core::tune::TuneValue;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Parse the frontend's string permission names (e.g. from consent-dialog
/// checkboxes) into typed [`WasmPermission`]s, ignoring anything unrecognized
/// rather than failing the whole load — an unrecognized name just can't be
/// granted, which is the safe default.
fn parse_permissions(names: &[String]) -> Vec<WasmPermission> {
    names
        .iter()
        .filter_map(|n| match n.as_str() {
            "ReadTables" => Some(WasmPermission::ReadTables),
            "WriteConstants" => Some(WasmPermission::WriteConstants),
            "SubscribeChannels" => Some(WasmPermission::SubscribeChannels),
            "ExecuteActions" => Some(WasmPermission::ExecuteActions),
            _ => None,
        })
        .collect()
}

/// The four permissions a plugin can be granted, as the consent step offers
/// them: the name the backend takes, a title and what granting it allows.
pub const PLUGIN_PERMISSIONS: [(&str, &str, &str); 4] = [
    (
        "ReadTables",
        "Read tables",
        "Read the tune's tables and settings.",
    ),
    (
        "WriteConstants",
        "Write constants",
        "Change settings, written to the ECU like your own edits (not burned).",
    ),
    (
        "SubscribeChannels",
        "Read live values",
        "Read the ECU's live channels.",
    ),
    (
        "ExecuteActions",
        "Ask for actions",
        "Ask LibreTune to run actions. They aren't run yet: you see what it asked.",
    ),
];

/// The name a plugin file is loaded under: its file name without `.wasm`.
pub fn plugin_name_of(path: &std::path::Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

/// Serializable plugin info returned to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WasmPluginInfo {
    pub name: String,
    pub version: String,
    pub description: String,
    pub author: String,
    pub state: String,
    pub permissions: Vec<String>,
    pub exec_count: u64,
}

/// Ensure the WASM plugin manager is initialized.
fn new_plugin_manager() -> WasmPluginManager {
    WasmPluginManager::new(WasmPluginConfig {
        data_dir: String::new(),
        ecu_type: String::from("Unknown"),
        libretune_version: String::from(env!("CARGO_PKG_VERSION")),
    })
}

/// A constant a plugin proposed and that was actually applied.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppliedConstant {
    pub name: String,
    pub value: f64,
}

/// Result of one `execute_wasm_plugin` call, reported back to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WasmPluginExecutionResult {
    pub exec_count: u64,
    /// The plugin's own `plugin_execute()` return value, if it exported one.
    pub result_code: Option<i32>,
    /// Constants the plugin proposed that were actually written (through the
    /// same path a user-driven edit takes).
    pub applied_constants: Vec<AppliedConstant>,
    /// Action-scripting proposals the plugin made that were *not* applied —
    /// LibreTune's action-scripting engine has no generic "run this one
    /// action now" dispatcher yet, so these are surfaced as raw JSON rather
    /// than silently dropped or half-implemented.
    pub unapplied_actions: Vec<String>,
}

/// Build a read-only snapshot of current tune/table/channel data for a
/// plugin's `execute()` call.
///
/// Table and constant reads are offline-only — sourced from the synced tune
/// cache via [`crate::table_internals::get_table_data_internal`] and [`TuneFile::get_value`],
/// never a live ECU read — matching how the table editors already treat
/// synced data as authoritative, and sidestepping any risk of holding a lock
/// across ECU I/O while building this. Channel data comes from a single
/// best-effort realtime poll; if not connected, `channels` is simply empty
/// rather than failing the whole snapshot.
async fn build_plugin_data_snapshot(state: &Backend) -> PluginDataSnapshot {
    let table_names: Vec<String> = {
        let def_guard = state.definition.lock().await;
        def_guard
            .as_ref()
            .map(|d| d.tables.values().map(|t| t.name.clone()).collect())
            .unwrap_or_default()
    };

    let mut tables = HashMap::new();
    for name in &table_names {
        if let Ok(t) = crate::table_internals::get_table_data_internal(state, name).await {
            tables.insert(
                name.clone(),
                WasmTableSnapshot {
                    x_bins: t.x_bins,
                    y_bins: t.y_bins,
                    z_values: t.z_values,
                },
            );
        }
    }

    let constant_names: Vec<String> = {
        let def_guard = state.definition.lock().await;
        def_guard
            .as_ref()
            .map(|d| d.constants.keys().cloned().collect())
            .unwrap_or_default()
    };
    let mut constants = HashMap::new();
    {
        let tune_guard = state.current_tune.lock().await;
        if let Some(tune) = tune_guard.as_ref() {
            for name in &constant_names {
                match tune.get_value(name) {
                    Some(TuneValue::Scalar(v)) => {
                        constants.insert(name.clone(), *v);
                    }
                    Some(TuneValue::Bool(b)) => {
                        constants.insert(name.clone(), if *b { 1.0 } else { 0.0 });
                    }
                    _ => {}
                }
            }
        }
    }

    let channels = state.get_realtime_data().await.unwrap_or_default();

    PluginDataSnapshot {
        tables,
        constants,
        channels,
    }
}

impl Backend {
    /// Load a WASM plugin from a .wasm file.
    ///
    /// # Arguments
    /// * `path` - Path to the .wasm plugin file
    /// * `manifest_json` - JSON string with plugin manifest (the permissions the
    ///   plugin is *requesting*)
    /// * `approved_permissions` - The permission names the user actually
    ///   approved (e.g. via a consent dialog listing the manifest's request).
    ///   Only permissions present in both this list and the manifest are
    ///   granted — a manifest can never self-grant a permission the user didn't
    ///   check.
    ///
    /// Returns: Plugin name on success
    pub async fn load_wasm_plugin(
        &self,
        path: String,
        manifest_json: String,
        approved_permissions: Vec<String>,
    ) -> BackendResult<String> {
        let manifest: WasmPluginManifest = serde_json::from_str(&manifest_json)
            .map_err(|e| format!("Invalid plugin manifest: {}", e))?;

        let wasm_path = std::path::Path::new(&path);
        if !wasm_path.exists() {
            return Err(format!("WASM file not found: {}", path).into());
        }

        let approved = parse_permissions(&approved_permissions);

        let mut pm_guard = self.wasm_plugin_manager.lock().await;
        let pm = pm_guard.get_or_insert_with(new_plugin_manager);

        let name = pm.load_plugin(manifest, wasm_path, &approved)?;
        Ok(name)
    }

    /// Load a `.wasm` file with the permissions the user ticked. The plugin
    /// carries no manifest of its own, so its name comes from the file name
    /// and the manifest asks for exactly what was approved (as main's panel
    /// does). Returns the name it is loaded under.
    pub async fn load_wasm_plugin_file(
        &self,
        path: std::path::PathBuf,
        approved: Vec<String>,
    ) -> BackendResult<String> {
        let name = plugin_name_of(&path);
        let manifest = serde_json::json!({
            "name": name,
            "version": "1.0.0",
            "description": format!("Plugin loaded from {name}.wasm"),
            "author": "Unknown",
            "permissions": approved,
        })
        .to_string();
        self.load_wasm_plugin(path.to_string_lossy().into_owned(), manifest, approved)
            .await
    }

    /// Unload a WASM plugin by name.
    pub async fn unload_wasm_plugin(&self, name: String) -> BackendResult<()> {
        let mut pm_guard = self.wasm_plugin_manager.lock().await;
        let pm = pm_guard.as_mut().ok_or("Plugin manager not initialized")?;
        Ok(pm.unload_plugin(&name)?)
    }

    /// List all loaded WASM plugins with their info.
    pub async fn list_wasm_plugins(&self) -> BackendResult<Vec<WasmPluginInfo>> {
        let pm_guard = self.wasm_plugin_manager.lock().await;

        match pm_guard.as_ref() {
            Some(pm) => {
                let list = pm.list_plugins();
                Ok(list
                    .iter()
                    .map(|(name, stats)| {
                        let (version, description, author, permissions) =
                            if let Some(plugin) = pm.get_plugin(name) {
                                let m = plugin.manifest();
                                (
                                    m.version.clone(),
                                    m.description.clone(),
                                    m.author.clone(),
                                    plugin
                                        .granted_permissions()
                                        .iter()
                                        .map(|p| format!("{:?}", p))
                                        .collect(),
                                )
                            } else {
                                (String::new(), String::new(), String::new(), vec![])
                            };

                        WasmPluginInfo {
                            name: name.clone(),
                            version,
                            description,
                            author,
                            state: format!("{:?}", stats.state),
                            permissions,
                            exec_count: stats.exec_count,
                        }
                    })
                    .collect())
            }
            None => Ok(vec![]),
        }
    }

    /// Execute a WASM plugin by name against a fresh snapshot of current
    /// tune/table/channel data. Any `set_constant` proposal the plugin made
    /// (only reachable if `WriteConstants` was granted at load time) is applied
    /// afterward via the same [`crate::Backend::update_constant`]
    /// path a user-driven edit takes; `execute_action` proposals are returned
    /// unapplied.
    pub async fn execute_wasm_plugin(
        &self,
        name: String,
    ) -> BackendResult<WasmPluginExecutionResult> {
        let snapshot = build_plugin_data_snapshot(self).await;

        let result = {
            let mut pm_guard = self.wasm_plugin_manager.lock().await;
            let pm = pm_guard.as_mut().ok_or("Plugin manager not initialized")?;
            pm.execute_plugin(&name, snapshot)?
        };

        let mut applied_constants = Vec::new();
        let mut unapplied_actions = Vec::new();
        for proposal in result.proposals {
            match proposal {
                WasmPluginProposal::SetConstant {
                    name: const_name,
                    value,
                } => match self.update_constant(const_name.clone(), value).await {
                    Ok(()) => applied_constants.push(AppliedConstant {
                        name: const_name,
                        value,
                    }),
                    // In the tune, and sent to the ECU later.
                    Err(e) if crate::ecu_write::kept(&e.to_string()) => {
                        tracing::warn!("plugin '{name}': {e}");
                        applied_constants.push(AppliedConstant {
                            name: const_name,
                            value,
                        });
                    }
                    Err(e) => eprintln!(
                        "[WARN] plugin '{}' proposed constant '{}' = {} but the write failed: {}",
                        name, const_name, value, e
                    ),
                },
                WasmPluginProposal::ExecuteAction { action_json } => {
                    unapplied_actions.push(action_json);
                }
            }
        }

        Ok(WasmPluginExecutionResult {
            exec_count: result.exec_count,
            result_code: result.result_code,
            applied_constants,
            unapplied_actions,
        })
    }

    /// Get info about a specific WASM plugin.
    pub async fn get_wasm_plugin_info(&self, name: String) -> BackendResult<WasmPluginInfo> {
        let pm_guard = self.wasm_plugin_manager.lock().await;
        let pm = pm_guard.as_ref().ok_or("Plugin manager not initialized")?;

        let plugin = pm
            .get_plugin(&name)
            .ok_or_else(|| format!("Plugin '{}' not found", name))?;

        let stats = plugin.stats();
        let manifest = plugin.manifest();

        Ok(WasmPluginInfo {
            name: manifest.name.clone(),
            version: manifest.version.clone(),
            description: manifest.description.clone(),
            author: manifest.author.clone(),
            state: format!("{:?}", stats.state),
            permissions: plugin
                .granted_permissions()
                .iter()
                .map(|p| format!("{:?}", p))
                .collect(),
            exec_count: stats.exec_count,
        })
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{connect_simulator, ecu_page, parse, INI_SYMBOLS};
    use crate::Backend;
    use libretune_core::tune::{TuneFile, TuneValue};
    use std::sync::Arc;

    /// A page with one scalar, a bits field and a small table, and a realtime
    /// channel for the plugin's snapshot.
    const PLUGIN_INI: &str = r#"
[MegaTune]
signature = "plugin test 1"

[TunerStudio]
signature = "plugin test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
injLayout = bits, U08, 1, [0:0], "Paired", "Sequential"
veTable = array, U08, 2, [2x2], "%", 1, 0, 0, 255, 0
rpmBins = array, U08, 6, [2], "rpm", 100, 0, 0, 25500, 0
mapBins = array, U08, 8, [2], "kPa", 1, 0, 0, 255, 0

[OutputChannels]
ochBlockSize = 4
rpm = scalar, U16, 0, "rpm", 1, 0

[TableEditor]
table = veTbl, veMap, "VE", 1
xBins = rpmBins, rpm
yBins = mapBins, rpm
zBins = veTable
"#;

    /// Proposes two constant writes (one the INI has, one it does not) and
    /// an action, then returns `get_constant`'s status for `reqFuel`: 0 when
    /// the snapshot had it.
    const PLUGIN_WAT: &str = r#"
        (module
            (import "env" "get_constant" (func $get_constant (param i32 i32 i32) (result i32)))
            (import "env" "set_constant" (func $set_constant (param i32 i32 f32) (result i32)))
            (import "env" "execute_action" (func $execute_action (param i32 i32) (result i32)))
            (memory (export "memory") 1)
            (data (i32.const 0) "reqFuel")
            (data (i32.const 16) "noSuchThing")
            (data (i32.const 32) "{\"type\":\"pause\"}")
            (func (export "plugin_execute") (result i32)
                (drop (call $set_constant (i32.const 0) (i32.const 7) (f32.const 15)))
                (drop (call $set_constant (i32.const 16) (i32.const 11) (f32.const 1)))
                (drop (call $execute_action (i32.const 32) (i32.const 16)))
                (call $get_constant (i32.const 0) (i32.const 7) (i32.const 100))
            )
        )
    "#;

    const ALL: [&str; 4] = [
        "ReadTables",
        "WriteConstants",
        "SubscribeChannels",
        "ExecuteActions",
    ];

    fn manifest(name: &str, permissions: &[&str]) -> String {
        serde_json::json!({
            "name": name,
            "version": "1.2.3",
            "description": "a test plugin",
            "author": "Tests",
            "permissions": permissions,
        })
        .to_string()
    }

    fn write_plugin(dir: &tempfile::TempDir) -> String {
        let path = dir.path().join("plugin.wasm");
        std::fs::write(&path, wat::parse_str(PLUGIN_WAT).unwrap()).unwrap();
        path.to_string_lossy().into_owned()
    }

    #[tokio::test]
    async fn a_plugin_runs_on_a_snapshot_and_its_constant_writes_go_to_the_ecu() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        let def = parse(PLUGIN_INI);
        let mut tune = TuneFile::new("plugin test 1");
        tune.constants
            .insert("reqFuel".into(), TuneValue::Scalar(8.0));
        tune.constants
            .insert("injLayout".into(), TuneValue::Bool(true));
        // The page image the table is read from: VE 10..40, rpm bins
        // 1000/2000, map bins 50/100.
        tune.pages.insert(
            0,
            vec![80, 1, 10, 20, 30, 40, 10, 20, 50, 100, 0, 0, 0, 0, 0, 0],
        );
        *session.definition.lock().await = Some(def);
        *session.current_tune.lock().await = Some(tune);
        let _simulator = connect_simulator(&session).await;
        let snapshot = super::build_plugin_data_snapshot(&session).await;
        assert_eq!(
            snapshot.tables["veTbl"].z_values,
            [[10.0, 20.0], [30.0, 40.0]]
        );
        assert_eq!(snapshot.constants["reqFuel"], 8.0);
        assert_eq!(snapshot.constants["injLayout"], 1.0);
        assert!(snapshot.channels.contains_key("rpm"));
        let dir = tempfile::tempdir().unwrap();
        let wasm = write_plugin(&dir);

        // The user approved everything but channel subscriptions, and
        // something the runtime has never heard of.
        let name = session
            .load_wasm_plugin(
                wasm,
                manifest("tuner", &ALL),
                vec![
                    "ReadTables".into(),
                    "WriteConstants".into(),
                    "ExecuteActions".into(),
                    "FlyToTheMoon".into(),
                ],
            )
            .await
            .unwrap();
        assert_eq!(name, "tuner");

        let result = session.execute_wasm_plugin("tuner".into()).await.unwrap();
        assert_eq!(result.result_code, Some(0), "reqFuel was in the snapshot");
        assert_eq!(result.exec_count, 1);
        let applied: Vec<_> = result
            .applied_constants
            .iter()
            .map(|c| (c.name.as_str(), c.value))
            .collect();
        assert_eq!(applied, [("reqFuel", 15.0)], "the unknown one is skipped");
        assert_eq!(result.unapplied_actions, [r#"{"type":"pause"}"#]);
        assert_eq!(
            ecu_page(&session, 0).await[0],
            150,
            "15 ms at 0.1 per count"
        );

        let info = session.get_wasm_plugin_info("tuner".into()).await.unwrap();
        assert_eq!(
            (
                info.name.as_str(),
                info.version.as_str(),
                info.author.as_str()
            ),
            ("tuner", "1.2.3", "Tests")
        );
        assert_eq!(info.exec_count, 1);
        let mut granted = info.permissions.clone();
        granted.sort();
        assert_eq!(granted, ["ExecuteActions", "ReadTables", "WriteConstants"]);

        let listed = session.list_wasm_plugins().await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "tuner");
        assert_eq!(listed[0].description, "a test plugin");
        assert_eq!(listed[0].exec_count, 1);

        session.unload_wasm_plugin("tuner".into()).await.unwrap();
        assert!(session.list_wasm_plugins().await.unwrap().is_empty());
        session.disconnect_ecu().await.unwrap();
    }

    #[tokio::test]
    async fn a_plugin_file_loads_under_its_name_with_only_what_was_ticked() {
        let session = Backend::for_test();
        let dir = tempfile::tempdir().unwrap();
        let path = std::path::PathBuf::from(write_plugin(&dir));
        let name = session
            .load_wasm_plugin_file(path, vec!["ReadTables".into()])
            .await
            .unwrap();
        assert_eq!(name, "plugin");
        let info = session.get_wasm_plugin_info(name).await.unwrap();
        assert_eq!(info.permissions, ["ReadTables"]);
        assert_eq!(info.description, "Plugin loaded from plugin.wasm");
        assert_eq!(
            super::plugin_name_of(std::path::Path::new("/x/boost by gear.wasm")),
            "boost by gear"
        );
    }

    #[tokio::test]
    async fn a_plugin_without_the_user_s_approval_cannot_read_or_write() {
        let session = Backend::for_test();
        let dir = tempfile::tempdir().unwrap();
        session
            .load_wasm_plugin(write_plugin(&dir), manifest("asks", &ALL), Vec::new())
            .await
            .unwrap();
        let result = session.execute_wasm_plugin("asks".into()).await.unwrap();
        assert_ne!(result.result_code, Some(0));
        assert!(result.applied_constants.is_empty());
        assert!(result.unapplied_actions.is_empty());
        assert!(session
            .get_wasm_plugin_info("asks".into())
            .await
            .unwrap()
            .permissions
            .is_empty());
    }

    #[tokio::test]
    async fn bad_plugins_and_unknown_names_are_errors() {
        let session = Backend::for_test();
        assert!(session.list_wasm_plugins().await.unwrap().is_empty());
        for err in [
            session.unload_wasm_plugin("x".into()).await.unwrap_err(),
            session.execute_wasm_plugin("x".into()).await.unwrap_err(),
            session.get_wasm_plugin_info("x".into()).await.unwrap_err(),
        ] {
            assert_eq!(err.to_string(), "Plugin manager not initialized");
        }

        let dir = tempfile::tempdir().unwrap();
        let wasm = write_plugin(&dir);
        let err = session
            .load_wasm_plugin(wasm.clone(), "{".into(), Vec::new())
            .await
            .unwrap_err();
        assert!(
            err.to_string().starts_with("Invalid plugin manifest"),
            "{err}"
        );
        let missing = dir
            .path()
            .join("missing.wasm")
            .to_string_lossy()
            .into_owned();
        assert_eq!(
            session
                .load_wasm_plugin(missing.clone(), manifest("m", &[]), Vec::new())
                .await
                .unwrap_err()
                .to_string(),
            format!("WASM file not found: {missing}")
        );
        let not_wasm = dir.path().join("not.wasm");
        std::fs::write(&not_wasm, "hello").unwrap();
        assert!(session
            .load_wasm_plugin(
                not_wasm.to_string_lossy().into_owned(),
                manifest("n", &[]),
                Vec::new()
            )
            .await
            .is_err());

        session
            .load_wasm_plugin(wasm, manifest("real", &[]), Vec::new())
            .await
            .unwrap();
        assert_eq!(
            session
                .get_wasm_plugin_info("other".into())
                .await
                .unwrap_err()
                .to_string(),
            "Plugin 'other' not found"
        );
        assert!(session.execute_wasm_plugin("other".into()).await.is_err());
        // Unloading a name that is not loaded does nothing.
        session.unload_wasm_plugin("other".into()).await.unwrap();
        assert_eq!(session.list_wasm_plugins().await.unwrap().len(), 1);
    }
}
