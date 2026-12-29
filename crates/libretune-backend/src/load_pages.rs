//! Reading the pages the tune cache is missing from the ECU.

use crate::events::Event;
use crate::{Backend, BackendResult};

impl Backend {
    /// Load all ECU pages into the cache (background operation)
    pub async fn load_all_pages(&self) -> BackendResult<()> {
        // Get pages to load and their sizes
        let pages_to_load: Vec<(u8, u16)>;
        {
            // Lock order: definition before tune_cache, matching the convention used
            // everywhere else these two are held together (avoids an AB-BA deadlock).
            let def_guard = self.definition.lock().await;
            let cache_guard = self.tune_cache.lock().await;

            let cache = cache_guard.as_ref().ok_or("TuneCache not initialized")?;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;

            pages_to_load = cache
                .pages_to_load()
                .into_iter()
                .filter_map(|p| def.page_sizes.get(p as usize).map(|size| (p, *size)))
                .collect();
        }

        if pages_to_load.is_empty() {
            return Ok(());
        }

        // Mark pages as loading
        {
            let mut cache_guard = self.tune_cache.lock().await;
            if let Some(cache) = cache_guard.as_mut() {
                for (page, _) in &pages_to_load {
                    cache.mark_loading(*page);
                }
            }
        }

        // Emit loading started event
        self.host.emit(Event::PageLoadingStarted {
            pages: pages_to_load.len(),
        });

        // Load pages one at a time to avoid blocking
        for (page, size) in pages_to_load {
            // Read page from ECU
            let page_data: Result<Vec<u8>, String> = {
                let mut conn_guard = self.connection.lock().await;
                if let Some(conn) = conn_guard.as_mut() {
                    let params = libretune_core::protocol::commands::ReadMemoryParams {
                        can_id: 0,
                        page,
                        offset: 0,
                        length: size,
                    };
                    conn.read_memory(params).map_err(|e| e.to_string())
                } else {
                    Err("Not connected".to_string())
                }
            };

            // Update cache with result
            {
                let mut cache_guard = self.tune_cache.lock().await;
                if let Some(cache) = cache_guard.as_mut() {
                    match page_data {
                        Ok(data) => {
                            cache.load_page(page, data);
                            self.ecu_unsent.lock().await.forget_page(page);
                            self.host.emit(Event::PageLoaded { page, error: None });
                        }
                        Err(e) => {
                            cache.mark_error(page);
                            self.host.emit(Event::PageLoaded {
                                page,
                                error: Some(e),
                            });
                        }
                    }
                }
            }

            // Small delay between pages to avoid overwhelming the ECU
            tokio::time::sleep(tokio::time::Duration::from_millis(10)).await;
        }

        // Emit loading complete event
        self.host.emit(Event::PageLoadingComplete);

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_fixtures::{connect_simulator, ecu_page, parse, INI_SYMBOLS, TEST_INI};
    use crate::testing::RecordingHost;
    use libretune_core::protocol::commands::WriteMemoryParams;
    use libretune_core::tune::{PageState, TuneCache};
    use std::sync::Arc;

    /// A session with the test INI and a cache with no page loaded.
    async fn session() -> (Arc<Backend>, Arc<RecordingHost>) {
        let host = RecordingHost::new();
        let session = Arc::new(Backend::new(host.clone()));
        let def = parse(TEST_INI);
        *session.tune_cache.lock().await = Some(TuneCache::from_definition(&def));
        *session.definition.lock().await = Some(def);
        (session, host)
    }

    fn page_events(host: &RecordingHost) -> Vec<Event> {
        host.events()
            .into_iter()
            .filter(|e| {
                matches!(
                    e,
                    Event::PageLoadingStarted { .. }
                        | Event::PageLoaded { .. }
                        | Event::PageLoadingComplete
                )
            })
            .collect()
    }

    #[tokio::test]
    async fn missing_pages_are_read_from_the_ecu_into_the_cache() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = session().await;
        connect_simulator(&session).await;
        session
            .connection
            .lock()
            .await
            .as_mut()
            .unwrap()
            .write_memory(WriteMemoryParams {
                can_id: 0,
                page: 0,
                offset: 3,
                data: vec![0x5A, 0xA5],
            })
            .unwrap();
        let ecu = ecu_page(&session, 0).await;
        assert_eq!(
            session
                .tune_cache
                .lock()
                .await
                .as_ref()
                .unwrap()
                .pages_to_load(),
            [0],
            "a fresh cache has every page still to load"
        );

        session.load_all_pages().await.unwrap();

        let cache = session.tune_cache.lock().await;
        let cache = cache.as_ref().unwrap();
        assert_eq!(cache.get_page(0), Some(ecu.as_slice()));
        assert_eq!(cache.page_state(0), PageState::Clean);
        assert_eq!(
            page_events(&host),
            [
                Event::PageLoadingStarted { pages: 1 },
                Event::PageLoaded {
                    page: 0,
                    error: None
                },
                Event::PageLoadingComplete,
            ]
        );
    }

    #[tokio::test]
    async fn without_a_connection_each_page_is_marked_failed() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = session().await;

        session.load_all_pages().await.unwrap();

        let cache = session.tune_cache.lock().await;
        let cache = cache.as_ref().unwrap();
        assert_eq!(cache.page_state(0), PageState::Error);
        assert_eq!(cache.get_page(0), None);
        assert_eq!(
            page_events(&host),
            [
                Event::PageLoadingStarted { pages: 1 },
                Event::PageLoaded {
                    page: 0,
                    error: Some("Not connected".into())
                },
                Event::PageLoadingComplete,
            ]
        );
    }

    #[tokio::test]
    async fn a_fully_loaded_cache_reads_nothing_and_says_nothing() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host) = session().await;
        let page = vec![9u8; 16];
        session
            .tune_cache
            .lock()
            .await
            .as_mut()
            .unwrap()
            .load_page(0, page.clone());

        session.load_all_pages().await.unwrap();

        assert!(page_events(&host).is_empty());
        assert_eq!(
            session
                .tune_cache
                .lock()
                .await
                .as_ref()
                .unwrap()
                .get_page(0),
            Some(page.as_slice()),
            "a loaded page is not read again"
        );
    }

    #[tokio::test]
    async fn without_a_cache_or_definition_it_refuses() {
        let session = Backend::for_test();
        let err = session.load_all_pages().await.unwrap_err();
        assert!(
            err.to_string().contains("TuneCache not initialized"),
            "{err}"
        );
    }
}
