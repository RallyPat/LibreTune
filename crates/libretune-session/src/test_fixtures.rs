//! Shared fixtures for the session's own tests.

use crate::events::Event;
use crate::testing::RecordingHost;
use crate::Session;
use libretune_core::ini::EcuDefinition;
use libretune_core::project::Project;
use libretune_core::protocol::ConnectionConfig;
use libretune_core::simulator::EcuSimulator;
use libretune_core::tune::{TuneFile, TuneValue};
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
veRow = array, U08, 2, [4], "%", 1, 0, 0, 255, 0

[PcVariables]
rpmwarn = scalar, U16, "rpm", 1, 0, 0, 30000, 0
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
///
/// The ECU connection's cancel handle is process-wide too (see
/// `state::set_ecu_cancel_handle`): connecting sets it and disconnecting
/// clears it. Tests that connect or disconnect hold this lock as well.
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

/// A tune for [`TEST_INI`] holding one value of each kind: a scalar, a bits
/// label, an array, a PC variable, and a constant the INI does not have.
///
/// With `page_image: Some(len)`, it also carries `len` bytes of 0xAA as the
/// page's image (an MSQ's `<pageData>`), which the cache needs before it
/// accepts constant writes into a page. A full-size image (16, the INI's page
/// size) is authoritative when a project is opened; a shorter one, as from an
/// older firmware's MSQ, has the named values written over it.
pub fn sample_tune(def: &EcuDefinition, page_image: Option<usize>) -> TuneFile {
    let mut tune = TuneFile::new(def.signature.clone());
    if let Some(len) = page_image {
        tune.pages
            .insert(def.constants["reqFuel"].page, vec![0xAA; len]);
    }
    let values = [
        ("reqFuel", TuneValue::Scalar(12.0)),
        ("nCylinders", TuneValue::String("4".into())),
        ("veRow", TuneValue::Array(vec![10.0, 20.0, 30.0, 40.0])),
        ("rpmwarn", TuneValue::Scalar(6500.0)),
        ("notInThisIni", TuneValue::Scalar(1.0)),
    ];
    for (name, value) in values {
        tune.constants.insert(name.into(), value);
    }
    tune
}

/// Parse an INI's text. The caller must hold [`INI_SYMBOLS`].
pub fn parse(ini: &str) -> EcuDefinition {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("parse.ini");
    std::fs::write(&path, ini).unwrap();
    EcuDefinition::from_file(&path).unwrap()
}

/// Connect `session` to an in-process simulated ECU built from its loaded
/// definition, through the same handshake as real hardware. Keep the
/// simulator to drop the link or reboot the ECU mid-test; its memory is
/// what the ECU holds. The caller must hold [`INI_SYMBOLS`].
pub async fn connect_simulator(session: &Arc<Session>) -> EcuSimulator {
    let def = session
        .definition
        .lock()
        .await
        .clone()
        .expect("connect_simulator needs a loaded definition");
    let simulator = EcuSimulator::from_definition(&def);
    let channel = simulator.channel();
    session
        .connect_with(ConnectionConfig::default(), move |conn| {
            conn.connect_with_channel(Box::new(channel))
        })
        .await
        .expect("connect to the simulator");
    simulator
}

/// Page `page` as the connected ECU holds it.
pub async fn ecu_page(session: &Session, page: u8) -> Vec<u8> {
    session
        .connection
        .lock()
        .await
        .as_mut()
        .expect("connected")
        .read_page(page)
        .expect("read the page from the ECU")
}

/// An INI with output channels the simulated ECU fills in: raw channels, a
/// computed channel built on one of them, and a computed channel that reads
/// a tune constant.
pub const STREAM_INI: &str = r#"
[MegaTune]
signature = "stream test 1"

[TunerStudio]
signature = "stream test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1

[OutputChannels]
ochBlockSize = 16
secl = scalar, U08, 0, "s", 1, 0
rpm = scalar, U16, 4, "rpm", 1, 0
map = scalar, U16, 6, "kPa", 1, 0
tps = scalar, U08, 8, "%", 1, 0
rpmDoubled = { rpm * 2 }
fuelMs = { reqFuel * 10 }
"#;

/// A session that loaded [`STREAM_INI`] the way the app does (so it has the
/// output-channel cache and the evaluator), with no project. The caller must
/// hold [`INI_SYMBOLS`]; the folder holding the INI lives as long as the guard.
pub async fn stream_session() -> (Arc<Session>, Arc<RecordingHost>, TempDir) {
    let dir = TempDir::new().unwrap();
    let ini = dir.path().join("stream.ini");
    std::fs::write(&ini, STREAM_INI).unwrap();
    let host = RecordingHost::new();
    let session = Arc::new(Session::new(host.clone()));
    session
        .load_ini(ini.to_string_lossy().into_owned())
        .await
        .unwrap();
    (session, host, dir)
}

/// Wait up to five seconds for an event `pick` accepts, and return what it
/// picked.
pub async fn wait_for_event<T>(host: &RecordingHost, pick: impl Fn(Event) -> Option<T>) -> T {
    for _ in 0..500 {
        if let Some(found) = host.events().into_iter().find_map(&pick) {
            return found;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    panic!(
        "the event never arrived; got {:?}",
        host.events().iter().map(Event::name).collect::<Vec<_>>()
    );
}

/// An INI with the things a dialog and the dashboards ask about: output
/// channels (one past the `ochBlockSize`, one computed), a dialog, an
/// indicator and a readout panel, a help topic, a port editor, gauges on the
/// front page and an AutoTune map.
pub const DIALOG_INI: &str = r#"
[MegaTune]
signature = "dialogs test 1"

[TunerStudio]
signature = "dialogs test 1"

[Constants]
endianness = little
nPages = 1
pageSize = 16
pageActivationDelay = 25
blockReadTimeout = 300
interWriteDelay = 3

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1
nCylinders = bits, U08, 1, [0:3], "1", "2", "3", "4", "5", "6", "7", "8"

[OutputChannels]
ochGetCommand = "A"
ochBlockSize = 8
rpm = scalar, U16, 0, "rpm", 1, 0
map = scalar, U16, 2, "kPa", 1, 0
coolant = scalar, U08, 4, "C", 1, -40
afr = scalar, U08, 5, "AFR", 0.1, 0
beyond = scalar, U16, 8, "x", 1, 0
rpmDoubled = { rpm * 2 }

[GaugeConfigurations]
tachometer = rpm, "Engine Speed", "RPM", 0, 8000, 300, 600, 3000, 5000, 0, 0
cltGauge = coolant, "Coolant", "C", -40, 120, -40, 0, 100, 110, 0, 0
noSuchChannelGauge = boost, "Boost", "kPa", 0, 300, 0, 0, 250, 280, 0, 0

[FrontPage]
gauge1 = tachometer
gauge2 = noSuchGauge
gauge3 = cltGauge

[UserDefined]
dialog = engineDialog, "Engine Constants"
field = "Required fuel", reqFuel
field = "Cylinders", nCylinders

indicatorPanel = statusPanel, 3
indicator = { rpm > 0 }, "Stopped", "Running"

readoutPanel = livePanel, 2
readout = rpm

help = reqFuelHelp, "Required Fuel"
text = "The injector open time for a full cycle."
webHelp = "https://example.org/reqfuel"

[PortEditor]
boostOut = "Boost Output", { nCylinders > 2 }
"#;

/// A CRC-framed ECU with the sensor calibration tables Speeduino declares
/// (thermistors 0 and 1, AFR 2) and a throttle position sensor's ADC
/// channel and min/max constants.
pub const CALIBRATION_INI: &str = r#"
[MegaTune]
signature = "calibration test 1"

[TunerStudio]
signature = "calibration test 1"
messageEnvelopeFormat = msEnvelope_1.0

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
tpsMin = scalar, U08, 0, "ADC", 1, 0, 0, 250, 0
tpsMax = scalar, U08, 1, "ADC", 1, 0, 0, 250, 0

[OutputChannels]
ochBlockSize = 4
rpm = scalar, U16, 0, "rpm", 1, 0
tpsADC = scalar, U08, 2, "ADC", 1, 0

[ReferenceTables]
    referenceTable = std_ms2gentherm, "Calibrate Thermistor Tables."
      tableIdentifier = 000, "Coolant Temperature Sensor", 001, "Air Temperature Sensor"
      adcCount = 32
      bytesPerAdc = 2
      scale = 10
      tableGenerator = thermGenerator, "Thermistor Measurements"
      thermOption = "GM", 2490, -40, 100700, 30, 2238, 99, 177
      solution = "3 Point Therm Generator", thermGenerator
    referenceTable = std_ms2geno2, "Calibrate AFR Table..."
      tableIdentifier = 002, "AFR Table"
      adcCount = 1024
      bytesPerAdc = 1
      scale = 10
      tableGenerator = linearGenerator, "Custom Linear WB", "Volts", "AFR", 1, 4, 9.7, 18.7
      tableGenerator = fileBrowseGenerator, "Browse for Inc File"
      solutionsLabel = "EGO Sensor"
      solution = "Narrowband", { table(adcValue*5/1023 , "nb.inc") }
      solution = "14Point7", { 10.0001 + ( adcValue * 0.0097752 )}
      solution = "Custom inc File", fileBrowseGenerator
"#;
