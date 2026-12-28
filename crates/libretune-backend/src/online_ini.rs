//! The online INI repository: searching, refreshing and downloading INIs.

use crate::{Backend, BackendResult};
use libretune_core::project::{IniSource, OnlineIniEntry};
use serde::Serialize;
use std::path::{Path, PathBuf};

/// Serializable version of OnlineIniEntry for the frontend
#[derive(Serialize, Clone, Debug)]
pub struct OnlineIniEntryResponse {
    pub source: String,
    pub name: String,
    pub signature: Option<String>,
    pub download_url: String,
    pub repo_path: String,
    pub size: Option<u64>,
}

impl From<OnlineIniEntry> for OnlineIniEntryResponse {
    fn from(entry: OnlineIniEntry) -> Self {
        OnlineIniEntryResponse {
            source: entry.source.display_name().to_string(),
            name: entry.name,
            signature: entry.signature,
            download_url: entry.download_url,
            repo_path: entry.repo_path,
            size: entry.size,
        }
    }
}

/// Search / refresh results plus cache metadata for display.
#[derive(Serialize)]
pub struct OnlineIniListResponse {
    pub entries: Vec<OnlineIniEntryResponse>,
    /// RFC 3339 timestamp of the last successful network refresh.
    pub last_updated: Option<String>,
    /// True when this call performed a network refresh (vs. serving cache).
    pub refreshed: bool,
}

/// Path of the persisted online-INI listing cache.
fn online_cache_path(session: &Backend) -> PathBuf {
    session.app_data_dir().join("online_ini_cache.json")
}

/// Ensure the repository holds a usable listing: load the persisted cache on
/// first use, then refresh from the network when it is stale (or missing).
/// A stale cache survives a failed refresh so offline use stays possible.
/// Returns whether a network refresh happened.
async fn ensure_repo_cache(
    repo: &mut libretune_core::project::OnlineIniRepository,
    cache_path: &Path,
) -> Result<bool, String> {
    if repo.entries().is_empty() {
        match repo.load_cache(cache_path) {
            Ok(_) => {}
            Err(e) => eprintln!("Warning: online INI cache unreadable: {e}"),
        }
    }
    if !repo.is_stale() {
        return Ok(false);
    }
    match repo.refresh().await {
        Ok(()) => {
            if let Err(e) = repo.save_cache(cache_path) {
                eprintln!("Warning: failed to persist online INI cache: {e}");
            }
            Ok(true)
        }
        Err(e) => {
            if repo.entries().is_empty() {
                // Nothing to fall back on — surface the failure.
                return Err(format!("Failed to refresh online INIs: {e}"));
            }
            eprintln!("Warning: online INI refresh failed, serving stale cache: {e}");
            Ok(false)
        }
    }
}

impl Backend {
    /// Check if we have internet connectivity
    pub async fn check_internet_connectivity(&self) -> BackendResult<bool> {
        let repo = self.online_ini_repository.lock().await.downloader();
        Ok(repo.check_connectivity().await)
    }

    /// Search for INI files online matching a signature.
    /// If signature is None, returns all available INIs. Serves the persisted
    /// cache when fresh; refreshes from the network when stale or missing.
    pub async fn search_online_inis(
        &self,
        signature: Option<String>,
    ) -> BackendResult<OnlineIniListResponse> {
        let mut repo = self.online_ini_repository.lock().await;
        let refreshed = ensure_repo_cache(&mut repo, &online_cache_path(self)).await?;

        let results = repo
            .search(signature.as_deref())
            .await
            .map_err(|e| format!("Failed to search online INIs: {}", e))?;

        Ok(OnlineIniListResponse {
            entries: results.into_iter().map(|e| e.into()).collect(),
            last_updated: repo.last_updated_rfc3339(),
            refreshed,
        })
    }

    /// Force a network refresh of the online INI listing, bypassing the cache
    /// TTL (the dialog's manual Refresh button). Falls back to the stale cache
    /// only when the refresh fails and one exists.
    pub async fn refresh_online_inis(&self) -> BackendResult<OnlineIniListResponse> {
        let mut repo = self.online_ini_repository.lock().await;

        let refreshed = match repo.refresh().await {
            Ok(()) => {
                if let Err(e) = repo.save_cache(&online_cache_path(self)) {
                    eprintln!("Warning: failed to persist online INI cache: {e}");
                }
                true
            }
            Err(e) => {
                if repo.entries().is_empty() {
                    return Err(format!("Failed to refresh online INIs: {e}").into());
                }
                eprintln!("Warning: online INI refresh failed, keeping cache: {e}");
                false
            }
        };

        let results = repo
            .search(None)
            .await
            .map_err(|e| format!("Failed to list online INIs: {}", e))?;

        Ok(OnlineIniListResponse {
            entries: results.into_iter().map(|e| e.into()).collect(),
            last_updated: repo.last_updated_rfc3339(),
            refreshed,
        })
    }

    /// Refresh the online INI listing only when the cached one has expired past
    /// its TTL. Intended for a periodic background timer: a no-op while fresh.
    pub async fn refresh_online_inis_if_stale(&self) -> BackendResult<OnlineIniListResponse> {
        let mut repo = self.online_ini_repository.lock().await;
        if repo.entries().is_empty() {
            if let Err(e) = repo.load_cache(&online_cache_path(self)) {
                eprintln!("Warning: online INI cache unreadable: {e}");
            }
        }
        if !repo.is_stale() {
            let results = repo
                .search(None)
                .await
                .map_err(|e| format!("Failed to list online INIs: {}", e))?;
            return Ok(OnlineIniListResponse {
                entries: results.into_iter().map(|e| e.into()).collect(),
                last_updated: repo.last_updated_rfc3339(),
                refreshed: false,
            });
        }
        drop(repo);
        self.refresh_online_inis().await
    }

    /// Download an INI file from online repository
    pub async fn download_ini(
        &self,
        download_url: String,
        name: String,
        source: String,
    ) -> BackendResult<String> {
        let repo = self.online_ini_repository.lock().await.downloader();

        let source_enum = match source.to_lowercase().as_str() {
            "speeduino" => IniSource::Speeduino,
            "rusefi" => IniSource::RusEFI,
            "fome" => IniSource::Fome,
            "epicefi" => IniSource::EpicEFI,
            _ => IniSource::Custom,
        };

        let entry = OnlineIniEntry {
            source: source_enum,
            name: name.clone(),
            signature: None,
            download_url,
            repo_path: name.clone(),
            size: None,
        };

        let definitions_dir = self.definitions_dir();

        let downloaded_path = repo
            .download(&entry, &definitions_dir)
            .await
            .map_err(|e| format!("Failed to download INI: {}", e))?;

        drop(repo);
        let mut local_repo_guard = self.ini_repository.lock().await;
        if let Some(ref mut local_repo) = *local_repo_guard {
            let _ = local_repo.import(&downloaded_path);
        }

        Ok(downloaded_path.to_string_lossy().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::online_cache_path;
    use crate::test_fixtures::{INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::project::{IniSource, OnlineIniEntry};
    use std::path::Path;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    fn entry(source: IniSource, name: &str) -> OnlineIniEntry {
        OnlineIniEntry {
            source,
            name: name.into(),
            signature: Some(format!("{name} sig")),
            download_url: format!("https://example.invalid/{name}"),
            repo_path: format!("ini/{name}"),
            size: Some(1234),
        }
    }

    /// Give `session` a saved listing, `age_secs` old, so nothing needs the
    /// network. These tests never reach the internet.
    fn seed_cache(session: &Backend, age_secs: i64) {
        // The repository's own cache format (version 1).
        let file = serde_json::json!({
            "version": 1,
            "last_updated": (chrono::Utc::now() - chrono::Duration::seconds(age_secs))
                .to_rfc3339(),
            "entries": [
                entry(IniSource::Speeduino, "speeduino.ini"),
                entry(IniSource::Fome, "fome_proteus.ini"),
            ],
        });
        let path = online_cache_path(session);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, serde_json::to_vec(&file).unwrap()).unwrap();
    }

    #[tokio::test]
    async fn a_fresh_saved_listing_is_served_without_the_network() {
        let session = Backend::for_test();
        seed_cache(&session, 60);

        let all = session.search_online_inis(None).await.unwrap();
        assert!(!all.refreshed);
        assert!(all.last_updated.is_some());
        let names: Vec<_> = all.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(names, ["speeduino.ini", "fome_proteus.ini"]);
        let first = &all.entries[0];
        assert_eq!(first.source, "Speeduino");
        assert_eq!(first.signature.as_deref(), Some("speeduino.ini sig"));
        assert_eq!(first.repo_path, "ini/speeduino.ini");
        assert_eq!(first.size, Some(1234));
        assert_eq!(first.download_url, "https://example.invalid/speeduino.ini");

        // A signature that names none of them finds nothing.
        let none = session
            .search_online_inis(Some("nothing here".into()))
            .await
            .unwrap();
        assert!(none.entries.is_empty());

        // The timer's refresh is a no-op while the listing is fresh, also in
        // a session that has not read the file yet.
        let fresh = Backend::new(session.host.clone());
        let listed = fresh.refresh_online_inis_if_stale().await.unwrap();
        assert!(!listed.refreshed);
        assert_eq!(listed.entries.len(), 2);
    }

    /// Serve one HTTP request on a local port: `body` for `/good.ini`,
    /// a 404 for anything else.
    async fn serve_once(body: &'static str) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = vec![0u8; 4096];
            let n = socket.read(&mut request).await.unwrap();
            let request = String::from_utf8_lossy(&request[..n]);
            let response = if request.starts_with("GET /good.ini ") {
                format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                )
            } else {
                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_string()
            };
            socket.write_all(response.as_bytes()).await.unwrap();
        });
        url
    }

    #[tokio::test]
    async fn a_download_lands_in_the_definitions_and_the_local_repository() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        session.init_ini_repository().await.unwrap();

        let url = serve_once(TEST_INI).await;
        let path = session
            .download_ini(
                format!("{url}/good.ini"),
                "loader.ini".into(),
                "FOME".into(),
            )
            .await
            .unwrap();
        assert!(
            Path::new(&path).ends_with("definitions/fome_loader.ini"),
            "{path}"
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), TEST_INI);
        assert_eq!(session.list_repository_inis().await.unwrap().len(), 1);

        let url = serve_once(TEST_INI).await;
        let err = session
            .download_ini(
                format!("{url}/missing.ini"),
                "x.ini".into(),
                "rusefi".into(),
            )
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.starts_with("Failed to download INI: Download failed: 404"),
            "{err}"
        );
    }

    #[tokio::test]
    async fn each_source_name_saves_under_its_own_prefix() {
        for (source, prefix) in [
            ("speeduino", "speeduino"),
            ("rusEFI", "rusefi"),
            ("epicefi", "epicefi"),
            ("somewhere", "custom"),
        ] {
            let session = Backend::for_test();
            let url = serve_once("[MegaTune]\n").await;
            let path = session
                .download_ini(format!("{url}/good.ini"), "a.ini".into(), source.into())
                .await
                .unwrap();
            assert!(
                Path::new(&path).ends_with(format!("{prefix}_a.ini")),
                "{path}"
            );
        }
    }
}
