//! The Lua functions a FOME ECU's scripts can call, for the Lua tab's
//! reference and the assistant.
//!
//! The names, arguments and return types are FOME's, checked against the
//! Lua definitions proposed for its firmware (FOME-Tech/fome-fw#888, which
//! may move to FOME's wiki instead) and its `lua_hooks.cpp`; what each does
//! is said here in LibreTune's own words. rusEFI and epicEFI scripts share
//! much of it, but their firmware isn't checked against this list, so it is
//! offered for FOME only.

use serde::Serialize;

/// One function, or a method of one of the firmware's classes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LuaFunction {
    /// "getSensor", "Timer.new", "Timer:reset".
    pub name: &'static str,
    /// How it's called and what it gives back: "getSensor(name) → number | nil".
    pub call: &'static str,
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
    "Pedals, A/C and fan",
    "Vehicle",
    "Firmware state",
    "CAN",
    "Utilities",
];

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
        name,
        call,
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
        name,
        call,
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

/// What a Lua script can use on this ECU: the reference for FOME, none
/// (yet) for the others.
pub fn lua_reference(ecu: crate::ini::EcuType) -> &'static [LuaFunction] {
    match ecu {
        crate::ini::EcuType::FOME => FOME_LUA,
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::{lua_group_note, FOME_LUA, LUA_GROUPS};
    use std::collections::HashSet;

    #[test]
    fn every_function_is_in_a_known_group_once() {
        let mut names = HashSet::new();
        for f in FOME_LUA {
            assert!(LUA_GROUPS.contains(&f.group), "{} in {}", f.name, f.group);
            assert!(names.insert(f.name), "{} twice", f.name);
            assert!(!f.about.is_empty(), "{}", f.name);
            let called = f.name.rsplit([':', '.']).next().unwrap();
            assert!(f.call.contains(called), "{}: {}", f.name, f.call);
        }
        assert_eq!(FOME_LUA.len(), 77, "FOME's list has 77");
        assert!(lua_group_note("Boost").is_some());
    }
}
