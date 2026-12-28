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

/// [`TEST_INI`] of a newer firmware: page 0 is as large as before, with
/// reqFuel at its other end.
fn newer_ini() -> String {
    let from = "reqFuel = scalar, U08, 0,";
    assert!(TEST_INI.contains(from));
    TEST_INI
        .replace("loader test 1", "loader test 2")
        .replace(from, "reqFuel = scalar, U08, 15,")
}

/// reqFuel as the app shows it.
async fn req_fuel(session: &Backend) -> f64 {
    let def = session.definition.lock().await;
    let def = def.as_ref().unwrap();
    crate::cache_read::read_constant_from_cache_or_tune(
        "reqFuel",
        &def.constants["reqFuel"],
        def.endianness,
        session.current_tune.lock().await.as_ref(),
        session.tune_cache.lock().await.as_ref(),
    )
}

/// The named reqFuel in the tune file at `path`.
fn saved_req_fuel(path: &Path) -> f64 {
    match TuneFile::load(path).unwrap().constants.get("reqFuel") {
        Some(TuneValue::Scalar(v)) => *v,
        other => panic!("reqFuel is {other:?}"),
    }
}

#[tokio::test]
async fn a_new_definition_reads_a_moved_setting_by_name() {
    let _symbols = INI_SYMBOLS.lock().await;
    // The page size is the same, so only the layout tells.
    for signature in ["loader test 2", "loader test 1"] {
        let a = open_project().await;
        a.session
            .add_checkpoint("before the update".into())
            .await
            .unwrap();
        // An edit the autosave hasn't seen, which the names have to have.
        crate::constant_update::update_constant_internal(&a.session, "reqFuel".into(), 13.0)
            .await
            .unwrap();
        let ini = a.dir.path().join("newer.ini");
        std::fs::write(&ini, newer_ini().replace("loader test 2", signature)).unwrap();

        a.session
            .update_project_ini(text(&ini), false)
            .await
            .unwrap();

        assert!((req_fuel(&a.session).await - 13.0).abs() < 1e-9);
        let file = a.path.join("CurrentTune.msq");
        assert!((saved_req_fuel(&file) - 13.0).abs() < 1e-9);
        assert_eq!(TuneFile::load(&file).unwrap().signature, signature);
        // The tune as it was, byte for byte, and its history.
        let points = a.session.list_restore_points().await.unwrap();
        assert_eq!(points.len(), 1);
        let old = TuneFile::load(&points[0].path).unwrap();
        assert_eq!(old.pages[&0][0], 130);
        let kept = named(&a.path, "history.other-definition-");
        assert_eq!(kept.len(), 1);
        assert!(std::fs::read_to_string(&kept[0])
            .unwrap()
            .contains("before the update"));
        // Undo must not put the old layout's bytes back.
        assert!(!a.session.tune_history().await.can_undo);

        // The same after closing and opening it.
        a.session.close_project().await.unwrap();
        a.session.open_project(text(&a.path)).await.unwrap();
        assert!((req_fuel(&a.session).await - 13.0).abs() < 1e-9);
        assert_eq!(a.session.list_restore_points().await.unwrap().len(), 1);
    }
}

/// The definition was changed while the project was closed: by hand, or by
/// a version of LibreTune that didn't take the tune along.
#[tokio::test]
async fn opening_with_a_replaced_definition_reads_by_name() {
    let _symbols = INI_SYMBOLS.lock().await;
    for marked in [true, false] {
        let a = open_project().await;
        a.session.mark_tune_modified().await.unwrap();
        a.session.close_project().await.unwrap();
        let file = a.path.join("CurrentTune.msq");
        let mut tune = TuneFile::load(&file).unwrap();
        assert!(tune.constant_manifest.is_some());
        if !marked {
            tune.constant_manifest = None;
            tune.ini_metadata = None;
            tune.save(&file).unwrap();
        }
        let project = Project::open(&a.path).unwrap();
        std::fs::write(project.ini_path(), newer_ini()).unwrap();

        a.session.open_project(text(&a.path)).await.unwrap();

        assert!((req_fuel(&a.session).await - 12.0).abs() < 1e-9);
        assert!(a.session.autosave_tune().await.unwrap());
        assert!((saved_req_fuel(&file) - 12.0).abs() < 1e-9);
        let points = a.session.list_restore_points().await.unwrap();
        assert_eq!(TuneFile::load(&points[0].path).unwrap().pages[&0][0], 120);
        // Converted once.
        a.session.open_project(text(&a.path)).await.unwrap();
        assert_eq!(a.session.list_restore_points().await.unwrap().len(), 1);
    }
}

#[tokio::test]
async fn a_changed_scale_is_reported() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    let ini = a.dir.path().join("newer.ini");
    let from = "\"ms\", 0.1,";
    assert!(TEST_INI.contains(from));
    std::fs::write(
        &ini,
        TEST_INI
            .replace("loader test 1", "loader test 2")
            .replace(from, "\"ms\", 0.2,"),
    )
    .unwrap();

    a.session
        .update_project_ini(text(&ini), false)
        .await
        .unwrap();

    assert!((req_fuel(&a.session).await - 12.0).abs() < 1e-9);
    let told = a.host.events().into_iter().find_map(|e| match e {
        Event::MigrationNeeded(report) => Some(report),
        _ => None,
    });
    assert_eq!(told.unwrap().scale_changed[0].name, "reqFuel");
}

/// Pages without names can only be read by the definition they were saved
/// with.
#[tokio::test]
async fn raw_pages_of_unknown_firmware_are_refused() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    let mut raw = TuneFile::new("something else 7");
    raw.pages.insert(0, vec![9; 16]);
    let file = a.dir.path().join("raw.msq");
    raw.save(&file).unwrap();
    let before = std::fs::read(a.path.join("CurrentTune.msq")).unwrap();

    let e = a.session.load_tune(text(&file)).await.err().unwrap();
    assert!(e.to_string().contains("something else 7"), "{e}");
    assert!((req_fuel(&a.session).await - 12.0).abs() < 1e-9);
    assert_eq!(
        std::fs::read(a.path.join("CurrentTune.msq")).unwrap(),
        before
    );

    raw.save(a.path.join("CurrentTune.msq")).unwrap();
    let session = Backend::for_test();
    let e = session.open_project(text(&a.path)).await.err().unwrap();
    assert!(e.to_string().contains("something else 7"), "{e}");
    assert!(session.current_project.lock().await.is_none());
}

/// The file is copied to the ECU byte for byte.
#[tokio::test]
async fn a_tune_laid_out_for_other_firmware_is_not_sent_to_the_ecu() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    let _ecu = connect_simulator(&a.session).await;
    let before = crate::test_fixtures::ecu_page(&a.session, 0).await;
    let mut other = sample_tune(&parse(TEST_INI), Some(16));
    other.signature = "loader test 2".into();
    libretune_core::tune::layout::mark_layout(&mut other, &parse(&newer_ini()), "definition.ini");
    other.save(a.path.join("CurrentTune.msq")).unwrap();

    let e = a.session.write_project_tune_to_ecu().await.unwrap_err();

    assert!(e.to_string().contains("other firmware"), "{e}");
    assert_eq!(crate::test_fixtures::ecu_page(&a.session, 0).await, before);
}

/// Choosing the project's tune after a mismatch writes the ECU's pages with
/// the project's values into the file, which used to keep the layout it was
/// saved with.
#[tokio::test]
async fn the_projects_tune_chosen_over_the_ecus_says_how_it_is_laid_out() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    let mut older = sample_tune(&parse(TEST_INI), Some(16));
    older.signature = "loader test 0".into();
    libretune_core::tune::layout::mark_layout(&mut older, &parse(&newer_ini()), "definition.ini");
    older.save(a.path.join("CurrentTune.msq")).unwrap();
    *a.session.tune_mismatch_snapshot.lock().await = Some(crate::state::TuneMismatchSnapshot {
        project_pages: Default::default(),
        ecu_pages: [(0, vec![1; 16])].into(),
    });

    a.session.use_project_tune().await.unwrap();

    a.session.open_project(text(&a.path)).await.unwrap();
    assert!((req_fuel(&a.session).await - 12.0).abs() < 1e-9);
    let tune = a.session.current_tune.lock().await;
    assert_eq!(tune.as_ref().unwrap().pages[&0][0], 120);
}

/// A second copy of the app: another session with the same app folder.
struct SecondCopy(PathBuf);

impl crate::Host for SecondCopy {
    fn app_data_dir(&self) -> PathBuf {
        self.0.clone()
    }

    fn emit(&self, _event: Event) {}
}

#[tokio::test]
async fn a_project_opens_in_one_copy_of_the_app_only() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    let other = Backend::new(Arc::new(SecondCopy(a.session.app_data_dir())));

    let e = other.open_project(text(&a.path)).await.err().unwrap();
    assert!(e.to_string().contains("another copy of LibreTune"), "{e}");
    assert!(other.current_project.lock().await.is_none());

    // Opening it again where it is open is no second copy.
    a.session.open_project(text(&a.path)).await.unwrap();
    assert!(other.open_project(text(&a.path)).await.is_err());

    // Closed there, it opens here, by whichever path.
    a.session.close_project().await.unwrap();
    let roundabout = a.path.join("..").join(a.path.file_name().unwrap());
    other.open_project(text(&roundabout)).await.unwrap();
    assert!(a.session.open_project(text(&a.path)).await.is_err());

    // A copy that is gone, however it went, holds nothing.
    drop(other);
    a.session.open_project(text(&a.path)).await.unwrap();
}

#[tokio::test]
async fn a_project_opens_where_nothing_can_be_locked() {
    let _symbols = INI_SYMBOLS.lock().await;
    let a = open_project().await;
    a.session.close_project().await.unwrap();
    // A file where the locks' folder should go.
    let app_data = a.dir.path().join("app");
    std::fs::create_dir_all(&app_data).unwrap();
    std::fs::write(app_data.join("open-projects"), "").unwrap();

    let session = Backend::new(Arc::new(SecondCopy(app_data)));
    session.open_project(text(&a.path)).await.unwrap();
}
