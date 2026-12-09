//! Reading the pages the tune cache is missing from the ECU.

use crate::events::Event;
use crate::{Session, SessionResult};

impl Session {
    /// Load all ECU pages into the cache (background operation)
    pub async fn load_all_pages(&self) -> SessionResult<()> {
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
