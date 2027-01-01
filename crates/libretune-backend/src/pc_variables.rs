//! PC variables: settings the definition keeps in the tune and no ECU page
//! holds. These tests follow one from a file through an edit to the saved
//! file; the code is where the constants are read and written.

use crate::test_fixtures::{connect_simulator, make_project, INI_SYMBOLS};
use crate::Backend;
use libretune_core::protocol::commands::ReadMemoryParams;
use libretune_core::tune::{TuneFile, TuneValue};
use std::sync::Arc;
use tempfile::TempDir;

const INI: &str = r#"
[MegaTune]
signature = "pc test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
loadUnits = bits, U08, 1, [0:1], "kPa", "%TPS", "g/s", "INVALID"
veRow = array, U08, 2, [4], { bitStringValue(loadUnits, loadUnits) }, 1, 0, 0, 255, 0
rowBins = array, U08, 6, [4], "rpm", 100, 0, 0, 25500, 0

[PcVariables]
rpmwarn = scalar, U16, "rpm", 1, 0, 0, 30000, 0
gaugeStyle = bits, U08, [0:1], "Round", "Bar", "Text", "INVALID"
offsets = array, S16, [4], "", 0.1, 0, -3, 3, 1

[CurveEditor]
curve = rowCurve, "Row"
  columnLabel = "RPM", "Value"
  xBins = rowBins
  yBins = veRow
curve = offsetCurve, "Offsets"
  columnLabel = "RPM", "Offset"
  xBins = rowBins
  yBins = offsets
"#;

/// A project whose tune is as registered TS writes it: named values, PC
/// variables on a page of their own.
async fn session() -> (Arc<Backend>, TempDir) {
    let (dir, project) = make_project(INI);
    let mut tune = TuneFile::new("pc test 1");
    let one = |v| TuneValue::Array(vec![v; 4]);
    tune.constants
        .insert("reqFuel".into(), TuneValue::Scalar(12.0));
    tune.constants
        .insert("loadUnits".into(), TuneValue::String("%TPS".into()));
    tune.constants.insert("veRow".into(), one(50.0));
    tune.constants.insert("rowBins".into(), one(1000.0));
    tune.set_pc_variable("rpmwarn", TuneValue::Scalar(6500.0));
    tune.set_pc_variable("gaugeStyle", TuneValue::String("Text".into()));
    tune.set_pc_variable("offsets", TuneValue::Array(vec![0.1, 0.2, 0.3, 0.4]));
    tune.save(project.current_tune_path()).unwrap();
    let session = Arc::new(Backend::for_test());
    session
        .open_project(project.path.to_string_lossy().into_owned())
        .await
        .unwrap();
    (session, dir)
}

async fn value(session: &Backend, name: &str) -> f64 {
    session.get_constant_value(name.into()).await.unwrap()
}

/// What the ECU holds.
async fn ecu_page(session: &Backend) -> Vec<u8> {
    let mut conn = session.connection.lock().await;
    let params = ReadMemoryParams {
        can_id: 0,
        page: 0,
        offset: 0,
        length: 16,
    };
    conn.as_mut().unwrap().read_memory(params).unwrap()
}

/// Save, and read the file back.
async fn saved(session: &Backend, dir: &TempDir) -> TuneFile {
    let path = dir.path().join("saved.msq");
    session
        .save_tune(Some(path.to_string_lossy().into_owned()))
        .await
        .unwrap();
    TuneFile::load(&path).unwrap()
}

fn text(value: Option<&TuneValue>) -> String {
    format!("{value:?}")
}

#[tokio::test]
async fn a_files_pc_variables_are_read() {
    let _symbols = INI_SYMBOLS.lock().await;
    let (session, _dir) = session().await;
    assert_eq!(value(&session, "rpmwarn").await, 6500.0);
    assert_eq!(value(&session, "gaugeStyle").await, 2.0);
    let all = session.get_all_constant_values().await.unwrap();
    assert_eq!((all["rpmwarn"], all["gaugeStyle"]), (6500.0, 2.0));
    let curve = session.get_curve_data("offsetCurve".into()).await.unwrap();
    assert_eq!(curve.y_bins, vec![0.1, 0.2, 0.3, 0.4]);
}

#[tokio::test]
async fn an_edited_pc_variable_is_the_only_value_in_the_saved_file() {
    let _symbols = INI_SYMBOLS.lock().await;
    let (session, dir) = session().await;
    session
        .update_constant("rpmwarn".into(), 7200.0)
        .await
        .unwrap();
    session
        .update_constant("gaugeStyle".into(), 1.0)
        .await
        .unwrap();

    let file = saved(&session, &dir).await;

    for kept in [&file.constants, &file.pc_variables] {
        assert_eq!(text(kept.get("rpmwarn")), "Some(Scalar(7200.0))");
        assert_eq!(text(kept.get("gaugeStyle")), "Some(String(\"Bar\"))");
    }
    // More than one number: not cut down to its first.
    assert_eq!(
        text(file.get_value("offsets")),
        "Some(Array([0.1, 0.2, 0.3, 0.4]))"
    );
}

#[tokio::test]
async fn a_pc_variable_curve_is_never_written_to_the_ecu() {
    let _symbols = INI_SYMBOLS.lock().await;
    let (session, dir) = session().await;
    let _simulator = connect_simulator(&session).await;
    let before = ecu_page(&session).await;
    let offsets = vec![0.5, 0.6, 0.7, 0.8];

    session
        .update_curve_data("offsetCurve".into(), Some(offsets.clone()), None)
        .await
        .unwrap();

    let curve = session.get_curve_data("offsetCurve".into()).await.unwrap();
    assert_eq!(curve.y_bins, offsets);
    assert_eq!(ecu_page(&session).await, before);
    let file = saved(&session, &dir).await;
    assert_eq!(
        text(file.get_value("offsets")),
        "Some(Array([0.5, 0.6, 0.7, 0.8]))"
    );
}

#[tokio::test]
async fn units_name_the_option_the_tune_holds() {
    let _symbols = INI_SYMBOLS.lock().await;
    let (session, _dir) = session().await;
    let units = |c: crate::curve_ops::CurveData| c.y_format.units;
    let curve = session.get_curve_data("rowCurve".into()).await.unwrap();
    assert_eq!(units(curve), "%TPS");

    session
        .update_constant("loadUnits".into(), 2.0)
        .await
        .unwrap();

    let curve = session.get_curve_data("rowCurve".into()).await.unwrap();
    assert_eq!(units(curve), "g/s");
}

#[tokio::test]
async fn an_option_changed_offline_is_kept_by_its_label() {
    let _symbols = INI_SYMBOLS.lock().await;
    let (session, _dir) = session().await;
    session
        .update_constant("loadUnits".into(), 2.0)
        .await
        .unwrap();
    let tune = session.current_tune.lock().await;
    let kept = tune.as_ref().unwrap().constants.get("loadUnits");
    assert_eq!(text(kept), "Some(String(\"g/s\"))");
}
