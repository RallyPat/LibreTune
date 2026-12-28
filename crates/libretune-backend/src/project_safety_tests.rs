//! A project's tune and history are never lost, mixed with another
//! project's or silently misread.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use libretune_core::project::Project;
use libretune_core::protocol::ConnectionConfig;
use libretune_core::simulator::EcuSimulator;
use libretune_core::tune::{TuneFile, TuneValue};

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

/// Two pages of 16 bytes, over the framed protocol.
const TWO_PAGES: &str = r#"
[MegaTune]
signature = "two page 1"

[TunerStudio]
signature = "two page 1"
messageEnvelopeFormat = msEnvelope_1.0

[Constants]
endianness = little
nPages = 2
pageSize = 16, 16
pageIdentifier = "\x00\x00", "\x01\x00"
burnCommand = "b%2i", "b%2i"

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
page = 2
veRow = array, U08, 0, [4], "%", 1, 0, 0, 255, 0

[OutputChannels]
ochBlockSize = 16
secl = scalar, U08, 0, "s", 1, 0
"#;

/// Connect to an ECU that has the first page of [`TWO_PAGES`] and not the
/// second.
async fn connect_to_half_an_ecu(session: &Arc<Backend>) -> EcuSimulator {
    let half = TWO_PAGES
        .replace("nPages = 2", "nPages = 1")
        .replace("pageSize = 16, 16", "pageSize = 16")
        .replace(r#""\x00\x00", "\x01\x00""#, r#""\x00\x00""#)
        .replace("page = 2\nveRow = array, U08, 0,", "veRow = array, U08, 4,");
    let ecu = EcuSimulator::from_definition(&parse(&half));
    let channel = ecu.channel();
    session
        .connect_with(ConnectionConfig::default(), move |c| {
            c.connect_with_channel(Box::new(channel))
        })
        .await
        .unwrap();
    ecu
}

/// A tune of named values has no pages to fall back on. A read that got
/// only some of the ECU's pages used to leave those as the project's tune.
#[tokio::test]
async fn a_partial_read_keeps_a_tune_of_named_values() {
    let _symbols = INI_SYMBOLS.lock().await;
    for unsaved in [false, true] {
        let (_dir, project) = make_project(TWO_PAGES);
        let mut tune = TuneFile::new("two page 1");
        tune.set_constant("reqFuel", TuneValue::Scalar(12.0));
        tune.set_constant("veRow", TuneValue::Array(vec![81.0, 82.0, 83.0, 84.0]));
        tune.save(project.current_tune_path()).unwrap();
        let session = Arc::new(Backend::for_test());
        session.open_project(text(&project.path)).await.unwrap();
        let _ecu = connect_to_half_an_ecu(&session).await;
        if unsaved {
            update_constant_array_internal(&session, "veRow", vec![91.0, 82.0, 83.0, 84.0])
                .await
                .ok();
        }

        let read = session.sync_ecu_data().await.unwrap();
        assert_eq!((read.pages_synced, read.pages_failed), (1, 1));

        session.mark_tune_modified().await.unwrap();
        session.autosave_tune().await.unwrap();
        let saved = TuneFile::load(project.current_tune_path()).unwrap();
        assert!(
            matches!(saved.constants.get("reqFuel"), Some(TuneValue::Scalar(v)) if *v == 12.0),
            "{:?}",
            saved.constants
        );
        let first = if unsaved { 91.0 } else { 81.0 };
        assert!(
            matches!(saved.constants.get("veRow"), Some(TuneValue::Array(v)) if *v == [first, 82.0, 83.0, 84.0]),
            "{:?}",
            saved.constants
        );
    }
}

/// Connecting compares the ECU with the project's file, so an edit made
/// just before has to be in it.
#[tokio::test]
async fn an_edit_made_just_before_reading_the_ecu_is_kept() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    update_constant_array_internal(&a.session, "veRow", vec![99.0, 20.0, 30.0, 40.0])
        .await
        .unwrap();
    let _ecu = connect_simulator(&a.session).await;

    a.session.sync_ecu_data().await.unwrap();

    let tune = a.session.current_tune.lock().await;
    assert_eq!(tune.as_ref().unwrap().pages[&0][2..6], [99, 20, 30, 40]);
    let saved = TuneFile::load(a.path.join("CurrentTune.msq")).unwrap();
    assert_eq!(saved.pages[&0][2..6], [99, 20, 30, 40]);
}

/// The ways out of an open project.
#[derive(Debug, Clone, Copy)]
enum Way {
    Close,
    Open,
    Create,
    Import,
    Demo,
}

const WAYS: [Way; 5] = [Way::Close, Way::Open, Way::Create, Way::Import, Way::Demo];

/// The definition of the project gone to: other settings, elsewhere.
fn other_ini() -> String {
    TEST_INI.replace("loader test 1", "other 9")
}

/// Leave `a`'s project; the path of the one gone to, if it is one.
async fn leave(a: &Open, way: Way) -> crate::BackendResult<Option<PathBuf>> {
    let s = &a.session;
    let elsewhere = a.dir.path().join(format!("{way:?}"));
    std::fs::create_dir_all(elsewhere.join("projectCfg")).unwrap();
    let ini = elsewhere.join("projectCfg/mainController.ini");
    std::fs::write(&ini, other_ini()).unwrap();
    Ok(match way {
        Way::Close => {
            s.close_project().await?;
            None
        }
        Way::Open => {
            let b = Project::create("Car D", &ini, "other 9", Some(&elsewhere)).unwrap();
            s.open_project(text(&b.path)).await?;
            Some(b.path)
        }
        Way::Create => {
            s.init_ini_repository().await.unwrap();
            let id = s.import_ini(text(&ini)).await.unwrap().id;
            Some(
                s.create_project("Car B".into(), id, None)
                    .await?
                    .path
                    .into(),
            )
        }
        Way::Import => {
            std::fs::write(
                elsewhere.join("projectCfg/project.properties"),
                "projectName=Car C\n",
            )
            .unwrap();
            let info = s.import_tunerstudio_project(text(&elsewhere)).await?;
            Some(info.path.into())
        }
        Way::Demo => {
            s.set_demo_mode(true).await?;
            None
        }
    })
}

#[tokio::test]
async fn every_way_out_of_a_project_saves_it_and_takes_nothing_along() {
    let _symbols = INI_SYMBOLS.lock().await;
    for way in WAYS {
        let a = open_project().await;
        a.session
            .add_checkpoint("before dyno".into())
            .await
            .unwrap();
        // Changed within the two seconds before the next autosave.
        update_constant_array_internal(&a.session, "veRow", vec![99.0, 20.0, 30.0, 40.0])
            .await
            .unwrap();

        let next = leave(&a, way).await.unwrap();

        let saved = TuneFile::load(a.path.join("CurrentTune.msq")).unwrap();
        assert_eq!(saved.pages[&0][2..6], [99, 20, 30, 40], "{way:?}");
        let history = std::fs::read_to_string(a.path.join("history.json")).unwrap();
        assert!(history.contains("before dyno"), "{way:?}");
        assert!(!*a.session.tune_modified.lock().await, "{way:?}");
        if let Some(tune) = a.session.current_tune.lock().await.as_ref() {
            assert_ne!(tune.signature, "loader test 1", "{way:?}");
            assert!(!tune.constants.contains_key("reqFuel"), "{way:?}");
        }
        let path = a.session.current_tune_path.lock().await.clone();
        assert!(
            path.is_none_or(|p| !p.starts_with(&a.path)),
            "{way:?}: a save would still go to the old project"
        );

        // Whatever the session does next leaves the old project alone.
        let files = |name: &str| std::fs::read(a.path.join(name)).unwrap();
        let before = (files("CurrentTune.msq"), files("history.json"));
        a.session.mark_tune_modified().await.unwrap();
        a.session.autosave_tune().await.unwrap();
        assert!(
            before == (files("CurrentTune.msq"), files("history.json")),
            "{way:?}"
        );
        if let Some(next) = next {
            // And the new project has nothing of the old one's.
            a.session.open_project(text(&next)).await.unwrap();
            a.session.mark_tune_modified().await.unwrap();
            a.session.autosave_tune().await.unwrap();
            if let Ok(tune) = TuneFile::load(next.join("CurrentTune.msq")) {
                assert!(!tune.constants.contains_key("reqFuel"), "{way:?}");
                assert!(tune.pages.is_empty(), "{way:?}");
            }
        }
    }
}

#[tokio::test]
async fn a_project_that_cannot_be_saved_stays_open_until_told_otherwise() {
    let _symbols = INI_SYMBOLS.lock().await;
    for way in WAYS {
        let a = open_project().await;
        update_constant_array_internal(&a.session, "veRow", vec![99.0, 20.0, 30.0, 40.0])
            .await
            .unwrap();
        // A folder in the tune's place: nothing can be written there.
        let file = a.path.join("CurrentTune.msq");
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir_all(file.join("in the way")).unwrap();

        assert!(leave(&a, way).await.is_err(), "{way:?}");

        let open = a.session.get_current_project().await.unwrap().unwrap();
        assert_eq!(PathBuf::from(open.path), a.path, "{way:?}");
        assert!(open.tune_modified, "{way:?}: still to be saved");
        {
            let tune = a.session.current_tune.lock().await;
            assert_eq!(tune.as_ref().unwrap().pages[&0][2..6], [99, 20, 30, 40]);
        }
        assert!(!*a.session.demo_mode.lock().await);

        // The user would rather lose the change than stay.
        a.session.forget_unsaved_changes().await;
        a.session.close_project().await.unwrap();
        assert!(a.session.get_current_project().await.unwrap().is_none());
    }
}

#[tokio::test]
async fn a_project_that_cannot_be_opened_leaves_the_open_one_as_it_is() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    let (_dir, b) = make_project(TEST_INI);
    std::fs::write(b.path.join("CurrentTune.msq"), "<msq><page>").unwrap();

    assert!(a.session.open_project(text(&b.path)).await.is_err());

    let open = a.session.get_current_project().await.unwrap().unwrap();
    assert_eq!(PathBuf::from(open.path), a.path);
    update_constant_array_internal(&a.session, "veRow", vec![99.0, 20.0, 30.0, 40.0])
        .await
        .unwrap();
    assert!(a.session.autosave_tune().await.unwrap());
    let saved = TuneFile::load(a.path.join("CurrentTune.msq")).unwrap();
    assert_eq!(saved.pages[&0][2..6], [99, 20, 30, 40]);
}
