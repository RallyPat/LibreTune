//! Shared fixtures for the session's own tests.

use crate::testing::RecordingHost;
use crate::Session;
use libretune_core::project::Project;
use std::sync::Arc;
use tempfile::TempDir;

/// A small but complete INI: one page with a scalar and a bits constant.
pub const TEST_INI: &str = r#"
[MegaTune]
signature = "loader test 1"

[TunerStudio]
signature = "loader test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
nCylinders = bits, U08, 1, [0:3], "1", "2", "3", "4", "5", "6", "7", "8"
"#;

/// An INI that branches on `CELSIUS`, like the Speeduino and MS INIs do.
pub const CELSIUS_INI: &str = r#"
[MegaTune]
signature = "units test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
#if CELSIUS
crankingTemp = scalar, U08, 0, "C", 1, -40, -40, 215, 0
#else
crankingTemp = scalar, U08, 0, "F", 1.8, -40, -40, 419, 0
#endif
"#;

/// The parser's default symbols (`CELSIUS` and the like) are process-wide, and
/// loading an INI or a project seeds them. Every test that does either holds
/// this lock, so parallel tests cannot see each other's symbols.
pub static INI_SYMBOLS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// A project on disk, made from `ini`, under a temporary folder.
pub fn make_project(ini: &str) -> (TempDir, Project) {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.ini");
    std::fs::write(&source, ini).unwrap();
    let signature = ini
        .lines()
        .find_map(|l| l.trim().strip_prefix("signature = "))
        .map(|s| s.trim_matches('"').to_string())
        .unwrap_or_default();
    let project = Project::create("Fixture", &source, &signature, Some(dir.path())).unwrap();
    (dir, project)
}

/// A session that has opened a project made from `ini`. The caller must hold
/// [`INI_SYMBOLS`]. The temporary folder lives as long as the returned guard.
pub async fn session_with_project(ini: &str) -> (Session, Arc<RecordingHost>, TempDir) {
    let host = RecordingHost::new();
    let session = Session::new(host.clone());
    let (dir, project) = make_project(ini);
    session
        .open_project(project.path.to_string_lossy().into_owned())
        .await
        .unwrap();
    (session, host, dir)
}
