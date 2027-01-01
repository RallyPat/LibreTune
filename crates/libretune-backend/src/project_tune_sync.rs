//! Moving a tune between the project file and the ECU.

use crate::{Backend, BackendResult};
use libretune_core::tune::TuneFile;
use std::sync::Arc;
use tokio::time::{sleep, Duration};

/// Pause realtime streaming so bulk page writes don't race the OCH poller.
/// The stream treats write responses as bad realtime frames and disconnects after 3 errors.
async fn pause_realtime_stream(session: &Backend) {
    let mut task_guard = session.streaming_task.lock().await;
    if let Some(handle) = task_guard.take() {
        handle.abort();
    }
    drop(task_guard);
    // Let the aborted task release the connection lock.
    sleep(Duration::from_millis(80)).await;
}

/// The slice of [`libretune_core::protocol::Connection`] that the bulk page
/// write needs. Exists so the write-then-burn sequence can be exercised
/// without a live ECU.
pub trait PageWriteTarget {
    fn set_auto_burn_on_page_change(&mut self, enabled: bool);
    fn clear_rx_buffer(&mut self);
    fn write_page(&mut self, page: u8, data: &[u8]) -> Result<(), String>;
    fn send_burn_command(&mut self) -> Result<(), String>;
}

impl PageWriteTarget for libretune_core::protocol::Connection {
    fn set_auto_burn_on_page_change(&mut self, enabled: bool) {
        libretune_core::protocol::Connection::set_auto_burn_on_page_change(self, enabled)
    }
    fn clear_rx_buffer(&mut self) {
        libretune_core::protocol::Connection::clear_rx_buffer(self)
    }
    fn write_page(&mut self, page: u8, data: &[u8]) -> Result<(), String> {
        libretune_core::protocol::Connection::write_page(self, page, data)
            .map_err(|e| e.to_string())
    }
    fn send_burn_command(&mut self) -> Result<(), String> {
        libretune_core::protocol::Connection::send_burn_command(self).map_err(|e| e.to_string())
    }
}

/// Write every page to ECU RAM, then commit them with a single burn.
///
/// Auto-burn is off for the duration: a burn between each page costs a 2 s
/// sleep per page change and freezes the link. The one burn at the end walks
/// the connection's dirty-page set, so it covers every page written here —
/// without it the tune lives in RAM only and a power cycle reverts it.
pub fn write_pages_and_burn<C: PageWriteTarget + ?Sized>(
    conn: &mut C,
    pages: &[(u8, Vec<u8>)],
) -> Result<(), String> {
    conn.set_auto_burn_on_page_change(false);
    conn.clear_rx_buffer();

    let mut result = Ok(());
    for (page_num, page_data) in pages {
        if let Err(e) = conn.write_page(*page_num, page_data) {
            result = Err(format!("Failed to write page {}: {}", page_num, e));
            break;
        }
    }

    // A partial write is never committed to flash — leaving it in RAM lets a
    // power cycle restore the last good tune.
    if result.is_ok() {
        result = conn.send_burn_command().map_err(|e| {
            crate::ecu_write::not_burned(&format!("Failed to burn tune to ECU: {}", e))
        });
    }

    conn.clear_rx_buffer();
    conn.set_auto_burn_on_page_change(true);
    result
}

impl Backend {
    /// Write the project's tune to the ECU and burn it; an entry and a burn marker in the change history.
    pub async fn write_project_tune_to_ecu(self: &Arc<Self>) -> BackendResult<()> {
        use libretune_core::tune::history::{Mark, Source};
        self.record_history(Source::You).await;
        let done = self.write_project_tune_to_ecu_inner().await;
        self.record_history_as(Source::Loaded, "The project's tune, sent to the ECU".into())
            .await;
        if done.is_ok() {
            self.mark_history(Mark::Burned).await;
        }
        done
    }

    /// Flag the tune as having unsaved changes.
    pub async fn mark_tune_modified(&self) -> BackendResult<()> {
        *self.tune_modified.lock().await = true;
        Ok(())
    }

    /// Write the project tune to ECU
    ///
    /// Loads the tune from the project's CurrentTune.msq, writes all pages, burns
    /// once, and restarts the realtime stream it paused — on the failure path too,
    /// so a failed write never leaves the app without realtime data. Callers must
    /// not burn or restart the stream again.
    async fn write_project_tune_to_ecu_inner(self: &Arc<Self>) -> BackendResult<()> {
        // Lock order: definition before current_project, matching apply_base_map —
        // avoids an AB-BA deadlock against it.
        let def_guard = self.definition.lock().await;
        let project_guard = self.current_project.lock().await;

        let project = project_guard.as_ref().ok_or("No project open")?;
        let _def = def_guard.as_ref().ok_or("Definition not loaded")?;

        // Load project tune
        let tune_path = project.current_tune_path();
        let tune = TuneFile::load(&tune_path)
            .map_err(|e| format!("Failed to load project tune: {}", e))?;

        drop(project_guard);
        drop(def_guard);

        pause_realtime_stream(self).await;

        let mut pages: Vec<(u8, Vec<u8>)> = tune
            .pages
            .iter()
            .filter(|(_, v)| crate::tune_apply::page_has_content(v))
            .map(|(k, v)| (*k, v.clone()))
            .collect();
        pages.sort_by_key(|(p, _)| *p);
        if pages.is_empty() {
            let _ = self.start_realtime_stream(Some(50)).await;
            return Err(
                "Tune has no real page data to write (empty or all zeros). Sync from the ECU first."
                    .into(),
            );
        }

        let write_result = {
            let mut conn_guard = self.connection.lock().await;
            match conn_guard.as_mut() {
                Some(conn) => write_pages_and_burn(conn, &pages),
                None => Err("Not connected to ECU".to_string()),
            }
        };

        match &write_result {
            // The ECU runs the project's tune, so that is the tune here too.
            Err(e) if crate::ecu_write::sent_but_not_burned(e) => {}
            Err(e) => {
                // The stream was paused for the write; bring it back before surfacing
                // the failure.
                let _ = self.start_realtime_stream(Some(50)).await;
                return Err(e.clone().into());
            }
            Ok(()) => {}
        }

        // Update cache and current_tune with project tune
        {
            let mut cache_guard = self.tune_cache.lock().await;
            if let Some(cache) = cache_guard.as_mut() {
                for (page_num, page_data) in &tune.pages {
                    cache.load_page(*page_num, page_data.clone());
                }
            }
        }
        self.ecu_unsent.lock().await.clear();

        let mut tune_guard = self.current_tune.lock().await;
        *tune_guard = Some(tune);

        // Update path to project tune file
        *self.current_tune_path.lock().await = Some(tune_path);

        // Mark as not modified (freshly loaded from project)
        *self.tune_modified.lock().await = false;
        drop(tune_guard);

        let _ = self.start_realtime_stream(Some(50)).await;

        Ok(write_result?)
    }

    /// Save the current tune to the project's tune file: sync the cache into
    /// the in-memory tune, stamp the INI signature, write the project's tune
    /// file and clear the modified flag. The AI assistant's apply path uses
    /// it too.
    pub async fn save_tune_to_project(&self) -> BackendResult<()> {
        let project_guard = self.current_project.lock().await;
        let project = project_guard.as_ref().ok_or("No project open")?;
        let tune_path = project.current_tune_path();
        drop(project_guard);

        let ini_signature = {
            let def_guard = self.definition.lock().await;
            def_guard.as_ref().map(|d| d.signature.clone())
        };

        // Sync cache pages into the in-memory tune before writing disk.
        let mut tune = {
            let tune_guard = self.current_tune.lock().await;
            tune_guard.as_ref().ok_or("No tune loaded")?.clone()
        };
        {
            let cache_guard = self.tune_cache.lock().await;
            if let Some(cache) = cache_guard.as_ref() {
                for page_num in 0..cache.page_count() {
                    if let Some(page_data) = cache.get_page(page_num) {
                        tune.pages.insert(page_num, page_data.to_vec());
                    }
                }
            }
        }
        if let Some(sig) = ini_signature {
            tune.signature = sig;
        }

        tune.save(&tune_path)
            .map_err(|e| format!("Failed to save tune to project: {}", e))?;

        crate::save_tune::keep_project_copy(self, &tune_path, tune.clone()).await;
        *self.current_tune.lock().await = Some(tune);
        *self.current_tune_path.lock().await = Some(tune_path);
        *self.tune_modified.lock().await = false;

        Ok(())
    }
}

#[cfg(test)]
mod write_pages_and_burn_tests {
    use super::{write_pages_and_burn, PageWriteTarget};

    #[derive(Debug, PartialEq, Eq)]
    enum Op {
        AutoBurn(bool),
        ClearRx,
        Write(u8),
        Burn,
    }

    #[derive(Default)]
    struct MockConn {
        ops: Vec<Op>,
        fail_on_page: Option<u8>,
    }

    impl PageWriteTarget for MockConn {
        fn set_auto_burn_on_page_change(&mut self, enabled: bool) {
            self.ops.push(Op::AutoBurn(enabled));
        }
        fn clear_rx_buffer(&mut self) {
            self.ops.push(Op::ClearRx);
        }
        fn write_page(&mut self, page: u8, _data: &[u8]) -> Result<(), String> {
            self.ops.push(Op::Write(page));
            if self.fail_on_page == Some(page) {
                return Err("link died".to_string());
            }
            Ok(())
        }
        fn send_burn_command(&mut self) -> Result<(), String> {
            self.ops.push(Op::Burn);
            Ok(())
        }
    }

    fn pages() -> Vec<(u8, Vec<u8>)> {
        vec![(0, vec![1, 2]), (1, vec![3, 4]), (2, vec![5, 6])]
    }

    #[test]
    fn burns_once_after_every_page_is_written() {
        let mut conn = MockConn::default();

        write_pages_and_burn(&mut conn, &pages()).expect("write succeeds");

        assert_eq!(
            conn.ops,
            vec![
                Op::AutoBurn(false),
                Op::ClearRx,
                Op::Write(0),
                Op::Write(1),
                Op::Write(2),
                Op::Burn,
                Op::ClearRx,
                Op::AutoBurn(true),
            ],
            "expected exactly one burn, issued after all pages are in RAM"
        );
    }

    #[test]
    fn does_not_burn_when_a_page_write_fails() {
        let mut conn = MockConn {
            fail_on_page: Some(1),
            ..MockConn::default()
        };

        let err = write_pages_and_burn(&mut conn, &pages()).expect_err("write fails");

        assert!(err.contains("page 1"), "unexpected error: {err}");
        assert!(
            !conn.ops.contains(&Op::Burn),
            "a partial write must not be committed to flash"
        );
        // Auto-burn is restored even on the failure path.
        assert_eq!(conn.ops.last(), Some(&Op::AutoBurn(true)));
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{
        connect_simulator, ecu_page, session_with_project, INI_SYMBOLS, TEST_INI,
    };
    use crate::Backend;
    use libretune_core::tune::TuneFile;
    use std::path::PathBuf;
    use std::sync::Arc;

    async fn tune_path(session: &Backend) -> PathBuf {
        session
            .current_project
            .lock()
            .await
            .as_ref()
            .unwrap()
            .current_tune_path()
    }

    /// Save a project tune whose page 0 is `page`.
    async fn save_project_tune(session: &Backend, page: Vec<u8>) -> PathBuf {
        let path = tune_path(session).await;
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, page);
        tune.save(&path).unwrap();
        path
    }

    fn page_of(byte: u8) -> Vec<u8> {
        vec![byte; 16]
    }

    #[tokio::test]
    async fn marking_the_tune_modified_sets_the_flag() {
        let session = Backend::for_test();
        session.mark_tune_modified().await.unwrap();
        assert!(*session.tune_modified.lock().await);
    }

    #[tokio::test]
    async fn saving_needs_a_project_and_a_tune() {
        let err = Backend::for_test()
            .save_tune_to_project()
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "No project open");

        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        *session.current_tune.lock().await = None;
        let err = session.save_tune_to_project().await.unwrap_err();
        assert_eq!(err.to_string(), "No tune loaded");
    }

    /// The saved file carries the cache's pages (where edits land) and the
    /// loaded INI's signature, and the tune is no longer flagged as modified.
    #[tokio::test]
    async fn saving_writes_the_cache_pages_and_the_ini_signature() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let mut tune = TuneFile::new("an older signature");
        tune.pages.insert(0, page_of(0x00));
        *session.current_tune.lock().await = Some(tune);
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .load_page(0, page_of(0x5A));
        *session.tune_modified.lock().await = true;

        session.save_tune_to_project().await.unwrap();

        let path = tune_path(&session).await;
        let saved = TuneFile::load(&path).unwrap();
        assert_eq!(saved.pages[&0], page_of(0x5A));
        assert_eq!(saved.signature, "loader test 1");
        assert!(!*session.tune_modified.lock().await);
        assert_eq!(*session.current_tune_path.lock().await, Some(path));
    }

    /// #413: this save copies the cache pages but keeps `tune.constants` as
    /// they are, so an edit that had to round used to reach the file
    /// unrounded: 85.4 for a cell the ECU holds as 85.
    #[tokio::test]
    async fn an_edit_that_rounds_is_saved_as_the_ecu_holds_it() {
        use libretune_core::tune::TuneValue;
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, page_of(0x00));
        *session.current_tune.lock().await = Some(tune);
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .load_page(0, page_of(0x00));

        crate::table_internals::update_constant_array_internal(
            &session,
            "veRow",
            vec![85.4, 20.0, 30.6, 40.2],
        )
        .await
        .unwrap();
        session.save_tune_to_project().await.unwrap();

        let saved = TuneFile::load(tune_path(&session).await).unwrap();
        // veRow is U08 at offset 2 with scale 1: what the ECU holds.
        assert_eq!(&saved.pages[&0][2..6], &[85, 20, 31, 40]);
        match saved.constants.get("veRow") {
            Some(TuneValue::Array(values)) => {
                assert_eq!(values, &vec![85.0, 20.0, 31.0, 40.0])
            }
            other => panic!("veRow was not saved: {other:?}"),
        }
    }

    #[tokio::test]
    async fn writing_to_the_ecu_needs_a_project_tune_file() {
        let session = Arc::new(Backend::for_test());
        let err = session.write_project_tune_to_ecu().await.unwrap_err();
        assert_eq!(err.to_string(), "No project open");

        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        let err = session.write_project_tune_to_ecu().await.unwrap_err();
        assert!(
            err.to_string().starts_with("Failed to load project tune"),
            "{err}"
        );
    }

    /// Every page is written and burned: it survives an ECU reboot. The
    /// session then holds the project tune, unmodified, and the stream runs.
    #[tokio::test]
    async fn the_project_tune_is_written_burned_and_streamed() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        let simulator = connect_simulator(&session).await;
        let path = save_project_tune(&session, page_of(0x42)).await;
        *session.tune_modified.lock().await = true;

        session.write_project_tune_to_ecu().await.unwrap();

        assert_eq!(ecu_page(&session, 0).await, page_of(0x42));
        simulator.reboot();
        assert_eq!(ecu_page(&session, 0).await, page_of(0x42), "not burned");
        let cache_page = session
            .tune_cache
            .lock()
            .await
            .as_ref()
            .unwrap()
            .get_page(0)
            .map(<[u8]>::to_vec);
        assert_eq!(cache_page, Some(page_of(0x42)));
        assert!(!*session.tune_modified.lock().await);
        assert_eq!(*session.current_tune_path.lock().await, Some(path));
        assert!(session.streaming_task.lock().await.is_some());
        session.stop_realtime_stream().await.unwrap();
    }

    /// A tune with nothing but zeros would wipe the ECU: it is refused, and
    /// the stream paused for the write comes back.
    #[tokio::test]
    async fn an_all_zero_project_tune_is_not_written() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        let _simulator = connect_simulator(&session).await;
        save_project_tune(&session, page_of(0x00)).await;
        session.start_realtime_stream(Some(50)).await.unwrap();

        let err = session.write_project_tune_to_ecu().await.unwrap_err();
        assert!(err.to_string().contains("no real page data"), "{err}");
        assert!(session.streaming_task.lock().await.is_some());
        session.stop_realtime_stream().await.unwrap();
    }

    #[tokio::test]
    async fn a_failed_write_is_reported_and_the_stream_comes_back() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let session = Arc::new(session);
        let simulator = connect_simulator(&session).await;
        save_project_tune(&session, page_of(0x42)).await;
        simulator.set_link_dropped(true);

        let err = session.write_project_tune_to_ecu().await.unwrap_err();
        assert!(
            err.to_string().starts_with("Failed to write page 0"),
            "{err}"
        );
        assert!(session.streaming_task.lock().await.is_some());
        session.stop_realtime_stream().await.unwrap();
        simulator.set_link_dropped(false);
        assert_ne!(ecu_page(&session, 0).await, page_of(0x42));
    }
}
