//! Icons for the sidebar's INI menu rows, picked from their labels: "Fuel"
//! gets a droplet, "Trigger" a bolt, "Coolant…" a thermometer. A label no
//! rule knows gets the icon of what the row opens (the caller's).
//!
//! The rules are ordered and the first match wins, so specific ones come
//! before broad ones. Icons are named as in Lucide (`droplet`,
//! `triangle-alert`); the app ships an SVG for each name in [`ALL`].

use std::sync::LazyLock;

use regex::Regex;

/// (pattern, icon), checked top to bottom. Patterns are case-insensitive.
const RULES: &[(&str, &str)] = &[
    // Top-level menu names.
    (r"^setup$", "wrench"),
    (r"^fuel$", "droplet"),
    (r"^ignition$", "flame"),
    (r"^cranking$", "circle-play"),
    (r"^idle$", "wind"),
    (r"^advanced$", "settings-2"),
    (r"^sensors?$", "radio"),
    (r"^can\s*-?bus$", "network"),
    (r"^controller$", "cpu"),
    (r"^expert\s*/?\s*extra$", "puzzle"),
    (r"^(help|about)$", "circle-question-mark"),
    (r"^diagnostics?$", "stethoscope"),
    (r"^tools?$", "wrench"),
    (r"^tables?$", "table-2"),
    (r"^(curves?|graphs?)$", "trending-up"),
    // Well-known settings pages.
    (r"vehicle\s*info", "car"),
    (r"limits?\s*(and|&)\s*protection", "shield-alert"),
    (r"misfire", "triangle-alert"),
    (r"(vr\s*sensor|reluctance)", "activity"),
    (r"odd\s*fire", "git-branch"),
    (r"firing\s*order", "list-ordered"),
    (r"\bcam(shaft)?\b", "disc-3"),
    (r"\bcrank(shaft)?\b", "circle-dot"),
    (r"\btrigger\b", "zap"),
    (r"(battery|alternator)", "battery-charging"),
    (r"key\s*input|immobili[sz]er", "key-round"),
    (r"sd\s*-?\s*card", "memory-stick"),
    // Tauri had `log(ging)?\b`, which matched inside "Analog".
    (r"(data\s*log|\blog(s|ging)?\b)", "scroll-text"),
    (r"standard\s*outputs?", "plug"),
    (r"programmable\s*(ports?|outputs?)", "toggle-left"),
    (r"(fans?\s*(and|&)\s*water\s*pumps?)", "fan"),
    (r"\bfan\b", "fan"),
    (r"water\s*pump|\bpump\b", "droplets"),
    (r"\btach(ometer)?\b", "gauge"),
    (r"speedo(meter)?", "route"),
    (r"air\s*condition|\ba/?c\b", "snowflake"),
    (r"status\s*leds?|\bled\b", "lightbulb"),
    (r"check\s*engine|\bmil\b", "circle-alert"),
    (r"boost", "gauge"),
    (r"injector", "droplet"),
    (r"(afr|lambda|wideband|\bo2\b|oxygen)", "waves"),
    (r"knock", "triangle-alert"),
    (r"(spark|dwell|coil)", "zap"),
    (r"throttle|\btps\b", "gauge"),
    (r"\bmap\b|manifold\s*pressure", "gauge"),
    (r"coolant|\bclt\b", "thermometer"),
    (r"\biat\b|intake\s*air\s*temp", "thermometer"),
    (r"\boil\b", "droplet"),
    (
        r"warm\s*-?\s*up|\bwue\b|\base\b|cold\s*start",
        "thermometer",
    ),
    (r"accel(eration)?\s*enrich", "trending-up"),
    (r"launch\s*control", "rocket"),
    (r"flat\s*shift|shift\s*(cut|light)", "arrow-up-down"),
    (r"nitrous", "flame"),
    (r"staging", "layers"),
    (r"\bvvt\b|cam\s*control", "disc-3"),
    (r"wizard", "sparkles"),
    (r"(communications?|serial|usb)", "usb"),
    (r"board|pinout|wiring", "circuit-board"),
    (r"security", "shield-check"),
    (r"can\s*-?bus", "network"),
    (r"\bcustom\b", "sliders-vertical"),
    (r"(warning|alarm)", "triangle-alert"),
    // Not in Tauri: what its rules left on the row's type, measured on the
    // Speeduino, rusEFI and FOME menus. Checked after the rules above, so
    // they only fill gaps.
    (r"^settings$", "settings-2"),
    (r"^tuning$", "sliders-vertical"),
    (r"^accessor(y|ies)$", "cable"),
    (r"\b3d\b", "box"),
    (r"\brotary\b", "rotate-cw"),
    (r"anti-?\s*lag|\bals\b", "flame"),
    (r"\btemp(erature)?s?\b|\begt\b|exhaust\s*gas", "thermometer"),
    (r"after\s*-?\s*start", "thermometer"),
    (r"\bfans\b", "fan"),
    (r"\bidle\b|\biac\b", "wind"),
    (
        r"\bcranking\b|\bstart\s*-?up\b|\bprim(e|ing)\b",
        "circle-play",
    ),
    (r"stag(ed|ing)", "layers"),
    (r"\bwmi\b|water\s*meth", "droplets"),
    (
        r"wall\s*wetting|\bevap\b|\bhpfp\b|high\s*pressure\s*fuel",
        "droplets",
    ),
    (r"\bfuel\b|\bve\b|\binjection\b|\bdfco\b", "droplet"),
    (r"\bignition\b|\bign\b|\badvance\b|\btiming\b", "zap"),
    (r"\bmaf\b|mass\s*air", "air-vent"),
    (r"\bbaro(metric)?\b", "mountain"),
    (r"\betb\b|throttle\s*body|wastegate", "gauge"),
    (r"\bpedal\b", "footprints"),
    (r"accelerometer", "move-3d"),
    (r"\bvss\b|vehicle\s*speed|\bgear\b", "route"),
    (r"\bvehicles?\b", "car"),
    (r"traction", "car"),
    (r"\bdyno\b", "chart-line"),
    (r"\blua\b|\bscript", "code"),
    (r"\bgauges?\b|realtime|dashboard|\brpm\b", "gauge"),
    (r"torque|\btcu\b|transmission", "cog"),
    (r"protection|\blimit(s|er)?\b|\brev\s*limit", "shield-alert"),
    (r"\bengine\b", "cog"),
    (r"\bpressure\b", "gauge"),
    (r"\bpwm\b|\bduty\b", "activity"),
    (r"stepper|\bmotors?\b|\bdc\b", "cog"),
    (r"\brelay\b|\bbutton", "toggle-right"),
    (r"\bcan\b", "network"),
    (r"console|\bcommands?\b|\bstm32\b", "terminal"),
    (r"calibrat", "ruler"),
    (
        r"\btest(s|ing)?\b|stimulator|experimental|fancy",
        "flask-conical",
    ),
    (r"closed[\s-]*loop|\bpid\b", "refresh-cw"),
    (r"\breset\b", "rotate-ccw"),
    (r"i/o|\boutputs?\b|\bports?\b", "plug"),
    (r"\baux|\binputs?\b|\bsent\b|\badc\b|\bchannels?\b", "cable"),
    (r"\bspi\b|\bmcp\d+|\bmc\d+|\bpt\d+", "microchip"),
    (r"\bsensors?\b", "radio"),
    (r"\bhelp\b|\binfo\b", "circle-question-mark"),
];

static COMPILED: LazyLock<Vec<(Regex, &'static str)>> = LazyLock::new(|| {
    RULES
        .iter()
        .map(|(pattern, icon)| {
            let re = Regex::new(&format!("(?i){pattern}")).expect("sidebar icon rule");
            (re, *icon)
        })
        .collect()
});

/// Every icon name [`for_label`] can give, each once.
pub const ALL: &[&str] = &[
    "activity",
    "air-vent",
    "arrow-up-down",
    "battery-charging",
    "box",
    "cable",
    "car",
    "chart-line",
    "circle-alert",
    "circle-dot",
    "circle-play",
    "circle-question-mark",
    "circuit-board",
    "code",
    "cog",
    "cpu",
    "disc-3",
    "droplet",
    "droplets",
    "fan",
    "flame",
    "flask-conical",
    "footprints",
    "gauge",
    "git-branch",
    "key-round",
    "layers",
    "lightbulb",
    "list-ordered",
    "memory-stick",
    "microchip",
    "mountain",
    "move-3d",
    "network",
    "plug",
    "puzzle",
    "radio",
    "refresh-cw",
    "rocket",
    "rotate-ccw",
    "rotate-cw",
    "route",
    "ruler",
    "scroll-text",
    "settings-2",
    "shield-alert",
    "shield-check",
    "sliders-vertical",
    "snowflake",
    "sparkles",
    "stethoscope",
    "table-2",
    "terminal",
    "thermometer",
    "toggle-left",
    "toggle-right",
    "trending-up",
    "triangle-alert",
    "usb",
    "waves",
    "wind",
    "wrench",
    "zap",
];

/// The icon for a row labelled `label`, or `None` when no rule knows it
/// (the row then shows the icon of what it opens).
pub fn for_label(label: &str) -> Option<&'static str> {
    // INI names stand in for some labels (`ignition_state`): an underscore
    // separates words there.
    let label = label.trim().replace('_', " ");
    COMPILED
        .iter()
        .find(|(re, _)| re.is_match(&label))
        .map(|(_, icon)| *icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn top_level_menus_get_their_own_icons() {
        assert_eq!(for_label("Fuel"), Some("droplet"));
        assert_eq!(for_label("ignition"), Some("flame"));
        assert_eq!(for_label("CAN-bus"), Some("network"));
        assert_eq!(for_label("Expert/Extra"), Some("puzzle"));
        assert_eq!(for_label("Help"), Some("circle-question-mark"));
    }

    #[test]
    fn pages_are_known_by_a_word_in_their_label() {
        assert_eq!(for_label("Trigger Setup"), Some("zap"));
        assert_eq!(for_label("Injector Characteristics"), Some("droplet"));
        assert_eq!(for_label("AFR Table"), Some("waves"));
        assert_eq!(for_label("Spark Table"), Some("zap"));
        assert_eq!(for_label("Dwell Map"), Some("zap"));
        assert_eq!(for_label("Warmup Enrichment"), Some("thermometer"));
        assert_eq!(
            for_label("Afterstart Enrichment (ASE)"),
            Some("thermometer")
        );
        assert_eq!(for_label("IAT Retard"), Some("thermometer"));
        assert_eq!(for_label("Acceleration Enrichment"), Some("trending-up"));
        assert_eq!(for_label("Air Conditioning"), Some("snowflake"));
        assert_eq!(
            for_label("Battery and alternator"),
            Some("battery-charging")
        );
        assert_eq!(for_label("Programmable outputs"), Some("toggle-left"));
    }

    #[test]
    fn the_first_rule_that_matches_wins() {
        // "Fans and water pumps" is a fan, not a pump.
        assert_eq!(for_label("Fans and water pumps"), Some("fan"));
        // The cam rule comes before the crank and trigger ones.
        assert_eq!(for_label("Cam/crank trigger"), Some("disc-3"));
        assert_eq!(for_label("Crank trigger"), Some("circle-dot"));
        // "Boost" before "map": a boost map is a boost page.
        assert_eq!(for_label("Boost map"), Some("gauge"));
        assert_eq!(for_label("Spark knock"), Some("triangle-alert"));
    }

    #[test]
    fn words_match_whole_not_inside_other_words() {
        // "map" only as a word: "Dwell Map" is a dwell page, "Bitmap" nothing.
        assert_eq!(for_label("Bitmap"), None);
        assert_eq!(for_label("MAP sensor"), Some("gauge"));
        // "led" only as a word, not inside "Controlled".
        assert_eq!(for_label("Controlled"), None);
    }

    #[test]
    fn the_rules_tauri_lacked_fill_its_gaps() {
        assert_eq!(for_label("VE Table"), Some("droplet"));
        assert_eq!(for_label("Idle - RPM targets"), Some("wind"));
        assert_eq!(for_label("Cranking settings"), Some("circle-play"));
        assert_eq!(for_label("Ignition advance"), Some("zap"));
        assert_eq!(for_label("Staged injection % table"), Some("layers"));
        assert_eq!(for_label("MAF transfer function"), Some("air-vent"));
        assert_eq!(for_label("Lua Script Settings"), Some("code"));
        assert_eq!(for_label("CAN Bus"), Some("network"));
        assert_eq!(for_label("Bench test"), Some("flask-conical"));
        assert_eq!(for_label("Rev limiter"), Some("shield-alert"));
    }

    #[test]
    fn tauri_s_rules_still_come_first() {
        // CLT before fuel; oil before pressure; AFR before calibrate.
        assert_eq!(for_label("Fuel CLT multiplier"), Some("thermometer"));
        assert_eq!(for_label("Oil pressure protection"), Some("droplet"));
        assert_eq!(for_label("Calibrate AFR Sensor"), Some("waves"));
    }

    #[test]
    fn the_new_rules_mind_their_own_order() {
        assert_eq!(for_label("Gauge Limits"), Some("gauge"));
        assert_eq!(for_label("Engine Protection"), Some("shield-alert"));
        assert_eq!(for_label("Virtual Engine Dyno"), Some("chart-line"));
        assert_eq!(for_label("Lua Script PWM Outputs"), Some("code"));
        assert_eq!(for_label("Idle Target RPM Ignition advance"), Some("wind"));
    }

    #[test]
    fn analog_is_not_a_log() {
        // Tauri's rule matched "log" inside "Analog".
        assert_eq!(for_label("Analog O2 sensor"), Some("waves"));
        assert_eq!(for_label("Lua Analog Aux Inputs"), Some("code"));
        assert_eq!(for_label("Data Logging"), Some("scroll-text"));
        assert_eq!(for_label("SD logs"), Some("scroll-text"));
    }

    #[test]
    fn ini_names_read_as_words() {
        assert_eq!(for_label("ignition_state"), Some("zap"));
        assert_eq!(for_label("fan_control0"), Some("fan"));
        assert_eq!(for_label("ac_control"), Some("snowflake"));
    }

    #[test]
    fn a_label_no_rule_knows_gets_none() {
        assert_eq!(for_label("Cylinder offsets"), None);
        assert_eq!(for_label("Impact fraction"), None);
        assert_eq!(for_label(""), None);
    }

    #[test]
    fn every_rule_s_icon_is_listed_once() {
        for (_, icon) in RULES {
            assert!(ALL.contains(icon), "{icon} missing from ALL");
        }
        let mut seen = std::collections::HashSet::new();
        assert!(ALL.iter().all(|i| seen.insert(i)), "ALL has a duplicate");
        assert!(ALL.iter().all(|i| RULES.iter().any(|(_, r)| r == i)));
    }
}
