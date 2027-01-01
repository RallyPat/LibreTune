//! The open project's change history (core `tune::history`): kept in the
//! project's `history.json`, fed from the tune cache, and walked back and
//! forth by undo, redo and "go back to this entry".
//!
//! Changes are recorded by comparing pages, so nothing that writes the
//! tune has to report itself. Edits by hand are picked up by the next
//! autosave (every couple of seconds) or before an undo; the backend's own
//! bulk changes (a loaded tune, AutoTune, the assistant, a reset, reading
//! the ECU) record what was pending as the user's first, then their own
//! changes under their source.

use std::path::PathBuf;

use libretune_core::ini::{Constant, DataType, DialogComponent, EcuDefinition, Endianness};
use libretune_core::protocol::commands::WriteMemoryParams;
use libretune_core::tune::history::{Change, History, Mark, Pages, Source, What, Write};
use libretune_core::tune::{TuneCache, TuneFile, TuneValue};
use serde::Serialize;

use crate::events::{Event, TuneSource};
use crate::{Backend, BackendResult};

/// The project's history and where it's kept.
pub struct Kept {
    pub log: History,
    pub file: PathBuf,
    /// Changed since it was last written.
    pub dirty: bool,
}

/// One entry, as the history panel shows it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct HistoryEntry {
    pub id: u64,
    /// Unix milliseconds: when it started and when it last grew.
    pub at: i64,
    pub until: i64,
    /// `edit`, or the marker: `burned`, `connected`, `disconnected`,
    /// `checkpoint`.
    pub kind: &'static str,
    /// Who made an edit.
    pub source: Option<Source>,
    /// What an edit changed, or a checkpoint's name.
    pub label: String,
    /// What it changed, thing by thing.
    pub touched: Vec<Touched>,
    /// Undone (ahead of where the tune is).
    pub ahead: bool,
}

/// How much of one thing (a table, a dialog's settings) an entry changed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Touched {
    pub thing: String,
    /// Values changed (table cells, settings).
    pub values: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TuneHistory {
    /// Latest first.
    pub entries: Vec<HistoryEntry>,
    pub can_undo: bool,
    pub can_redo: bool,
    /// Changes to some settings aren't recorded, so they can't be undone:
    /// see [`Backend::history_incomplete`].
    pub incomplete: bool,
}

/// What a history belongs to: another definition, or the same one with
/// other page sizes, can't take these bytes back.
fn fingerprint(def: &EcuDefinition) -> String {
    format!("{}|{:?}", def.signature, def.page_sizes)
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn pages_of(cache: &TuneCache) -> Pages {
    (0..cache.page_count())
        .filter_map(|p| cache.get_page(p).map(|b| (p, b.to_vec())))
        .collect()
}

/// The history kept in `file`, if there is one. One that can't be read is
/// set aside: a new history takes its place.
fn read_history(file: &std::path::Path) -> Option<History> {
    let text = match std::fs::read(file) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
        Err(e) => {
            tracing::warn!("{} can't be read: {e}", file.display());
            keep_aside(file, "damaged");
            return None;
        }
    };
    match serde_json::from_slice(&text) {
        Ok(history) => Some(history),
        Err(e) => {
            tracing::warn!("{} is damaged: {e}", file.display());
            keep_aside(file, "damaged");
            None
        }
    }
}

pub(crate) fn keep_aside(file: &std::path::Path, why: &str) {
    if !file.exists() {
        return;
    }
    match libretune_core::safe_file::set_aside(file, why) {
        Ok(kept) => tracing::info!("the change history was kept as {}", kept.display()),
        Err(e) => tracing::warn!("{} couldn't be set aside: {e}", file.display()),
    }
}

/// The bytes `constant` takes on its page: (start, length).
fn bytes_of(c: &Constant) -> Option<(usize, usize)> {
    if c.is_pc_variable {
        return None;
    }
    if c.data_type == DataType::Bits {
        let pos = c.bit_position.unwrap_or(0) as usize;
        let end = pos % 8 + c.bit_size.unwrap_or(1) as usize;
        return Some((c.offset as usize + pos / 8, end.div_ceil(8).max(1)));
    }
    let len = c.size_bytes();
    (len > 0).then_some((c.offset as usize, len))
}

/// The constants `changes` touch, in page order, with how many of their
/// values changed.
fn constants_touched<'d>(def: &'d EcuDefinition, changes: &[Change]) -> Vec<(&'d Constant, usize)> {
    let mut found: Vec<(&Constant, usize)> = def
        .constants
        .values()
        .filter_map(|c| {
            let (start, len) = bytes_of(c)?;
            let element = match c.data_type {
                DataType::Bits | DataType::String => len,
                d => d.size_bytes().max(1),
            };
            let changed = (0..len.div_ceil(element))
                .filter(|i| {
                    let (a, b) = (start + i * element, start + (i + 1) * element);
                    changes.iter().any(|ch| {
                        let (s, e) = (ch.offset as usize, ch.offset as usize + ch.after.len());
                        ch.page == c.page && s < b && a < e
                    })
                })
                .count();
            (changed > 0).then_some((c, changed))
        })
        .collect();
    found.sort_by(|a, b| (a.0.page, a.0.offset, &a.0.name).cmp(&(b.0.page, b.0.offset, &b.0.name)));
    found
}

/// What a constant is to the user: the table or curve it's part of, the
/// dialog it's set in, or its name.
///
/// Bins several tables share go to one whose values changed too (`with`),
/// else to the first by name.
fn thing(def: &EcuDefinition, name: &str, with: &[&str]) -> String {
    let mut tables: Vec<_> = def.tables.values().collect();
    tables.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some(t) = tables.iter().find(|t| t.map == name) {
        return t.title.clone();
    }
    let axis_of = |t: &&&libretune_core::ini::TableDefinition| {
        t.x_bins == name || t.y_bins.as_deref() == Some(name)
    };
    if let Some(t) = tables
        .iter()
        .filter(axis_of)
        .find(|t| with.contains(&t.map.as_str()))
        .or_else(|| tables.iter().find(axis_of))
    {
        return t.title.clone();
    }
    let mut curves: Vec<_> = def.curves.values().collect();
    curves.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some(c) = curves.iter().find(|c| c.x_bins == name || c.y_bins == name) {
        return c.title.clone();
    }
    let mut dialogs: Vec<_> = def.dialogs.values().collect();
    dialogs.sort_by(|a, b| a.name.cmp(&b.name));
    for d in dialogs {
        let field = d.components.iter().find_map(|c| match c {
            DialogComponent::Field { label, name: n, .. }
            | DialogComponent::Checkbox { label, name: n, .. }
            | DialogComponent::Slider { label, name: n, .. }
                if n == name =>
            {
                Some(label)
            }
            _ => None,
        });
        if let Some(label) = field {
            let title = d.title.trim();
            return if title.is_empty() {
                label.trim().to_string()
            } else {
                title.to_string()
            };
        }
    }
    name.to_string()
}

/// The things `changes` touch, each once, with the values changed in it.
fn things_touched(def: &EcuDefinition, changes: &[Change]) -> Vec<Touched> {
    let mut out: Vec<Touched> = Vec::new();
    let touched = constants_touched(def, changes);
    let names: Vec<&str> = touched.iter().map(|(c, _)| c.name.as_str()).collect();
    for (c, values) in &touched {
        let values = *values;
        let name = thing(def, &c.name, &names);
        match out.iter_mut().find(|t| t.thing == name) {
            Some(t) => t.values += values,
            None => out.push(Touched {
                thing: name,
                values,
            }),
        }
    }
    out
}

/// An edit's label: "VE Table", "VE Table and Ignition Table", "VE Table
/// and 3 more".
pub fn label(def: &EcuDefinition, changes: &[Change]) -> String {
    let things = things_touched(def, changes);
    match things.as_slice() {
        [] => "The tune".into(),
        [one] => one.thing.clone(),
        [a, b] => format!("{} and {}", a.thing, b.thing),
        [a, rest @ ..] => format!("{} and {} more", a.thing, rest.len()),
    }
}

/// `writes` as the bytes they leave, one write per run.
fn final_writes(writes: &[Write]) -> Vec<Write> {
    let mut bytes = std::collections::BTreeMap::new();
    for w in writes {
        for (i, b) in w.bytes.iter().enumerate() {
            bytes.insert((w.page, w.offset as usize + i), *b);
        }
    }
    let mut out: Vec<Write> = Vec::new();
    for ((page, at), b) in bytes {
        match out.last_mut() {
            Some(w) if w.page == page && w.offset as usize + w.bytes.len() == at => w.bytes.push(b),
            _ => out.push(Write {
                page,
                offset: at as u16,
                bytes: vec![b],
            }),
        }
    }
    out
}

/// The named value a tune file keeps for `c`, read back from the cache.
fn value_in_cache(c: &Constant, cache: &TuneCache, endianness: Endianness) -> Option<TuneValue> {
    match c.data_type {
        DataType::Bits => {
            let raw = crate::cache_read::read_constant_from_cache(c, endianness, cache);
            Some(TuneValue::String(c.bit_label_for_value(raw as u32)))
        }
        DataType::String => {
            let bytes = cache.read_bytes(c.page, c.offset, c.size_bytes() as u16)?;
            let text = bytes.split(|b| *b == 0).next().unwrap_or_default();
            Some(TuneValue::String(
                String::from_utf8_lossy(text).into_owned(),
            ))
        }
        d => {
            let bytes = cache.read_bytes(c.page, c.offset, c.size_bytes() as u16)?;
            let values: Vec<f64> = (0..c.shape.element_count())
                .map(|i| {
                    d.read_from_bytes(bytes, i * d.size_bytes(), endianness)
                        .map(|raw| c.raw_to_display(raw))
                })
                .collect::<Option<_>>()?;
            Some(match values.as_slice() {
                [one] if c.shape.element_count() == 1 => TuneValue::Scalar(*one),
                _ => TuneValue::Array(values),
            })
        }
    }
}

impl Backend {
    /// Start the open project's history: the one kept in the project if it
    /// is for this definition (with anything changed since it was written
    /// recorded as changed outside LibreTune), else a new one.
    pub async fn start_history(&self) {
        let Some(file) = self
            .current_project
            .lock()
            .await
            .as_ref()
            .map(|p| p.path.join("history.json"))
        else {
            return;
        };
        let mut kept = self.history.lock().await;
        let def_guard = self.definition.lock().await;
        let Some(def) = def_guard.as_ref() else {
            return;
        };
        let pages = match self.tune_cache.lock().await.as_ref() {
            Some(cache) => pages_of(cache),
            None => return,
        };
        let fp = fingerprint(def);
        let saved = read_history(&file).filter(|h| {
            // The first save writes the file anew.
            h.fingerprint == fp || {
                keep_aside(&file, "other-definition");
                false
            }
        });
        let (log, dirty) = match saved {
            Some(mut log) => {
                let changed = log.record(&pages, Source::Outside, now_ms(), |c| label(def, c));
                (log, changed)
            }
            None => (History::new(fp, pages), true),
        };
        *kept = Some(Kept { log, file, dirty });
    }

    /// Write the history into the project, if it changed.
    pub async fn save_history(&self) -> BackendResult<()> {
        let mut kept = self.history.lock().await;
        let Some(k) = kept.as_mut().filter(|k| k.dirty) else {
            return Ok(());
        };
        let json = serde_json::to_string(&k.log).map_err(|e| e.to_string())?;
        libretune_core::safe_file::write(&k.file, json)
            .map_err(|e| format!("Couldn't keep the change history: {e}"))?;
        k.dirty = false;
        Ok(())
    }

    /// Record what changed since the history last looked, as `source`'s.
    /// Returns whether anything had.
    pub async fn record_history(&self, source: Source) -> bool {
        self.record(source, None).await
    }

    /// [`Self::record_history`] with a label of the caller's (a loaded
    /// file's name) instead of what the changes touched.
    pub async fn record_history_as(&self, source: Source, label: String) -> bool {
        self.record(source, Some(label)).await
    }

    async fn record(&self, source: Source, named: Option<String>) -> bool {
        let mut kept = self.history.lock().await;
        let Some(k) = kept.as_mut() else {
            return false;
        };
        let def_guard = self.definition.lock().await;
        let Some(def) = def_guard.as_ref() else {
            return false;
        };
        let pages = match self.tune_cache.lock().await.as_ref() {
            Some(cache) => pages_of(cache),
            None => return false,
        };
        let fp = fingerprint(def);
        if k.log.fingerprint != fp {
            // Another definition: its bytes mean other things. Start again,
            // and keep what was on disk.
            keep_aside(&k.file, "other-definition");
            k.log = History::new(fp, pages);
            k.dirty = true;
            return false;
        }
        let changed = k.log.record(&pages, source, now_ms(), |c| {
            named.unwrap_or_else(|| label(def, c))
        });
        k.dirty |= changed;
        changed
    }

    /// Put a marker in the history (after recording what was pending).
    pub async fn mark_history(&self, mark: Mark) {
        self.record_history(Source::You).await;
        if let Some(k) = self.history.lock().await.as_mut() {
            k.log.mark(mark, now_ms());
            k.dirty = true;
        }
    }

    /// ⌘S: a named checkpoint.
    pub async fn add_checkpoint(&self, name: String) -> BackendResult<()> {
        let name = name.trim().to_string();
        if name.is_empty() {
            return Err("A checkpoint needs a name.".into());
        }
        self.mark_history(Mark::Checkpoint(name)).await;
        self.save_history().await
    }

    /// The next change starts a new entry (the user went to another tab).
    pub async fn close_history_entry(&self) {
        self.record_history(Source::You).await;
        if let Some(k) = self.history.lock().await.as_mut() {
            k.log.close();
        }
    }

    /// Undo the last change. Returns whether there was one.
    pub async fn undo_tune(&self) -> BackendResult<bool> {
        self.walk(|log| log.undo()).await
    }

    /// Redo the next change. Returns whether there was one.
    pub async fn redo_tune(&self) -> BackendResult<bool> {
        self.walk(|log| log.redo()).await
    }

    /// Take the tune back (or forward) to just after entry `id`.
    pub async fn tune_back_to(&self, id: u64) -> BackendResult<bool> {
        self.walk(|log| log.back_to(id)).await
    }

    async fn walk(
        &self,
        step: impl FnOnce(&mut History) -> Option<Vec<Write>>,
    ) -> BackendResult<bool> {
        self.record_history(Source::You).await;
        let writes = {
            let mut kept = self.history.lock().await;
            let Some(k) = kept.as_mut() else {
                return Err("No project is open.".into());
            };
            let Some(writes) = step(&mut k.log) else {
                return Ok(false);
            };
            k.dirty = true;
            writes
        };
        self.put_bytes(&final_writes(&writes)).await?;
        self.host.emit(Event::TuneLoaded(TuneSource::History));
        Ok(true)
    }

    /// Put bytes on the tune's pages: the cache, the tune file's pages and
    /// named values, and the ECU when one is connected.
    async fn put_bytes(&self, writes: &[Write]) -> BackendResult<()> {
        if writes.is_empty() {
            return Ok(());
        }
        let (touched, endianness) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let as_changes: Vec<Change> = writes
                .iter()
                .map(|w| Change {
                    page: w.page,
                    offset: w.offset,
                    before: w.bytes.clone(),
                    after: w.bytes.clone(),
                })
                .collect();
            let touched: Vec<Constant> = constants_touched(def, &as_changes)
                .into_iter()
                .map(|(c, _)| c.clone())
                .collect();
            (touched, def.endianness)
        };
        let mut conn_guard = self.connection.lock().await;
        {
            let mut cache_guard = self.tune_cache.lock().await;
            let cache = cache_guard.as_mut().ok_or("No tune is loaded")?;
            let mut tune_guard = self.current_tune.lock().await;
            for w in writes {
                cache.write_bytes(w.page, w.offset, &w.bytes);
                if let Some(tune) = tune_guard.as_mut() {
                    tune.patch_page_bytes(w.page, w.offset, &w.bytes);
                }
            }
            if let Some(tune) = tune_guard.as_mut() {
                refresh_named(tune, cache, &touched, endianness);
            }
        }
        *self.tune_modified.lock().await = true;
        if let Some(conn) = conn_guard.as_mut() {
            for w in writes {
                conn.write_memory(WriteMemoryParams {
                    can_id: 0,
                    page: w.page,
                    offset: w.offset,
                    data: w.bytes.clone(),
                })
                .map_err(|e| format!("Failed to write to ECU: {e}"))?;
            }
        }
        Ok(())
    }

    /// Whether there's something to undo or redo, counting changes not
    /// yet recorded (an edit made a moment ago).
    pub async fn history_status(&self) -> (bool, bool) {
        let kept = self.history.lock().await;
        let Some(k) = kept.as_ref() else {
            return (false, false);
        };
        let pending = match self.tune_cache.lock().await.as_ref() {
            Some(cache) => !k.log.pending(&pages_of(cache)).is_empty(),
            None => false,
        };
        (pending || k.log.can_undo(), !pending && k.log.can_redo())
    }

    /// Whether changes to some settings go unrecorded. The history compares
    /// the ECU's pages, and a tune that came as named values, or whose
    /// definition was changed, has them only once an ECU was read.
    pub async fn history_incomplete(&self) -> bool {
        if self.current_project.lock().await.is_none() {
            return false;
        }
        let def = self.definition.lock().await;
        let cache = self.tune_cache.lock().await;
        let (Some(def), Some(cache)) = (def.as_ref(), cache.as_ref()) else {
            return false;
        };
        def.constants.values().any(|c| {
            let on_a_page = def
                .page_sizes
                .get(c.page as usize)
                .is_some_and(|&size| size > 0);
            on_a_page && bytes_of(c).is_some() && cache.get_page(c.page).is_none()
        })
    }

    /// The history, latest first.
    pub async fn tune_history(&self) -> TuneHistory {
        let incomplete = self.history_incomplete().await;
        let kept = self.history.lock().await;
        let Some(k) = kept.as_ref() else {
            return TuneHistory {
                entries: Vec::new(),
                can_undo: false,
                can_redo: false,
                incomplete: false,
            };
        };
        let def_guard = self.definition.lock().await;
        let cursor = k.log.cursor();
        let entries = k
            .log
            .entries()
            .iter()
            .enumerate()
            .rev()
            .map(|(i, e)| {
                let (kind, source, label, touched) = match &e.what {
                    What::Edit {
                        source,
                        label,
                        changes,
                    } => (
                        "edit",
                        Some(*source),
                        label.clone(),
                        def_guard
                            .as_ref()
                            .map(|d| things_touched(d, changes))
                            .unwrap_or_default(),
                    ),
                    What::Mark { mark } => {
                        let (kind, label) = match mark {
                            Mark::Burned => ("burned", String::new()),
                            Mark::Connected => ("connected", String::new()),
                            Mark::Disconnected => ("disconnected", String::new()),
                            Mark::Checkpoint(name) => ("checkpoint", name.clone()),
                        };
                        (kind, None, label, Vec::new())
                    }
                };
                HistoryEntry {
                    id: e.id,
                    at: e.at,
                    until: e.until,
                    kind,
                    source,
                    label,
                    touched,
                    ahead: i >= cursor,
                }
            })
            .collect();
        TuneHistory {
            entries,
            can_undo: k.log.can_undo(),
            can_redo: k.log.can_redo(),
            incomplete,
        }
    }
}

/// Bring the tune file's named values for `constants` in line with the
/// cache's bytes (what reading a constant offline returns first).
fn refresh_named(
    tune: &mut TuneFile,
    cache: &TuneCache,
    constants: &[Constant],
    endianness: Endianness,
) {
    for c in constants {
        if let Some(value) = value_in_cache(c, cache, endianness) {
            tune.set_constant_with_page(c.name.clone(), value, c.page);
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::tune::history::{Mark, Source};
    use libretune_core::tune::{TuneFile, TuneValue};

    async fn with_tune(session: &Backend) {
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, vec![0; 16]);
        *session.current_tune.lock().await = Some(tune);
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .load_page(0, vec![0; 16]);
        session.start_history().await;
    }

    async fn set_row(session: &Backend, row: [f64; 4]) {
        crate::table_internals::update_constant_array_internal(session, "veRow", row.to_vec())
            .await
            .unwrap();
    }

    async fn named_row(session: &Backend) -> Vec<f64> {
        match &session
            .current_tune
            .lock()
            .await
            .as_ref()
            .unwrap()
            .constants["veRow"]
        {
            TuneValue::Array(v) => v.clone(),
            other => panic!("not an array: {other:?}"),
        }
    }

    #[tokio::test]
    async fn an_edit_is_recorded_named_and_undone_everywhere() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        with_tune(&session).await;
        set_row(&session, [1.0, 2.0, 0.0, 0.0]).await;
        assert!(session.record_history(Source::You).await);

        let history = session.tune_history().await;
        assert_eq!(history.entries.len(), 1);
        assert_eq!(history.entries[0].label, "veRow");
        assert_eq!(history.entries[0].touched[0].values, 2);
        assert!(history.can_undo);

        assert!(session.undo_tune().await.unwrap());
        let cache = session.tune_cache.lock().await;
        assert_eq!(
            &cache.as_ref().unwrap().get_page(0).unwrap()[2..6],
            &[0, 0, 0, 0]
        );
        drop(cache);
        assert_eq!(named_row(&session).await, vec![0.0; 4]);
        assert!(*session.tune_modified.lock().await, "to be autosaved");

        assert!(session.redo_tune().await.unwrap());
        assert_eq!(named_row(&session).await, vec![1.0, 2.0, 0.0, 0.0]);
    }

    #[tokio::test]
    async fn an_edit_not_yet_recorded_is_what_undo_takes_back() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        with_tune(&session).await;
        assert_eq!(session.history_status().await, (false, false));
        set_row(&session, [5.0, 0.0, 0.0, 0.0]).await;
        assert_eq!(session.history_status().await, (true, false));
        assert!(session.undo_tune().await.unwrap());
        assert_eq!(named_row(&session).await, vec![0.0; 4]);
    }

    #[tokio::test]
    async fn going_back_to_a_burn_and_keeping_it_in_the_project() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        with_tune(&session).await;
        set_row(&session, [1.0, 0.0, 0.0, 0.0]).await;
        session.mark_history(Mark::Burned).await;
        set_row(&session, [1.0, 9.0, 9.0, 0.0]).await;
        session.record_history(Source::AutoTune).await;

        let burned = session
            .tune_history()
            .await
            .entries
            .iter()
            .find(|e| e.kind == "burned")
            .unwrap()
            .id;
        session.tune_back_to(burned).await.unwrap();
        assert_eq!(named_row(&session).await, vec![1.0, 0.0, 0.0, 0.0]);
        let history = session.tune_history().await;
        assert!(history.entries[0].ahead, "the AutoTune entry can be redone");
        assert_eq!(history.entries[0].source, Some(Source::AutoTune));

        // Kept in the project, and read back on the next open.
        session.save_history().await.unwrap();
        let project = session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .path
            .clone();
        assert!(project.join("history.json").exists());
        session.start_history().await;
        assert_eq!(session.tune_history().await, history);
    }

    #[tokio::test]
    async fn a_change_made_while_closed_is_recorded_as_from_outside() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        with_tune(&session).await;
        session.save_history().await.unwrap();
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .write_bytes(0, 0, &[42]);
        session.start_history().await;
        let history = session.tune_history().await;
        assert_eq!(history.entries[0].source, Some(Source::Outside));
        assert_eq!(history.entries[0].label, "reqFuel");
    }

    #[test]
    fn shared_bins_go_with_the_table_whose_values_changed() {
        use libretune_core::ini::EcuDefinition;
        use libretune_core::tune::history::Change;
        let def = EcuDefinition::from_str(crate::test_fixtures::AUTOTUNE_INI).unwrap();
        let change = |offset: u16| Change {
            page: 0,
            offset,
            before: vec![0],
            after: vec![1],
        };
        // A VE Table 2 cell and an RPM bin all three tables share.
        assert_eq!(super::label(&def, &[change(50), change(16)]), "VE Table 2");
        // The bin alone: the first table using it.
        assert_eq!(super::label(&def, &[change(16)]), "AFR Table");
    }

    #[tokio::test]
    async fn a_checkpoint_needs_a_name() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        with_tune(&session).await;
        assert!(session.add_checkpoint("  ".into()).await.is_err());
        session
            .add_checkpoint("Before the dyno".into())
            .await
            .unwrap();
        let entry = &session.tune_history().await.entries[0];
        assert_eq!(
            (entry.kind, entry.label.as_str()),
            ("checkpoint", "Before the dyno")
        );
    }
}
