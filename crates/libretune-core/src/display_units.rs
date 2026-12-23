//! The units values are shown in, whatever units the ECU definition uses.
//!
//! An INI gives each gauge and channel a unit string ("C", "kPa", "AFR").
//! [`UnitPrefs::conversion`] recognises those strings exactly (so "deg" of
//! timing or "sec" never pass for a temperature) and returns the linear map
//! from the INI's unit to the preferred one. Every conversion here is linear,
//! so the same [`Conversion`] serves a value and a gauge's limits alike.
//!
//! Serialized with the keys and values the AI assistant reads for its unit
//! hints (`temperature: "C"`, `pressure: "kPa"`, `afr: "Lambda"`,
//! `fuel_type: "gasoline"`), plus `speed`.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Temperature {
    #[default]
    #[serde(rename = "C")]
    Celsius,
    #[serde(rename = "F")]
    Fahrenheit,
    #[serde(rename = "K")]
    Kelvin,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Pressure {
    #[default]
    #[serde(rename = "kPa")]
    Kpa,
    #[serde(rename = "PSI")]
    Psi,
    #[serde(rename = "bar")]
    Bar,
    #[serde(rename = "inHg")]
    InHg,
}

/// Air-fuel mixture: as a ratio, or as lambda (1.0 = stoichiometric).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Mixture {
    #[default]
    #[serde(rename = "AFR")]
    Afr,
    #[serde(rename = "Lambda")]
    Lambda,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Speed {
    #[default]
    #[serde(rename = "km/h")]
    Kmh,
    #[serde(rename = "mph")]
    Mph,
}

/// The fuel, for converting between AFR and lambda.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Fuel {
    #[default]
    Gasoline,
    E85,
    Ethanol,
    Methanol,
    Diesel,
}

impl Fuel {
    pub const ALL: [Fuel; 5] = [
        Fuel::Gasoline,
        Fuel::E85,
        Fuel::Ethanol,
        Fuel::Methanol,
        Fuel::Diesel,
    ];

    /// The stoichiometric air-fuel ratio.
    pub fn stoich(self) -> f64 {
        match self {
            Fuel::Gasoline => 14.7,
            Fuel::E85 => 9.8,
            Fuel::Ethanol => 9.0,
            Fuel::Methanol => 6.4,
            Fuel::Diesel => 14.5,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Fuel::Gasoline => "Gasoline",
            Fuel::E85 => "E85",
            Fuel::Ethanol => "Ethanol",
            Fuel::Methanol => "Methanol",
            Fuel::Diesel => "Diesel",
        }
    }
}

/// The units the user wants to see.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UnitPrefs {
    pub temperature: Temperature,
    pub pressure: Pressure,
    #[serde(rename = "afr")]
    pub mixture: Mixture,
    pub speed: Speed,
    #[serde(rename = "fuel_type")]
    pub fuel: Fuel,
}

/// A named set of units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Preset {
    /// °C, kPa, km/h.
    Metric,
    /// °F, PSI, mph.
    Imperial,
}

impl UnitPrefs {
    pub fn metric() -> Self {
        Self::default()
    }

    pub fn imperial() -> Self {
        Self {
            temperature: Temperature::Fahrenheit,
            pressure: Pressure::Psi,
            speed: Speed::Mph,
            ..Self::default()
        }
    }

    /// The preset these units match, or `None` for a custom mix. Mixture and
    /// fuel are left out: both presets show AFR, and the fuel isn't a unit.
    pub fn preset(&self) -> Option<Preset> {
        let same = |p: UnitPrefs| {
            (self.temperature, self.pressure, self.speed) == (p.temperature, p.pressure, p.speed)
        };
        if same(Self::metric()) {
            Some(Preset::Metric)
        } else if same(Self::imperial()) {
            Some(Preset::Imperial)
        } else {
            None
        }
    }

    /// These units switched to `preset`, keeping the mixture and fuel.
    pub fn with_preset(self, preset: Preset) -> Self {
        let p = match preset {
            Preset::Metric => Self::metric(),
            Preset::Imperial => Self::imperial(),
        };
        Self {
            temperature: p.temperature,
            pressure: p.pressure,
            speed: p.speed,
            ..self
        }
    }

    /// How to show a value whose INI unit is `units`: `None` when it is
    /// already in the preferred unit, or not a unit this knows.
    pub fn conversion(&self, units: &str) -> Option<Conversion> {
        match Quantity::parse(units)? {
            Quantity::Temperature(from) if from != self.temperature => {
                // Through Celsius: c = a·v + b, then out of it.
                let (a, b) = match from {
                    Temperature::Celsius => (1.0, 0.0),
                    Temperature::Fahrenheit => (5.0 / 9.0, -32.0 * 5.0 / 9.0),
                    Temperature::Kelvin => (1.0, -273.15),
                };
                let (c, d, units) = match self.temperature {
                    Temperature::Celsius => (1.0, 0.0, "°C"),
                    Temperature::Fahrenheit => (9.0 / 5.0, 32.0, "°F"),
                    Temperature::Kelvin => (1.0, 273.15, "K"),
                };
                Some(Conversion::new(c * a, c * b + d, units))
            }
            Quantity::Pressure(from) if from != self.pressure => {
                let to = self.pressure;
                let units = match to {
                    Pressure::Kpa => "kPa",
                    Pressure::Psi => "PSI",
                    Pressure::Bar => "bar",
                    Pressure::InHg => "inHg",
                };
                Some(Conversion::new(kpa_per(from) / kpa_per(to), 0.0, units))
            }
            Quantity::Mixture(from) if from != self.mixture => {
                let stoich = self.fuel.stoich();
                Some(match from {
                    Mixture::Afr => Conversion::new(1.0 / stoich, 0.0, "λ"),
                    Mixture::Lambda => Conversion::new(stoich, 0.0, "AFR"),
                })
            }
            Quantity::Speed(from) if from != self.speed => Some(match from {
                Speed::Kmh => Conversion::new(1.0 / KM_PER_MILE, 0.0, "mph"),
                Speed::Mph => Conversion::new(KM_PER_MILE, 0.0, "km/h"),
            }),
            _ => None,
        }
    }
}

const KM_PER_MILE: f64 = 1.609_344;

/// kPa in one of `p`.
fn kpa_per(p: Pressure) -> f64 {
    match p {
        Pressure::Kpa => 1.0,
        Pressure::Psi => 6.894_757,
        Pressure::Bar => 100.0,
        Pressure::InHg => 3.386_389,
    }
}

/// A value in the INI's unit → the same value in the preferred unit:
/// `value · scale + offset`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Conversion {
    pub scale: f64,
    pub offset: f64,
    /// The preferred unit's label ("°F", "λ").
    pub units: &'static str,
    /// Decimal places to add (or, negative, drop) to keep the same
    /// precision: AFR 14.7 is λ 1.00, 100 kPa is 14.5 PSI or 1.00 bar.
    pub extra_digits: i8,
}

impl Conversion {
    /// The decimals follow the scale's order of magnitude: a unit about ten
    /// times bigger needs one more.
    fn new(scale: f64, offset: f64, units: &'static str) -> Self {
        Self {
            scale,
            offset,
            units,
            extra_digits: (-scale.abs().log10()).round() as i8,
        }
    }

    pub fn apply(&self, value: f64) -> f64 {
        value * self.scale + self.offset
    }

    /// The inverse of [`Conversion::apply`]: a value typed in the preferred
    /// unit back into the INI's.
    pub fn unapply(&self, value: f64) -> f64 {
        (value - self.offset) / self.scale
    }

    /// `digits` decimals in the INI's unit → decimals for the converted value.
    pub fn digits(&self, digits: u8) -> u8 {
        (i16::from(digits) + i16::from(self.extra_digits)).clamp(0, 4) as u8
    }
}

/// What an INI unit string measures, and in which unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quantity {
    Temperature(Temperature),
    Pressure(Pressure),
    Mixture(Mixture),
    Speed(Speed),
}

impl Quantity {
    /// The unit's standard label ("°C", "km/h", "λ"), whatever spelling the
    /// INI used.
    pub fn label(self) -> &'static str {
        match self {
            Quantity::Temperature(Temperature::Celsius) => "°C",
            Quantity::Temperature(Temperature::Fahrenheit) => "°F",
            Quantity::Temperature(Temperature::Kelvin) => "K",
            Quantity::Pressure(Pressure::Kpa) => "kPa",
            Quantity::Pressure(Pressure::Psi) => "PSI",
            Quantity::Pressure(Pressure::Bar) => "bar",
            Quantity::Pressure(Pressure::InHg) => "inHg",
            Quantity::Mixture(Mixture::Afr) => "AFR",
            Quantity::Mixture(Mixture::Lambda) => "λ",
            Quantity::Speed(Speed::Kmh) => "km/h",
            Quantity::Speed(Speed::Mph) => "mph",
        }
    }

    /// Recognises a unit string as INIs write it. Exact matches only (after
    /// trimming; case is ignored except for the one-letter temperatures), so
    /// "deg" (timing), "sec", "mbar" or "kg/h" are never mistaken.
    pub fn parse(units: &str) -> Option<Self> {
        let u = units.trim();
        let lower = u.to_lowercase();
        let compact: String = lower.chars().filter(|c| !c.is_whitespace()).collect();
        Some(match u {
            // rusEFI-family INIs write "*C" for the degree sign.
            "C" | "°C" | "ºC" | "*C" => Quantity::Temperature(Temperature::Celsius),
            "F" | "°F" | "ºF" | "*F" => Quantity::Temperature(Temperature::Fahrenheit),
            "K" => Quantity::Temperature(Temperature::Kelvin),
            _ => match compact.as_str() {
                "degc" | "celsius" => Quantity::Temperature(Temperature::Celsius),
                "degf" | "fahrenheit" => Quantity::Temperature(Temperature::Fahrenheit),
                "kelvin" => Quantity::Temperature(Temperature::Kelvin),
                "kpa" => Quantity::Pressure(Pressure::Kpa),
                "psi" => Quantity::Pressure(Pressure::Psi),
                "bar" => Quantity::Pressure(Pressure::Bar),
                "inhg" => Quantity::Pressure(Pressure::InHg),
                "afr" | "a/f" => Quantity::Mixture(Mixture::Afr),
                "lambda" | "λ" => Quantity::Mixture(Mixture::Lambda),
                "km/h" | "kmh" | "kph" => Quantity::Speed(Speed::Kmh),
                "mph" => Quantity::Speed(Speed::Mph),
                _ => return None,
            },
        })
    }
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_star_stands_for_the_degree_sign() {
        assert_eq!(
            Quantity::parse("*C"),
            Some(Quantity::Temperature(Temperature::Celsius))
        );
        assert_eq!(
            Quantity::parse("*F"),
            Some(Quantity::Temperature(Temperature::Fahrenheit))
        );
        assert_eq!(Quantity::parse("*"), None);
    }
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-6
    }

    fn shown(prefs: UnitPrefs, value: f64, units: &str) -> (f64, &'static str) {
        let c = prefs.conversion(units).expect("a conversion");
        (c.apply(value), c.units)
    }

    #[test]
    fn a_converted_value_typed_back_lands_on_the_ini_value() {
        let prefs = UnitPrefs::imperial();
        for (value, units) in [(90.0, "C"), (100.0, "kPa"), (14.7, "AFR")] {
            if let Some(c) = prefs.conversion(units) {
                assert!(close(c.unapply(c.apply(value)), value), "{units}");
            }
        }
        let f = prefs.conversion("C").expect("°F");
        assert!(close(f.unapply(212.0), 100.0));
    }

    #[test]
    fn unit_strings_are_matched_exactly() {
        use Quantity as Q;
        assert_eq!(Q::parse(" C "), Some(Q::Temperature(Temperature::Celsius)));
        assert_eq!(
            Q::parse("deg C"),
            Some(Q::Temperature(Temperature::Celsius))
        );
        assert_eq!(
            Q::parse("°F"),
            Some(Q::Temperature(Temperature::Fahrenheit))
        );
        assert_eq!(Q::parse("KPA"), Some(Q::Pressure(Pressure::Kpa)));
        assert_eq!(Q::parse("kmh"), Some(Q::Speed(Speed::Kmh)));
        assert_eq!(Q::parse("λ"), Some(Q::Mixture(Mixture::Lambda)));
        assert_eq!(Q::parse("deg C").map(Q::label), Some("°C"));
        assert_eq!(Q::parse("kph").map(Q::label), Some("km/h"));
        // Timing degrees, time, millibar, mass flow, lowercase letters.
        for not in [
            "deg", "degrees", "sec", "mSec", "mbar", "kg/h", "c", "k", "", "%",
        ] {
            assert_eq!(Q::parse(not), None, "{not:?}");
        }
    }

    #[test]
    fn temperatures_convert_both_ways_and_to_kelvin() {
        let f = UnitPrefs::imperial();
        assert!(close(shown(f, 100.0, "C").0, 212.0));
        assert_eq!(shown(f, 100.0, "C").1, "°F");
        assert!(close(shown(UnitPrefs::metric(), 212.0, "°F").0, 100.0));
        let k = UnitPrefs {
            temperature: Temperature::Kelvin,
            ..UnitPrefs::default()
        };
        assert!(close(shown(k, 32.0, "F").0, 273.15));
        // Already in the preferred unit: nothing to do.
        assert_eq!(UnitPrefs::metric().conversion("C"), None);
    }

    #[test]
    fn pressures_convert_through_kpa() {
        let psi = UnitPrefs::imperial();
        assert!((shown(psi, 100.0, "kPa").0 - 14.5038).abs() < 1e-3);
        assert_eq!(psi.conversion("kPa").unwrap().digits(0), 1);
        assert_eq!(UnitPrefs::metric().conversion("PSI").unwrap().digits(1), 0);
        let bar = UnitPrefs {
            pressure: Pressure::Bar,
            ..UnitPrefs::default()
        };
        let c = bar.conversion("kPa").unwrap();
        assert!(close(c.apply(250.0), 2.5));
        assert_eq!(c.digits(0), 2);
        let inhg = UnitPrefs {
            pressure: Pressure::InHg,
            ..UnitPrefs::default()
        };
        assert!((shown(inhg, 1.0, "bar").0 - 29.53).abs() < 1e-2);
    }

    #[test]
    fn mixture_uses_the_fuels_stoich_ratio() {
        let lambda = UnitPrefs {
            mixture: Mixture::Lambda,
            fuel: Fuel::E85,
            ..UnitPrefs::default()
        };
        let c = lambda.conversion("AFR").unwrap();
        assert!(close(c.apply(9.8), 1.0));
        assert_eq!((c.units, c.digits(1)), ("λ", 2));
        assert!(close(shown(UnitPrefs::metric(), 1.0, "lambda").0, 14.7));
    }

    #[test]
    fn speeds_convert() {
        assert!((shown(UnitPrefs::imperial(), 100.0, "km/h").0 - 62.137).abs() < 1e-3);
    }

    #[test]
    fn presets_are_recognised_and_keep_the_mixture() {
        assert_eq!(UnitPrefs::metric().preset(), Some(Preset::Metric));
        assert_eq!(UnitPrefs::imperial().preset(), Some(Preset::Imperial));
        let custom = UnitPrefs {
            pressure: Pressure::Bar,
            ..UnitPrefs::default()
        };
        assert_eq!(custom.preset(), None);
        let lambda = UnitPrefs {
            mixture: Mixture::Lambda,
            ..UnitPrefs::default()
        };
        let switched = lambda.with_preset(Preset::Imperial);
        assert_eq!(switched.preset(), Some(Preset::Imperial));
        assert_eq!(switched.mixture, Mixture::Lambda);
    }

    #[test]
    fn saved_with_the_keys_the_assistant_reads() {
        let json = serde_json::to_value(UnitPrefs::imperial()).unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "temperature": "F", "pressure": "PSI", "afr": "AFR",
                "speed": "mph", "fuel_type": "gasoline"
            })
        );
        let partial: UnitPrefs = serde_json::from_str(r#"{"pressure":"bar"}"#).unwrap();
        assert_eq!(partial.pressure, Pressure::Bar);
        assert_eq!(partial.temperature, Temperature::Celsius);
    }
}
