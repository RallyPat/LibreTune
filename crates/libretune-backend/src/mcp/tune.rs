//! MCP data access and offline workbench. The desktop owns authorization,
//! review and file export. Never apply the draft to the session or ECU.
use std::path::PathBuf;

use libretune_core::{
    agent::{
        constant_safety_tier,
        tools::tool_names::{PROPOSE_CONSTANT_CHANGE, PROPOSE_TABLE_EDIT},
        CapabilityTier, ConstantSafetyTier,
    },
    datalog::{format::visit_log, LogFormat},
    ini::{DataType, EcuDefinition, Shape},
    llm::types::ToolDef,
    tune::{TuneFile, TuneValue},
};
use serde::Deserialize;
use serde_json::{json, Value};
use uuid::Uuid;

use crate::{save_tune::copy_cache_into_tune, Backend};

const READ: &str = "read_tune_page";
const LIVE: &str = "read_live_channels";
const LOGS: &str = "list_project_logs";
const LOG: &str = "read_log_page";
const EDIT: &str = "stage_tune_edits";
const MAX_EDITS: usize = 16;

pub(super) fn known(name: &str) -> bool {
    matches!(name, READ | LIVE | LOGS | LOG | EDIT)
}

fn tier(b: &Backend) -> CapabilityTier {
    CapabilityTier::parse(&b.load_settings().ai_capability_tier)
}

pub(super) fn allowed(b: &Backend, name: &str) -> bool {
    known(name) && (name != EDIT || tier(b).allows(PROPOSE_TABLE_EDIT))
}

pub(super) fn catalogue() -> Vec<ToolDef> {
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| ToolDef {
        name: name.into(),
        description: description.into(),
        parameters: json!({"type":"object","properties":properties,"required":required,
            "additionalProperties":false}),
    };
    let offset = json!({"type":"integer","minimum":0});
    let limit = json!({"type":"integer","minimum":1,"maximum":128});
    vec![
        tool(READ, "Page through all ECU settings by name. Includes active and offline draft values, limits, table bindings, review status and revision. Pass revision on subsequent pages.",
            json!({"offset":offset,"limit":limit,"revision":{"type":"string"}}), &[]),
        tool(LIVE, "Read all live channels in one frame, including computed channels and aliases. Requires an ECU connection.", json!({}), &[]),
        tool(LOGS, "List saved logs in the open project.", json!({}), &[]),
        tool(LOG, "Read every recorded channel in sample order. Supply a listed filename or omit name for the current logging session. Time is in seconds.",
            json!({"name":{"type":"string"},"offset":offset,"limit":limit}), &[]),
        tool(EDIT, "Request an atomic batch against the offline draft from read_tune_page. Use its revision, constant name, previous draft value and optional zero-based flat table index. Review is the default. No file or ECU writes.",
            json!({"revision":{"type":"string"},"edits":{"type":"array","minItems":1,"maxItems":MAX_EDITS,
                "items":{"type":"object","additionalProperties":false,"required":["name","old","value"],
                    "properties":{"name":{"type":"string"},"index":offset,"old":{"type":"number"},"value":{"type":"number"}}}}}),
            &["revision","edits"]),
    ]
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Page {
    #[serde(default)]
    offset: usize,
    limit: Option<usize>,
    name: Option<String>,
    revision: Option<String>,
}

pub(super) async fn execute(b: &Backend, tool: &str, args: &str) -> Result<Value, String> {
    if !allowed(b, tool) {
        return Err("Tool unavailable at this permission level".into());
    }
    if tool == EDIT {
        let request: Request = serde_json::from_str(args).map_err(|e| e.to_string())?;
        return b.request_edits(request).await;
    }
    let page: Page = serde_json::from_str(args).map_err(|e| e.to_string())?;
    let limit = page.limit.unwrap_or(32);
    if !(1..=128).contains(&limit) {
        return Err("limit must be 1..128".into());
    }
    let end = page
        .offset
        .checked_add(limit)
        .ok_or("offset is too large")?;
    match tool {
        READ => b.read_tune_page(page, end).await,
        LIVE => {
            let frame = b.get_realtime_data().await?;
            let def = b.definition.lock().await;
            let units: std::collections::BTreeMap<_, _> = def
                .iter()
                .flat_map(|d| d.output_channels.iter())
                .map(|(key, c)| (key, &c.units))
                .collect();
            Ok(json!({"channels":frame,"units":units}))
        }
        LOGS => Ok(json!({"logs":b.list_datalog_files().await})),
        LOG => log_page(b, page, end).await,
        _ => Err("Unknown tool".into()),
    }
}

async fn log_page(b: &Backend, page: Page, end: usize) -> Result<Value, String> {
    let (path, tail) = if let Some(name) = page.name {
        if name.contains(['/', '\\', ':']) || name.contains("..") {
            return Err("Use a filename from list_project_logs".into());
        }
        let root = b
            .current_project
            .lock()
            .await
            .as_ref()
            .ok_or("No open project")?
            .path
            .clone();
        let dir = root.join("datalogs");
        let file = dir.join(name);
        let canonical = file.canonicalize().map_err(|_| "No such project log")?;
        if LogFormat::from_extension(&file).is_none()
            || !file.is_file()
            || dir.is_symlink()
            || file.is_symlink()
            || canonical.parent() != dir.canonicalize().ok().as_deref()
        {
            return Err("No such project log".into());
        }
        (Some(canonical), None)
    } else {
        let data = b.current_session_datalog().await;
        (data.path, Some((data.channels, data.tail)))
    };
    tokio::task::spawn_blocking(move || {
        let mut total = 0;
        let mut rows = vec![];
        let mut record = |entry: &libretune_core::datalog::LogEntry| {
            if (page.offset..end).contains(&total) {
                rows.push(json!({"seconds":entry.timestamp.as_secs_f64(),"values":entry.values}));
            }
            total += 1;
            Ok(())
        };
        let channels = if let Some(path) = path {
            visit_log(path, record).map_err(|e| e.to_string())?
        } else {
            let (channels, entries) = tail.ok_or("No log")?;
            entries.iter().try_for_each(&mut record).map_err(|e| e.to_string())?;
            channels
        };
        Ok(json!({"channels":channels,"rows":rows,"total":total,"next_offset":(end<total).then_some(end)}))
    }).await.map_err(|e| e.to_string())?
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    revision: String,
    edits: Vec<Edit>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    name: String,
    index: Option<usize>,
    old: f64,
    value: f64,
}

struct Pending {
    changes: Vec<String>,
    candidate: TuneFile,
    needs_config: bool,
}

pub(crate) struct Draft {
    project: PathBuf,
    source: TuneFile,
    copy: TuneFile,
    revision: String,
    pending: Option<Pending>,
    direct: Option<CapabilityTier>,
    dirty: bool,
    status: String,
}

/// Desktop commands only. Never deserialized or exposed to the MCP dispatcher.
pub enum DraftAction {
    Refresh,
    ReviewOnly,
    EnableDirect,
    Approve,
    Reject,
    Export,
    Discard,
}

#[derive(Clone, Default)]
pub struct DraftView {
    pub revision: String,
    pub direct: bool,
    pub dirty: bool,
    pub changes: Vec<String>,
    pub status: String,
}

impl Draft {
    fn update(&mut self, status: impl Into<String>) {
        self.status = status.into();
        self.revision = Uuid::new_v4().to_string();
    }

    fn view(&self) -> DraftView {
        DraftView {
            revision: self.revision.clone(),
            direct: self.direct.is_some(),
            dirty: self.dirty,
            changes: self
                .pending
                .as_ref()
                .map(|p| p.changes.clone())
                .unwrap_or_default(),
            status: self.status.clone(),
        }
    }

    fn check(&self, revision: &str) -> Result<(), String> {
        if self.revision != revision {
            return Err("Draft changed. Refresh before continuing.".into());
        }
        Ok(())
    }
}

impl Backend {
    // Follow save_tune's lock order. Build the same image as Save As, including
    // unsaved edits. The draft mutex serializes both clients and UI decisions.
    async fn sync_draft<'a>(
        &self,
        slot: &'a mut Option<Draft>,
        def: &EcuDefinition,
    ) -> Result<&'a mut Draft, String> {
        let cache = self.tune_cache.lock().await;
        let cache = cache.as_ref().ok_or("No tune cache")?;
        let mut source = self
            .current_tune
            .lock()
            .await
            .clone()
            .ok_or("Load a tune first")?;
        let project = self
            .current_project
            .lock()
            .await
            .as_ref()
            .ok_or("Open a project first")?
            .path
            .clone();
        copy_cache_into_tune(&mut source, cache, def);
        if slot.as_ref().is_some_and(|d| {
            d.project != project
                || d.source.signature != source.signature
                || d.source.pages != source.pages
                || d.source.ecu_settings != source.ecu_settings
        }) {
            *slot = None;
        }
        let draft = slot.get_or_insert_with(|| Draft {
            project,
            copy: source.clone(),
            source,
            revision: Uuid::new_v4().to_string(),
            pending: None,
            direct: None,
            dirty: false,
            status: "No draft edits".into(),
        });
        if draft
            .direct
            .is_some_and(|permission| permission != tier(self))
        {
            draft.direct = None;
            draft.update("Review required");
        }
        Ok(draft)
    }

    async fn read_tune_page(&self, page: Page, end: usize) -> Result<Value, String> {
        let mut slot = self.mcp_draft.lock().await;
        let def = self.definition.lock().await;
        let def = def.as_ref().ok_or("No ECU definition")?;
        let draft = self.sync_draft(&mut slot, def).await?;
        if let Some(rev) = page.revision {
            draft.check(&rev)?;
        }
        let mut names: Vec<_> = def.constants.keys().collect();
        names.sort_unstable();
        let entries = names.iter().skip(page.offset).take(end-page.offset).map(|&name| {
            let c = &def.constants[name];
            let tables: Vec<_> = def.tables.values().filter(|t| t.map == *name)
                .map(|t| json!({"name":t.name,"x_bins":t.x_bins,"y_bins":t.y_bins})).collect();
            json!({"name":name, "label":c.label, "help":c.help, "units":c.units, "type":c.data_type,
                "shape":c.shape,"choices":c.bit_options,"min":c.min,"max":c.max,"range_resolved":c.range_resolved,
                "scale":c.scale,"translate":c.translate,"safety":constant_safety_tier(name),"tables":tables,
                "active":draft.source.constants.get(name),"draft":draft.copy.constants.get(name)})
        }).collect::<Vec<_>>();
        let mode = if !allowed(self, EDIT) {
            "read_only"
        } else if draft.direct.is_some() {
            "direct_copy"
        } else {
            "review"
        };
        Ok(
            json!({"signature":def.signature,"revision":draft.revision,"status":draft.status,
            "mode":mode,"pending":draft.pending.is_some(),"settings":entries,
            "total":names.len(),"next_offset":(end<names.len()).then_some(end)}),
        )
    }

    async fn request_edits(&self, request: Request) -> Result<Value, String> {
        let mut slot = self.mcp_draft.lock().await;
        let def = self.definition.lock().await;
        let def = def.as_ref().ok_or("No ECU definition")?;
        let draft = self.sync_draft(&mut slot, def).await?;
        draft.check(&request.revision)?;
        if draft.pending.is_some() {
            return Err("A batch is already waiting for review".into());
        }
        let batch = validate_batch(&draft.copy, def, request.edits, tier(self))?;
        let changes = batch.changes.clone();
        if draft.direct == Some(tier(self)) {
            draft.copy = batch.candidate;
            draft.dirty = true;
            draft.update("Edited offline copy");
        } else {
            draft.pending = Some(batch);
            draft.update("Waiting for review in Settings / AI Assistant");
        }
        Ok(
            json!({"revision":draft.revision,"pending":draft.pending.is_some(),"status":draft.status,"changes":changes}),
        )
    }

    /// The desktop supplies the revision it actually displayed, so approval
    /// cannot authorize a different request that arrived later.
    pub async fn mcp_draft_action(
        &self,
        action: DraftAction,
        revision: String,
    ) -> Result<DraftView, String> {
        let mut slot = self.mcp_draft.lock().await;
        let guard = self.definition.lock().await;
        let draft = self
            .sync_draft(&mut slot, guard.as_ref().ok_or("No ECU definition")?)
            .await?;
        drop(guard);
        if matches!(action, DraftAction::Refresh) {
            return Ok(draft.view());
        }
        draft.check(&revision)?;
        match action {
            DraftAction::Refresh => unreachable!(),
            DraftAction::ReviewOnly => {
                draft.direct = None;
                draft.update("Review required");
            }
            DraftAction::EnableDirect => {
                if !allowed(self, EDIT) || draft.pending.is_some() {
                    return Err("Enable tune proposals and finish the current review first".into());
                }
                draft.direct = Some(tier(self));
                draft.update("Direct edits to this offline copy enabled");
            }
            DraftAction::Approve => {
                let batch = draft.pending.as_ref().ok_or("Nothing to review")?;
                let permission = if batch.needs_config {
                    PROPOSE_CONSTANT_CHANGE
                } else {
                    PROPOSE_TABLE_EDIT
                };
                if !tier(self).allows(permission) {
                    return Err(
                        "Permission changed. Reject this batch or restore permission.".into(),
                    );
                }
                draft.copy = draft.pending.take().unwrap().candidate;
                draft.dirty = true;
                draft.update("Accepted in offline copy");
            }
            DraftAction::Reject => {
                draft.pending = None;
                draft.update("Rejected");
            }
            DraftAction::Discard => {
                draft.copy = draft.source.clone();
                draft.pending = None;
                draft.direct = None;
                draft.dirty = false;
                draft.update("Discarded offline edits");
            }
            DraftAction::Export => {
                if !draft.dirty || draft.pending.is_some() {
                    return Err("Finish reviewing edits before export".into());
                }
                let project = draft.project.clone();
                let copy = draft.copy.clone();
                let name = tokio::task::spawn_blocking(move || export_copy(&copy, project))
                    .await
                    .map_err(|e| e.to_string())??;
                draft.update(format!("Saved {name} in the project folder"));
            }
        }
        Ok(draft.view())
    }
}

fn export_copy(copy: &TuneFile, dir: PathBuf) -> Result<String, String> {
    let name = format!("MCP-{}.msq", Uuid::new_v4());
    let file = tempfile::Builder::new()
        .suffix(".msq")
        .tempfile_in(&dir)
        .map_err(|e| e.to_string())?;
    copy.save(file.path()).map_err(|e| e.to_string())?;
    file.persist_noclobber(dir.join(&name))
        .map_err(|e| e.to_string())?;
    Ok(name)
}

// Only bounded numeric settings and fixed-size table data can be edited.
// Keep both representations in sync, and reject silent clamping/rounding.
fn validate_batch(
    base: &TuneFile,
    def: &EcuDefinition,
    edits: Vec<Edit>,
    tier: CapabilityTier,
) -> Result<Pending, String> {
    if !tier.allows(PROPOSE_TABLE_EDIT) || !(1..=MAX_EDITS).contains(&edits.len()) {
        return Err(format!("Tune permission and 1..{MAX_EDITS} edits required"));
    }
    let mut batch = Pending {
        changes: vec![],
        candidate: base.clone(),
        needs_config: false,
    };
    let mut touched = std::collections::HashSet::new();
    for edit in edits {
        let Edit {
            name,
            index,
            old,
            value,
        } = edit;
        let c = def.constants.get(&name).ok_or("Unknown constant")?;
        if c.is_pc_variable
            || c.dynamic_size.is_some()
            || !c.range_resolved
            || matches!(c.data_type, DataType::Bits | DataType::String)
            || constant_safety_tier(&name) == ConstantSafetyTier::Dangerous
            || !value.is_finite()
            || !c.is_in_range(value)
            || c.scale == 0.0
        {
            return Err(format!(
                "{name} is protected, unsupported or outside its resolved limits"
            ));
        }
        let target = batch
            .candidate
            .constants
            .get_mut(&name)
            .ok_or("Missing constant data")?;
        let cell = match (target, index) {
            (TuneValue::Scalar(v), None)
                if c.shape == Shape::Scalar && tier.allows(PROPOSE_CONSTANT_CHANGE) =>
            {
                batch.needs_config = true;
                v
            }
            (TuneValue::Array(v), Some(i))
                if def.tables.values().any(|t| t.map == name) && i < c.shape.element_count() =>
            {
                v.get_mut(i).ok_or("Invalid table index")?
            }
            _ => {
                return Err(format!(
                    "{name} requires a table cell index or scalar configuration permission"
                ))
            }
        };
        if (*cell - old).abs() > 1e-12 || !cell.is_finite() {
            return Err(format!("Stale previous value for {name}"));
        }
        let page = batch
            .candidate
            .pages
            .get_mut(&c.page)
            .ok_or("Missing page")?;
        let size = c.data_type.size_bytes();
        let start = usize::from(c.offset) + index.unwrap_or_default() * size;
        let bytes = page
            .get_mut(start..start + size)
            .ok_or("Missing page bytes")?;
        if !(start..start + size).all(|offset| touched.insert((c.page, offset))) {
            return Err("Duplicate or overlapping edits".into());
        }
        let endian = c.endianness_override.unwrap_or(def.endianness);
        let raw = c.display_to_raw_unclamped(value);
        c.data_type.write_to_bytes(bytes, 0, raw, endian);
        let stored = c.raw_to_display(
            c.data_type
                .read_from_bytes(bytes, 0, endian)
                .ok_or("Invalid data type")?,
        );
        if !raw.is_finite()
            || !stored.is_finite()
            || (stored - value).abs() > 1e-9 * value.abs().max(1.0)
        {
            return Err(format!("{name} cannot store that exact value"));
        }
        *cell = stored;
        let suffix = index.map(|i| format!("[{i}]")).unwrap_or_default();
        batch
            .changes
            .push(format!("{name}{suffix}   {old} → {stored} {}", c.units));
    }
    Ok(batch)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS};
    use std::{fs, sync::Arc};

    const INI: &str = r#"
[MegaTune]
signature = "mcp test"

[Constants]
endianness = little
nPages = 1
pageSize = 16
page = 1
fuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
revLimit = scalar, U08, 1, "rpm", 100, 0, 0, 25500, 0
ve = array, U08, 2, [2x2], "%", 1, 0, 0, 255, 0
rpmBins = array, U08, 6, [2], "rpm", 100, 0, 0, 25500, 0
mapBins = array, U08, 8, [2], "kPa", 1, 0, 0, 255, 0

[TableEditor]
table = veTbl, veMap, "VE Table", 1
xBins = rpmBins, rpm
yBins = mapBins, map
zBins = ve
"#;

    async fn fixture() -> (Arc<Backend>, tempfile::TempDir, PathBuf) {
        let (b, _, dir) = session_with_project(INI).await;
        let path = b
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .clone();
        let mut bytes = vec![0; 16];
        bytes[..6].copy_from_slice(&[10, 40, 1, 2, 3, 4]);
        b.tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .load_page(0, bytes);
        *b.current_tune.lock().await = Some(TuneFile::new("mcp test"));
        (Arc::new(b), dir, path)
    }

    async fn submit(b: &Backend, rev: &str, edits: Value) -> Result<Value, String> {
        execute(b, EDIT, &json!({"revision":rev,"edits":edits}).to_string()).await
    }

    async fn refresh(b: &Backend) -> DraftView {
        b.mcp_draft_action(DraftAction::Refresh, String::new())
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn review_requires_the_displayed_revision_and_exports_a_separate_msq() {
        let _guard = INI_SYMBOLS.lock().await;
        let (b, _dir, path) = fixture().await;
        let page = execute(&b, READ, r#"{"limit":1}"#).await.unwrap();
        assert_eq!(page["mode"], "read_only");
        assert_eq!(page["next_offset"], 1);
        assert_eq!(page["settings"][0]["active"]["Scalar"], 1.0);
        let rev = page["revision"].as_str().unwrap();
        let edits = json!([{"name":"fuel","old":1,"value":1.2}]);
        assert!(submit(&b, rev, edits.clone()).await.is_err());
        b.with_settings(|s| s.ai_capability_tier = "tune".into());
        assert!(submit(&b, rev, edits.clone()).await.is_err());
        b.with_settings(|s| s.ai_capability_tier = "config".into());
        let reply = submit(&b, rev, edits.clone()).await.unwrap();
        assert_eq!(reply["pending"], true);
        let view = refresh(&b).await;
        assert_eq!(view.changes.len(), 1);
        assert!(!view.dirty);
        assert!(submit(&b, &view.revision, edits).await.is_err());
        assert!(b
            .mcp_draft_action(DraftAction::Approve, rev.into())
            .await
            .is_err());
        b.with_settings(|s| s.ai_capability_tier = "read".into());
        assert!(b
            .mcp_draft_action(DraftAction::Approve, view.revision.clone())
            .await
            .is_err());
        b.with_settings(|s| s.ai_capability_tier = "config".into());
        let approved = b
            .mcp_draft_action(DraftAction::Approve, view.revision)
            .await
            .unwrap();
        assert!(approved.dirty);
        b.mcp_draft_action(DraftAction::Export, approved.revision)
            .await
            .unwrap();
        let saved = fs::read_dir(path)
            .unwrap()
            .flatten()
            .find(|f| f.file_name().to_string_lossy().starts_with("MCP-"))
            .unwrap();
        let saved = TuneFile::load(saved.path()).unwrap();
        assert_eq!(saved.pages[&0][0], 12);
        assert!(
            matches!(saved.constants.get("fuel"),Some(TuneValue::Scalar(v)) if (*v-1.2).abs()<1e-8)
        );
        assert_eq!(
            b.tune_cache
                .lock()
                .await
                .as_ref()
                .unwrap()
                .get_page(0)
                .unwrap()[0],
            10
        );
        assert!(b
            .current_tune
            .lock()
            .await
            .as_ref()
            .unwrap()
            .constants
            .is_empty());
    }

    #[tokio::test]
    async fn explicit_direct_mode_is_atomic_scoped_and_reset_on_source_changes() {
        let _guard = INI_SYMBOLS.lock().await;
        let (b, _dir, _path) = fixture().await;
        b.with_settings(|s| s.ai_capability_tier = "tune".into());
        let view = refresh(&b).await;
        let direct = b
            .mcp_draft_action(DraftAction::EnableDirect, view.revision)
            .await
            .unwrap();
        let first = json!({"name":"ve","index":1,"old":2,"value":7});
        for bad in [
            first.clone(),
            json!({"name":"ve","index":4,"old":4,"value":8}),
            json!({"name":"ve","index":0,"old":22,"value":8}),
            json!({"name":"ve","index":0,"old":1,"value":256}),
            json!({"name":"ve","index":0,"old":1,"value":1.5}),
            json!({"name":"mapBins","index":0,"old":0,"value":1}),
        ] {
            assert!(submit(&b, &direct.revision, json!([first, bad]))
                .await
                .is_err());
        }
        let reply = submit(&b, &direct.revision, json!([first])).await.unwrap();
        assert_eq!(reply["pending"], false);
        let page = execute(&b, READ, "{}").await.unwrap();
        let ve = page["settings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == "ve")
            .unwrap();
        assert_eq!(ve["draft"]["Array"][1], 7.0);
        assert_eq!(ve["active"]["Array"][1], 2.0);
        assert!(submit(&b, &direct.revision, json!([first])).await.is_err());
        b.tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .write_bytes(0, 0, &[15]);
        let reset = refresh(&b).await;
        assert!(!reset.direct && !reset.dirty);
        b.with_settings(|s| s.ai_capability_tier = "config".into());
        assert!(submit(
            &b,
            &reset.revision,
            json!([{"name":"revLimit","old":4000,"value":4100}])
        )
        .await
        .is_err());
        submit(&b, &reset.revision, json!([first])).await.unwrap();
        let pending = refresh(&b).await;
        let rejected = b
            .mcp_draft_action(DraftAction::Reject, pending.revision)
            .await
            .unwrap();
        assert!(!rejected.dirty && rejected.changes.is_empty());
        b.mcp_set_enabled(false).await.unwrap();
        assert!(b.mcp_draft.lock().await.is_none());
    }

    #[tokio::test]
    async fn a_live_frame_includes_computed_channels_and_units() {
        let _guard = INI_SYMBOLS.lock().await;
        let (b, _host, _dir) = crate::test_fixtures::stream_session().await;
        let _ecu = crate::test_fixtures::connect_simulator(&b).await;
        let frame = execute(&b, LIVE, "{}").await.unwrap();
        let values = &frame["channels"];
        assert_eq!(frame["units"]["map"], "kPa");
        assert!(values["fuelMs"].is_number());
        assert_eq!(
            values["rpmDoubled"].as_f64().unwrap(),
            2.0 * values["rpm"].as_f64().unwrap()
        );
    }

    #[tokio::test]
    async fn log_pages_retain_timestamps_and_all_channels_and_reject_paths() {
        let _guard = INI_SYMBOLS.lock().await;
        let (b, _dir, path) = fixture().await;
        let logs = path.join("datalogs");
        fs::create_dir_all(&logs).unwrap();
        fs::write(logs.join("example.csv"), "Time,A,B\n0,1,2\n0.125,3,4\n").unwrap();
        assert_eq!(
            execute(&b, LOGS, "{}").await.unwrap()["logs"][0]["name"],
            "example.csv"
        );
        let page = execute(&b, LOG, r#"{"name":"example.csv","offset":1,"limit":1}"#)
            .await
            .unwrap();
        assert_eq!(page["channels"], json!(["A", "B"]));
        assert_eq!(page["rows"], json!([{"seconds":0.125,"values":[3.0,4.0]}]));
        assert!(page["next_offset"].is_null());
        for args in [
            r#"{"name":"../config.csv"}"#,
            r#"{"name":"example.csv","limit":129}"#,
            r#"{"name":"C:example.csv"}"#,
        ] {
            assert!(execute(&b, LOG, args).await.is_err());
        }
        assert!(execute(&b, LIVE, "{}").await.is_err());
    }
}
