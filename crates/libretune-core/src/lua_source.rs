//! Which Lua functions and sensors a firmware has, read from its own source.
//!
//! What a script can call changes between versions, so for FOME, rusEFI
//! and epicEFI the names come from the source of the day the ECU's firmware was built
//! (its signature says which day). Only the names are read: what each does
//! is LibreTune's text, in [`crate::lua_reference`]. Fetching the files is
//! the backend's; this reads them, and works without the network.

use std::sync::LazyLock;

use chrono::NaiveDate;
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::ini::EcuType;

/// The files that register Lua functions, in the firmware's repository.
/// The last isn't in every version.
pub const LUA_FILES: [&str; 4] = [
    "firmware/controllers/lua/lua.cpp",
    "firmware/controllers/lua/lua_hooks.cpp",
    "firmware/controllers/lua/lua_hooks_util.cpp",
    "firmware/controllers/lua/lua_class_adapters.cpp",
];

/// How many of [`LUA_FILES`] every version has.
pub const LUA_FILES_NEEDED: usize = 3;

/// The file that lists the sensors.
pub const SENSOR_FILE: &str = "firmware/controllers/sensors/sensor_type.h";

/// Where a project's source is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SourceHome {
    /// This repository on GitHub.
    GitHub(&'static str),
    /// In the bundles on epicEFI's firmware page ([`crate::lua_bundle`]).
    EpicEfiBundles,
}

/// Where the project's source is, when it can be read.
pub fn source_home(ecu: EcuType) -> Option<SourceHome> {
    match ecu {
        EcuType::FOME => Some(SourceHome::GitHub("FOME-Tech/fome-fw")),
        EcuType::RusEFI => Some(SourceHome::GitHub("rusefi/rusefi")),
        EcuType::EpicEFI => Some(SourceHome::EpicEfiBundles),
        _ => None,
    }
}

/// Which source a firmware was built from, as its signature says.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SourceDay {
    /// "master", "release_2612".
    pub branch: String,
    pub date: NaiveDate,
    /// "proteus_f4".
    pub board: String,
}

impl SourceDay {
    /// Read "rusEFI (FOME) release_2612.2026.12.20.proteus_f4.3302999433".
    pub fn read(signature: &str) -> Option<Self> {
        let parts: Vec<&str> = signature
            .trim_matches(|c: char| c.is_control() || c.is_whitespace())
            .rsplitn(6, '.')
            .collect();
        let [_, board, day, month, year, before] = parts[..] else {
            return None;
        };
        let date =
            NaiveDate::from_ymd_opt(year.parse().ok()?, month.parse().ok()?, day.parse().ok()?)?;
        let branch = before.rsplit(' ').next().unwrap_or_default();
        // It goes in a URL and a file's name.
        let plain = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_');
        (!branch.is_empty() && branch.bytes().all(plain)).then(|| Self {
            branch: branch.to_string(),
            date,
            board: board.to_string(),
        })
    }
}

/// The names in a firmware's source.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LuaNames {
    /// "getSensor", "Timer.new", "Timer:reset", in the source's order.
    pub functions: Vec<String>,
    /// "Clt", in the source's order.
    pub sensors: Vec<String>,
}

/// The source without comments, and without what is built only for the
/// firmware's own tests. A preprocessor line stays out as well.
fn compiled(source: &str) -> String {
    let mut plain = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(c) = rest.chars().next() {
        if rest.starts_with("//") {
            rest = &rest[rest.find('\n').unwrap_or(rest.len())..];
        } else if rest.starts_with("/*") {
            rest = rest.find("*/").map_or("", |end| &rest[end + 2..]);
            plain.push(' ');
        } else if c == '"' {
            let mut end = 1;
            let bytes = rest.as_bytes();
            while end < bytes.len() && bytes[end] != b'"' && bytes[end] != b'\n' {
                end += if bytes[end] == b'\\' { 2 } else { 1 };
            }
            let mut end = (end + 1).min(rest.len());
            while !rest.is_char_boundary(end) {
                end += 1;
            }
            plain.push_str(&rest[..end]);
            rest = &rest[end..];
        } else {
            plain.push(c);
            rest = &rest[c.len_utf8()..];
        }
    }

    let mut out = String::with_capacity(plain.len());
    // For each #if around a line: whether what follows is left out.
    let mut left_out: Vec<bool> = Vec::new();
    for line in plain.lines() {
        let words: String = line.split_whitespace().collect();
        if words.starts_with("#if") {
            left_out.push(words == "#ifEFI_UNIT_TEST");
        } else if words.starts_with("#el") {
            if let Some(last) = left_out.last_mut() {
                *last = false;
            }
        } else if words.starts_with("#endif") {
            left_out.pop();
        } else if !words.starts_with('#') && !left_out.contains(&true) {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

/// A registration: a class, a method of the class before it, or a function.
static REGISTERED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(concat!(
        r#"LuaClass\s*<[^;"]*>\s*\w+\s*\(\s*\w+\s*,\s*"(?<class>\w+)""#,
        r#"|\.\s*fun\s*\(\s*"(?<method>\w+)""#,
        r#"|(?:lua_register\s*\(\s*\w+\s*,|\.\s*add\s*\()\s*(?:"(?<name>\w+)"|(?<burn>CMD_BURNCONFIG))\s*,"#,
    ))
    .expect("a valid pattern")
});

/// Read the names out of the contents of [`LUA_FILES`] and
/// [`SENSOR_FILE`]. `None` when they don't look like what this can read, so
/// nobody is told a function is missing because the source changed shape.
pub fn read_lua_names(lua: &[String], sensors: &str) -> Option<LuaNames> {
    let mut functions: Vec<String> = Vec::new();
    for file in lua {
        let source = compiled(file);
        let mut class = "";
        for found in REGISTERED.captures_iter(&source) {
            let name = if let Some(c) = found.name("class") {
                class = c.as_str();
                format!("{class}.new")
            } else if let Some(m) = found.name("method") {
                format!("{class}:{}", m.as_str())
            } else if let Some(n) = found.name("name") {
                n.as_str().to_string()
            } else {
                "burnconfig".to_string()
            };
            if !functions.contains(&name) {
                functions.push(name);
            }
        }
    }

    let listed = compiled(sensors);
    let listed = &listed[listed.find("enum class SensorType")?..];
    let listed = &listed[listed.find('{')? + 1..listed.find('}')?];
    let sensors: Vec<String> = listed
        .split(',')
        .map(|s| s.split('=').next().unwrap_or_default().trim())
        .filter(|s| !s.is_empty() && !matches!(*s, "Invalid" | "PlaceholderLast"))
        .map(str::to_string)
        .collect();

    let has = |name: &str| functions.iter().any(|f| f == name);
    let whole = [
        "getSensor",
        "print",
        "setTickRate",
        "Timer.new",
        "Timer:reset",
    ]
    .iter()
    .all(|n| has(n))
        && functions.len() >= 40
        && sensors.len() >= 20
        && sensors.iter().any(|s| s == "Rpm");
    whole.then_some(LuaNames { functions, sensors })
}

#[cfg(test)]
mod tests {
    use super::{compiled, read_lua_names, source_home, SourceDay, SourceHome};
    use crate::ini::EcuType;
    use chrono::NaiveDate;

    /// Enough functions to count as a whole list, in the older style.
    fn many() -> String {
        (0..40)
            .map(|i| format!("lua_register(l, \"extra{i}\", lua_extra);\n"))
            .collect()
    }

    fn sensors() -> String {
        let more: String = (0..20).map(|i| format!("  Aux{i},\n")).collect();
        format!(
            "// enum class SensorType {{ Not }};\nenum class SensorType : unsigned char {{\n  \
             Invalid,\n  /* the\n crank */ Rpm, // Fake,\n  Clt = 7,\n{more}  PlaceholderLast,\n}};\n"
        )
    }

    const HOOKS: &str = r#"
        #include "pch.h"
        void hooks(lua_State* l) {
            lua_register(l, "getSensor", lua_getSensorByName);
            hooks.add( "getFan", [](lua_State* l) { return 1; });
            hooks.add(CMD_BURNCONFIG, [](lua_State*) { requestBurn(); });
            // hooks.add("old", x);
            /* lua_register(l, "older", x); */
            efiPrintf("see // lua_register(l, nothing");
        #if EFI_UNIT_TEST
            hooks.add("advanceTimeUs", x);
        #endif
        #if EFI_CAN_SUPPORT || EFI_UNIT_TEST
            hooks.add(
                "txCan", lua_txCan);
        #endif
        #if EFI_UNIT_TEST
        #else
            hooks.add("startPwm", lua_startPwm);
        #endif
            LuaClass<Timer> luaTimer(l, "Timer");
            luaTimer.ctor()
                .fun("reset", static_cast<void (Timer::*)()>(&Timer::reset))
                .fun("getElapsedSeconds", directMethod<&Timer::get>);
            LuaClass<LuaPid> luaPid(l, "Pid");
            luaPid.ctor<float, float>().fun("get", &LuaPid::get);
        }
    "#;

    fn lua() -> Vec<String> {
        vec![
            "lua_register(ls, \"setTickRate\", lua_setTickRate);".into(),
            HOOKS.into(),
            format!("lua_register(l, \"print\", lua_print);\n{}", many()),
        ]
    }

    #[test]
    fn the_names_are_read_from_both_styles_of_source() {
        let names = read_lua_names(&lua(), &sensors()).unwrap();
        assert_eq!(
            names.functions[..12],
            [
                "setTickRate",
                "getSensor",
                "getFan",
                "burnconfig",
                "txCan",
                "startPwm",
                "Timer.new",
                "Timer:reset",
                "Timer:getElapsedSeconds",
                "Pid.new",
                "Pid:get",
                "print"
            ]
        );
        assert_eq!(names.functions.len(), 12 + 40);
        assert_eq!(names.sensors[..3], ["Rpm", "Clt", "Aux0"]);
        assert_eq!(names.sensors.len(), 22);
    }

    #[test]
    fn source_in_another_shape_gives_nothing_rather_than_a_short_list() {
        assert_eq!(read_lua_names(&lua()[..2], &sensors()), None, "no print");
        assert_eq!(read_lua_names(&lua(), "enum class Other { A };"), None);
        assert_eq!(read_lua_names(&lua(), ""), None);
        assert_eq!(read_lua_names(&[], &sensors()), None);
        assert!(!compiled("a \"unclosed\n// b").contains('b'));
    }

    #[test]
    fn the_signature_says_the_branch_and_the_day() {
        let day = |s: &str| SourceDay::read(s).map(|d| (d.branch, d.date.to_string()));
        assert_eq!(
            day("rusEFI (FOME) release_2612.2026.12.20.proteus_f4.3302999433"),
            Some(("release_2612".into(), "2026-12-20".into()))
        );
        assert_eq!(
            day("rusEFI master.2026.12.24.mre_f4.1655422473\0"),
            Some(("master".into(), "2026-12-24".into()))
        );
        assert_eq!(day("speeduino 202501"), None);
        assert_eq!(day("rusEFI master.2026.13.24.mre_f4.1"), None);
        assert_eq!(day("rusEFI ../x.2026.12.24.mre_f4.1"), None);
        assert_eq!(
            SourceDay::read("rusEFI master.2026.12.24.mre_f4.1")
                .unwrap()
                .date,
            NaiveDate::from_ymd_opt(2026, 12, 24).unwrap()
        );
        assert_eq!(
            SourceDay::read("epicEFI master.2026.12.25.epicECUv1.1422238121")
                .unwrap()
                .board,
            "epicECUv1"
        );
        assert_eq!(
            source_home(EcuType::EpicEFI),
            Some(SourceHome::EpicEfiBundles)
        );
        assert!(source_home(EcuType::Speeduino).is_none());
    }
}
