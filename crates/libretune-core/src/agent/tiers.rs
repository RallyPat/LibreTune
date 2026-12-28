//! Constant safety tiering.
//!
//! [`Constant::min`] / [`Constant::max`] guarantee a value is *storable*, but
//! they cannot tell whether a storable-but-wrong value is *dangerous* (e.g.
//! re-assigning a coil output to a pin shared with the crank trigger can
//! damage hardware or prevent a restart). This module classifies constants by
//! safety tier so the AI assistant (and any other automation) can flag risky
//! configuration changes for explicit confirmation.
//!
//! [`setting_safety_tier`] judges a constant by everything the definition says
//! about it: what kind of value it is, its units, and the words on the pages
//! that show it. [`constant_safety_tier`] has only the name to go by. Both
//! err on the dangerous side: a false alarm costs a click, a miss can cost
//! an engine.
//!
//! [`Constant::min`]: crate::ini::Constant::min
//! [`Constant::max`]: crate::ini::Constant::max

use crate::ini::{Constant, DataType, DialogComponent, EcuDefinition, MenuItem, Shape};
use serde::{Deserialize, Serialize};

/// How risky it is to change a given constant.
///
/// Ordered from least to most restrictive. The AI assistant surfaces the tier
/// on every proposed [`crate::action_scripting::Action::ConstantChange`] and
/// gates dangerous ones behind an explicit per-item confirmation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ConstantSafetyTier {
    /// Benign runtime/comfort setting (e.g. display units, gauge config).
    /// No engine-behavior impact.
    Safe,
    /// Affects engine calibration (fuel, ignition, idle, boost targets) but
    /// is reversible and bounded by `min`/`max`. Review recommended. This is
    /// also the default tier for unknown constants — anything not clearly
    /// safe is never silently applied.
    #[default]
    Caution,
    /// Can alter engine behavior in ways that `min`/`max` cannot protect
    /// against: I/O pin assignment, trigger/decoder config, output inversion,
    /// rev/boost limits set to extreme values. Requires explicit confirmation.
    Dangerous,
}

/// Substrings (lowercased) that mark a constant as [`ConstantSafetyTier::Dangerous`],
/// keyed by ECU family signature prefix. Matched against the constant *name*.
///
/// This is deliberately conservative: false positives (flagging a safe
/// constant) only cost the user a confirmation click, while false negatives
/// (treating a dangerous constant as safe) can brick hardware.
fn dangerous_name_substrings() -> Vec<&'static str> {
    // These keywords are common across Speeduino / rusEFI / FOME / epicEFI /
    // MegaSquirt INIs. ECU-family-specific overrides can be added later
    // without changing the public API.
    vec![
        // Output / pin assignment
        "outputpin",
        "outputpinnumber",
        "pin",
        "inversion",
        "invert",
        // Trigger / decoder
        "triggertype",
        "triggerpattern",
        "triggerspeed",
        "decoder",
        "primarytrigger",
        "secondarytrigger",
        // Hardware protection limits
        "boostcut",
        "overboost",
        "maxrpm",
        "revlimit",
        "hardrevlimit",
        "maxduty",
        // Injection / ignition hardware
        "injopen",
        "ignfire",
        "coilcharge",
        // Cranking / startup safety
        "crankingpwm",
        "fuelprime",
    ]
}

/// Substrings that mark a constant as [`ConstantSafetyTier::Safe`].
fn safe_name_substrings() -> Vec<&'static str> {
    vec![
        // Display / UI
        "units",
        "display",
        "language",
        // Communication-only
        "baud",
        "bluetooth",
    ]
}

/// Classify a constant by name into a safety tier.
///
/// The classification is heuristic (name-substring based) and conservative:
/// anything not clearly safe is treated as [`ConstantSafetyTier::Caution`],
/// and anything matching a hardware-affecting keyword is
/// [`ConstantSafetyTier::Dangerous`]. Dangerous wins over safe if both match.
///
/// Where the definition is at hand, use [`setting_safety_tier`] instead.
pub fn constant_safety_tier(constant_name: &str) -> ConstantSafetyTier {
    let lname = constant_name.to_lowercase();

    // Dangerous takes precedence: if a name looks hardware-affecting at all,
    // treat it as dangerous regardless of whether it also matched "safe".
    for needle in dangerous_name_substrings() {
        if lname.contains(needle) {
            return ConstantSafetyTier::Dangerous;
        }
    }
    for needle in safe_name_substrings() {
        if lname.contains(needle) {
            return ConstantSafetyTier::Safe;
        }
    }
    ConstantSafetyTier::Caution
}

/// Starts of words that mark a setting as dangerous wherever the definition
/// uses them: in its name, its label, or the title of the page it is on.
const DANGEROUS_WORDS: &[&str] = &[
    // Wiring
    "pin",
    "gpio",
    "output",
    "relay",
    "pump",
    "fan",
    "starter",
    "invert",
    "inversion",
    "polarity",
    "edge",
    "solenoid",
    "stepper",
    "alternator",
    "pwm",
    "duty",
    "address",
    // Where the engine is, and what it is
    "trig",
    "tooth",
    "teeth",
    "decoder",
    "crank",
    "cam",
    "sync",
    "vvt",
    "angle",
    "cylinder",
    "firing",
    "stroke",
    "displacement",
    "flow",
    "stoich",
    // What keeps it in one piece
    "limit",
    "lim",
    "cut",
    "protect",
    "safety",
    "max",
    "redline",
    "shutdown",
    "oil",
    "knock",
    "dwell",
    "coil",
    "dead",
    "opening",
    "warn",
    "error",
    // What pushes it
    "boost",
    "wastegate",
    "overboost",
    "launch",
    "flat",
    "antilag",
    "als",
    "nitrous",
    "torque",
    "throttle",
    "etb",
    "pedal",
    // What the readings mean
    "calibrat",
    "sensor",
    "divider",
];

/// Whether `text` has a word (camelCase and snake_case names included)
/// starting with one of [`DANGEROUS_WORDS`].
fn sounds_dangerous(text: &str) -> bool {
    let mut words: Vec<String> = Vec::new();
    let mut last = ' ';
    for c in text.chars() {
        if c.is_alphabetic() {
            if !last.is_alphabetic() || (c.is_uppercase() && last.is_lowercase()) {
                words.push(String::new());
            }
            if let Some(word) = words.last_mut() {
                word.extend(c.to_lowercase());
            }
        }
        last = c;
    }
    words
        .iter()
        .any(|w| DANGEROUS_WORDS.iter().any(|d| w.starts_with(d)))
}

/// An angle, such as a fixed timing: "deg", "degrees BTDC", "°". Not a
/// temperature ("deg C", "°F").
fn is_angle(units: &str) -> bool {
    let units = units.to_lowercase();
    let units = units.trim();
    let Some(rest) = ["degrees", "degree", "deg", "°"]
        .iter()
        .find_map(|d| units.strip_prefix(d))
    else {
        return false;
    };
    !matches!(
        rest.trim_start_matches([' ', '.', '°']).chars().next(),
        Some('c' | 'f' | 'k')
    )
}

/// The words the definition shows a constant under: its label on each page,
/// and what that page is called. A page with no title goes by the pages it
/// is part of. Empty if no page has it.
fn shown_as(def: &EcuDefinition, name: &str) -> Vec<String> {
    // Built-in panels aren't in the definition's dialogs; it only names them.
    let built_in: Vec<_> = def
        .dialogs
        .values()
        .flat_map(|d| &d.components)
        .filter_map(|c| match c {
            DialogComponent::Panel { name, .. } if !def.dialogs.contains_key(name) => {
                def.std_panel_definition(name)
            }
            _ => None,
        })
        .collect();
    let pages = || def.dialogs.values().chain(&built_in);

    let mut words = Vec::new();
    let mut open: Vec<&str> = Vec::new();
    for page in pages() {
        for component in &page.components {
            match component {
                DialogComponent::Field { label, name: n, .. }
                | DialogComponent::Checkbox { label, name: n, .. }
                | DialogComponent::Slider { label, name: n, .. }
                    if n == name =>
                {
                    words.push(label.clone());
                    open.push(&page.name);
                }
                _ => {}
            }
        }
    }
    let mut seen: Vec<&str> = Vec::new();
    while let Some(at) = open.pop() {
        if seen.contains(&at) {
            continue;
        }
        seen.push(at);
        let mut titles: Vec<String> = pages()
            .filter(|p| p.name == at)
            .map(|p| p.title.clone())
            .collect();
        for menu in &def.menus {
            menu_labels(&menu.items, at, &mut titles);
        }
        titles.retain(|t| !t.trim().is_empty());
        if titles.is_empty() {
            open.extend(
                pages()
                    .filter(|p| holds_panel(&p.components, at))
                    .map(|p| p.name.as_str()),
            );
        }
        words.extend(titles);
    }
    words
}

fn holds_panel(components: &[DialogComponent], panel: &str) -> bool {
    components
        .iter()
        .any(|c| matches!(c, DialogComponent::Panel { name, .. } if name == panel))
}

/// The labels of the menu items that open `page`.
fn menu_labels(items: &[MenuItem], page: &str, out: &mut Vec<String>) {
    for item in items {
        match item {
            MenuItem::Dialog { label, target, .. } if target == page => out.push(label.clone()),
            MenuItem::SubMenu { items, .. } => menu_labels(items, page, out),
            _ => {}
        }
    }
}

/// Classify a constant by what the definition says about it.
///
/// Dangerous is: a choice or a switch (the change limits can't soften it, and
/// the next option may be another trigger or pin), an angle, an electrical value,
/// anything the ECU must restart for, anything the definition calls by a dangerous word, and
/// anything no page shows, because then nobody can say what it does.
pub fn setting_safety_tier(def: &EcuDefinition, name: &str) -> ConstantSafetyTier {
    let Some(constant) = def.constants.get(name) else {
        return ConstantSafetyTier::Dangerous;
    };
    let by_name = constant_safety_tier(name);
    // A PC variable never reaches the ECU.
    if by_name == ConstantSafetyTier::Dangerous || constant.is_pc_variable {
        return by_name;
    }
    let shown = shown_as(def, name);
    let dangerous = !is_plain_number(constant)
        || is_angle(&constant.units)
        || is_electrical(&constant.units)
        || def.requires_power_cycle.iter().any(|n| n == name)
        || shown.is_empty()
        || sounds_dangerous(name)
        || constant.label.as_deref().is_some_and(sounds_dangerous)
        || shown.iter().any(|text| sounds_dangerous(text));
    if dangerous {
        ConstantSafetyTier::Dangerous
    } else {
        by_name
    }
}

/// Volts, ohms or hertz: how something is wired or read, not how it's tuned.
fn is_electrical(units: &str) -> bool {
    let units = units.trim().to_lowercase();
    units == "v"
        || ["volt", "ohm", "hz", "hertz"]
            .iter()
            .any(|u| units.starts_with(u))
}

fn is_plain_number(constant: &Constant) -> bool {
    constant.shape == Shape::Scalar
        && !matches!(constant.data_type, DataType::Bits | DataType::String)
}

#[cfg(test)]
mod tests {
    use super::*;

    const INI: &str = r#"
[MegaTune]
signature = "tier test"

[Constants]
page = 1
pageSize = 32
TrigAng = scalar, S16, 0, "deg", 1, 0, -360, 360, 0
SoftLimitRpm = scalar, U08, 2, "rpm", 100, 0, 0, 25500, 0
sparkMode = bits, U08, 3, [0:1], "Wasted", "Single", "Rotary", "INVALID"
idleTaper = scalar, U08, 4, "s", 0.1, 0, 0, 25, 1
taeTime = scalar, U08, 5, "ms", 10, 0, 0, 2550, 0
flowRate = scalar, U08, 6, "cc/min", 10, 0, 0, 2550, 0
canFlag = scalar, U08, 7, "", 1, 0, 0, 255, 0
pullUp = scalar, U08, 11, "Ohm", 10, 0, 0, 2550, 0
hidden = scalar, U08, 8, "", 1, 0, 0, 255, 0
warmTemp = scalar, U08, 9, "deg C", 1, 0, 0, 255, 0
unitsShown = scalar, U08, 10, "", 1, 0, 0, 255, 0

[ConstantsExtensions]
requiresPowerCycle = canFlag

[Menu]
menuDialog = main
menu = "&Settings"
subMenu = timing, "Wheel"
subMenu = idle, "Idle"
subMenu = guard, "Engine Protection"

[UserDefined]
dialog = timing, "Wheel"
field = "Offset", TrigAng
field = "Mode", sparkMode
dialog = idle, "Idle"
field = "Taper time", idleTaper
field = "Warm above", warmTemp
field = "Flag", canFlag
field = "Pull-up", pullUp
field = "Shown units", unitsShown
panel = inner
dialog = inner, ""
field = "Enrichment time", taeTime
dialog = guard, "Engine Protection"
panel = guardInner
dialog = guardInner, ""
field = "Flow", flowRate
"#;

    #[test]
    fn a_setting_is_judged_by_what_the_definition_says_of_it() {
        let def = EcuDefinition::from_str(INI).unwrap();
        let tier = |name: &str| setting_safety_tier(&def, name);
        for (name, why) in [
            ("TrigAng", "an angle"),
            ("SoftLimitRpm", "a limit, by its name"),
            ("sparkMode", "a choice"),
            ("flowRate", "on a protection page, two levels up"),
            ("canFlag", "needs a restart"),
            ("pullUp", "electrical"),
            ("hidden", "on no page"),
            ("notThere", "not in the definition"),
        ] {
            assert_eq!(tier(name), ConstantSafetyTier::Dangerous, "{name}: {why}");
        }
        for name in ["idleTaper", "taeTime", "warmTemp"] {
            assert_eq!(tier(name), ConstantSafetyTier::Caution, "{name}");
        }
        assert_eq!(tier("unitsShown"), ConstantSafetyTier::Safe);
    }

    #[test]
    fn dangerous_words_are_found_at_the_start_of_a_word() {
        for text in [
            "fanInv",
            "TrigPattern",
            "dwell_lim",
            "Rev limiter",
            "Max. duty",
        ] {
            assert!(sounds_dangerous(text), "{text}");
        }
        for text in ["Idle Target", "spinning", "execute", "Climate", ""] {
            assert!(!sounds_dangerous(text), "{text}");
        }
        assert!(is_angle("deg") && is_angle("Degrees BTDC") && is_angle("°"));
        assert!(!is_angle("deg C") && !is_angle("°F") && !is_angle("%"));
    }

    #[test]
    fn dangerous_keywords_flag() {
        assert_eq!(
            constant_safety_tier("boostCutPressure"),
            ConstantSafetyTier::Dangerous
        );
        assert_eq!(
            constant_safety_tier("maxRpm"),
            ConstantSafetyTier::Dangerous
        );
        assert_eq!(
            constant_safety_tier("fanOutputPin"),
            ConstantSafetyTier::Dangerous
        );
        assert_eq!(
            constant_safety_tier("inversion"),
            ConstantSafetyTier::Dangerous
        );
    }

    #[test]
    fn safe_keywords_flag() {
        assert_eq!(
            constant_safety_tier("displayUnits"),
            ConstantSafetyTier::Safe
        );
        assert_eq!(
            constant_safety_tier("canBaudRate"),
            ConstantSafetyTier::Safe
        );
    }

    #[test]
    fn unknown_defaults_to_caution() {
        // A fuel-related constant that isn't in either list.
        assert_eq!(constant_safety_tier("reqFuel"), ConstantSafetyTier::Caution);
        assert_eq!(
            constant_safety_tier("idleRpmTarget"),
            ConstantSafetyTier::Caution
        );
    }

    #[test]
    fn dangerous_wins_over_safe() {
        // "pin" is dangerous even though it might co-occur with safe substrings.
        assert_eq!(
            constant_safety_tier("displayPinConfig"),
            ConstantSafetyTier::Dangerous
        );
    }
}
