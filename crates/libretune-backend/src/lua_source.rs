//! The Lua functions of the ECU's own firmware version: the source of the
//! day it was built, fetched once from the project's GitHub, or for epicEFI
//! from its firmware page, and kept in `lua` in the app's data folder (core
//! `lua_source` reads it). Without it, as offline, LibreTune's own list is
//! used.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use libretune_core::ini::EcuType;
use libretune_core::lua_bundle::{bundle_of, read_bundle};
use libretune_core::lua_reference::{LuaApi, LuaBasis};
use libretune_core::lua_source::{
    read_lua_names, source_home, LuaNames, SourceDay, SourceHome, LUA_FILES, LUA_FILES_NEEDED,
    SENSOR_FILE,
};

use crate::remote_file::RemoteFile;
use crate::Backend;

/// How long to wait before asking again for a version that couldn't be read.
const AGAIN: Duration = Duration::from_secs(10 * 60);

/// The longest the whole fetch may take. epicEFI's server first gets a bundle
/// ready that nobody asked for lately, which takes it 10 to 15 seconds.
fn longest(home: SourceHome) -> Duration {
    Duration::from_secs(match home {
        SourceHome::GitHub(_) => 20,
        SourceHome::EpicEfiBundles => 60,
    })
}

/// The largest file to read: a source file is under 50 KB, epicEFI's list of
/// bundles under 300 KB.
const FILE_MAX: usize = 2 * 1024 * 1024;

/// The lists read so far, and when a version was last asked for.
#[derive(Default)]
pub struct LuaApis {
    known: HashMap<String, Arc<LuaApi>>,
    asked: HashMap<String, Instant>,
}

/// Where the source is; tests serve their own.
struct Site<'a> {
    api: &'a str,
    files: &'a str,
    epicefi: &'a str,
}

const SITE: Site = Site {
    api: "https://api.github.com",
    files: "https://raw.githubusercontent.com",
    epicefi: "https://www.epicefi.com/firmware",
};

/// Whose list to look for, and what it's kept under.
struct Version {
    ecu: EcuType,
    /// `None` when the source can't be found: there is none to read, or the
    /// signature doesn't say the day.
    source: Option<(SourceHome, SourceDay)>,
    key: String,
}

impl Version {
    fn of(ecu: EcuType, signature: &str) -> Self {
        let source = source_home(ecu).zip(SourceDay::read(signature));
        let name = ecu.display_name().to_ascii_lowercase();
        let key = match &source {
            Some((_, day)) => format!("{name}-{}-{}", day.branch, day.date),
            None => name,
        };
        Self { ecu, source, key }
    }
}

async fn get(client: &reqwest::Client, url: String) -> Result<Option<String>, String> {
    let failed = |e: reqwest::Error| e.to_string();
    let mut answer = client.get(url).send().await.map_err(failed)?;
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !answer.status().is_success() {
        return Err(format!("the server answered {}", answer.status()));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(failed)? {
        if bytes.len() + chunk.len() > FILE_MAX {
            return Err("the answer is too long".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
}

/// The branch the signature means. A FOME release's says "release_2612"
/// where the branch is "release_261210".
async fn branch_on(
    client: &reqwest::Client,
    site: &Site<'_>,
    repository: &str,
    said: &str,
) -> Result<String, String> {
    if said == "master" {
        return Ok(said.to_string());
    }
    #[derive(serde::Deserialize)]
    struct Ref {
        r#ref: String,
    }
    let url = format!(
        "{}/repos/{repository}/git/matching-refs/heads/{said}",
        site.api
    );
    let found = get(client, url).await?.unwrap_or_default();
    let found: Vec<Ref> = serde_json::from_str(&found).map_err(|e| e.to_string())?;
    let names: Vec<&str> = found
        .iter()
        .filter_map(|r| r.r#ref.strip_prefix("refs/heads/"))
        .collect();
    match names[..] {
        _ if names.contains(&said) => Ok(said.to_string()),
        // Only one can be meant; with more it would be a guess.
        [only]
            if only
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')) =>
        {
            Ok(only.to_string())
        }
        _ => Err(format!("{repository} has no branch {said}")),
    }
}

/// Read the names from the source as it was on `day`.
async fn read_source(
    site: &Site<'_>,
    home: SourceHome,
    day: &SourceDay,
) -> Result<LuaNames, String> {
    let client = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(longest(home))
        .user_agent(concat!("LibreTune/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| e.to_string())?;
    let (lua, sensors) = match home {
        SourceHome::GitHub(repository) => from_github(client, site, repository, day).await?,
        SourceHome::EpicEfiBundles => from_bundle(client, site, day).await?,
    };
    read_lua_names(&lua, &sensors).ok_or_else(|| "the source reads differently now".into())
}

/// The sources in epicEFI's bundle of `day`.
async fn from_bundle(
    client: reqwest::Client,
    site: &Site<'_>,
    day: &SourceDay,
) -> Result<(Vec<String>, String), String> {
    let list = get(&client, format!("{}/list.php", site.epicefi))
        .await?
        .ok_or("the list of bundles isn't where it was")?;
    let list: Vec<String> = serde_json::from_str(&list).map_err(|e| e.to_string())?;
    let bundle = bundle_of(&list, day).ok_or("no bundle from that day")?;
    let url = format!("{}/{bundle}", site.epicefi);
    tokio::task::spawn_blocking(move || {
        read_bundle(RemoteFile::open(client, url).map_err(|e| e.to_string())?)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// The sources as they were in `repository` at the end of `day`.
async fn from_github(
    client: reqwest::Client,
    site: &Site<'_>,
    repository: &str,
    day: &SourceDay,
) -> Result<(Vec<String>, String), String> {
    let branch = branch_on(&client, site, repository, &day.branch).await?;

    #[derive(serde::Deserialize)]
    struct Commit {
        sha: String,
    }
    let url = format!(
        "{}/repos/{repository}/commits?sha={branch}&until={}T23:59:59Z&per_page=1",
        site.api, day.date
    );
    let commits = get(&client, url)
        .await?
        .ok_or("the branch isn't there any more")?;
    let commits: Vec<Commit> = serde_json::from_str(&commits).map_err(|e| e.to_string())?;
    let sha = commits
        .into_iter()
        .map(|c| c.sha)
        .find(|sha| !sha.is_empty() && sha.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("no source from that day")?;

    let file = |path: &str| {
        let url = format!("{}/{repository}/{sha}/{path}", site.files);
        get(&client, url)
    };
    let (a, b, c, d, sensors) = tokio::try_join!(
        file(LUA_FILES[0]),
        file(LUA_FILES[1]),
        file(LUA_FILES[2]),
        file(LUA_FILES[3]),
        file(SENSOR_FILE),
    )?;
    let files = [a, b, c, d];
    if files[..LUA_FILES_NEEDED].iter().any(Option::is_none) {
        return Err("a source file isn't where it was".into());
    }
    let lua = files.into_iter().flatten().collect();
    Ok((lua, sensors.unwrap_or_default()))
}

impl Backend {
    /// The connected ECU's version, else the definition's.
    async fn lua_version(&self) -> Version {
        if *self.demo_mode.lock().await {
            // The demo has no firmware to be wrong about: it gets FOME's
            // functions, for completion and the checks to try out.
            return Version::of(EcuType::FOME, "");
        }
        let (ecu, defined) = match self.definition.lock().await.as_ref() {
            Some(def) => (def.ecu_type, def.signature.clone()),
            None => (EcuType::Unknown, String::new()),
        };
        let said = self
            .connection
            .lock()
            .await
            .as_ref()
            .and_then(|c| c.signature())
            // The definition decides whose firmware it is.
            .filter(|s| EcuType::detect(s, None) == ecu)
            .map(str::to_string);
        Version::of(ecu, &said.unwrap_or(defined))
    }

    fn lua_names_file(&self, key: &str) -> PathBuf {
        self.app_data_dir().join("lua").join(format!("{key}.json"))
    }

    /// What the ECU's scripts can use, as far as known now: nothing is
    /// fetched ([`Backend::fetch_lua_api`] does).
    pub async fn lua_api(&self) -> Arc<LuaApi> {
        let version = self.lua_version().await;
        let mut apis = self.lua_apis.lock().await;
        if let Some(api) = apis.known.get(&version.key) {
            return api.clone();
        }
        let kept = version.source.as_ref().and_then(|(_, day)| {
            let text = std::fs::read_to_string(self.lua_names_file(&version.key)).ok()?;
            let names: LuaNames = serde_json::from_str(&text).ok()?;
            Some(LuaApi::from_source(version.ecu, &names, day.date))
        });
        let api = Arc::new(kept.unwrap_or_else(|| LuaApi::bundled(version.ecu)));
        apis.known.insert(version.key, api.clone());
        api
    }

    /// Read the list of the ECU's own version from its source, unless it is
    /// known. Whether [`Backend::lua_api`] now says something else. When it
    /// can't be read LibreTune's own list stays, and says it is that.
    pub async fn fetch_lua_api(&self) -> bool {
        self.fetch_lua_api_at(&SITE).await
    }

    async fn fetch_lua_api_at(&self, site: &Site<'_>) -> bool {
        if matches!(self.lua_api().await.basis, LuaBasis::Source(_)) {
            return false;
        }
        let version = self.lua_version().await;
        let Some((home, day)) = &version.source else {
            return false;
        };
        {
            let mut apis = self.lua_apis.lock().await;
            if apis
                .asked
                .get(&version.key)
                .is_some_and(|at| at.elapsed() < AGAIN)
            {
                return false;
            }
            apis.asked.insert(version.key.clone(), Instant::now());
        }
        let read = tokio::time::timeout(longest(*home), read_source(site, *home, day))
            .await
            .unwrap_or_else(|_| Err("it took too long".into()));
        let names = match read {
            Ok(names) => names,
            Err(why) => {
                tracing::info!("No Lua list for {} from its source: {why}", version.key);
                return false;
            }
        };
        // Today's source can still change; an earlier day's can't.
        if day.date < chrono::Utc::now().date_naive() {
            let file = self.lua_names_file(&version.key);
            let kept = serde_json::to_vec(&names)
                .map_err(std::io::Error::other)
                .and_then(|text| {
                    std::fs::create_dir_all(file.parent().unwrap_or(&file))?;
                    std::fs::write(&file, text)
                });
            if let Err(e) = kept {
                tracing::warn!("Couldn't keep {}: {e}", file.display());
            }
        }
        let api = LuaApi::from_source(version.ecu, &names, day.date);
        let mut apis = self.lua_apis.lock().await;
        apis.known.insert(version.key, Arc::new(api));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Site, Version};
    use crate::remote_file::serve_range;
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS};
    use crate::Backend;
    use axum::extract::{Request, State};
    use axum::http::StatusCode;
    use axum::response::IntoResponse;
    use libretune_core::ini::EcuType;
    use libretune_core::lua_reference::LuaBasis;
    use std::io::{Cursor, Write};
    use std::sync::{Arc, Mutex};

    const FOME: &str = "rusEFI (FOME) release_2612.2026.12.20.proteus_f4.3302999433";

    type Asked = Arc<Mutex<Vec<String>>>;

    /// A GitHub of our own: one release branch, one commit, and source with
    /// 50 functions. `refs` is its answer about branches.
    async fn github(refs: &'static str) -> (String, Asked) {
        let asked = Asked::default();
        async fn answer(
            State((asked, refs)): State<(Asked, &'static str)>,
            request: Request,
        ) -> (StatusCode, String) {
            let path = request.uri().to_string();
            asked.lock().unwrap().push(path.clone());
            let body = if path.contains("/matching-refs/") {
                refs.to_string()
            } else if path.contains("/commits?") {
                r#"[{"sha":"abc123"}]"#.to_string()
            } else if path.ends_with("/lua.cpp") {
                "lua_register(ls, \"setTickRate\", x);".to_string()
            } else if path.ends_with("/lua_hooks.cpp") {
                let more: String = (0..44)
                    .map(|i| format!("lua_register(l, \"new{i}\", x);\n"))
                    .collect();
                format!(
                    "lua_register(l, \"getSensor\", x);\n{more}LuaClass<Timer> t(l, \"Timer\");\n\
                     t.ctor().fun(\"reset\", &Timer::reset);"
                )
            } else if path.ends_with("/lua_hooks_util.cpp") {
                "lua_register(l, \"print\", x);".to_string()
            } else if path.ends_with("/sensor_type.h") {
                let more: String = (0..20).map(|i| format!("S{i}, ")).collect();
                format!("enum class SensorType {{ Invalid, Rpm, {more} PlaceholderLast }};")
            } else {
                return (StatusCode::NOT_FOUND, String::new());
            };
            (StatusCode::OK, body)
        }
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let router = axum::Router::new()
            .fallback(answer)
            .with_state((asked.clone(), refs));
        tokio::spawn(async move { axum::serve(listener, router).await });
        (url, asked)
    }

    async fn session(ecu: EcuType, signature: &str) -> (Backend, tempfile::TempDir) {
        let (session, _host, dir) = session_with_project(crate::test_fixtures::TOOTH_INI).await;
        let mut definition = session.definition.lock().await;
        let def = definition.as_mut().unwrap();
        def.ecu_type = ecu;
        def.signature = signature.into();
        drop(definition);
        (session, dir)
    }

    #[tokio::test]
    async fn the_versions_own_list_is_fetched_once_and_kept() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (url, asked) = github(r#"[{"ref":"refs/heads/release_261210"}]"#).await;
        let site = Site {
            api: &url,
            files: &url,
            epicefi: &url,
        };
        let (session, _dir) = session(EcuType::FOME, FOME).await;
        assert_eq!(session.lua_api().await.basis, LuaBasis::Bundled);
        assert!(session.fetch_lua_api_at(&site).await);
        let api = session.lua_api().await;
        assert!(matches!(api.basis, LuaBasis::Source(day) if day.to_string() == "2026-12-20"));
        assert!(api.find("new7").is_some() && api.find("getFan").is_none());
        {
            let asked = asked.lock().unwrap();
            assert_eq!(asked.len(), 2 + 5, "{asked:?}");
            assert_eq!(
                asked[1],
                "/repos/FOME-Tech/fome-fw/commits?sha=release_261210&until=2026-12-20T23:59:59Z&per_page=1"
            );
            assert!(asked[2..]
                .iter()
                .all(|p| p.starts_with("/FOME-Tech/fome-fw/abc123/firmware/")));
        }
        assert!(!session.fetch_lua_api_at(&site).await, "known already");

        // Another run of the app reads it from the disk.
        let next = Backend::new(session.host.clone());
        *next.definition.lock().await = session.definition.lock().await.clone();
        assert!(matches!(next.lua_api().await.basis, LuaBasis::Source(_)));
        assert!(!next.fetch_lua_api_at(&site).await);
        assert_eq!(asked.lock().unwrap().len(), 7, "nothing more was asked");
    }

    #[tokio::test]
    async fn epicefis_list_is_read_from_the_bundle_of_the_day() {
        let _symbols = INI_SYMBOLS.lock().await;
        let functions: String = ["getSensor", "print", "setTickRate", "onlyInThisOne"]
            .into_iter()
            .map(str::to_string)
            .chain((0..40).map(|i| format!("new{i}")))
            .map(|name| format!("lua_register(l, \"{name}\", x);\n"))
            .collect();
        let sensors: String = (0..20).map(|i| format!("S{i}, ")).collect();
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, text) in [
            // As in a real one, most of it is something else.
            ("k/firmware/big.bin", "x".repeat(300_000)),
            ("k/firmware/firmware/controllers/lua/lua.cpp", functions),
            (
                "k/firmware/firmware/controllers/lua/lua_hooks.cpp",
                "LuaClass<Timer> t(l, \"Timer\");\nt.ctor().fun(\"reset\", x);".into(),
            ),
            (
                "k/firmware/firmware/controllers/lua/lua_hooks_util.cpp",
                String::new(),
            ),
            (
                "k/firmware/firmware/controllers/sensors/sensor_type.h",
                format!("enum class SensorType {{ Invalid, Rpm, {sensors} }};"),
            ),
        ] {
            let stored = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Stored);
            out.start_file(name, stored).unwrap();
            out.write_all(text.as_bytes()).unwrap();
        }
        let bundle = Arc::new(out.finish().unwrap().into_inner());
        let router = axum::Router::new().fallback(move |request: Request| {
            let bundle = bundle.clone();
            async move {
                let range = request.headers().get("range");
                let range = range.and_then(|v| v.to_str().ok());
                match request.uri().path() {
                    "/list.php" => r#"["2026-12-25/epicefi_bundle_uaefi.zip"]"#.into_response(),
                    "/2026-12-25/epicefi_bundle_uaefi.zip" => serve_range(&bundle, range),
                    _ => StatusCode::NOT_FOUND.into_response(),
                }
            }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, router).await });
        let site = Site {
            api: &url,
            files: &url,
            epicefi: &url,
        };

        let (session_24, _dir) =
            session(EcuType::EpicEFI, "epicEFI master.2026.12.24.uaefi.1").await;
        assert!(!session_24.fetch_lua_api_at(&site).await, "none that day");
        assert_eq!(session_24.lua_api().await.basis, LuaBasis::Bundled);

        let (session, _dir) = session(EcuType::EpicEFI, "epicEFI master.2026.12.25.uaefi.1").await;
        assert!(session.fetch_lua_api_at(&site).await);
        let api = session.lua_api().await;
        assert!(matches!(api.basis, LuaBasis::Source(day) if day.to_string() == "2026-12-25"));
        assert!(api.find("onlyInThisOne").is_some() && api.find("setEtb").is_none());
        assert!(api.basis_text().unwrap().contains("epicEFI's source"));
    }

    #[tokio::test]
    async fn without_the_source_the_bundled_list_stays() {
        let _symbols = INI_SYMBOLS.lock().await;
        // Two branches could be meant: not a guess to make.
        let (url, asked) =
            github(r#"[{"ref":"refs/heads/release_26121"},{"ref":"refs/heads/release_26129"}]"#)
                .await;
        let site = Site {
            api: &url,
            files: &url,
            epicefi: &url,
        };
        let (session, _dir) = session(EcuType::FOME, FOME).await;
        assert!(!session.fetch_lua_api_at(&site).await);
        assert_eq!(session.lua_api().await.basis, LuaBasis::Bundled);
        assert!(!session.fetch_lua_api_at(&site).await);
        assert_eq!(asked.lock().unwrap().len(), 1, "not asked again at once");
    }

    #[tokio::test]
    async fn nothing_is_asked_where_there_is_no_source_to_find() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (url, asked) = github("[]").await;
        let site = Site {
            api: &url,
            files: &url,
            epicefi: &url,
        };
        for (ecu, signature, basis) in [
            (EcuType::EpicEFI, "epicEFI lua test 1", LuaBasis::Bundled),
            (EcuType::FOME, "FOME lua test 1", LuaBasis::Bundled),
            (EcuType::Speeduino, "speeduino 202501", LuaBasis::None),
        ] {
            let (session, _dir) = session(ecu, signature).await;
            assert!(!session.fetch_lua_api_at(&site).await);
            assert_eq!(session.lua_api().await.basis, basis);
        }
        let (session, _dir) = session(EcuType::RusEFI, FOME).await;
        *session.demo_mode.lock().await = true;
        assert!(!session.fetch_lua_api_at(&site).await, "nor in the demo");
        assert_eq!(session.lua_api().await.ecu, EcuType::FOME);
        assert!(asked.lock().unwrap().is_empty());
        assert_eq!(
            Version::of(EcuType::RusEFI, "rusEFI master.2026.12.24.mre_f4.1").key,
            "rusefi-master-2026-12-24"
        );
    }
}
