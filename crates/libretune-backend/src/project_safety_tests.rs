//! A project's tune and history are never lost, mixed with another
//! project's or silently misread.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use libretune_core::tune::TuneFile;

use crate::events::Event;
use crate::table_internals::update_constant_array_internal;
use crate::test_fixtures::{
    connect_simulator, make_project, parse, sample_tune, INI_SYMBOLS, TEST_INI,
};
use crate::testing::RecordingHost;
use crate::Backend;

/// The page of [`TEST_INI`] as these tests start: reqFuel 12.0, veRow 10,
/// 20, 30, 40.
const PAGE: [u8; 16] = [120, 3, 10, 20, 30, 40, 0, 0, 0, 0, 0, 0, 0, 0, 0, 7];

#[allow(dead_code)]
struct Open {
    session: Arc<Backend>,
    host: Arc<RecordingHost>,
    path: PathBuf,
    dir: tempfile::TempDir,
}

/// A project made with [`TEST_INI`] that has its tune, open.
async fn open_project() -> Open {
    let host = RecordingHost::new();
    let session = Arc::new(Backend::new(host.clone()));
    let (dir, project) = make_project(TEST_INI);
    let mut tune = sample_tune(&parse(TEST_INI), Some(16));
    tune.pages.insert(0, PAGE.to_vec());
    tune.save(project.current_tune_path()).unwrap();
    session.open_project(text(&project.path)).await.unwrap();
    Open {
        session,
        host,
        path: project.path,
        dir,
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Files in `folder` whose name starts with `start`.
fn named(folder: &Path, start: &str) -> Vec<PathBuf> {
    std::fs::read_dir(folder)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with(start))
        .collect()
}

#[tokio::test]
async fn a_cut_off_tune_is_refused_and_no_save_touches_it() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    let file = a.path.join("CurrentTune.msq");
    let whole = std::fs::read(&file).unwrap();
    for percent in [0, 25, 50, 75, 90] {
        let part = &whole[..whole.len() * percent / 100];
        std::fs::write(&file, part).unwrap();
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());

        let e = session
            .open_project(text(&a.path))
            .await
            .err()
            .unwrap_or_else(|| panic!("opened with {percent}% of the tune"));

        assert!(e.to_string().contains("CurrentTune.msq"), "{e}");
        assert!(session.current_project.lock().await.is_none());
        assert!(!host
            .events()
            .iter()
            .any(|e| matches!(e, Event::TuneLoaded(_))));
        session.mark_tune_modified().await.unwrap();
        assert!(!session.autosave_tune().await.unwrap());
        assert_eq!(std::fs::read(&file).unwrap(), part, "{percent}%");
    }
}

#[tokio::test]
async fn a_damaged_history_is_kept_beside_the_new_one() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    a.session
        .add_checkpoint("before dyno".into())
        .await
        .unwrap();
    let file = a.path.join("history.json");
    let whole = std::fs::read(&file).unwrap();
    std::fs::write(&file, &whole[..whole.len() / 2]).unwrap();

    let session = Backend::for_test();
    session.open_project(text(&a.path)).await.unwrap();
    session.save_history().await.unwrap();

    let kept = named(&a.path, "history.damaged-");
    assert_eq!(kept.len(), 1);
    assert_eq!(std::fs::read(&kept[0]).unwrap(), &whole[..whole.len() / 2]);
    assert!(file.exists());
}

#[tokio::test]
async fn a_change_burned_before_it_was_saved_is_still_saved() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    let _ecu = connect_simulator(&a.session).await;
    update_constant_array_internal(&a.session, "veRow", vec![99.0, 20.0, 30.0, 40.0])
        .await
        .unwrap();

    a.session.burn_to_ecu(None).await.unwrap();

    assert!(a.session.autosave_tune().await.unwrap());
    let saved = TuneFile::load(a.path.join("CurrentTune.msq")).unwrap();
    assert_eq!(saved.pages[&0][2..6], [99, 20, 30, 40]);
}
