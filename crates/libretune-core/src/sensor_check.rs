//! The guide's sensor check: with the ignition on and the engine off, each
//! sensor has a reading anyone can predict (a cold engine is as warm as the
//! air, the manifold is at outside pressure), so a wrong sensor type or a
//! wiring fault shows before the engine is started.
//!
//! Channels are found by the names the firmwares give them; values are
//! judged in °C, kPa, %, V and rpm whatever the channel is in.

use serde::{Deserialize, Serialize};

/// What is checked, in the order it is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sensor {
    Coolant,
    Air,
    Manifold,
    Throttle,
    Battery,
    Speed,
}

impl Sensor {
    pub const ALL: [Self; 6] = [
        Self::Coolant,
        Self::Air,
        Self::Manifold,
        Self::Throttle,
        Self::Battery,
        Self::Speed,
    ];

    /// The channel names firmwares use for it, most telling first
    /// (compared without case).
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Coolant => &["coolant", "clt", "coolantTemperature", "cltValue"],
            Self::Air => &["iat", "intake", "mat", "intakeTemp", "airTemp", "iatValue"],
            Self::Manifold => &["map", "MAPValue", "mapFast"],
            Self::Throttle => &["tps", "TPSValue", "throttle"],
            Self::Battery => &["batteryVoltage", "VBatt", "battery", "vbat"],
            Self::Speed => &["rpm", "RPMValue"],
        }
    }

    /// Its channel among `channels`, if the ECU sends one.
    pub fn channel<'a>(self, channels: impl Iterator<Item = &'a str> + Clone) -> Option<&'a str> {
        self.names()
            .iter()
            .find_map(|name| channels.clone().find(|c| c.eq_ignore_ascii_case(name)))
    }

    /// `value`, given in `units`, in what [`check`] judges by.
    pub fn canonical(self, value: f64, units: &str) -> f64 {
        let u = units.trim().to_ascii_lowercase();
        match self {
            Self::Coolant | Self::Air if u.ends_with('f') => (value - 32.0) / 1.8,
            Self::Coolant | Self::Air if u.ends_with('k') => value - 273.15,
            Self::Manifold if u.starts_with("psi") => value * 6.894_757,
            Self::Manifold if u == "bar" => value * 100.0,
            _ => value,
        }
    }
}

/// What a reading says about its sensor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// As it should be.
    Good,
    /// Could be right; the reason says when.
    Look(Reason),
    /// Can't be right with the engine off.
    Wrong(Reason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// The coolant is warm: right only if the engine ran lately.
    WarmEngine,
    /// A cold engine should be as warm as the air.
    ApartFromAir,
    /// At the end of the sensor's range: not connected, or shorted.
    EndOfRange,
    /// Not a temperature the air has.
    NotAirTemperature,
    /// Not the pressure outside.
    NotOutsidePressure,
    /// The throttle isn't at 0 % closed.
    NotClosed,
    /// The battery is low.
    LowBattery,
    /// Charging: the engine is running, or a charger is on.
    Charging,
    /// The engine turns, or the trigger picks up noise.
    Turning,
}

/// Judge `sensor` reading `value` (canonical units, [`Sensor::canonical`]),
/// with the air temperature when there is one. `turning`: the engine runs,
/// so what only holds with it off isn't held against a sensor.
pub fn check(sensor: Sensor, value: f64, air: Option<f64>, turning: bool) -> Verdict {
    use Reason::*;
    use Verdict::*;
    if !value.is_finite() {
        return Wrong(EndOfRange);
    }
    match sensor {
        Sensor::Coolant if !(-35.0..=130.0).contains(&value) => Wrong(EndOfRange),
        Sensor::Coolant => match air {
            Some(a) if (value - a).abs() <= 12.0 => Good,
            _ if turning => Good,
            // Warmer than the air: an engine that ran today, or the wrong
            // sensor type. Colder than the air is never the engine.
            _ if value > 45.0 => Look(WarmEngine),
            Some(_) => Look(ApartFromAir),
            None => Good,
        },
        Sensor::Air if !(-35.0..=110.0).contains(&value) => Wrong(EndOfRange),
        Sensor::Air if !(-25.0..=55.0).contains(&value) => Look(NotAirTemperature),
        Sensor::Manifold | Sensor::Throttle | Sensor::Battery if turning => Look(Turning),
        // About 100 kPa at sea level, 70 at 3000 m.
        Sensor::Manifold if !(60.0..=108.0).contains(&value) => Wrong(NotOutsidePressure),
        Sensor::Throttle if !(-2.0..=4.0).contains(&value) => Look(NotClosed),
        Sensor::Battery if value < 11.5 => Look(LowBattery),
        Sensor::Battery if value > 13.4 => Look(Charging),
        Sensor::Speed if value.abs() >= 1.0 => Look(Turning),
        _ => Good,
    }
}

/// The throttle, pressed to the floor, should have read at least this much.
pub const WIDE_OPEN: f64 = 95.0;

#[cfg(test)]
mod tests {
    use super::{check, Reason, Sensor, Verdict};

    #[test]
    fn each_firmwares_channels_are_found() {
        let speeduino = [
            "secl",
            "map",
            "iat",
            "coolant",
            "batteryVoltage",
            "tps",
            "rpm",
        ];
        let rusefi = [
            "RPMValue", "coolant", "intake", "MAPValue", "TPSValue", "VBatt",
        ];
        for channels in [&speeduino[..], &rusefi[..]] {
            for s in Sensor::ALL {
                assert!(s.channel(channels.iter().copied()).is_some(), "{s:?}");
            }
        }
        assert_eq!(Sensor::Air.channel(["rpm"].into_iter()), None);
    }

    #[test]
    fn fahrenheit_kelvin_and_psi_are_judged_too() {
        assert!((Sensor::Coolant.canonical(68.0, "°F") - 20.0).abs() < 0.01);
        assert!((Sensor::Coolant.canonical(293.15, "K") - 20.0).abs() < 0.01);
        assert!((Sensor::Manifold.canonical(14.7, "psi") - 101.35).abs() < 0.1);
        assert_eq!(Sensor::Coolant.canonical(20.0, "deg C"), 20.0);
    }

    #[test]
    fn a_cold_engine_is_as_warm_as_the_air() {
        use Verdict::*;
        assert_eq!(check(Sensor::Coolant, 19.0, Some(17.0), false), Good);
        assert_eq!(
            check(Sensor::Coolant, 40.0, Some(17.0), false),
            Look(Reason::ApartFromAir)
        );
        assert_eq!(
            check(Sensor::Coolant, 80.0, Some(25.0), false),
            Look(Reason::WarmEngine)
        );
        assert_eq!(
            check(Sensor::Coolant, -40.0, Some(17.0), false),
            Wrong(Reason::EndOfRange)
        );
    }

    #[test]
    fn the_rest_with_the_engine_off() {
        use Verdict::*;
        assert_eq!(check(Sensor::Air, 17.0, None, false), Good);
        assert_eq!(check(Sensor::Manifold, 100.0, None, false), Good);
        assert_eq!(check(Sensor::Manifold, 84.0, None, false), Good);
        assert_eq!(
            check(Sensor::Manifold, 34.0, None, false),
            Wrong(Reason::NotOutsidePressure)
        );
        assert_eq!(check(Sensor::Throttle, 0.5, None, false), Good);
        assert_eq!(
            check(Sensor::Throttle, 14.0, None, false),
            Look(Reason::NotClosed)
        );
        assert_eq!(check(Sensor::Battery, 12.4, None, false), Good);
        assert_eq!(
            check(Sensor::Battery, 14.1, None, false),
            Look(Reason::Charging)
        );
        assert_eq!(check(Sensor::Speed, 0.0, None, false), Good);
        assert_eq!(
            check(Sensor::Speed, 850.0, None, false),
            Look(Reason::Turning)
        );
        // Running, only the sensors' ends of range still tell.
        assert_eq!(check(Sensor::Coolant, 80.0, Some(25.0), true), Good);
        assert_eq!(
            check(Sensor::Manifold, 34.0, None, true),
            Look(Reason::Turning)
        );
        assert_eq!(
            check(Sensor::Battery, f64::NAN, None, false),
            Wrong(Reason::EndOfRange)
        );
    }
}
