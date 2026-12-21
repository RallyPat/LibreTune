use crate::ini::expression::{Expr, Parser};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UserMathChannel {
    pub name: String,
    pub units: String,
    pub expression: String, // The source string
    /// Decimals to show it with (gauges, the status bar, logs' readouts);
    /// `None` leaves it to whoever shows it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub digits: Option<u8>,

    #[serde(skip)]
    pub cached_ast: Option<Expr>,
}

impl UserMathChannel {
    pub fn new(name: String, units: String, expression: String) -> Self {
        Self {
            name,
            units,
            expression,
            digits: None,
            cached_ast: None,
        }
    }

    pub fn compile(&mut self) -> Result<(), String> {
        let mut parser = Parser::new(&self.expression);
        match parser.parse() {
            Ok(expr) => {
                self.cached_ast = Some(expr);
                Ok(())
            }
            Err(e) => Err(e),
        }
    }
}

/// The functions a math channel's formula can call, with how: for
/// completion and the editor's reference line. Names are matched without
/// regard to case.
pub const MATH_FUNCTIONS: &[(&str, &str)] = &[
    ("abs", "abs(x): the value without its sign"),
    ("min", "min(a, b): the smaller"),
    ("max", "max(a, b): the larger"),
    ("if", "if(cond, then, else): then when cond isn't 0"),
    ("round", "round(x): to the nearest whole number"),
    ("floor", "floor(x): down to a whole number"),
    ("ceil", "ceil(x): up to a whole number"),
    ("trunc", "trunc(x): the whole part"),
    ("sqrt", "sqrt(x): the square root"),
    ("pow", "pow(x, y): x to the power y"),
    ("log", "log(x): the natural logarithm"),
    ("exp", "exp(x): e to the power x"),
    ("recip", "recip(x): 1 / x, 0 for 0"),
    ("sin", "sin(x): x in radians"),
    ("cos", "cos(x): x in radians"),
    ("tan", "tan(x): x in radians"),
    ("asin", "asin(x): in radians"),
    ("acos", "acos(x): in radians"),
    ("atan", "atan(x): in radians"),
    ("not", "not(x): 1 when x is 0, else 0"),
    ("timeNow", "timeNow(): seconds since LibreTune started"),
];

/// The names a formula reads, where they are: every identifier that isn't
/// a function call, with its byte range. For underlining unknown channels.
pub fn formula_names(src: &str) -> Vec<(std::ops::Range<usize>, &str)> {
    let bytes = src.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        if c.is_ascii_digit() || c == b'.' {
            // A number (with its exponent or a suffix), not a name.
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'.') {
                i += 1;
            }
            continue;
        }
        if c == b'"' {
            i += 1;
            while i < bytes.len() && bytes[i] != b'"' {
                i += 1;
            }
            i += 1;
            continue;
        }
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let mut j = i;
            while j < bytes.len() && bytes[j] == b' ' {
                j += 1;
            }
            if bytes.get(j) != Some(&b'(') {
                out.push((start..i, &src[start..i]));
            }
            continue;
        }
        i += 1;
    }
    out
}

/// One completion for a formula: a channel or a function.
#[derive(Debug, Clone, PartialEq)]
pub struct FormulaCompletion {
    pub name: String,
    /// Its label and units, or how a function is called.
    pub detail: String,
    pub function: bool,
}

/// What completes the word before `offset` in a formula: the byte range to
/// replace and the matches, names starting with the word first, then names
/// containing it, each group in the order given; at most `most`.
/// `channels` are (name, detail).
pub fn formula_completions(
    src: &str,
    offset: usize,
    channels: &[(String, String)],
    most: usize,
) -> (std::ops::Range<usize>, Vec<FormulaCompletion>) {
    let offset = offset.min(src.len());
    let start = src[..offset]
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_alphanumeric() || *c == '_')
        .last()
        .map_or(offset, |(i, _)| i);
    let word = src[start..offset].to_ascii_lowercase();
    if word.is_empty() || word.starts_with(|c: char| c.is_ascii_digit()) {
        return (start..offset, Vec::new());
    }
    let all = channels
        .iter()
        .map(|(n, d)| FormulaCompletion {
            name: n.clone(),
            detail: d.clone(),
            function: false,
        })
        .chain(MATH_FUNCTIONS.iter().map(|(n, d)| FormulaCompletion {
            name: n.to_string(),
            detail: d.to_string(),
            function: true,
        }));
    let (mut first, mut then) = (Vec::new(), Vec::new());
    for c in all {
        let lower = c.name.to_ascii_lowercase();
        if lower == word {
            continue;
        }
        if lower.starts_with(&word) {
            first.push(c);
        } else if lower.contains(&word) {
            then.push(c);
        }
    }
    first.extend(then);
    first.truncate(most);
    (start..offset, first)
}

/// A recent stretch of a value, as a graph draws it: each point as
/// fractions across (oldest 0, now 1) and up, and the value axis' ticks
/// as (fraction up, value). Samples are (seconds ago, value).
/// A [`recent_trace`]: the points, and the value axis' ticks.
pub type Trace = (Vec<(f32, f32)>, Vec<(f32, f64)>);

pub fn recent_trace(samples: &[(f64, f64)], span: f64) -> Trace {
    let shown: Vec<(f64, f64)> = samples
        .iter()
        .copied()
        .filter(|(ago, v)| *ago <= span && v.is_finite())
        .collect();
    if shown.is_empty() {
        return (Vec::new(), Vec::new());
    }
    let (mut lo, mut hi) = shown.iter().fold((f64::MAX, f64::MIN), |(lo, hi), (_, v)| {
        (lo.min(*v), hi.max(*v))
    });
    if hi - lo < 1e-9 {
        let pad = if hi.abs() < 1e-9 { 1.0 } else { hi.abs() * 0.1 };
        lo -= pad;
        hi += pad;
    }
    // Out to the round values either side, so the axis is labelled at both
    // ends and the line stays between them.
    let inner = crate::curve_plot::ticks(lo, hi, 4);
    let step = match inner.as_slice() {
        [a, b, ..] => b - a,
        _ => (hi - lo) / 2.0,
    };
    let (lo, hi) = ((lo / step).floor() * step, (hi / step).ceil() * step);
    let ticks: Vec<f64> = (0..=((hi - lo) / step).round() as usize)
        .map(|i| lo + step * i as f64)
        .map(|t| if t.abs() < step * 1e-6 { 0.0 } else { t })
        .collect();
    let up = |v: f64| ((v - lo) / (hi - lo)) as f32;
    let points = shown
        .iter()
        .map(|(ago, v)| ((1.0 - ago / span) as f32, up(*v)))
        .collect();
    (points, ticks.into_iter().map(|t| (up(t), t)).collect())
}

/// Collect every `Expr::Variable` name referenced by an expression.
///
/// Function names are not variables: in `max(a, b)` this yields `a` and `b`.
/// Public so the app can check a user-authored math channel against the
/// channels an INI actually declares.
pub fn collect_expression_variables(expr: &Expr, out: &mut std::collections::HashSet<String>) {
    match expr {
        Expr::Literal(_) => {}
        Expr::Variable(name) => {
            out.insert(name.clone());
        }
        Expr::Binary(a, _, b) => {
            collect_expression_variables(a, out);
            collect_expression_variables(b, out);
        }
        Expr::Ternary(a, b, c) => {
            collect_expression_variables(a, out);
            collect_expression_variables(b, out);
            collect_expression_variables(c, out);
        }
        Expr::Unary(_, a) => collect_expression_variables(a, out),
        Expr::FunctionCall(_, args) => {
            for a in args {
                collect_expression_variables(a, out);
            }
        }
    }
}

/// Dependency-aware evaluation order for user math channels.
///
/// Channels are evaluated by inserting each result into the shared value map,
/// so a channel can only see the channels evaluated before it. Iterating in
/// stored (creation) order makes a forward reference — a channel referencing
/// another math channel created after it — silently read 0 forever (issue
/// #127). This returns indices in dependency order (Kahn's algorithm, stable
/// with respect to stored order among ready channels), so creation order no
/// longer matters. Channels involved in a reference cycle can't be ordered;
/// they are appended in stored order, which matches the old behavior for
/// exactly that unresolvable case.
///
/// Compiles any channel whose AST isn't cached yet (same as the evaluation
/// loops did); channels that fail to compile have no dependencies.
pub fn math_channel_evaluation_order(channels: &mut [UserMathChannel]) -> Vec<usize> {
    use std::collections::{HashMap, HashSet};

    let n = channels.len();
    if n <= 1 {
        return (0..n).collect();
    }

    for ch in channels.iter_mut() {
        if ch.cached_ast.is_none() {
            let _ = ch.compile();
        }
    }

    let index_by_name: HashMap<&str, usize> = channels
        .iter()
        .enumerate()
        .map(|(i, c)| (c.name.as_str(), i))
        .collect();

    // deps[i] = indices of math channels that channel i references.
    let mut deps: Vec<HashSet<usize>> = vec![HashSet::new(); n];
    for (i, ch) in channels.iter().enumerate() {
        if let Some(expr) = &ch.cached_ast {
            let mut vars = HashSet::new();
            collect_expression_variables(expr, &mut vars);
            for v in vars {
                if let Some(&j) = index_by_name.get(v.as_str()) {
                    if j != i {
                        deps[i].insert(j);
                    }
                }
            }
        }
    }

    // Kahn's algorithm, scanning in stored order each round so the result is
    // deterministic and matches stored order whenever dependencies allow.
    let mut ordered = Vec::with_capacity(n);
    let mut placed = vec![false; n];
    loop {
        let mut progressed = false;
        for i in 0..n {
            if !placed[i] && deps[i].iter().all(|&j| placed[j]) {
                placed[i] = true;
                ordered.push(i);
                progressed = true;
            }
        }
        if !progressed {
            break;
        }
    }

    // Anything left is part of a reference cycle: append in stored order.
    for (i, done) in placed.iter().enumerate() {
        if !done {
            ordered.push(i);
        }
    }

    ordered
}

pub fn save_math_channels(path: &Path, channels: &[UserMathChannel]) -> Result<(), String> {
    let json = serde_json::to_string_pretty(channels).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| e.to_string())
}

pub fn load_math_channels(path: &Path) -> Result<Vec<UserMathChannel>, String> {
    if !path.exists() {
        return Ok(Vec::new());
    }

    let content = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut channels: Vec<UserMathChannel> =
        serde_json::from_str(&content).map_err(|e| e.to_string())?;

    // Compile them after loading
    for channel in &mut channels {
        // We suppress errors here - invalid channels will fail at runtime
        // or be flagged in the UI, but shouldn't prevent loading
        let _ = channel.compile();
    }

    Ok(channels)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_user_math_channel_compile() {
        let mut ch = UserMathChannel::new(
            "test".to_string(),
            "psi".to_string(),
            "(map - 100) * 0.1".to_string(),
        );
        assert!(ch.cached_ast.is_none());
        assert!(ch.compile().is_ok());
        assert!(ch.cached_ast.is_some());
    }

    #[test]
    fn test_invalid_expression() {
        let mut ch = UserMathChannel::new("bad".to_string(), "".to_string(), "map + ".to_string());
        assert!(ch.compile().is_err());
    }

    fn variables_of(expr: &str) -> Vec<String> {
        let ast = Parser::new(expr).parse().expect("expression should parse");
        let mut vars = std::collections::HashSet::new();
        collect_expression_variables(&ast, &mut vars);
        let mut v: Vec<String> = vars.into_iter().collect();
        v.sort();
        v
    }

    /// The app's unknown-variable check relies on this: a function's NAME
    /// must not be reported as a variable, or `max(a, b)` would flag `max`
    /// as an unknown channel and users would learn to ignore the warning.
    #[test]
    fn function_names_are_not_variables() {
        assert_eq!(variables_of("max(rpm, tps)"), ["rpm", "tps"]);
        assert_eq!(variables_of("min(map, 100) * 2"), ["map"]);
    }

    #[test]
    fn collects_variables_across_operators_and_ternaries() {
        assert_eq!(
            variables_of("rpm / 1000 + (tps > 5 ? map : clt)"),
            ["clt", "map", "rpm", "tps"]
        );
        // A literal-only expression references nothing.
        assert!(variables_of("1.5 + 2 * 3").is_empty());
        // The same name twice is reported once.
        assert_eq!(variables_of("rpm * rpm"), ["rpm"]);
    }

    fn ch(name: &str, expr: &str) -> UserMathChannel {
        UserMathChannel::new(name.to_string(), String::new(), expr.to_string())
    }

    #[test]
    fn forward_reference_evaluates_dependency_first() {
        // The issue #127 repro: Boost_Warn created BEFORE Boost_PSI, but it
        // references Boost_PSI — so Boost_PSI must be evaluated first.
        let mut channels = vec![
            ch("Boost_Warn", "Boost_PSI > 5 ? 1 : 0"),
            ch("Boost_PSI", "(map - 100) * 0.145"),
        ];
        let order = math_channel_evaluation_order(&mut channels);
        assert_eq!(order, vec![1, 0]);

        // And evaluating in that order actually produces the right values.
        let mut data = std::collections::HashMap::from([("map".to_string(), 150.0)]);
        for &i in &order {
            let expr = channels[i].cached_ast.as_ref().unwrap();
            let v = crate::ini::expression::evaluate_simple(expr, &data)
                .unwrap()
                .as_f64();
            data.insert(channels[i].name.clone(), v);
        }
        assert!((data["Boost_PSI"] - 7.25).abs() < 1e-9);
        assert_eq!(data["Boost_Warn"], 1.0);
    }

    #[test]
    fn chain_orders_transitively_and_independents_keep_stored_order() {
        // c -> b -> a defined in reverse; x is independent and stays put
        // relative to its dependency-free peers.
        let mut channels = vec![
            ch("c", "b + 1"),
            ch("x", "map * 2"),
            ch("b", "a + 1"),
            ch("a", "rpm / 100"),
        ];
        let order = math_channel_evaluation_order(&mut channels);
        let pos = |name: &str| {
            order
                .iter()
                .position(|&i| channels[i].name == name)
                .unwrap()
        };
        assert!(pos("a") < pos("b"));
        assert!(pos("b") < pos("c"));
        // x has no deps: it must come before the channels that wait on others.
        assert!(pos("x") < pos("b"));
    }

    #[test]
    fn cycle_falls_back_to_stored_order_without_losing_channels() {
        let mut channels = vec![ch("p", "q + 1"), ch("q", "p + 1"), ch("solo", "rpm")];
        let order = math_channel_evaluation_order(&mut channels);
        // Every channel appears exactly once.
        let mut seen = order.clone();
        seen.sort_unstable();
        assert_eq!(seen, vec![0, 1, 2]);
        // solo is orderable and comes first; the cycle keeps stored order.
        assert_eq!(order, vec![2, 0, 1]);
    }

    #[test]
    fn invalid_expression_still_included_in_order() {
        let mut channels = vec![ch("bad", "map + "), ch("good", "rpm * 2")];
        let order = math_channel_evaluation_order(&mut channels);
        let mut seen = order.clone();
        seen.sort_unstable();
        assert_eq!(seen, vec![0, 1]);
    }

    #[test]
    fn test_persistence() {
        let temp_dir = std::env::temp_dir().join("libretune_test_math");
        fs::create_dir_all(&temp_dir).unwrap();
        let file_path = temp_dir.join("math_channels.json");

        let channels = vec![
            UserMathChannel::new("A".to_string(), "u".to_string(), "1+1".to_string()),
            UserMathChannel::new("B".to_string(), "v".to_string(), "2*2".to_string()),
        ];

        assert!(save_math_channels(&file_path, &channels).is_ok());

        let loaded = load_math_channels(&file_path).unwrap();
        assert_eq!(loaded.len(), 2);
        assert_eq!(loaded[0].name, "A");
        // Check if expression was preserved
        assert_eq!(loaded[0].expression, "1+1");
        // Check if it was compiled during load
        assert!(loaded[0].cached_ast.is_some());

        fs::remove_dir_all(temp_dir).unwrap();
    }

    #[test]
    fn a_formula_names_its_channels_but_not_its_functions_or_numbers() {
        let names: Vec<_> = formula_names("max(afr - afrTarget, 0) / 14.7 + rpm_2 * 1e3")
            .into_iter()
            .map(|(r, n)| (r.start, n))
            .collect();
        assert_eq!(names, vec![(4, "afr"), (10, "afrTarget"), (33, "rpm_2")]);
        assert!(formula_names("if (x, \"y\", 2)")
            .iter()
            .all(|(_, n)| *n == "x"));
    }

    #[test]
    fn digits_are_optional_in_the_saved_file() {
        let old: UserMathChannel =
            serde_json::from_str(r#"{"name":"a","units":"x","expression":"1"}"#).unwrap();
        assert_eq!(old.digits, None);
        let mut new = UserMathChannel::new("a".into(), "x".into(), "1".into());
        new.digits = Some(2);
        let back: UserMathChannel =
            serde_json::from_str(&serde_json::to_string(&new).unwrap()).unwrap();
        assert_eq!(back.digits, Some(2));
    }

    #[test]
    fn completion_offers_channels_then_functions_by_the_word_typed() {
        let channels = vec![
            ("afr".to_string(), "AFR".to_string()),
            ("afrTarget".to_string(), "Target AFR".to_string()),
            ("map".to_string(), "MAP kPa".to_string()),
        ];
        let (range, found) = formula_completions("(af - 1", 3, &channels, 10);
        assert_eq!(range, 1..3);
        let names: Vec<_> = found.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["afr", "afrTarget"]);
        let (_, found) = formula_completions("ma", 2, &channels, 10);
        let names: Vec<_> = found.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["map", "max"]);
        assert!(found[1].function);
        assert!(formula_completions("1 + 2", 5, &channels, 10).1.is_empty());
        assert!(formula_completions("12", 2, &channels, 10).1.is_empty());
    }

    #[test]
    fn a_recent_trace_runs_oldest_to_now_inside_its_ticks() {
        let (points, ticks) =
            recent_trace(&[(30.0, -0.1), (15.0, 0.0), (0.0, 0.1), (40.0, 9.0)], 30.0);
        assert_eq!(
            points.len(),
            3,
            "the sample older than the span is left out"
        );
        assert_eq!(points[0].0, 0.0);
        assert_eq!(points[2].0, 1.0);
        assert!(points.iter().all(|(_, y)| (0.0..=1.0).contains(y)));
        assert!(ticks.len() >= 2 && ticks.iter().all(|(f, _)| (0.0..=1.0).contains(f)));
        assert_eq!(ticks.first().unwrap().0, 0.0, "labelled at the bottom");
        assert_eq!(ticks.last().unwrap().0, 1.0, "and at the top");
        let (flat, flat_ticks) = recent_trace(&[(1.0, 5.0), (0.0, 5.0)], 30.0);
        assert!(flat.iter().all(|(_, y)| *y > 0.0 && *y < 1.0) && !flat_ticks.is_empty());
        assert_eq!(recent_trace(&[], 30.0), (vec![], vec![]));
    }
}
