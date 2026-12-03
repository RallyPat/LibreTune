//! Dump what the INI parser makes of a set of real ECU definitions, one sorted
//! line per item, so two parser versions can be compared with `diff`.
//!
//! ```text
//! cargo run -q -p libretune-core --example ini_corpus_dump -- \
//!     [--symbols LAMBDA,CELSIUS] <file.ini | directory>...
//! ```
//!
//! Directories are searched recursively for `*.ini`. Each line starts with the
//! INI's path (relative to the directory it was found under) and a kind:
//! `const`, `och` (output channel), `gauge`, `table` or `curve`, followed by the
//! fields that decide how a value is read, scaled and shown. A file that fails
//! to load prints a single `ERROR` line.
//!
//! `scripts/ini-corpus-diff.sh` runs this against a base git ref and the working
//! tree and summarises the difference; see
//! `.github/skills/firmware-reference/SKILL.md` for how that is used as evidence.

use libretune_core::ini::{set_default_symbols, EcuDefinition};
use std::path::{Path, PathBuf};

fn main() {
    let mut symbols: Vec<String> = Vec::new();
    let mut inputs: Vec<PathBuf> = Vec::new();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--symbols" {
            let list = args.next().unwrap_or_default();
            symbols = list
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from)
                .collect();
        } else {
            inputs.push(PathBuf::from(arg));
        }
    }
    if inputs.is_empty() {
        eprintln!("usage: ini_corpus_dump [--symbols A,B] <file.ini | directory>...");
        std::process::exit(2);
    }
    set_default_symbols(symbols);

    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for input in &inputs {
        if input.is_dir() {
            collect_inis(input, input, &mut files);
        } else {
            let label = input
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| input.display().to_string());
            files.push((label, input.clone()));
        }
    }
    files.sort();

    for (label, path) in files {
        // from_file, as the app loads INIs: it handles non-UTF-8 vendor files
        // and resolves `#include` relative to the INI.
        match EcuDefinition::from_file(&path) {
            Ok(def) => dump(&label, &def),
            Err(e) => println!("{label}|ERROR|{e}"),
        }
    }
}

fn collect_inis(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_inis(root, &path, out);
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
        {
            let label = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .display()
                .to_string();
            out.push((label, path));
        }
    }
}

fn dump(file: &str, def: &EcuDefinition) {
    let mut lines: Vec<String> = Vec::new();

    for (name, c) in &def.constants {
        lines.push(format!(
            "{file}|const|{name}|page={} offset={} type={:?} shape={:?} bits={:?}+{:?} \
             units={:?} scale={} translate={} min={} max={} options={:?}",
            c.page,
            c.offset,
            c.data_type,
            c.shape,
            c.bit_position,
            c.bit_size,
            c.units,
            c.scale,
            c.translate,
            c.min,
            c.max,
            c.bit_options,
        ));
    }
    for (name, c) in &def.output_channels {
        lines.push(format!(
            "{file}|och|{name}|type={:?} offset={} bits={:?}+{:?} units={:?} scale={} \
             translate={} expression={:?}",
            c.data_type,
            c.offset,
            c.bit_position,
            c.bit_count,
            c.units,
            c.scale,
            c.translate,
            c.expression,
        ));
    }
    for (name, g) in &def.gauges {
        lines.push(format!(
            "{file}|gauge|{name}|channel={} title={:?} units={:?} range={}..{} \
             danger={}/{} warning={}/{}",
            g.channel,
            g.title,
            g.units,
            g.lo,
            g.hi,
            g.low_danger,
            g.high_danger,
            g.low_warning,
            g.high_warning,
        ));
    }
    for (name, t) in &def.tables {
        lines.push(format!(
            "{file}|table|{name}|map={} x={} y={:?} x_channel={:?} y_channel={:?} size={}x{}",
            t.map, t.x_bins, t.y_bins, t.x_output_channel, t.y_output_channel, t.x_size, t.y_size,
        ));
    }
    for (name, c) in &def.curves {
        lines.push(format!(
            "{file}|curve|{name}|x={} y={} x_channel={:?} x_axis={:?} y_axis={:?}",
            c.x_bins, c.y_bins, c.x_output_channel, c.x_axis, c.y_axis,
        ));
    }

    lines.sort();
    for line in lines {
        println!("{line}");
    }
}
