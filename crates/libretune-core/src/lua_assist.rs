//! Help while writing an ECU's Lua script: completion, what a name is, and
//! the problems the ECU would only report once the script is sent.
//!
//! The syntax is checked by compiling the script (never running it) with
//! the Lua 5.4 this crate embeds, the version FOME and rusEFI run. The rest
//! knows what their Lua offers: only Lua's `math` library (not the base
//! library: no `tostring`, `pairs` or `pcall`, and no `string` or `table`),
//! and the functions and sensors in the ECU's [`LuaApi`]. Where that is only
//! a guide (epicEFI) names are offered but never called wrong, and without
//! one only the syntax is checked.

use std::borrow::Cow;
use std::collections::HashSet;
use std::ops::Range;

use serde::Serialize;

use crate::lua_reference::{LuaApi, LuaFunction};

const MATH: &str = "Math";

const fn m(name: &'static str, call: &'static str, about: &'static str) -> LuaFunction {
    LuaFunction {
        name: Cow::Borrowed(name),
        call: Cow::Borrowed(call),
        group: MATH,
        about,
        example: None,
    }
}

/// Lua 5.4's math library, the one standard library the ECUs load.
pub const LUA_MATH: &[LuaFunction] = &[
    m(
        "math.abs",
        "math.abs(x) → number",
        "The value without its sign.",
    ),
    m(
        "math.ceil",
        "math.ceil(x) → integer",
        "Rounds up to a whole number.",
    ),
    m(
        "math.floor",
        "math.floor(x) → integer",
        "Rounds down to a whole number.",
    ),
    m(
        "math.fmod",
        "math.fmod(x, y) → number",
        "The remainder of x / y, signed like x.",
    ),
    m(
        "math.modf",
        "math.modf(x) → integer, fraction",
        "Splits x into its whole and fractional parts.",
    ),
    m(
        "math.max",
        "math.max(x, …) → number",
        "The largest of its arguments.",
    ),
    m(
        "math.min",
        "math.min(x, …) → number",
        "The smallest of its arguments.",
    ),
    m("math.sqrt", "math.sqrt(x) → number", "The square root."),
    m("math.exp", "math.exp(x) → number", "e to the power x."),
    m(
        "math.log",
        "math.log(x [, base]) → number",
        "The logarithm, natural unless a base is given.",
    ),
    m("math.sin", "math.sin(x) → number", "Sine of x, in radians."),
    m(
        "math.cos",
        "math.cos(x) → number",
        "Cosine of x, in radians.",
    ),
    m(
        "math.tan",
        "math.tan(x) → number",
        "Tangent of x, in radians.",
    ),
    m(
        "math.asin",
        "math.asin(x) → number",
        "Arc sine, in radians.",
    ),
    m(
        "math.acos",
        "math.acos(x) → number",
        "Arc cosine, in radians.",
    ),
    m(
        "math.atan",
        "math.atan(y [, x]) → number",
        "Arc tangent of y / x, in radians, in the right quadrant.",
    ),
    m("math.deg", "math.deg(x) → number", "Radians to degrees."),
    m("math.rad", "math.rad(x) → number", "Degrees to radians."),
    m("math.pi", "math.pi", "π."),
    m(
        "math.huge",
        "math.huge",
        "A value larger than any number (infinity).",
    ),
    m("math.maxinteger", "math.maxinteger", "The largest integer."),
    m(
        "math.mininteger",
        "math.mininteger",
        "The smallest integer.",
    ),
    m(
        "math.random",
        "math.random([m [, n]]) → number",
        "A random number: 0 to 1, 1 to m, or m to n.",
    ),
    m(
        "math.randomseed",
        "math.randomseed([x])",
        "Seeds the random numbers.",
    ),
    m(
        "math.tointeger",
        "math.tointeger(x) → integer | nil",
        "x as an integer, or nil if it isn't a whole number.",
    ),
    m(
        "math.type",
        "math.type(x) → \"integer\" | \"float\" | nil",
        "Whether x is an integer or a float, nil if not a number.",
    ),
    m(
        "math.ult",
        "math.ult(m, n) → boolean",
        "Whether m < n, compared as unsigned integers.",
    ),
];

/// Lua's reserved words.
pub const LUA_KEYWORDS: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "goto", "if", "in",
    "local", "nil", "not", "or", "repeat", "return", "then", "true", "until", "while",
];

// ---------------------------------------------------------------- tokens

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tok {
    Name,
    Keyword,
    /// A string; `closed` is false when it runs off the end of its line
    /// (or the script, for a long one).
    Str {
        closed: bool,
        long: bool,
    },
    Number,
    Comment,
    Op,
}

#[derive(Debug, Clone, Copy)]
struct Token {
    kind: Tok,
    start: usize,
    end: usize,
}

/// The level of a long bracket at `i` (`[[` is 0, `[==[` is 2), if one opens there.
fn long_open(b: &[u8], i: usize) -> Option<usize> {
    if b.get(i) != Some(&b'[') {
        return None;
    }
    let mut j = i + 1;
    while b.get(j) == Some(&b'=') {
        j += 1;
    }
    (b.get(j) == Some(&b'[')).then_some(j - i - 1)
}

/// Where the long bracket of this level that starts its body at `i` closes
/// (just past it), and whether it does.
fn long_close(b: &[u8], mut i: usize, level: usize) -> (usize, bool) {
    while i < b.len() {
        if b[i] == b']' {
            let mut j = i + 1;
            while b.get(j) == Some(&b'=') {
                j += 1;
            }
            if j - i - 1 == level && b.get(j) == Some(&b']') {
                return (j + 1, true);
            }
        }
        i += 1;
    }
    (b.len(), false)
}

fn tokenize(src: &str) -> Vec<Token> {
    let b = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        let kind = if c.is_ascii_whitespace() {
            i += 1;
            continue;
        } else if c == b'-' && b.get(i + 1) == Some(&b'-') {
            if let Some(level) = long_open(b, i + 2) {
                i = long_close(b, i + 2 + level + 2, level).0;
            } else {
                while i < b.len() && b[i] != b'\n' {
                    i += 1;
                }
            }
            Tok::Comment
        } else if c == b'"' || c == b'\'' {
            i += 1;
            let mut closed = false;
            while i < b.len() && b[i] != b'\n' {
                if b[i] == b'\\' {
                    i += 2;
                    continue;
                }
                if b[i] == c {
                    i += 1;
                    closed = true;
                    break;
                }
                i += 1;
            }
            i = i.min(b.len());
            Tok::Str {
                closed,
                long: false,
            }
        } else if let Some(level) = long_open(b, i) {
            let (end, closed) = long_close(b, i + level + 2, level);
            i = end;
            Tok::Str { closed, long: true }
        } else if c.is_ascii_alphabetic() || c == b'_' || c >= 0x80 {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] >= 0x80) {
                i += 1;
            }
            if LUA_KEYWORDS.contains(&&src[start..i]) {
                Tok::Keyword
            } else {
                Tok::Name
            }
        } else if c.is_ascii_digit() || (c == b'.' && b.get(i + 1).is_some_and(u8::is_ascii_digit))
        {
            while i < b.len()
                && (b[i].is_ascii_alphanumeric()
                    || b[i] == b'.'
                    || ((b[i] == b'+' || b[i] == b'-')
                        && matches!(b[i - 1], b'e' | b'E' | b'p' | b'P')))
            {
                i += 1;
            }
            Tok::Number
        } else {
            const THREE: &[&str] = &["..."];
            const TWO: &[&str] = &["==", "~=", "<=", ">=", "//", "::", "<<", ">>", ".."];
            let rest = &src[i..];
            i += if THREE.iter().any(|o| rest.starts_with(o)) {
                3
            } else if TWO.iter().any(|o| rest.starts_with(o)) {
                2
            } else {
                rest.chars().next().map_or(1, char::len_utf8)
            };
            Tok::Op
        };
        out.push(Token {
            kind,
            start,
            end: i,
        });
    }
    out
}

/// The script with its tokens, to ask about.
struct Script<'a> {
    src: &'a str,
    toks: Vec<Token>,
}

impl<'a> Script<'a> {
    fn new(src: &'a str) -> Self {
        Self {
            src,
            toks: tokenize(src),
        }
    }

    fn text(&self, i: usize) -> &'a str {
        let t = self.toks[i];
        &self.src[t.start..t.end]
    }

    fn is_op(&self, i: usize, op: &str) -> bool {
        self.toks.get(i).is_some_and(|t| t.kind == Tok::Op) && self.text(i) == op
    }

    fn is_name(&self, i: usize) -> bool {
        self.toks.get(i).is_some_and(|t| t.kind == Tok::Name)
    }

    /// The token before `i`, skipping comments.
    fn prev(&self, i: usize) -> Option<usize> {
        (0..i).rev().find(|&j| self.toks[j].kind != Tok::Comment)
    }

    /// The token after `i`, skipping comments.
    fn next(&self, i: usize) -> Option<usize> {
        (i + 1..self.toks.len()).find(|&j| self.toks[j].kind != Tok::Comment)
    }

    /// The name of the function a call's first argument at `i` goes to:
    /// "getSensor" for `getSensor(` + `i`, "Sensor.new" for `Sensor.new(`.
    fn callee_of_first_arg(&self, i: usize) -> Option<String> {
        let paren = self.prev(i)?;
        if !self.is_op(paren, "(") {
            return None;
        }
        let name = self.prev(paren)?;
        if !self.is_name(name) {
            return None;
        }
        match self.prev(name) {
            Some(dot) if self.is_op(dot, ".") => {
                let owner = self.prev(dot).filter(|&o| self.is_name(o))?;
                Some(format!("{}.{}", self.text(owner), self.text(name)))
            }
            Some(colon) if self.is_op(colon, ":") => None,
            _ => Some(self.text(name).to_string()),
        }
    }

    /// The class a variable holds, when the script sets it with
    /// `name = Timer.new(…)` (or `local name = …`).
    fn class_of<'l>(&self, var: &str, api: &'l LuaApi) -> Option<&'l str> {
        (0..self.toks.len()).find_map(|i| {
            if !(self.is_name(i) && self.text(i) == var) {
                return None;
            }
            let eq = self.next(i)?;
            if !self.is_op(eq, "=") {
                return None;
            }
            let class = self.next(eq)?;
            let dot = self.next(class)?;
            let new = self.next(dot)?;
            (self.is_op(dot, ".") && self.is_name(new) && self.text(new) == "new")
                .then(|| api.classes().find(|c| *c == self.text(class)))
                .flatten()
        })
    }

    /// The names the script itself sets: locals, parameters, loop
    /// variables, functions, and globals it assigns. Where each is in
    /// scope isn't tracked: a name set anywhere counts everywhere.
    fn own_names(&self) -> Vec<&'a str> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut add = |name: &'a str| {
            if seen.insert(name) {
                out.push(name);
            }
        };
        let kw = |i: usize, k: &str| {
            self.toks.get(i).is_some_and(|t| t.kind == Tok::Keyword) && self.text(i) == k
        };
        for i in 0..self.toks.len() {
            if !self.is_name(i) {
                continue;
            }
            let prev = self.prev(i);
            let after_dot = prev.is_some_and(|p| self.is_op(p, ".") || self.is_op(p, ":"));
            if after_dot {
                continue;
            }
            let defines = prev.is_some_and(|p| kw(p, "local") || kw(p, "function") || kw(p, "for"))
                || self.next(i).is_some_and(|n| self.is_op(n, "="))
                || self.in_list_after(i, &["local", "for"])
                || self.is_parameter(i);
            if defines {
                add(self.text(i));
            }
        }
        out
    }

    /// Whether name `i` is in a comma list (`a, b, c`) that one of these
    /// keywords starts.
    fn in_list_after(&self, mut i: usize, keywords: &[&str]) -> bool {
        loop {
            let Some(p) = self.prev(i) else { return false };
            if self.toks[p].kind == Tok::Keyword {
                return keywords.contains(&self.text(p));
            }
            if !self.is_op(p, ",") {
                return false;
            }
            let Some(name) = self.prev(p) else {
                return false;
            };
            if !self.is_name(name) {
                return false;
            }
            i = name;
        }
    }

    /// Whether name `i` is a parameter: in the parentheses right after a
    /// `function` head.
    fn is_parameter(&self, i: usize) -> bool {
        let mut j = i;
        while let Some(p) = self.prev(j) {
            if self.is_op(p, "(") {
                // `function name(`, `function a.b:c(`, or `function(`.
                let Some(before) = self.prev(p) else {
                    return false;
                };
                let mut k = before;
                loop {
                    let t = self.toks[k];
                    if t.kind == Tok::Keyword {
                        return self.text(k) == "function";
                    }
                    if !(t.kind == Tok::Name || self.is_op(k, ".") || self.is_op(k, ":")) {
                        return false;
                    }
                    let Some(pk) = self.prev(k) else { return false };
                    k = pk;
                }
            }
            if !(self.is_name(p) || self.is_op(p, ",") || self.is_op(p, "...")) {
                return false;
            }
            j = p;
        }
        false
    }

    /// The token that holds byte `offset`, or ends at it.
    fn at(&self, offset: usize) -> Option<usize> {
        self.toks
            .iter()
            .position(|t| t.start < offset && offset <= t.end)
    }
}

// ---------------------------------------------------------------- checks

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LuaSeverity {
    /// The ECU won't load the script.
    Error,
    /// The script loads but this will go wrong when it runs.
    Warning,
    /// Worth knowing.
    Info,
}

/// A problem in a script, at a byte range of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LuaIssue {
    pub range: Range<usize>,
    pub severity: LuaSeverity,
    pub message: String,
}

/// The byte range of 1-based line `line`, without its indentation.
fn line_range(src: &str, line: usize) -> Range<usize> {
    let mut start = 0;
    for (n, l) in src.split_inclusive('\n').enumerate() {
        if n + 1 == line {
            let body = l.trim_end_matches(['\n', '\r']);
            let indent = body.len() - body.trim_start().len();
            let s = start + indent;
            return s..(start + body.len()).max(s);
        }
        start += l.len();
    }
    src.len()..src.len()
}

/// Why the ECU wouldn't load this script, if it wouldn't: compiled here
/// by the same Lua (never run).
pub fn lua_syntax_error(src: &str) -> Option<LuaIssue> {
    use mlua::{ChunkMode, Lua, LuaOptions, StdLib};
    let lua = Lua::new_with(StdLib::NONE, LuaOptions::default()).ok()?;
    let err = lua
        .load(src)
        .set_name("=script")
        .set_mode(ChunkMode::Text)
        .into_function()
        .err()?;
    let text = match &err {
        mlua::Error::SyntaxError { message, .. } => message.clone(),
        other => other.to_string(),
    };
    let rest = text.strip_prefix("script:").unwrap_or(&text);
    let (line, message) = match rest.split_once(':') {
        Some((n, msg)) if n.parse::<usize>().is_ok() => (n.parse().unwrap(), msg.trim()),
        _ => (1, rest.trim()),
    };
    let message = message.replace("near <eof>", "at the end of the script");
    Some(LuaIssue {
        range: line_range(src, line),
        severity: LuaSeverity::Error,
        message,
    })
}

/// What Lua's base and other libraries would offer that the ECU (`ecu`)
/// doesn't, and what to do instead.
fn missing_on_ecu(name: &str, ecu: &str) -> Option<String> {
    let only_math = format!("{ecu}'s Lua has only the math library");
    let msg = match name {
        "tostring" => format!(
            "`tostring` isn't on the ECU: {only_math}. Join a number to text with `..`: \"rpm \" .. rpm."
        ),
        "pairs" | "ipairs" | "next" => format!(
            "`{name}` isn't on the ECU: {only_math}. Loop by index: for i = 1, #list do … end."
        ),
        "tonumber" | "type" | "pcall" | "xpcall" | "error" | "assert" | "select" | "unpack"
        | "setmetatable" | "getmetatable" | "rawget" | "rawset" | "rawequal" | "rawlen"
        | "collectgarbage" | "load" | "loadstring" | "dofile" | "require" | "_G" => {
            format!("`{name}` isn't on the ECU: {only_math}.")
        }
        "string" | "table" | "os" | "io" | "coroutine" | "utf8" | "debug" | "package"
        | "bit32" => format!("The `{name}` library isn't on the ECU: {only_math}."),
        _ => return None,
    };
    Some(msg)
}

/// Edit distance, for "did you mean".
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut prev = row[0];
        row[0] = i + 1;
        for (j, &cb) in b.iter().enumerate() {
            let cost = usize::from(!ca.eq_ignore_ascii_case(&cb));
            let next = (row[j] + cost).min(row[j + 1] + 1).min(row[j] + 1);
            let next = next.min(prev + cost);
            prev = row[j + 1];
            row[j + 1] = next;
        }
    }
    row[b.len()]
}

/// The closest of `known` to `name`, when it's close enough to be a typo.
fn closest<'k>(name: &str, known: impl IntoIterator<Item = &'k str>) -> Option<&'k str> {
    let limit = (name.chars().count() / 3).clamp(1, 3);
    known
        .into_iter()
        .map(|k| (distance(name, k), k))
        .filter(|(d, k)| *d <= limit || k.eq_ignore_ascii_case(name))
        .min_by_key(|(d, _)| *d)
        .map(|(_, k)| k)
}

fn did_you_mean(found: Option<&str>) -> String {
    found.map_or(String::new(), |k| format!(" Did you mean `{k}`?"))
}

/// The global names a script can use without setting them.
fn ecu_globals(api: &LuaApi) -> Vec<&str> {
    let mut names: Vec<&str> = api
        .functions
        .iter()
        .filter(|f| !f.name.contains(['.', ':']))
        .map(|f| &*f.name)
        .collect();
    names.extend(api.classes());
    names.push("math");
    names
}

/// Everything worth saying about a script before it goes to the ECU: a
/// syntax error first, then (when the ECU's list is whole) the names and
/// calls that will fail when it runs.
pub fn lua_check(src: &str, api: &LuaApi) -> Vec<LuaIssue> {
    let mut out: Vec<LuaIssue> = lua_syntax_error(src).into_iter().collect();
    if api.is_empty() {
        return out;
    }
    let s = Script::new(src);
    let own = s.own_names();
    if api.is_whole() {
        check_names(&s, &own, api, &mut out);
    }
    if out.iter().all(|i| i.severity != LuaSeverity::Error)
        && !src.trim().is_empty()
        && !own.contains(&"onTick")
    {
        out.push(LuaIssue {
            range: line_range(src, 1),
            severity: LuaSeverity::Info,
            message: "No `onTick` function: the script runs once, when it loads.".into(),
        });
    }
    out
}

/// The names and calls that will fail when the script runs, added to `out`.
fn check_names(s: &Script, own: &[&str], api: &LuaApi, out: &mut Vec<LuaIssue>) {
    let src = s.src;
    let ecu = api.ecu.display_name();
    let globals = ecu_globals(api);
    let warn = |range: Range<usize>, message: String| LuaIssue {
        range,
        severity: LuaSeverity::Warning,
        message,
    };

    for i in 0..s.toks.len() {
        let t = s.toks[i];
        match t.kind {
            Tok::Name => {
                let name = s.text(i);
                let range = t.start..t.end;
                let prev = s.prev(i);
                let after_goto =
                    prev.is_some_and(|p| s.toks[p].kind == Tok::Keyword && s.text(p) == "goto");
                if after_goto || prev.is_some_and(|p| s.is_op(p, "::")) {
                    continue;
                }
                if let Some(dot) = prev.filter(|&p| s.is_op(p, ".") || s.is_op(p, ":")) {
                    let Some(owner) = s.prev(dot).filter(|&o| s.is_name(o)) else {
                        continue;
                    };
                    let owner_name = s.text(owner);
                    if own.contains(&owner_name) && s.class_of(owner_name, api).is_none() {
                        continue;
                    }
                    let method = s.is_op(dot, ":");
                    if !method && owner_name == "math" {
                        let full = format!("math.{name}");
                        if !LUA_MATH.iter().any(|f| f.name == full) {
                            let near = closest(&full, LUA_MATH.iter().map(|f| &*f.name));
                            out.push(warn(
                                range,
                                format!(
                                    "`{full}` isn't in Lua's math library.{}",
                                    did_you_mean(near)
                                ),
                            ));
                        }
                    } else if !method && api.classes().any(|c| c == owner_name) {
                        if name != "new" {
                            out.push(warn(
                                range,
                                format!("Make one with `{owner_name}.new(…)`, then call its methods with `:`."),
                            ));
                        }
                    } else if let Some(class) = s.class_of(owner_name, api) {
                        let prefix = format!("{class}:");
                        let methods: Vec<&str> = api
                            .functions
                            .iter()
                            .filter_map(|f| f.name.strip_prefix(prefix.as_str()))
                            .collect();
                        if !method {
                            if methods.contains(&name) {
                                out.push(warn(
                                    range,
                                    format!(
                                        "Call a {class}'s methods with `:`: {owner_name}:{name}(…)."
                                    ),
                                ));
                            }
                        } else if !methods.contains(&name) {
                            out.push(warn(
                                range,
                                format!(
                                    "A {class} has no `{name}`; it has {}.{}",
                                    methods.join(", "),
                                    did_you_mean(closest(name, methods.iter().copied()))
                                ),
                            ));
                        }
                    }
                    continue;
                }
                if own.contains(&name)
                    || globals.contains(&name)
                    || name == "self"
                    || name == "_ENV"
                {
                    if name == "print" {
                        if let Some(issue) = print_with_many(s, i, ecu) {
                            out.push(issue);
                        }
                    }
                    continue;
                }
                let message = missing_on_ecu(name, ecu).unwrap_or_else(|| {
                    let near = closest(name, globals.iter().copied().chain(own.iter().copied()));
                    format!(
                        "`{name}` isn't a {ecu} function or a name this script sets.{}",
                        did_you_mean(near)
                    )
                });
                out.push(warn(range, message));
            }
            Tok::Str {
                closed: true,
                long: false,
            } if !api.sensors.is_empty() => {
                let Some(callee) = s.callee_of_first_arg(i) else {
                    continue;
                };
                if !api.takes_sensor(&callee) {
                    continue;
                }
                let name = &src[t.start + 1..t.end - 1];
                if !api.sensors.iter().any(|s| s.eq_ignore_ascii_case(name)) {
                    out.push(warn(
                        t.start + 1..t.end - 1,
                        format!(
                            "`{name}` isn't one of {ecu}'s sensors.{}",
                            did_you_mean(closest(name, api.sensors.iter().map(String::as_str)))
                        ),
                    ));
                }
            }
            _ => {}
        }
    }
}

/// The ECU's `print` shows only its first argument: say so when given more.
fn print_with_many(s: &Script, i: usize, ecu: &str) -> Option<LuaIssue> {
    let open = s.next(i).filter(|&o| s.is_op(o, "("))?;
    let mut depth = 0usize;
    let mut j = open;
    let mut extra = false;
    while j < s.toks.len() {
        if s.toks[j].kind == Tok::Op {
            match s.text(j) {
                "(" | "{" | "[" => depth += 1,
                ")" | "}" | "]" => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                "," if depth == 1 => extra = true,
                _ => {}
            }
        }
        j += 1;
    }
    extra.then(|| LuaIssue {
        range: s.toks[i].start..s.toks[j.min(s.toks.len() - 1)].end,
        severity: LuaSeverity::Warning,
        message: format!("{ecu}'s `print` shows only its first argument. Join them with `..`: print(\"rpm \" .. rpm)."),
    })
}

// ---------------------------------------------------------------- completion

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum LuaItemKind {
    Function,
    Method,
    Class,
    Module,
    Constant,
    Keyword,
    Variable,
    Sensor,
}

/// One completion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LuaCompletion {
    /// What's shown and inserted: "getSensor", "reset", "Clt".
    pub label: String,
    pub kind: LuaItemKind,
    /// How it's called, for a function.
    pub detail: Option<String>,
    /// What it does.
    pub about: Option<String>,
}

/// The completions at a point, and the bytes a pick replaces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LuaCompletions {
    pub replace: Range<usize>,
    pub items: Vec<LuaCompletion>,
}

fn from_function(f: &LuaFunction, label: &str, kind: LuaItemKind) -> LuaCompletion {
    LuaCompletion {
        label: label.to_string(),
        kind,
        detail: Some(f.call.to_string()),
        about: Some(f.about.to_string()),
    }
}

/// Keep the items that start with `typed`, then (from three letters on)
/// those that contain it, each group in its order; none equal to it.
fn filter(items: Vec<LuaCompletion>, typed: &str) -> Vec<LuaCompletion> {
    let typed = typed.to_ascii_lowercase();
    let (mut starts, mut contains) = (Vec::new(), Vec::new());
    for item in items {
        let label = item.label.to_ascii_lowercase();
        if label == typed {
            continue;
        }
        if label.starts_with(&typed) {
            starts.push(item);
        } else if typed.len() >= 3 && label.contains(&typed) {
            contains.push(item);
        }
    }
    starts.extend(contains);
    starts
}

/// What could go at byte `offset` of the script: a sensor's name in
/// `getSensor("…")`, a library's or object's members after `.` or `:`,
/// else the functions, keywords and the script's own names that start
/// like the word being typed. Nothing in a comment, or with no word begun.
pub fn lua_completions(src: &str, offset: usize, api: &LuaApi) -> LuaCompletions {
    let none = LuaCompletions {
        replace: offset..offset,
        items: Vec::new(),
    };
    if offset > src.len() || !src.is_char_boundary(offset) {
        return none;
    }
    let s = Script::new(src);
    let reference = &api.functions;
    let here = s.at(offset);

    // In a string: a sensor's name, for the functions that take one.
    if let Some(i) = here {
        let t = s.toks[i];
        match t.kind {
            Tok::Comment => return none,
            Tok::Str { closed, long } => {
                if long || (closed && offset == t.end) {
                    return none;
                }
                let sensors = &api.sensors;
                let takes = s
                    .callee_of_first_arg(i)
                    .is_some_and(|c| api.takes_sensor(&c));
                if !takes || sensors.is_empty() {
                    return none;
                }
                let body = t.start + 1;
                let end = if closed { t.end - 1 } else { t.end };
                let items = sensors
                    .iter()
                    .map(|name| LuaCompletion {
                        label: name.clone(),
                        kind: LuaItemKind::Sensor,
                        detail: Some(format!("{} sensor", api.ecu.display_name())),
                        about: None,
                    })
                    .collect();
                return LuaCompletions {
                    replace: body..end.max(offset),
                    items: filter(items, &src[body..offset]),
                };
            }
            _ => {}
        }
    }

    // The word being typed, and what's before it.
    let (word, before) = match here {
        Some(i) if s.toks[i].kind == Tok::Name || s.toks[i].kind == Tok::Keyword => {
            (s.toks[i].start..s.toks[i].end, s.prev(i))
        }
        Some(i) if s.is_op(i, ".") || s.is_op(i, ":") => (offset..offset, Some(i)),
        _ => (offset..offset, here),
    };
    let typed = &src[word.start..offset];

    if let Some(dot) = before.filter(|&p| s.is_op(p, ".") || s.is_op(p, ":")) {
        let Some(owner) = s.prev(dot).filter(|&o| s.is_name(o)) else {
            return none;
        };
        let owner = s.text(owner);
        let items: Vec<LuaCompletion> = if s.is_op(dot, ":") {
            let Some(class) = s.class_of(owner, api) else {
                return none;
            };
            let prefix = format!("{class}:");
            reference
                .iter()
                .filter_map(|f| {
                    f.name
                        .strip_prefix(prefix.as_str())
                        .map(|m| from_function(f, m, LuaItemKind::Method))
                })
                .collect()
        } else if owner == "math" && !reference.is_empty() {
            LUA_MATH
                .iter()
                .map(|f| {
                    let name = &f.name["math.".len()..];
                    let kind = if f.call.contains('(') {
                        LuaItemKind::Function
                    } else {
                        LuaItemKind::Constant
                    };
                    from_function(f, name, kind)
                })
                .collect()
        } else if api.classes().any(|c| c == owner) {
            let full = format!("{owner}.new");
            reference
                .iter()
                .filter(|f| f.name == full)
                .map(|f| from_function(f, "new", LuaItemKind::Function))
                .collect()
        } else {
            return none;
        };
        return LuaCompletions {
            replace: word,
            items: filter(items, typed),
        };
    }

    if typed.is_empty() {
        return none;
    }
    let mut items: Vec<LuaCompletion> = Vec::new();
    for f in reference.iter().filter(|f| !f.name.contains(['.', ':'])) {
        items.push(from_function(f, &f.name, LuaItemKind::Function));
    }
    if !reference.is_empty() {
        for class in api.classes() {
            let made = api.find(&format!("{class}.new"));
            items.push(LuaCompletion {
                label: class.into(),
                kind: LuaItemKind::Class,
                detail: made.map(|f| f.call.to_string()),
                about: made.map(|f| f.about.to_string()),
            });
        }
        items.push(LuaCompletion {
            label: "math".into(),
            kind: LuaItemKind::Module,
            detail: None,
            about: Some("Lua's math library, the one the ECU loads.".into()),
        });
    }
    let known: HashSet<String> = items.iter().map(|i| i.label.clone()).collect();
    let mut own: Vec<&str> = s.own_names();
    own.retain(|n| !known.contains(*n) && *n != typed);
    // A name only counts as the script's when it's set somewhere other
    // than the word being typed.
    own.retain(|n| {
        s.toks
            .iter()
            .any(|t| t.kind == Tok::Name && &src[t.start..t.end] == *n && t.start != word.start)
    });
    items.extend(own.into_iter().map(|n| LuaCompletion {
        label: n.into(),
        kind: LuaItemKind::Variable,
        detail: None,
        about: None,
    }));
    items.extend(LUA_KEYWORDS.iter().map(|k| LuaCompletion {
        label: (*k).into(),
        kind: LuaItemKind::Keyword,
        detail: None,
        about: None,
    }));
    LuaCompletions {
        replace: word,
        items: filter(items, typed),
    }
}

// ---------------------------------------------------------------- hover

/// What the name at byte `offset` is: one of the ECU's functions, a method
/// of the object it's called on, a class, or a math function.
pub fn lua_hover<'l>(src: &str, offset: usize, api: &'l LuaApi) -> Option<&'l LuaFunction> {
    if api.is_empty() {
        return None;
    }
    let s = Script::new(src);
    let i = s
        .toks
        .iter()
        .position(|t| t.start <= offset && offset < t.end)
        .filter(|&i| s.is_name(i))?;
    let name = s.text(i);
    let find = |full: &str| {
        api.functions
            .iter()
            .chain(LUA_MATH)
            .find(|f| f.name == full)
    };
    match s.prev(i).filter(|&p| s.is_op(p, ".") || s.is_op(p, ":")) {
        Some(dot) => {
            let owner = s.text(s.prev(dot).filter(|&o| s.is_name(o))?);
            if s.is_op(dot, ":") {
                find(&format!("{}:{name}", s.class_of(owner, api)?))
            } else {
                find(&format!("{owner}.{name}"))
            }
        }
        None if api.classes().any(|c| c == name) => find(&format!("{name}.new")),
        None => {
            let shadowed = s.own_names().contains(&name) && !matches!(name, "onTick" | "onCanRx");
            if shadowed {
                None
            } else {
                find(name)
            }
        }
    }
}

// ---------------------------------------------------------------- changes

/// A proposed script against the one it would replace: the rows (from 0)
/// of `after` that are new or changed, and how many of `before`'s lines it
/// drops. Lines are matched by a longest common subsequence, so moving a
/// block shows as removed and added, never as every line changed.
pub fn lua_changed_rows(before: &str, after: &str) -> (Vec<usize>, usize) {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    // Scripts are short (the ECU keeps a few kilobytes), so the table fits.
    let (n, m) = (a.len(), b.len());
    let mut lcs = vec![vec![0u32; m + 1]; n + 1];
    for i in (0..n).rev() {
        for j in (0..m).rev() {
            lcs[i][j] = if a[i] == b[j] {
                lcs[i + 1][j + 1] + 1
            } else {
                lcs[i + 1][j].max(lcs[i][j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let (mut added, mut removed) = (Vec::new(), 0);
    while i < n && j < m {
        if a[i] == b[j] {
            i += 1;
            j += 1;
        } else if lcs[i + 1][j] >= lcs[i][j + 1] {
            removed += 1;
            i += 1;
        } else {
            added.push(j);
            j += 1;
        }
    }
    removed += n - i;
    added.extend(j..m);
    (added, removed)
}

#[cfg(test)]
mod tests {
    use super::{
        lua_changed_rows, lua_check, lua_completions, lua_hover, lua_syntax_error, LuaCompletions,
        LuaIssue, LuaItemKind, LuaSeverity, LUA_MATH,
    };
    use crate::ini::EcuType;
    use crate::lua_reference::{LuaApi, FOME_SENSORS};

    fn fome(src: &str) -> Vec<LuaIssue> {
        lua_check(src, &LuaApi::bundled(EcuType::FOME))
    }

    fn messages(src: &str) -> Vec<String> {
        fome(src).into_iter().map(|i| i.message).collect()
    }

    /// Completions where `|` is in the script.
    fn at(src: &str) -> LuaCompletions {
        let offset = src.find('|').unwrap();
        let src = src.replace('|', "");
        lua_completions(&src, offset, &LuaApi::bundled(EcuType::FOME))
    }

    fn labels(c: &LuaCompletions) -> Vec<&str> {
        c.items.iter().map(|i| i.label.as_str()).collect()
    }

    #[test]
    fn a_good_script_has_nothing_to_say() {
        let src = "local t = Timer.new()\nt:reset()\n\nfunction onTick()\n  if t:getElapsedSeconds() >= 1 then\n    t:reset()\n    local clt = getSensor(\"Clt\") or -1\n    print(\"clt \" .. clt .. \" \" .. math.floor(clt))\n  end\nend\n";
        assert_eq!(fome(src), []);
    }

    #[test]
    fn a_syntax_error_is_found_on_its_line() {
        let src = "-- x\nfunction onTick()\n  print(\"hi\")\n";
        let err = lua_syntax_error(src).unwrap();
        assert_eq!(err.severity, LuaSeverity::Error);
        assert!(err.message.contains("'end' expected"), "{}", err.message);
        assert!(
            err.message.contains("at the end of the script"),
            "{}",
            err.message
        );
        let line = &src[err.range.clone()];
        assert!(line.is_empty() || src.ends_with(line), "{line:?}");

        let src = "function onTick()\n  local x = = 1\nend\n";
        let err = lua_syntax_error(src).unwrap();
        assert_eq!(&src[err.range], "local x = = 1");
        assert!(lua_syntax_error("function onTick() end").is_none());
    }

    #[test]
    fn what_fome_lacks_is_named_with_what_to_do() {
        let said = messages("function onTick()\n  print(tostring(1))\n  for k, v in pairs({}) do end\n  local s = string.format(\"%d\", 1)\nend\n");
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(said[0].starts_with("`tostring` isn't on the ECU") && said[0].contains(".."));
        assert!(said[1].starts_with("`pairs` isn't on the ECU") && said[1].contains("#list"));
        assert!(said[2].starts_with("The `string` library"));
    }

    #[test]
    fn a_misspelt_function_or_sensor_gets_a_suggestion() {
        let src =
            "function onTick()\n  local v = getSensr(\"Clt\")\n  local w = getSensor(\"VehicleSped\")\n  setTimingAd(0)\nend\n";
        let issues = fome(src);
        let said: Vec<_> = issues.iter().map(|i| i.message.as_str()).collect();
        assert_eq!(said.len(), 3, "{said:?}");
        assert!(said[0].ends_with("Did you mean `getSensor`?"));
        assert!(said[1].ends_with("Did you mean `VehicleSpeed`?"));
        assert_eq!(&src[issues[1].range.clone()], "VehicleSped");
        assert!(said[2].ends_with("Did you mean `setTimingAdd`?"));
    }

    #[test]
    fn the_scripts_own_names_and_fields_are_not_flagged() {
        let src = "local cfg = { limit = 3 }\nlocal function clamp(x, lo, hi)\n  return math.max(lo, math.min(x, hi))\nend\ncount = 0\nfunction onTick()\n  for i = 1, 3 do count = count + i end\n  local a, b = clamp(cfg.limit, 0, 9), cfg.other\n  print(\"n \" .. a .. b)\nend\nfunction onCanRx(bus, id, dlc, data)\n  print(\"id \" .. id .. data[1])\nend\n";
        assert_eq!(fome(src), []);
    }

    #[test]
    fn objects_methods_and_math_are_checked() {
        let said = messages("local t = Timer.new()\nfunction onTick()\n  t:restart()\n  t.reset()\n  local x = math.round(1)\n  Timer.reset()\nend\n");
        assert_eq!(said.len(), 4, "{said:?}");
        assert!(said[0].starts_with("A Timer has no `restart`; it has reset, getElapsedSeconds."));
        assert!(said[1].contains("t:reset(…)"));
        assert!(said[2].starts_with("`math.round` isn't in Lua's math library."));
        assert!(said[3].contains("Timer.new(…)"));
    }

    #[test]
    fn print_takes_one_argument_and_on_tick_is_expected() {
        let said = messages("function onTick()\n  print(\"a\", 1)\n  print(f(1, 2))\nend\nfunction f(a, b) return \"\" end\n");
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains("only its first argument"));
        let said = messages("print(\"loaded\")\n");
        assert_eq!(
            said,
            ["No `onTick` function: the script runs once, when it loads."]
        );
        assert_eq!(fome(""), []);
    }

    #[test]
    fn an_ecu_without_a_list_gets_the_syntax_check_only() {
        let none = LuaApi::bundled(EcuType::Speeduino);
        assert_eq!(lua_check("print(tostring(1))", &none), []);
        assert_eq!(lua_check("function (", &none).len(), 1);
    }

    #[test]
    fn rusefi_is_checked_against_its_own_list() {
        let api = LuaApi::bundled(EcuType::RusEFI);
        let said = |src: &str| -> Vec<String> {
            let found = lua_check(src, &api);
            found.into_iter().map(|i| i.message).collect()
        };
        assert_eq!(
            said("local s = SignalDebounce.new(0.1)\nfunction onTick()\n  s:set(getFan2())\n  if s:get() and hasSensor(1) then print(getSensor(\"clt\")) end\nend\n"),
            [""; 0],
            "its own class, functions and names in any case"
        );
        let wrong = said("function onTick()\n  local g = getCurrentGear()\n  print(tostring(g))\n  getSensor(\"MainRelayVoltage\")\nend\n");
        assert_eq!(wrong.len(), 3, "{wrong:?}");
        assert!(wrong[0].starts_with("`getCurrentGear` isn't a rusEFI function"));
        assert!(wrong[1].contains("rusEFI's Lua has only the math library"));
        assert!(wrong[2].contains("isn't one of rusEFI's sensors"));
    }

    #[test]
    fn epicefi_knows_its_own_names_and_not_rusefis() {
        let api = LuaApi::bundled(EcuType::EpicEFI);
        let src = "function onTick()\n  setEtb(getSensor(\"BrakePressure\"))\n  vin(1)\nend\n";
        let wrong = lua_check(src, &api);
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        assert_eq!(lua_check(src, &LuaApi::bundled(EcuType::RusEFI)).len(), 2);
        let offered = lua_completions("getSe", 5, &api);
        assert_eq!(offered.items[0].label, "getSensor");
        assert!(lua_hover(src, src.find("getSensor").unwrap(), &api).is_some());
    }

    #[test]
    fn strings_and_comments_hide_names() {
        let src = "-- tostring here\n--[[ pairs\n here ]]\nfunction onTick()\n  print(\"tostring [[ pairs\")\n  local s = [==[ ipairs ]] ]==]\nend\n";
        assert_eq!(fome(src), []);
    }

    #[test]
    fn completion_offers_fome_functions_by_what_is_typed() {
        let c = at("function onTick()\n  getS|\nend");
        assert_eq!(labels(&c)[0], "getSensor");
        assert!(labels(&c).contains(&"getSensorRaw"));
        assert_eq!(c.replace, 20..24);
        let first = &c.items[0];
        assert_eq!(first.kind, LuaItemKind::Function);
        assert_eq!(
            first.detail.as_deref(),
            Some("getSensor(name) → number | nil")
        );
        assert!(
            at("x = |").items.is_empty(),
            "nothing typed, nothing offered"
        );
        assert!(at("-- getS|").items.is_empty());
    }

    #[test]
    fn completion_offers_keywords_and_the_scripts_names() {
        let c = at("local launchRpm = 4000\nfunction onTick()\n  if rpm > lau|\nend");
        assert_eq!(labels(&c), ["launchRpm"]);
        let c = at("lo|");
        assert_eq!(labels(&c), ["local"]);
    }

    #[test]
    fn completion_offers_sensors_in_a_sensor_string() {
        let c = at("local v = getSensor(\"Veh|\")");
        assert_eq!(labels(&c), ["VehicleSpeed"]);
        assert_eq!(c.replace, 21..24, "the whole name is replaced");
        let c = at("local v = getSensor(\"Veh|");
        assert_eq!(c.replace, 21..24);
        let c = at("Sensor.new(\"|\")");
        assert_eq!(c.items.len(), FOME_SENSORS.len());
        assert!(at("print(\"Veh|\")").items.is_empty());
    }

    #[test]
    fn completion_offers_members_after_a_dot_or_colon() {
        let c = at("local t = Timer.new()\nt:|");
        assert_eq!(labels(&c), ["reset", "getElapsedSeconds"]);
        assert_eq!(c.items[0].kind, LuaItemKind::Method);
        let c = at("local p = Pid.new(1, 0, 0, -10, 10)\np:se|");
        assert_eq!(labels(&c), ["setOffset"]);
        let c = at("local p = Pid.new(1, 0, 0, -10, 10)\np:set|");
        assert_eq!(labels(&c), ["setOffset", "reset"]);
        let c = at("x = math.fl|");
        assert_eq!(labels(&c), ["floor"]);
        let c = at("x = math.|");
        assert_eq!(c.items.len(), LUA_MATH.len());
        assert_eq!(labels(&at("Timer.|")), ["new"]);
        assert!(at("cfg.|").items.is_empty());
    }

    #[test]
    fn hover_names_functions_methods_and_math() {
        let src = "local t = Timer.new()\nfunction onTick()\n  local c = getSensor(\"Clt\")\n  t:reset()\n  local f = math.floor(1)\nend\n";
        let api = LuaApi::bundled(EcuType::FOME);
        let hover =
            |word: &str| lua_hover(src, src.find(word).unwrap() + 1, &api).map(|f| &*f.name);
        assert_eq!(hover("getSensor"), Some("getSensor"));
        assert_eq!(hover("reset"), Some("Timer:reset"));
        assert_eq!(hover("floor"), Some("math.floor"));
        assert_eq!(hover("Timer"), Some("Timer.new"));
        assert_eq!(hover("onTick"), Some("onTick"));
        assert_eq!(hover("local c"), None);
        assert_eq!(
            lua_hover(src, 30, &LuaApi::bundled(EcuType::Speeduino)),
            None
        );
    }

    #[test]
    fn a_proposal_marks_only_the_lines_it_adds_or_changes() {
        let before = "setTickRate(50)\nfunction onTick()\n  local rpm = getSensor(\"Rpm\")\nend\n";
        let after = "setTickRate(50)\nfunction onTick()\n  local rpm = getSensor(\"Rpm\") or 0\n  print(rpm)\nend\n";
        assert_eq!(lua_changed_rows(before, after), (vec![2, 3], 1));
        assert_eq!(lua_changed_rows(before, before), (vec![], 0));
        assert_eq!(lua_changed_rows("", "a\nb"), (vec![0, 1], 0));
        assert_eq!(lua_changed_rows("a\nb", ""), (vec![], 2));
    }
}
