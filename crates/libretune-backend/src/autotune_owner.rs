//! What AutoTune's session and proposals were made for: the project, the
//! definition and the tables as they were. A proposal is a value worked out
//! from the cell it corrects, so it is worth nothing for another car's tune,
//! and wrong for a cell changed since.

use std::path::PathBuf;

use libretune_core::autotune::AutoTuneState;
use libretune_core::ini::EcuDefinition;
use libretune_core::tune::TuneCache;
use tokio::sync::{Mutex, MutexGuard};

use crate::start_autotune::read_table_z_values;
use crate::Backend;

/// See the module.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Owner {
    signature: String,
    project: Option<PathBuf>,
    /// The first table, and the second.
    tables: Vec<TableBytes>,
}

/// A table as the tune holds it. Its bytes, not its values: those read
/// differently for a moment while a definition loads.
#[derive(Debug, Clone, PartialEq)]
struct TableBytes {
    name: String,
    /// `None`: not read from the ECU yet.
    axes: Option<Vec<u8>>,
    cells: Option<Vec<u8>>,
}

impl TableBytes {
    fn read(def: &EcuDefinition, cache: Option<&TuneCache>, name: &str) -> Self {
        let bytes = |constant: &str| {
            let c = def.constants.get(constant)?;
            let bytes = cache?.read_bytes(c.page, c.offset, c.size_bytes() as u16)?;
            Some(bytes.to_vec())
        };
        let table = def.get_table_by_name_or_map(name);
        TableBytes {
            name: name.to_string(),
            axes: table.and_then(|t| {
                let mut axes = bytes(&t.x_bins)?;
                axes.extend(bytes(t.y_bins.as_deref()?)?);
                Some(axes)
            }),
            cells: table.and_then(|t| bytes(&t.map)),
        }
    }
}

/// The lock, waited for or (`wait` off) only if it's free.
async fn take<T>(mutex: &Mutex<T>, wait: bool) -> Option<MutexGuard<'_, T>> {
    if wait {
        Some(mutex.lock().await)
    } else {
        mutex.try_lock().ok()
    }
}

impl Backend {
    /// What is loaded now, for a session on `tables`; `None` with no
    /// definition.
    pub(crate) async fn autotune_owner_now(&self, tables: &[&str]) -> Option<Owner> {
        let (signature, tables) = {
            let def = self.definition.lock().await;
            let def = def.as_ref()?;
            let cache = self.tune_cache.lock().await;
            let read = |name: &&str| TableBytes::read(def, cache.as_ref(), name);
            (def.signature.clone(), tables.iter().map(read).collect())
        };
        let project = self.current_project.lock().await;
        Some(Owner {
            signature,
            project: project.as_ref().map(|p| p.path.clone()),
            tables,
        })
    }

    /// Stops AutoTune and lets its proposals go: the tune they were for is
    /// no longer the one loaded.
    pub async fn drop_autotune(&self) {
        let mut owner = self.autotune_owner.lock().await;
        self.drop_autotune_of(&mut owner).await;
    }

    async fn drop_autotune_of(&self, owner: &mut Option<Owner>) {
        *owner = None;
        let mut config = self.autotune_config.lock().await;
        let mut first = self.autotune_state.lock().await;
        let mut second = self.autotune_secondary_state.lock().await;
        if first.is_running || !first.recommendations.is_empty() {
            tracing::info!("AutoTune: another tune is loaded; its session and proposals are gone");
        }
        *config = None;
        *first = AutoTuneState::new();
        *second = AutoTuneState::new();
    }

    /// Brings AutoTune in step with what is loaded, before a sample is fed
    /// or a proposal is shown or taken. Another project or definition, or
    /// another axis on a table, ends it. A cell changed since is corrected
    /// from its new value, and loses its proposal.
    ///
    /// Asked here rather than told by whoever changes a cell: a hand edit,
    /// an undo, an import and a send all do.
    pub(crate) async fn settle_autotune(&self) {
        self.settle_autotune_if(true).await;
    }

    /// [`Self::settle_autotune`], for the stream: it goes on without when
    /// something it needs is busy, and asks again with the next sample.
    pub(crate) async fn settle_autotune_unless_busy(&self) {
        self.settle_autotune_if(false).await;
    }

    async fn settle_autotune_if(&self, wait: bool) {
        let Some(mut guard) = take(&self.autotune_owner, wait).await else {
            return;
        };
        let Some(owner) = guard.as_mut() else {
            return;
        };

        let mut same = {
            let Some(project) = take(&self.current_project, wait).await else {
                return;
            };
            project.as_ref().map(|p| &p.path) == owner.project.as_ref()
        };

        // The changed cells of each table, and the table as it is now.
        let mut changed: Vec<Changed> = Vec::new();
        {
            let Some(def) = take(&self.definition, wait).await else {
                return;
            };
            let Some(cache) = take(&self.tune_cache, wait).await else {
                return;
            };
            match def.as_ref().filter(|d| d.signature == owner.signature) {
                None => same = false,
                Some(def) => {
                    for (slot, was) in owner.tables.iter_mut().enumerate() {
                        let now = TableBytes::read(def, cache.as_ref(), &was.name);
                        // Not read (yet, after a reconnect) says nothing.
                        if now.axes.is_some() {
                            same &= was.axes.is_none() || was.axes == now.axes;
                            was.axes = now.axes;
                        }
                        if now.cells.is_none() || now.cells == was.cells {
                            continue;
                        }
                        let Some(table) = def.get_table_by_name_or_map(&was.name) else {
                            continue;
                        };
                        let values = read_table_z_values(
                            def,
                            cache.as_ref(),
                            &table.map,
                            table.x_size,
                            table.y_size,
                        );
                        if let Some(values) = values {
                            let cells =
                                cells_changed(&was.cells, &now.cells, table.x_size, &values);
                            changed.push((slot, values, cells));
                            was.cells = now.cells;
                        }
                    }
                }
            }
        }
        if !same {
            self.drop_autotune_of(&mut guard).await;
            return;
        }
        for (slot, values, cells) in changed {
            let state = if slot == 0 {
                &self.autotune_state
            } else {
                &self.autotune_secondary_state
            };
            state.lock().await.reanchor(values, &cells);
        }
    }
}

/// The table (first or second), its values now, and the cells changed.
type Changed = (usize, Vec<Vec<f64>>, Vec<(usize, usize)>);

/// The cells `(x, y)` whose bytes differ; all of them when there was
/// nothing to go by before.
fn cells_changed(
    was: &Option<Vec<u8>>,
    now: &Option<Vec<u8>>,
    cols: usize,
    values: &[Vec<f64>],
) -> Vec<(usize, usize)> {
    let count = cols * values.len();
    let (was, now) = (was.as_deref().unwrap_or(&[]), now.as_deref().unwrap_or(&[]));
    let size = (now.len() / count.max(1)).max(1);
    (0..count)
        .filter(|i| was.get(i * size..(i + 1) * size) != now.get(i * size..(i + 1) * size))
        .map(|i| (i % cols, i / cols))
        .collect()
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{
        autotune_session, ecu_page, make_project, recommendation, seed_recommendation,
        start_autotune_on, AUTOTUNE_INI, INI_SYMBOLS,
    };
    use crate::Backend;
    use libretune_core::tune::TuneFile;
    use std::collections::HashMap;

    const TABLE: &str = "veTable1Tbl";

    /// Sixty samples of the engine at 3000 rpm and 60 kPa, 5 % lean.
    async fn drive(session: &Backend, from_ms: u64) {
        let data: HashMap<String, f64> = [
            ("rpm", 3000.0),
            ("map", 60.0),
            ("tps", 20.0),
            ("afr", 15.4),
            ("clt", 90.0),
            ("ve", 50.0),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
        for i in 0..60 {
            crate::realtime_stream::feed_autotune_data(session, &data, from_ms + i * 50).await;
        }
    }

    /// Each proposal: its cell, from and to, rounded.
    async fn proposals(session: &Backend, table: &str) -> Vec<((usize, usize), i64, i64)> {
        let heat = session
            .get_autotune_heatmap(Some(table.into()))
            .await
            .unwrap();
        let mut out: Vec<_> = heat
            .iter()
            .map(|e| {
                (
                    (e.cell_x, e.cell_y),
                    e.beginning_value.round() as i64,
                    e.recommended_value.round() as i64,
                )
            })
            .collect();
        out.sort_unstable();
        out
    }

    /// The user types `value` into a cell of the first table.
    async fn edit(session: &Backend, (x, y): (usize, usize), value: f64) {
        let mut cells = session.get_table_data(TABLE.into()).await.unwrap().z_values;
        cells[y][x] = value;
        session
            .update_table_data(TABLE.into(), cells)
            .await
            .unwrap();
    }

    async fn running(session: &Backend) -> bool {
        session.get_autotune_status().await.unwrap().running
    }

    /// A tune of the fixture's with every byte 30.
    fn other_tune(path: &std::path::Path) {
        let mut tune = TuneFile::new("autotune test 1");
        tune.pages.insert(0, vec![30; 80]);
        tune.save(path).unwrap();
    }

    /// One car's proposals were offered for the next car opened, and written
    /// into its table when accepted.
    #[tokio::test]
    async fn another_project_ends_the_session_and_its_proposals() {
        let _symbols = INI_SYMBOLS.lock().await;
        for stopped in [true, false] {
            let (session, _host, _simulator, _dir) = autotune_session().await;
            start_autotune_on(&session, TABLE, None).await;
            seed_recommendation(&session, false, recommendation(1, 2, 50.0, 88.0)).await;
            if stopped {
                session.stop_autotune().await.unwrap();
            }
            let (_other, project) = make_project(AUTOTUNE_INI);
            other_tune(&project.path.join("CurrentTune.msq"));
            session
                .open_project(project.path.to_string_lossy().into_owned())
                .await
                .unwrap();

            assert!(!running(&session).await);
            assert!(proposals(&session, TABLE).await.is_empty());
            let refused = session
                .accept_autotune_changes(TABLE.into(), vec![(1, 2)], false)
                .await;
            assert!(refused.is_err());
            let table = session.get_table_data(TABLE.into()).await.unwrap();
            assert_eq!(table.z_values[2][1], 30.0);
        }
    }

    #[tokio::test]
    async fn closing_the_project_or_loading_a_tune_ends_it_too() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session().await;
        start_autotune_on(&session, TABLE, None).await;
        seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
        let msq = dir.path().join("other.msq");
        other_tune(&msq);
        session
            .load_tune(msq.to_string_lossy().into_owned())
            .await
            .unwrap();
        assert!(!running(&session).await);
        assert!(proposals(&session, TABLE).await.is_empty());

        start_autotune_on(&session, TABLE, None).await;
        seed_recommendation(&session, false, recommendation(1, 2, 30.0, 33.0)).await;
        session.close_project().await.unwrap();
        assert!(!running(&session).await);
        assert!(proposals(&session, TABLE).await.is_empty());
    }

    /// Connecting reads the project's definition again: the proposals of the
    /// drive before stay. Another definition ends them.
    #[tokio::test]
    async fn the_same_definition_read_again_keeps_them_and_another_does_not() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, dir) = autotune_session().await;
        start_autotune_on(&session, TABLE, None).await;
        seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
        session.stop_autotune().await.unwrap();
        let load = |name: &str| session.load_ini(dir.path().join(name).display().to_string());

        load("autotune.ini").await.unwrap();
        assert_eq!(proposals(&session, TABLE).await, [((1, 2), 50, 55)]);
        session.sync_ecu_data().await.unwrap();
        assert_eq!(proposals(&session, TABLE).await, [((1, 2), 50, 55)]);

        let other = AUTOTUNE_INI.replace("autotune test 1", "autotune test 2");
        std::fs::write(dir.path().join("other.ini"), other).unwrap();
        load("other.ini").await.unwrap();
        assert!(proposals(&session, TABLE).await.is_empty());
    }

    /// The driver sets a cell by hand while AutoTune runs: what it had
    /// worked out from the old value goes, and it goes on from the new one.
    #[tokio::test]
    async fn a_cell_changed_by_hand_is_corrected_from_its_new_value() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        start_autotune_on(&session, TABLE, None).await;
        drive(&session, 1_000).await;
        seed_recommendation(&session, false, recommendation(3, 3, 50.0, 55.0)).await;
        assert_eq!(proposals(&session, TABLE).await[0], ((1, 1), 50, 52));

        edit(&session, (1, 1), 60.0).await;
        assert_eq!(
            proposals(&session, TABLE).await,
            [((3, 3), 50, 55)],
            "only the changed cell's goes"
        );
        drive(&session, 10_000).await;
        assert_eq!(proposals(&session, TABLE).await[0], ((1, 1), 60, 63));

        // And once it has stopped.
        session.stop_autotune().await.unwrap();
        edit(&session, (1, 1), 70.0).await;
        let taken = session
            .accept_autotune_changes(TABLE.into(), vec![(1, 1), (3, 3)], false)
            .await
            .unwrap();
        assert_eq!(taken, 1);
        let page = ecu_page(&session, 0).await;
        assert_eq!((page[5], page[15]), (70, 55));
    }

    /// Sent while it runs, a change is in the table: it isn't asked for a
    /// second time on top of itself.
    #[tokio::test]
    async fn a_change_sent_is_not_proposed_again() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        start_autotune_on(&session, TABLE, Some("veTable2Tbl")).await;
        drive(&session, 1_000).await;
        let second = proposals(&session, "veTable2Tbl").await;
        session
            .send_autotune_recommendations(TABLE.into())
            .await
            .unwrap();
        assert_eq!(ecu_page(&session, 0).await[5], 52);
        assert!(proposals(&session, TABLE).await.is_empty());
        assert_eq!(proposals(&session, "veTable2Tbl").await, second);
    }

    /// Another RPM or load axis puts every sample in another cell.
    #[tokio::test]
    async fn a_changed_axis_ends_the_session() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = autotune_session().await;
        start_autotune_on(&session, TABLE, None).await;
        seed_recommendation(&session, false, recommendation(1, 2, 50.0, 55.0)).await;
        assert!(running(&session).await);
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .write_bytes(0, 17, &[35]);
        assert!(!running(&session).await);
        assert!(proposals(&session, TABLE).await.is_empty());
    }
}
