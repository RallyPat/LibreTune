//! The Lua functions an ECU's scripts can call, for the Lua tab, its checks
//! and the assistant.
//!
//! Each firmware has its own: FOME's here, rusEFI's in [`rusefi`]. The names,
//! arguments and return types are the firmware's, checked against its source
//! (FOME's also against the definitions proposed in FOME-Tech/fome-fw#888);
//! what each does is said in LibreTune's own words. [`LuaApi`] is the list
//! for one ECU: the names its version has, when its source could be read
//! ([`crate::lua_source`]), with these texts.

use std::borrow::Cow;

use chrono::NaiveDate;
use serde::Serialize;

use crate::ini::EcuType;
use crate::lua_source::LuaNames;

mod rusefi;

pub use rusefi::{rusefi_lua, RUSEFI_SENSORS};

/// One function, or a method of one of the firmware's classes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LuaFunction {
    /// "getSensor", "Timer.new", "Timer:reset".
    pub name: Cow<'static, str>,
    /// How it's called and what it gives back: "getSensor(name) → number | nil".
    pub call: Cow<'static, str>,
    /// Its group, one of [`LUA_GROUPS`].
    pub group: &'static str,
    /// What it does.
    pub about: &'static str,
    /// A short example, when one helps.
    pub example: Option<&'static str>,
}

/// The groups, in order.
pub const LUA_GROUPS: &[&str] = &[
    "Functions your script defines",
    "Sensors",
    "Input and output",
    "Fuel and ignition",
    "Throttle and idle",
    "Boost",
    "Launch and torque",
    "Pedals, A/C and fan",
    "Vehicle",
    "Firmware state",
    "CAN",
    "Utilities",
    NOT_DESCRIBED,
];

/// The group of what the firmware has and LibreTune has no text for.
const NOT_DESCRIBED: &str = "Not described yet";

/// What every group's adjustments have in common, said under its heading.
pub fn lua_group_note(group: &str) -> Option<&'static str> {
    match group {
        "Fuel and ignition" | "Throttle and idle" | "Boost" => {
            Some("Back to neutral when the script restarts.")
        }
        _ => None,
    }
}

const fn f(
    name: &'static str,
    call: &'static str,
    group: &'static str,
    about: &'static str,
) -> LuaFunction {
    LuaFunction {
        name: Cow::Borrowed(name),
        call: Cow::Borrowed(call),
        group,
        about,
        example: None,
    }
}

const fn ex(
    name: &'static str,
    call: &'static str,
    group: &'static str,
    about: &'static str,
    example: &'static str,
) -> LuaFunction {
    LuaFunction {
        name: Cow::Borrowed(name),
        call: Cow::Borrowed(call),
        group,
        about,
        example: Some(example),
    }
}

const DEFINES: &str = "Functions your script defines";
const SENSORS: &str = "Sensors";
const IO: &str = "Input and output";
const FUEL: &str = "Fuel and ignition";
const THROTTLE: &str = "Throttle and idle";
const BOOST: &str = "Boost";
const LAUNCH: &str = "Launch and torque";
const PEDALS: &str = "Pedals, A/C and fan";
const VEHICLE: &str = "Vehicle";
const STATE: &str = "Firmware state";
const CAN: &str = "CAN";
const UTIL: &str = "Utilities";

/// FOME's Lua functions, by group.
pub const FOME_LUA: &[LuaFunction] = &[
    // Functions your script defines
    ex(
        "onTick",
        "onTick()",
        DEFINES,
        "Yours to write: the ECU runs it 10 times a second, or as often as setTickRate says.",
        "function onTick()\n  local rpm = getSensor(\"Rpm\") or 0\n  setLuaGauge(1, rpm)\nend",
    ),
    f(
        "onCanRx",
        "onCanRx(bus, id, dlc, data)",
        DEFINES,
        "Yours to write: gets the CAN frames of filters added without a callback. bus counts from 0 here; data[1] to data[dlc] are the bytes.",
    ),
    // Sensors
    ex(
        "getSensor",
        "getSensor(name) → number | nil",
        SENSORS,
        "Reads a sensor. nil if the sensor isn't configured or has failed. An unknown name is an error.",
        "local clt = getSensor(\"Clt\")\nif clt and clt > 100 then … end",
    ),
    f(
        "hasSensor",
        "hasSensor(name) → boolean",
        SENSORS,
        "Whether a sensor is configured, valid right now or not. An unknown name is an error.",
    ),
    f(
        "getSensorRaw",
        "getSensorRaw(name) → number",
        SENSORS,
        "A sensor's raw reading: the input's volts, for most analog sensors. 0 when there is none.",
    ),
    ex(
        "Sensor.new",
        "Sensor.new(name) → Sensor",
        SENSORS,
        "A sensor your script gives the value of. Unless set again, it turns invalid after 100 ms (see setTimeout). An unknown name, or one that already exists, is an error.",
        "local speed = Sensor.new(\"VehicleSpeed\")\n-- in onTick or a CAN callback:\nspeed:set(kph)",
    ),
    f(
        "Sensor:set",
        "sensor:set(value)",
        SENSORS,
        "Gives the sensor a value, and starts its timeout again.",
    ),
    f(
        "Sensor:setTimeout",
        "sensor:setTimeout(timeoutMs)",
        SENSORS,
        "How long each value stays valid, in milliseconds.",
    ),
    f(
        "Sensor:setRedundant",
        "sensor:setRedundant(isRedundant)",
        SENSORS,
        "Marks the sensor as redundant, or not.",
    ),
    f(
        "Sensor:invalidate",
        "sensor:invalidate()",
        SENSORS,
        "Makes the sensor invalid until it's set again.",
    ),
    // Input and output
    ex(
        "getDigital",
        "getDigital(index) → boolean | nil",
        IO,
        "Reads a switch: 0 clutch down, 1 clutch up (or setClutchUpState's, without a pin), 2 brake pedal, 3 A/C request, 4 A/C pressure. nil for any other index.",
        "local clutchIn = getDigital(0)  -- 0: clutch down",
    ),
    f(
        "getAuxDigital",
        "getAuxDigital(index) → boolean | nil",
        IO,
        "Reads one of the 8 Lua digital inputs, from 0. nil when it has no pin.",
    ),
    f(
        "getAuxAnalog",
        "getAuxAnalog(index) → number | nil",
        IO,
        "Reads one of the 8 Lua analog inputs, from 0, in volts. nil when it isn't configured or has failed.",
    ),
    f(
        "readPin",
        "readPin(name) → number | nil",
        IO,
        "A processor pin's level, 0 or 1, by its name (\"PD15\"). nil when there's no such pin.",
    ),
    ex(
        "startPwm",
        "startPwm(index, frequency, duty)",
        IO,
        "Starts PWM on one of the 8 Lua outputs, from 0: 1 to 1000 Hz, duty 0 to 1.",
        "startPwm(0, 100, 0)\n-- later:\nsetPwmDuty(0, 0.35)",
    ),
    f(
        "setPwmDuty",
        "setPwmDuty(index, duty)",
        IO,
        "A started output's duty, 0 to 1.",
    ),
    f(
        "setPwmFreq",
        "setPwmFreq(index, frequency)",
        IO,
        "A started output's frequency, 1 to 1000 Hz.",
    ),
    f(
        "setLuaGauge",
        "setLuaGauge(index, value)",
        IO,
        "Sets Lua gauge 1 to 8, which logs and dashboards can show.",
    ),
    // Fuel and ignition
    f(
        "setTimingAdd",
        "setTimingAdd(angle)",
        FUEL,
        "Adds crank degrees to the ignition advance (negative retards), after setTimingMult.",
    ),
    f(
        "setTimingMult",
        "setTimingMult(coefficient)",
        FUEL,
        "Multiplies the ignition advance; 1 changes nothing.",
    ),
    f(
        "setFuelAdd",
        "setFuelAdd(amount)",
        FUEL,
        "Adds grams of fuel to each injection, after setFuelMult.",
    ),
    f(
        "setFuelMult",
        "setFuelMult(coefficient)",
        FUEL,
        "Multiplies each injection's fuel; 1 changes nothing.",
    ),
    ex(
        "setSparkSkipRatio",
        "setSparkSkipRatio(ratio)",
        FUEL,
        "How many sparks to skip, 0 to 1. Never two in a row, so from 0.5 up it skips every other one. Unlike the others here, it stays when the script restarts.",
        "setSparkSkipRatio(0.5)  -- cut half the sparks\nsetSparkSkipRatio(0)    -- and back",
    ),
    f(
        "setIgnDisabled",
        "setIgnDisabled(isDisabled)",
        FUEL,
        "Cuts the ignition while true.",
    ),
    f(
        "getAirmass",
        "getAirmass(mode?) → number",
        FUEL,
        "The cylinder's air mass in grams from a model: 0 speed density, 1 MAF, 2 alpha-N, 3 Lua, or the configured one. 0 when the model has none.",
    ),
    f(
        "setAirmass",
        "setAirmass(airmass, load)",
        FUEL,
        "The air mass (grams per cylinder) and load (%) the fuel uses when its algorithm is Lua.",
    ),
    // Throttle and idle
    f(
        "setEtbAdd",
        "setEtbAdd(percent)",
        THROTTLE,
        "Adds to the electronic throttle's target. Call it at least every 200 ms, or it goes back to 0.",
    ),
    f(
        "setEtbDisabled",
        "setEtbDisabled(isDisabled)",
        THROTTLE,
        "Turns the electronic throttle's control off, or back on.",
    ),
    f(
        "restartEtb",
        "restartEtb()",
        THROTTLE,
        "Sets the electronic throttle up again, as when a Lua sensor has taken over from a pedal sensor.",
    ),
    f(
        "setIdleAdd",
        "setIdleAdd(amount)",
        THROTTLE,
        "Adds percent to the open-loop idle position.",
    ),
    f(
        "setIdleAddRpm",
        "setIdleAddRpm(amount)",
        THROTTLE,
        "Adds rpm to the idle target.",
    ),
    f(
        "getIdlePosition",
        "getIdlePosition() → number",
        THROTTLE,
        "The idle valve's (or the throttle's, for idle) position now, in percent.",
    ),
    // Boost
    f(
        "setBoostTargetAdd",
        "setBoostTargetAdd(value)",
        BOOST,
        "Adds to the boost target, after setBoostTargetMult.",
    ),
    f(
        "setBoostTargetMult",
        "setBoostTargetMult(value)",
        BOOST,
        "Multiplies the boost target; 1 changes nothing.",
    ),
    f(
        "setBoostDutyAdd",
        "setBoostDutyAdd(value)",
        BOOST,
        "Adds percent to the open-loop boost duty.",
    ),
    // Pedals, A/C and fan
    f(
        "setClutchUpState",
        "setClutchUpState(isUp)",
        PEDALS,
        "The clutch-up switch, from CAN for example. Used only when no Clutch Up pin is set.",
    ),
    f(
        "getClutchState",
        "getClutchState() → integer",
        PEDALS,
        "The clutch as worked out from all its inputs: 0 unknown, 1 engaged, 2 slipping, 3 released, 4 engaged or slipping, 5 slipping or released.",
    ),
    f(
        "setBrakePedalState",
        "setBrakePedalState(isPressed)",
        PEDALS,
        "The brake pedal switch, from CAN for example. Used only when no pin and no CAN source gives it.",
    ),
    f(
        "setAcRequestState",
        "setAcRequestState(isRequested)",
        PEDALS,
        "The A/C request, from CAN for example. Used only when no A/C switch is set.",
    ),
    f(
        "setAcDisabled",
        "setAcDisabled(isDisabled)",
        PEDALS,
        "Keeps the A/C off while true, whatever asks for it.",
    ),
    f(
        "getTimeSinceAcToggleMs",
        "getTimeSinceAcToggleMs() → number",
        PEDALS,
        "Milliseconds since the A/C request last changed.",
    ),
    f(
        "getFan",
        "getFan() → boolean",
        PEDALS,
        "Whether the main fan's relay is on.",
    ),
    // Vehicle
    f(
        "getCurrentGear",
        "getCurrentGear() → integer",
        VEHICLE,
        "The gear the ECU detects, 0 for none.",
    ),
    f(
        "getRpmInGear",
        "getRpmInGear(gear) → integer",
        VEHICLE,
        "The rpm the engine would turn at this speed in a gear (1 is first). 0 for no such gear.",
    ),
    f(
        "resetOdometer",
        "resetOdometer()",
        VEHICLE,
        "Zeroes the trip odometer.",
    ),
    // Firmware state
    f(
        "getEngineState",
        "getEngineState() → number",
        STATE,
        "0 stopped, 1 cranking or spinning up, 2 running.",
    ),
    f(
        "getOutput",
        "getOutput(name) → number",
        STATE,
        "An output channel, by its firmware name. An unknown name is an error.",
    ),
    f(
        "getChannel",
        "getChannel(name) → number",
        STATE,
        "A value the firmware calculates, by name. An unknown name is an error.",
    ),
    ex(
        "getCalibration",
        "getCalibration(name) → number",
        STATE,
        "A single-value setting, by its name. An unknown name is an error.",
        "local crank = getCalibration(\"cranking.rpm\")",
    ),
    f(
        "setCalibration",
        "setCalibration(name, value, needEvent?)",
        STATE,
        "Changes a single-value setting in the ECU's memory. needEvent true tells the rest of the firmware.",
    ),
    f(
        "getGlobalConfigurationVersion",
        "getGlobalConfigurationVersion() → number",
        STATE,
        "A number that goes up each time the settings change.",
    ),
    f(
        "getTimeSinceTriggerEventMs",
        "getTimeSinceTriggerEventMs() → number",
        STATE,
        "Milliseconds since the last trigger tooth.",
    ),
    f(
        "stopEngine",
        "stopEngine()",
        STATE,
        "Stops the engine: cuts the fuel for 5 seconds.",
    ),
    f(
        "selfStimulateRPM",
        "selfStimulateRPM(rpm)",
        STATE,
        "Makes the ECU play a trigger signal as if the engine turned at rpm; below 1 stops it.",
    ),
    // CAN
    ex(
        "canRxAdd",
        "canRxAdd(bus?, id, callback?)",
        CAN,
        "Receives frames with this ID, on bus 1 or 2 or on both. Without a callback they go to onCanRx. Up to 48 filters, with canRxAddMask's.",
        "canRxAdd(1, 0x201, function(bus, id, dlc, data)\n  print(data[1])\nend)",
    ),
    f(
        "canRxAddMask",
        "canRxAddMask(bus?, id, mask, callback?)",
        CAN,
        "Receives frames whose ID & mask equals id. Otherwise as canRxAdd.",
    ),
    ex(
        "txCan",
        "txCan(bus, id, isExtended, data)",
        CAN,
        "Sends a frame on bus 1 or 2. isExtended is 0 or 1 (not true or false). data is up to 8 bytes and ends at its first empty element.",
        "txCan(1, 0x320, 0, { 0x01, 0x00, rpmHi, rpmLo })",
    ),
    f(
        "enableCanTx",
        "enableCanTx(isEnabled)",
        CAN,
        "Turns all of the ECU's CAN sending off or on (on to begin with).",
    ),
    // Utilities
    ex(
        "print",
        "print(message)",
        UTIL,
        "Prints one line to the ECU's output, which the Output pane shows. Takes one argument.",
        "print(\"clt \" .. (getSensor(\"Clt\") or -1))",
    ),
    f(
        "setTickRate",
        "setTickRate(frequency)",
        UTIL,
        "How often onTick runs and CAN frames are handled: 1 to 200 Hz, 10 to begin with.",
    ),
    ex(
        "Timer.new",
        "Timer.new() → Timer",
        UTIL,
        "A stopwatch, up to about 18 minutes. Reads that most until its first reset.",
        "local t = Timer.new()\nt:reset()\n-- later:\nif t:getElapsedSeconds() > 2 then … end",
    ),
    f(
        "Timer:reset",
        "timer:reset()",
        UTIL,
        "Starts the timer from zero.",
    ),
    f(
        "Timer:getElapsedSeconds",
        "timer:getElapsedSeconds() → number",
        UTIL,
        "Seconds since the last reset.",
    ),
    ex(
        "Pid.new",
        "Pid.new(kp, ki, kd, min, max) → Pid",
        UTIL,
        "A PID controller with its gains and output limits. It times the calls to get itself.",
        "local pid = Pid.new(0.5, 0.1, 0, 0, 100)\nlocal duty = pid:get(target, now)",
    ),
    f(
        "Pid:get",
        "pid:get(target, input) → number",
        UTIL,
        "Runs the controller once, from what you want and what you have, and gives its output.",
    ),
    f(
        "Pid:setOffset",
        "pid:setOffset(offset)",
        UTIL,
        "A fixed amount added to the output. Resets the controller too.",
    ),
    f("Pid:reset", "pid:reset()", UTIL, "Resets the controller."),
    ex(
        "table3d",
        "table3d(index, x, y) → number",
        UTIL,
        "Looks up script table 1 to 4 at x, y, between its cells.",
        "local t = findTableIndex(\"launchTiming\") or 1\nlocal adv = table3d(t, rpm, tps)",
    ),
    f(
        "findTableIndex",
        "findTableIndex(name) → number | nil",
        UTIL,
        "A script table's number, by the name it was given. nil when none has it.",
    ),
    f(
        "curve",
        "curve(index, x) → number",
        UTIL,
        "Looks up script curve 1 to 6 at x, between its points.",
    ),
    f(
        "findCurveIndex",
        "findCurveIndex(name) → number | nil",
        UTIL,
        "A script curve's number, by the name it was given. nil when none has it.",
    ),
    f(
        "findSetting",
        "findSetting(name, defaultValue) → number",
        UTIL,
        "A script setting, by the name it was given; defaultValue when none has it.",
    ),
    f(
        "interpolate",
        "interpolate(x1, y1, x2, y2, x) → number",
        UTIL,
        "The value at x on the line through (x1, y1) and (x2, y2).",
    ),
    f(
        "getPersistentValue",
        "getPersistentValue(index) → number",
        UTIL,
        "Reads value 1 to 64 of the backup memory, kept while the ECU has power. An error on boards without it.",
    ),
    f(
        "storePersistentValue",
        "storePersistentValue(index, value)",
        UTIL,
        "Keeps value 1 to 64 in the backup memory, while the ECU has power. An error on boards without it.",
    ),
    f(
        "crc8_j1850",
        "crc8_j1850(data, length) → number",
        UTIL,
        "The SAE J1850 CRC-8 of the first length bytes of data (up to 8).",
    ),
    f(
        "mcu_standby",
        "mcu_standby()",
        UTIL,
        "Puts the processor in low-power standby (STM32F4 and F7 boards).",
    ),
];

/// FOME's sensors, by the name `getSensor` and `Sensor.new` take (its
/// `SensorType`, without `Invalid` and the end marker).
pub const FOME_SENSORS: &[&str] = &[
    "Clt",
    "Iat",
    "Rpm",
    "Map",
    "Maf",
    "AmbientTemperature",
    "EcuInternalTemperature",
    "OilPressure",
    "OilTemperature",
    "FuelPressureLow",
    "FuelPressureHigh",
    "FuelPressureInjector",
    "FuelTemperature",
    "Tps1",
    "Tps1Primary",
    "Tps1Secondary",
    "Tps2",
    "Tps2Primary",
    "Tps2Secondary",
    "AcceleratorPedal",
    "AcceleratorPedalPrimary",
    "AcceleratorPedalSecondary",
    "DriverThrottleIntent",
    "AuxTemp1",
    "AuxTemp2",
    "Lambda1",
    "Lambda2",
    "Lambda3",
    "Lambda4",
    "WastegatePosition",
    "FuelEthanolPercent",
    "BatteryVoltage",
    "MainRelayVoltage",
    "Sensor5vVoltage",
    "VboostVoltage",
    "BarometricPressure",
    "FuelLevel",
    "VehicleSpeed",
    "WheelSpeedLF",
    "WheelSpeedRF",
    "WheelSpeedLR",
    "WheelSpeedRR",
    "TurbochargerSpeed",
    "MapFast",
    "MapSlow",
    "Maf2",
    "Map2",
    "MapSlow2",
    "MapFast2",
    "CompressorDischargePressure",
    "CompressorDischargeTemperature",
    "ThrottleInletPressure",
    "DetectedGear",
    "ClutchPosition",
    "AccelLat",
    "AccelLon",
    "AccelVert",
    "YawRate",
    "EGT1",
    "EGT2",
    "EGT3",
    "EGT4",
    "EGT5",
    "EGT6",
    "EGT7",
    "EGT8",
    "AuxAnalog1",
    "AuxAnalog2",
    "AuxAnalog3",
    "AuxAnalog4",
    "AuxAnalog5",
    "AuxAnalog6",
    "AuxAnalog7",
    "AuxAnalog8",
    "LuaGauge1",
    "LuaGauge2",
    "LuaGauge3",
    "LuaGauge4",
    "LuaGauge5",
    "LuaGauge6",
    "LuaGauge7",
    "LuaGauge8",
    "AuxLinear1",
    "AuxLinear2",
    "AuxLinear3",
    "AuxLinear4",
    "AuxSpeed1",
    "AuxSpeed2",
];

/// The day the lists in LibreTune were last checked against the firmware.
pub const LISTS_CHECKED: NaiveDate = match NaiveDate::from_ymd_opt(2026, 12, 24) {
    Some(day) => day,
    None => panic!("a real day"),
};

/// From this day FOME's [`BY_NUMBER_OR_NAME`] take a sensor's name.
const SENSORS_BY_NAME: NaiveDate = match NaiveDate::from_ymd_opt(2025, 10, 30) {
    Some(day) => day,
    None => panic!("a real day"),
};

/// The functions that take a sensor's number on rusEFI, and its name on FOME.
const BY_NUMBER_OR_NAME: &[&str] = &["hasSensor", "getSensorRaw"];

/// Where an ECU's list comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LuaBasis {
    /// There is none: only the syntax can be checked.
    None,
    /// The firmware's own source, of the day this ECU's was built.
    Source(NaiveDate),
    /// The list in LibreTune, of [`LISTS_CHECKED`]. The ECU's version may
    /// have more or less.
    Bundled,
    /// Another firmware's, as a guide: this one's isn't public. What isn't
    /// in it may still exist, so nothing is called wrong for that.
    Guide(EcuType),
}

/// What an ECU's scripts can use.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LuaApi {
    pub ecu: EcuType,
    pub basis: LuaBasis,
    pub functions: Vec<LuaFunction>,
    /// The sensors, by the name `getSensor` and `Sensor.new` take.
    pub sensors: Vec<String>,
}

fn owned(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_string()).collect()
}

impl LuaApi {
    /// The list in LibreTune for this ECU.
    pub fn bundled(ecu: EcuType) -> Self {
        let (basis, functions, sensors) = match ecu {
            EcuType::FOME => (LuaBasis::Bundled, FOME_LUA.to_vec(), owned(FOME_SENSORS)),
            EcuType::RusEFI => (LuaBasis::Bundled, rusefi_lua(), owned(RUSEFI_SENSORS)),
            // It began as rusEFI, and its source isn't public.
            EcuType::EpicEFI => (
                LuaBasis::Guide(EcuType::RusEFI),
                rusefi_lua(),
                owned(RUSEFI_SENSORS),
            ),
            _ => (LuaBasis::None, Vec::new(), Vec::new()),
        };
        Self {
            ecu,
            basis,
            functions,
            sensors,
        }
    }

    /// The list for the version whose source has `names`: what LibreTune
    /// describes and the version has, then what it has besides.
    pub fn from_source(ecu: EcuType, names: &LuaNames, date: NaiveDate) -> Self {
        let mut functions = Self::bundled(ecu).functions;
        if ecu == EcuType::FOME && date < SENSORS_BY_NAME {
            // They took a number then, as rusEFI's still do.
            for theirs in rusefi_lua() {
                if BY_NUMBER_OR_NAME.contains(&&*theirs.name) {
                    functions.retain(|f| f.name != theirs.name);
                    functions.push(theirs);
                }
            }
        }
        // A script defines those itself: the source registers nothing.
        functions.retain(|f| f.group == DEFINES || names.functions.iter().any(|n| *n == *f.name));
        for name in &names.functions {
            if !functions.iter().any(|f| *f.name == **name) {
                functions.push(LuaFunction {
                    name: Cow::Owned(name.clone()),
                    call: Cow::Owned(format!("{name}(…)")),
                    group: NOT_DESCRIBED,
                    about: "Your firmware has this function, but LibreTune has no description \
                            of it yet.",
                    example: None,
                });
            }
        }
        Self {
            ecu,
            basis: LuaBasis::Source(date),
            functions,
            sensors: names.sensors.clone(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.functions.is_empty()
    }

    /// The function of this name.
    pub fn find(&self, name: &str) -> Option<&LuaFunction> {
        self.functions.iter().find(|f| f.name == name)
    }

    /// The firmware's classes, made with `X.new(…)`.
    pub fn classes(&self) -> impl Iterator<Item = &str> {
        self.functions
            .iter()
            .filter_map(|f| f.name.strip_suffix(".new"))
    }

    /// Whether a name that isn't in the list doesn't exist.
    pub fn is_whole(&self) -> bool {
        matches!(self.basis, LuaBasis::Source(_) | LuaBasis::Bundled)
    }

    /// Whether this function takes a sensor's name first. rusEFI's
    /// `hasSensor` and `getSensorRaw` take a number.
    pub fn takes_sensor(&self, function: &str) -> bool {
        match function {
            "getSensor" | "Sensor.new" => true,
            _ if BY_NUMBER_OR_NAME.contains(&function) => match self.basis {
                LuaBasis::Source(day) => self.ecu == EcuType::FOME && day >= SENSORS_BY_NAME,
                _ => self.ecu == EcuType::FOME,
            },
            _ => false,
        }
    }

    /// Where the list comes from, for the user.
    pub fn basis_text(&self) -> Option<String> {
        let ecu = self.ecu.display_name();
        match self.basis {
            LuaBasis::None => None,
            LuaBasis::Source(day) => Some(format!(
                "Read from {ecu}'s source of {}, the day your firmware was built.",
                day.format("%-d %b %Y")
            )),
            LuaBasis::Bundled => Some(format!(
                "LibreTune's list for {ecu}, of {}. Your version may differ.",
                LISTS_CHECKED.format("%-d %b %Y")
            )),
            LuaBasis::Guide(from) => Some(format!(
                "{}'s functions, as a guide: {ecu}'s own list isn't public, so some may differ.",
                from.display_name()
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{lua_group_note, rusefi_lua, LuaApi, LuaBasis, FOME_LUA, LUA_GROUPS};
    use crate::ini::EcuType;
    use crate::lua_source::LuaNames;
    use chrono::NaiveDate;
    use std::collections::HashSet;

    #[test]
    fn every_function_is_in_a_known_group_once() {
        for list in [FOME_LUA.to_vec(), rusefi_lua()] {
            let mut names = HashSet::new();
            for f in &list {
                assert!(LUA_GROUPS.contains(&f.group), "{} in {}", f.name, f.group);
                assert!(names.insert(f.name.clone()), "{} twice", f.name);
                assert!(!f.about.is_empty(), "{}", f.name);
                let called = f.name.rsplit([':', '.']).next().unwrap();
                assert!(f.call.contains(called), "{}: {}", f.name, f.call);
            }
        }
        assert_eq!(FOME_LUA.len(), 77, "FOME's list has 77");
        assert!(lua_group_note("Boost").is_some());
    }

    #[test]
    fn rusefi_has_its_own_and_its_own_meaning_of_shared_names() {
        let api = LuaApi::bundled(EcuType::RusEFI);
        let fome = LuaApi::bundled(EcuType::FOME);
        assert_eq!(
            api.find("hasSensor").unwrap().call,
            "hasSensor(index) → boolean"
        );
        assert_eq!(
            fome.find("hasSensor").unwrap().call,
            "hasSensor(name) → boolean"
        );
        assert!(api.find("startCrankingEngine").is_some());
        assert!(fome.find("startCrankingEngine").is_none());
        for only_fome in [
            "getChannel",
            "getCurrentGear",
            "setIdleAddRpm",
            "getPersistentValue",
        ] {
            assert!(api.find(only_fome).is_none(), "{only_fome}");
        }
        assert_eq!(
            api.classes().collect::<Vec<_>>(),
            [
                "Sensor",
                "Timer",
                "Pid",
                "IndustrialPid",
                "Biquad",
                "SignalDebounce"
            ]
        );
        assert!(!api.takes_sensor("hasSensor") && fome.takes_sensor("hasSensor"));
    }

    #[test]
    fn a_versions_own_names_decide_what_is_listed() {
        let names = LuaNames {
            functions: ["getSensor", "brandNew", "Timer.new", "Timer:reset"]
                .map(str::to_string)
                .to_vec(),
            sensors: vec!["Rpm".into()],
        };
        let day = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let api = LuaApi::from_source(EcuType::RusEFI, &names, day);
        let listed: Vec<_> = api.functions.iter().map(|f| &*f.name).collect();
        assert_eq!(
            listed,
            [
                "onTick",
                "onCanRx",
                "getSensor",
                "Timer.new",
                "Timer:reset",
                "brandNew"
            ]
        );
        assert_eq!(api.find("brandNew").unwrap().call, "brandNew(…)");
        assert_eq!(api.sensors, ["Rpm"]);
        assert!(api.is_whole());
        assert_eq!(
            api.basis_text().unwrap(),
            "Read from rusEFI's source of 1 Jun 2026, the day your firmware was built."
        );
    }

    #[test]
    fn an_older_fomes_sensors_go_by_number() {
        let names = LuaNames {
            functions: vec!["hasSensor".into()],
            sensors: vec!["Rpm".into()],
        };
        let on = |day| {
            LuaApi::from_source(
                EcuType::FOME,
                &names,
                NaiveDate::from_ymd_opt(2025, day, 3).unwrap(),
            )
        };
        assert!(!on(2).takes_sensor("hasSensor") && on(11).takes_sensor("hasSensor"));
        assert!(on(2).find("hasSensor").unwrap().call.contains("(index)"));
        assert!(on(11).find("hasSensor").unwrap().call.contains("(name)"));
    }

    #[test]
    fn epicefi_gets_rusefis_list_as_a_guide_and_speeduino_none() {
        let epic = LuaApi::bundled(EcuType::EpicEFI);
        assert_eq!(epic.basis, LuaBasis::Guide(EcuType::RusEFI));
        assert!(!epic.is_whole() && !epic.is_empty());
        assert!(epic.basis_text().unwrap().contains("may differ"));
        let none = LuaApi::bundled(EcuType::Speeduino);
        assert!(none.is_empty() && none.basis_text().is_none());
    }
}
