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
    (r"(data\s*log|log(ging)?\b)", "scroll-text"),
    (r"standard\s*outputs?", "plug"),
    (r"programmable\s*(ports?|outputs?)", "toggle-left"),
    (r"(fans?\s*(and|&)\s*water\s*pumps?)", "fan"),
    (r"\bfan\b", "fan"),
    (r"water\s*pump|\bpump\b", "droplets"),
    (r"tach(ometer)?", "gauge"),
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
    "arrow-up-down",
    "battery-charging",
    "car",
    "circle-alert",
    "circle-dot",
    "circle-play",
    "circle-question-mark",
    "circuit-board",
    "cpu",
    "disc-3",
    "droplet",
    "droplets",
    "fan",
    "flame",
    "gauge",
    "git-branch",
    "key-round",
    "layers",
    "lightbulb",
    "list-ordered",
    "memory-stick",
    "network",
    "plug",
    "puzzle",
    "radio",
    "rocket",
    "route",
    "scroll-text",
    "settings-2",
    "shield-alert",
    "shield-check",
    "sliders-vertical",
    "snowflake",
    "sparkles",
    "stethoscope",
    "table-2",
    "thermometer",
    "toggle-left",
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
    let label = label.trim();
    COMPILED
        .iter()
        .find(|(re, _)| re.is_match(label))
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
        assert_eq!(for_label("Controlled idle"), None);
    }

    #[test]
    fn a_label_no_rule_knows_gets_none() {
        assert_eq!(for_label("VE Table"), None);
        assert_eq!(for_label("Engine Constants"), None);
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
