//! Demo mode: a simulated ECU, so the UI can be tried without hardware.

use crate::events::Event;
use crate::{Backend, BackendResult};
use libretune_core::ini::EcuDefinition;
use libretune_core::protocol::{Connection, ConnectionConfig};
use libretune_core::simulator::EcuSimulator;
use libretune_core::tune::{TuneCache, TuneFile};

impl Backend {
    /// Enable or disable demo mode (simulated ECU for UI testing).
    /// When enabled, loads the bundled demo INI ([`crate::Host::demo_ini_path`])
    /// and talks to an in-process simulator built from it.
    pub async fn set_demo_mode(&self, enabled: bool) -> BackendResult<()> {
        // Held for the whole transition, so a concurrent `connect_to_ecu`
        // cannot install a physical connection between the guard below and the
        // simulator landing in `self.connection` (or the reverse on disable).
        let _transition = self.connection_transition.lock().await;

        // Idempotent in both directions. Setting the mode it is already in is a
        // no-op, not a licence to abort the realtime stream and rebuild the
        // connection, project, cache and tune underneath a running session.
        if !self.demo_mode_transition_needed(enabled).await {
            return Ok(());
        }

        // Load the demo INI before tearing anything down: a missing or broken
        // INI must fail with the user's connection, project and tune intact.
        let demo = if enabled {
            let ini_path = self.host.demo_ini_path()?;
            let def = EcuDefinition::from_file(ini_path.to_string_lossy().as_ref())
                .map_err(|e| format!("Failed to load demo INI: {}", e))?;
            let cache = TuneCache::from_definition(&def);
            Some((def, cache))
        } else {
            None
        };

        // Stop any existing streaming first
        {
            let mut task_guard = self.streaming_task.lock().await;
            if let Some(handle) = task_guard.take() {
                handle.abort();
            }
        }

        if let Some((def, cache)) = demo {
            // Disconnect any existing connection to avoid mismatched definitions
            {
                let mut conn_guard = self.connection.lock().await;
                *conn_guard = None;
            }

            // Close and clear any open project/tune to ensure a clean demo state
            {
                let mut proj_guard = self.current_project.lock().await;
                if let Some(project) = proj_guard.take() {
                    let _ = project.close();
                }
            }
            {
                let mut tune_guard = self.current_tune.lock().await;
                *tune_guard = None;
            }
            {
                let mut tune_mod_guard = self.tune_modified.lock().await;
                *tune_mod_guard = false;
            }

            // Apply the demo state (aborts streaming, clears connection/project/tune and stores def/cache)
            self.apply_demo_enable(def, cache).await?;

            // Notify frontend that definition/demo mode changed
            self.host.emit(Event::DemoChanged(true));
            self.host.emit(Event::DefinitionChanged);

            eprintln!(
                "[DEMO] Demo mode enabled - loaded demo INI and cleared open project/connection"
            );
        } else {
            self.apply_demo_disable().await?;

            // Notify frontend demo disabled
            self.host.emit(Event::DemoChanged(false));

            eprintln!("[DEMO] Demo mode disabled");
        }

        Ok(())
    }

    /// Check if demo mode is currently enabled.
    pub async fn get_demo_mode(&self) -> BackendResult<bool> {
        Ok(*self.demo_mode.lock().await)
    }

    /// Whether `set_demo_mode(enabled)` has any work to do.
    ///
    /// `enabled || demo_mode` looked like the same test and is not: it calls a
    /// duplicate *enable* a transition, and rebuilding an already-running demo
    /// session throws away whatever the user had done in it.
    pub(crate) async fn demo_mode_transition_needed(&self, enabled: bool) -> bool {
        enabled != *self.demo_mode.lock().await
    }

    /// Fill `cache` from the pages the simulator already holds, and build the
    /// matching [`TuneFile`].
    ///
    /// The simulator boots on a seeded tune, but `TuneCache::from_definition`
    /// is all zeroes. Leaving the two unreconciled gives demo mode a split
    /// brain: the physics answer from the seeded veTable while AutoTune reads
    /// zeroes out of the cache, and the table editors refuse to open at all
    /// for want of a `current_tune`.
    /// All or nothing: a page that fails to read leaves both the cache and the
    /// tune untouched. A half-synced pair is worse than an unsynced one — the
    /// tune would silently lack the page while the cache still reported it as
    /// zeroes that were never loaded.
    async fn sync_tune_from_simulator(
        &self,
        def: &EcuDefinition,
        cache: &mut TuneCache,
    ) -> Option<TuneFile> {
        let pages = {
            let mut conn_guard = self.connection.lock().await;
            let connection = conn_guard.as_mut()?;
            let mut pages = Vec::with_capacity(def.n_pages as usize);
            for page in 0..def.n_pages {
                // A zero-length page is declared but has nothing to read; the
                // real sync path records it as empty rather than failing.
                if def.page_sizes.get(page as usize).copied().unwrap_or(0) == 0 {
                    pages.push((page, Vec::new()));
                    continue;
                }
                match connection.read_page(page) {
                    Ok(data) => pages.push((page, data)),
                    Err(error) => {
                        tracing::warn!(
                            "demo: page {page} did not sync from the simulator ({error}); \
                             leaving the tune unloaded rather than half-loaded"
                        );
                        return None;
                    }
                }
            }
            pages
        };

        let mut tune = TuneFile::new(&def.signature);
        for (page, data) in pages {
            cache.load_page(page, data.clone());
            tune.pages.insert(page, data);
        }
        Some(tune)
    }

    /// Install demo mode with a provided definition and cache.
    pub(crate) async fn apply_demo_enable(
        &self,
        def: EcuDefinition,
        cache: TuneCache,
    ) -> BackendResult<()> {
        // Handshake with the in-process simulator before touching any session
        // state: a failure here must not leave the previous connection torn
        // down with nothing installed in its place.
        let Some(simulator_connection) = connect_simulator(&def) else {
            return Err("Demo mode could not connect to its simulator".into());
        };

        // Stop any existing streaming task first
        {
            let mut task_guard = self.streaming_task.lock().await;
            if let Some(handle) = task_guard.take() {
                handle.abort();
            }
        }

        // Replace any existing connection with the simulator one, so demo mode
        // reads pages, writes and burns through the same protocol path as real
        // hardware instead of side-stepping it.
        {
            let mut conn_guard = self.connection.lock().await;
            if let Some(mut previous) = conn_guard.replace(simulator_connection) {
                previous.disconnect();
            }
        }

        // Close and clear any open project to ensure a clean demo state
        {
            let mut proj_guard = self.current_project.lock().await;
            if let Some(project) = proj_guard.take() {
                let _ = project.close();
            }
        }

        // The tune comes off the simulator itself, so the cache the editors read
        // and the memory the physics answer from are the same bytes. A session
        // whose tune never loaded is not a working demo — realtime would run
        // while every table editor refused to open — so the transition fails
        // rather than reporting success.
        let mut cache = cache;
        let tune = match self.sync_tune_from_simulator(&def, &mut cache).await {
            Some(tune) => tune,
            None => {
                let mut conn_guard = self.connection.lock().await;
                if let Some(mut connection) = conn_guard.take() {
                    connection.disconnect();
                }
                return Err("Demo mode could not read its tune out of the simulator".into());
            }
        };

        {
            let mut tune_guard = self.current_tune.lock().await;
            *tune_guard = Some(tune);
        }

        {
            let mut tune_mod_guard = self.tune_modified.lock().await;
            *tune_mod_guard = false;
        }

        // Store the provided cache and definition
        {
            let mut cache_guard = self.tune_cache.lock().await;
            *cache_guard = Some(cache);
        }

        {
            let mut def_guard = self.definition.lock().await;
            *def_guard = Some(def);
        }
        self.stop_recording_on_definition_change().await;
        self.stop_streaming_on_definition_change().await;
        self.forget_mismatch_on_definition_change().await;

        // Set demo mode flag
        {
            let mut demo_guard = self.demo_mode.lock().await;
            *demo_guard = true;
        }

        Ok(())
    }

    pub(crate) async fn apply_demo_disable(&self) -> BackendResult<()> {
        // Idempotent: a duplicate or stale "disable demo" must not touch a
        // connection it never owned. Only the simulator installed by
        // `apply_demo_enable` is torn down here, and only while demo mode is
        // actually on — otherwise this would disconnect real hardware.
        {
            let mut demo_guard = self.demo_mode.lock().await;
            if !*demo_guard {
                return Ok(());
            }
            *demo_guard = false;
        }

        // The simulator connection belongs to demo mode. Leaving it installed
        // makes connection status report a connected ECU that is not there, and
        // every later command keeps targeting the simulator.
        let mut conn_guard = self.connection.lock().await;
        if let Some(mut connection) = conn_guard.take() {
            connection.disconnect();
        }
        Ok(())
    }
}

/// Build a connection onto a simulator backed by `def`, or `None` if the
/// handshake doesn't come up.
fn connect_simulator(def: &EcuDefinition) -> Option<Connection> {
    let simulator = EcuSimulator::from_definition(def);
    // The handshake has to use the INI's own query command and endianness,
    // or it falls back to a generic probe and misreads the reply.
    let mut connection = Connection::with_protocol(
        ConnectionConfig::default(),
        def.protocol.clone(),
        def.endianness,
    );
    match connection.connect_with_channel(Box::new(simulator.channel())) {
        Ok(()) => Some(connection),
        Err(error) => {
            tracing::warn!("demo: simulator handshake failed ({error})");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::INI_SYMBOLS;
    use crate::testing::{bundled_demo_ini, RecordingHost};
    use std::sync::Arc;

    /// The bundled demo INI, the one demo mode actually loads.
    fn demo_def() -> EcuDefinition {
        let path = bundled_demo_ini();
        assert!(path.exists(), "Demo INI not found at {:?}", path);
        EcuDefinition::from_file(path.to_string_lossy().as_ref()).expect("Load demo INI")
    }

    fn recorded_session() -> (Arc<RecordingHost>, Backend) {
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        (host, session)
    }

    #[tokio::test]
    async fn test_apply_demo_enable_and_disable() {
        let _ini = INI_SYMBOLS.lock().await;
        let state = Backend::for_test();

        let def = demo_def();
        let cache = TuneCache::from_definition(&def);

        // initial state
        assert!(!*state.demo_mode.lock().await);
        assert!(state.definition.lock().await.is_none());
        assert!(state.tune_cache.lock().await.is_none());

        state
            .apply_demo_enable(def.clone(), cache)
            .await
            .expect("apply enable");
        assert!(*state.demo_mode.lock().await);
        assert!(state.definition.lock().await.is_some());
        assert!(state.tune_cache.lock().await.is_some());
        assert!(
            state.connection.lock().await.is_some(),
            "demo mode must install the simulator connection, or the realtime \
             stream silently falls back to the generator"
        );

        // The cache the editors read and the memory the physics answer from
        // have to be the same bytes. A zero-filled cache beside a seeded
        // simulator is a split brain: AutoTune samples nothing usable and the
        // table editors report "No tune is loaded".
        {
            let tune_guard = state.current_tune.lock().await;
            let tune = tune_guard
                .as_ref()
                .expect("demo mode must load a tune off the simulator");
            assert_eq!(
                tune.pages.len(),
                def.n_pages as usize,
                "every declared page must be synced"
            );
            assert!(
                tune.pages.values().any(|page| page.iter().any(|b| *b != 0)),
                "a tune of nothing but zeroes means the sync did not happen"
            );
        }
        {
            let cache_guard = state.tune_cache.lock().await;
            let cache = cache_guard.as_ref().expect("the cache is installed");
            assert!(
                (0..def.n_pages).any(|page| cache
                    .get_page(page)
                    .is_some_and(|bytes| bytes.iter().any(|b| *b != 0))),
                "the tune cache must hold the simulator's pages, not zeroes"
            );
        }

        state.apply_demo_disable().await.expect("apply disable");
        assert!(!*state.demo_mode.lock().await);
        assert!(
            state.connection.lock().await.is_none(),
            "leaving the simulator connected reports a phantom ECU once demo \
             mode is off"
        );
    }

    #[tokio::test]
    async fn enabling_demo_mode_closes_the_project_and_replaces_the_connection() {
        let _ini = INI_SYMBOLS.lock().await;
        let (state, _host, _dir) =
            crate::test_fixtures::session_with_project(crate::test_fixtures::TEST_INI).await;
        *state.connection.lock().await = Some(Connection::new(ConnectionConfig::default()));
        let def = demo_def();

        state
            .apply_demo_enable(def.clone(), TuneCache::from_definition(&def))
            .await
            .expect("enable");

        assert!(state.current_project.lock().await.is_none());
        assert_eq!(
            state
                .connection
                .lock()
                .await
                .as_ref()
                .and_then(|c| c.signature().map(str::to_string)),
            Some(def.signature.clone()),
            "the simulator, not the old connection, is installed"
        );
    }

    #[tokio::test]
    async fn setting_demo_mode_to_the_value_it_already_has_is_not_a_transition() {
        // `enabled || demo_mode` treated (true, true) as a transition, so a
        // duplicate enable aborted the realtime stream and rebuilt the
        // connection, cache and tune underneath a running session.
        let _ini = INI_SYMBOLS.lock().await;
        let state = Backend::for_test();

        assert!(
            state.demo_mode_transition_needed(true).await,
            "off -> on is a transition"
        );
        assert!(
            !state.demo_mode_transition_needed(false).await,
            "off -> off is not"
        );

        let def = demo_def();
        state
            .apply_demo_enable(def.clone(), TuneCache::from_definition(&def))
            .await
            .expect("enable");

        assert!(
            !state.demo_mode_transition_needed(true).await,
            "on -> on must not rebuild a running demo session"
        );
        assert!(
            state.demo_mode_transition_needed(false).await,
            "on -> off is a transition"
        );
    }

    #[tokio::test]
    async fn a_page_that_fails_to_read_leaves_the_tune_unloaded_rather_than_half_loaded() {
        // Publishing a partial sync gives the app a TuneFile missing pages
        // beside a cache still reporting them as never loaded.
        let _ini = INI_SYMBOLS.lock().await;
        let state = Backend::for_test();
        let def = demo_def();
        state
            .apply_demo_enable(def.clone(), TuneCache::from_definition(&def))
            .await
            .expect("enable");

        // Ask for one more page than the simulator was built with; the extra
        // one cannot resolve and the read fails.
        let mut beyond = def.clone();
        beyond.n_pages = def.n_pages + 1;
        beyond.page_sizes.push(64);

        let mut cache = TuneCache::from_definition(&def);
        let tune = state.sync_tune_from_simulator(&beyond, &mut cache).await;

        assert!(tune.is_none(), "a failed page must abort the whole sync");
        assert!(
            (0..def.n_pages).all(|page| cache
                .get_page(page)
                .is_none_or(|bytes| bytes.iter().all(|b| *b == 0))),
            "the cache must be left untouched when the sync aborts"
        );
    }

    #[tokio::test]
    async fn a_declared_empty_page_syncs_as_empty_instead_of_failing() {
        let _ini = INI_SYMBOLS.lock().await;
        let state = Backend::for_test();
        let def = demo_def();
        state
            .apply_demo_enable(def.clone(), TuneCache::from_definition(&def))
            .await
            .expect("enable");

        // A page beyond the simulator's, but of length zero: nothing is read.
        let mut with_empty = def.clone();
        with_empty.n_pages = def.n_pages + 1;
        with_empty.page_sizes.push(0);

        let mut cache = TuneCache::from_definition(&def);
        let tune = state
            .sync_tune_from_simulator(&with_empty, &mut cache)
            .await
            .expect("an empty page is not a failed read");
        assert_eq!(tune.pages.len(), with_empty.n_pages as usize);
        assert_eq!(tune.pages[&def.n_pages], Vec::<u8>::new());
    }

    #[tokio::test]
    async fn syncing_without_a_connection_loads_nothing() {
        let state = Backend::for_test();
        let def = demo_def();
        let mut cache = TuneCache::from_definition(&def);
        assert!(state
            .sync_tune_from_simulator(&def, &mut cache)
            .await
            .is_none());
    }

    #[tokio::test]
    async fn a_demo_session_whose_tune_will_not_load_fails_instead_of_half_starting() {
        // Installing the definition and flag while `current_tune` stays None
        // reports a healthy demo session in which realtime runs but every
        // table editor refuses to open.
        let _ini = INI_SYMBOLS.lock().await;
        let state = Backend::for_test();
        let mut def = demo_def();
        // Declare one identifier fewer than there are pages: the client
        // addresses the last page by index, which the simulator then cannot
        // resolve, and its read fails.
        def.protocol.page_identifiers.truncate(1);

        let result = state
            .apply_demo_enable(def.clone(), TuneCache::from_definition(&def))
            .await;

        assert!(
            result.is_err(),
            "a tune that will not load must fail loudly"
        );
        assert!(
            state.current_tune.lock().await.is_none(),
            "no half-loaded tune may be published"
        );
        assert!(
            state.connection.lock().await.is_none(),
            "the failed session must not leave a connection behind"
        );
        assert!(!*state.demo_mode.lock().await);
    }

    #[tokio::test]
    async fn disabling_demo_mode_that_is_already_off_leaves_the_connection_alone() {
        // `set_demo_mode(false)` fired twice, or from a stale UI action, used
        // to disconnect whatever was plugged in — including real hardware.
        let _ini = INI_SYMBOLS.lock().await;
        let state = Backend::for_test();
        let def = demo_def();
        let cache = TuneCache::from_definition(&def);
        state
            .apply_demo_enable(def, cache)
            .await
            .expect("apply enable");
        state.apply_demo_disable().await.expect("first disable");

        // Stand in for a real ECU connected after demo mode was turned off.
        {
            let mut conn_guard = state.connection.lock().await;
            *conn_guard = Some(Connection::new(ConnectionConfig::default()));
        }

        state.apply_demo_disable().await.expect("second disable");

        assert!(
            state.connection.lock().await.is_some(),
            "disabling demo mode it never enabled must not disconnect anything"
        );
    }

    #[tokio::test]
    async fn enabling_demo_mode_loads_the_bundled_ini_and_tells_the_ui() {
        let _ini = INI_SYMBOLS.lock().await;
        let (host, session) = recorded_session();

        assert!(!session.get_demo_mode().await.unwrap());
        session.set_demo_mode(true).await.expect("enable demo mode");

        assert!(session.get_demo_mode().await.unwrap());
        assert_eq!(
            session
                .definition
                .lock()
                .await
                .as_ref()
                .map(|d| d.signature.clone()),
            Some(demo_def().signature),
        );
        assert!(session.connection.lock().await.is_some());
        assert!(session.current_tune.lock().await.is_some());
        assert!(!*session.tune_modified.lock().await);
        assert_eq!(
            host.events(),
            vec![Event::DemoChanged(true), Event::DefinitionChanged]
        );
    }

    #[tokio::test]
    async fn the_demo_tune_burns() {
        // Its sensor pickers (blend parameters, axis overrides) all sit on
        // "Zero"; they are not pins, so they don't stop a burn.
        let _ini = INI_SYMBOLS.lock().await;
        let (_host, session) = recorded_session();
        session.set_demo_mode(true).await.expect("enable demo mode");

        let report = crate::pin_conflicts::scan_pin_conflicts(&session)
            .await
            .unwrap();
        assert!(!report.has_conflicts(), "{}", report.summary());
        session.burn_to_ecu(None).await.expect("burn");
    }

    #[tokio::test]
    async fn enabling_demo_mode_again_leaves_the_running_demo_alone() {
        let _ini = INI_SYMBOLS.lock().await;
        let (host, session) = recorded_session();
        session.set_demo_mode(true).await.expect("enable");
        // An edit made in the demo session.
        *session.tune_modified.lock().await = true;

        session.set_demo_mode(true).await.expect("enable again");

        assert!(
            *session.tune_modified.lock().await,
            "a duplicate enable must not rebuild the demo tune"
        );
        assert_eq!(host.events().len(), 2, "nothing more is announced");
    }

    #[tokio::test]
    async fn disabling_demo_mode_drops_the_simulator_and_tells_the_ui() {
        let _ini = INI_SYMBOLS.lock().await;
        let (host, session) = recorded_session();
        session.set_demo_mode(true).await.expect("enable");

        session.set_demo_mode(false).await.expect("disable");

        assert!(!session.get_demo_mode().await.unwrap());
        assert!(session.connection.lock().await.is_none());
        assert_eq!(host.events().last(), Some(&Event::DemoChanged(false)));
    }

    #[tokio::test]
    async fn disabling_demo_mode_while_it_is_off_does_nothing() {
        let (host, session) = recorded_session();
        session.set_demo_mode(false).await.expect("disable");
        assert!(host.events().is_empty());
        assert!(!session.get_demo_mode().await.unwrap());
    }

    #[tokio::test]
    async fn turning_demo_mode_on_or_off_stops_the_realtime_stream() {
        let _ini = INI_SYMBOLS.lock().await;
        let (_host, session) = recorded_session();
        let stream = tokio::spawn(std::future::pending::<()>());
        *session.streaming_task.lock().await = Some(stream);

        session.set_demo_mode(true).await.expect("enable");
        assert!(session.streaming_task.lock().await.is_none());

        let stream = tokio::spawn(std::future::pending::<()>());
        let abort = stream.abort_handle();
        *session.streaming_task.lock().await = Some(stream);
        session.set_demo_mode(false).await.expect("disable");
        assert!(session.streaming_task.lock().await.is_none());
        tokio::task::yield_now().await;
        assert!(abort.is_finished(), "the stream task must be aborted");
    }

    #[tokio::test]
    async fn a_missing_demo_ini_fails_and_leaves_demo_mode_off() {
        let (host, session) = recorded_session();
        host.set_demo_ini(None);

        let error = session.set_demo_mode(true).await.expect_err("no INI");

        assert!(error.to_string().contains("no demo INI"), "{error}");
        assert!(!session.get_demo_mode().await.unwrap());
        assert!(session.definition.lock().await.is_none());
        assert!(host.events().is_empty());
    }

    #[tokio::test]
    async fn a_demo_ini_that_will_not_load_leaves_the_users_session_as_it_was() {
        // Enabling used to drop the connection and clear the tune before it
        // looked for the demo INI, so a missing or broken INI returned an
        // error with the user's ECU disconnected and their tune gone.
        let _ini = INI_SYMBOLS.lock().await;
        let (host, session) = recorded_session();
        *session.connection.lock().await = Some(Connection::new(ConnectionConfig::default()));
        *session.current_tune.lock().await = Some(TuneFile::new("the user's tune"));
        *session.tune_modified.lock().await = true;

        for demo_ini in [None, Some(session.app_data_dir().join("missing-demo.ini"))] {
            host.set_demo_ini(demo_ini);
            session
                .set_demo_mode(true)
                .await
                .expect_err("no usable INI");

            assert!(
                session.connection.lock().await.is_some(),
                "the ECU connection must survive a failed enable"
            );
            assert_eq!(
                session
                    .current_tune
                    .lock()
                    .await
                    .as_ref()
                    .map(|t| t.signature.clone()),
                Some("the user's tune".to_string()),
                "the tune must survive a failed enable"
            );
            assert!(
                *session.tune_modified.lock().await,
                "unsaved edits must still be flagged"
            );
        }
    }

    #[tokio::test]
    async fn an_unreadable_demo_ini_fails_and_leaves_demo_mode_off() {
        let (host, session) = recorded_session();
        host.set_demo_ini(Some(session.app_data_dir().join("missing-demo.ini")));

        let error = session.set_demo_mode(true).await.expect_err("bad INI");

        assert!(
            error.to_string().starts_with("Failed to load demo INI"),
            "{error}"
        );
        assert!(!session.get_demo_mode().await.unwrap());
        assert!(host.events().is_empty());
    }
}
