//! Where log messages go: stderr, and this run's file in the app data
//! folder's `logs` (backend `log_file`), as a packaged app has no console.
//!
//! Our own crates' messages from information up, the libraries' (GPUI, the
//! graphics driver layer) from warnings up; `LIBRETUNE_LOG=debug` (or `info`,
//! `off`…) sets one level for all.

use std::path::Path;

use libretune_backend::log_file::{folder, without_home, LogFile};
use log::{LevelFilter, Log, Metadata, Record};

struct Output {
    /// `None` when it couldn't be made (a full disk, say).
    file: Option<LogFile>,
    asked: Option<LevelFilter>,
}

impl Log for Output {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= level_for(metadata.target(), self.asked)
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        // Formatted before the file is locked: formatting can panic, and the
        // crash report logs too.
        let line = format!(
            "{} {:<5} {}: {}",
            chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f"),
            record.level(),
            record.target(),
            record.args()
        );
        let line = without_home(&line);
        // Not `eprintln!`: ours comes back here, and std's panics when stderr
        // is closed.
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), "{line}");
        if let Some(file) = &self.file {
            file.write(&line);
        }
    }

    fn flush(&self) {}
}

/// The level `LIBRETUNE_LOG` asks for, if it says one.
fn asked(value: Option<&str>) -> Option<LevelFilter> {
    value.and_then(|level| level.trim().parse().ok())
}

fn level_for(target: &str, asked: Option<LevelFilter>) -> LevelFilter {
    asked.unwrap_or(if target.starts_with("libretune") {
        LevelFilter::Info
    } else {
        LevelFilter::Warn
    })
}

/// Start logging, this run's file in `app_data`.
pub fn install(app_data: &Path) {
    let started = chrono::Local::now().format("%Y-%m-%d-%H%M%S").to_string();
    let file = LogFile::start(&folder(app_data), &started);
    let failed = file.as_ref().err().map(ToString::to_string);
    let asked = asked(std::env::var("LIBRETUNE_LOG").ok().as_deref());
    let output = Output {
        file: file.ok(),
        asked,
    };
    if log::set_boxed_logger(Box::new(output)).is_err() {
        return;
    }
    log::set_max_level(asked.unwrap_or(LevelFilter::Info));
    log::info!(
        "LibreTune {} (build {}), {} {}",
        env!("LIBRETUNE_VERSION"),
        env!("LIBRETUNE_BUILD_ID"),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
    if let Some(e) = failed {
        log::warn!("no log file for this run: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::{asked, level_for};
    use log::LevelFilter;

    #[test]
    fn our_information_and_the_libraries_warnings_unless_a_level_is_asked_for() {
        assert_eq!(asked(None), None);
        assert_eq!(asked(Some("nonsense")), None);
        assert_eq!(asked(Some("OFF")), Some(LevelFilter::Off));
        let ours = "libretune_backend::connection";
        assert_eq!(level_for(ours, None), LevelFilter::Info);
        assert_eq!(level_for("wgpu_core", None), LevelFilter::Warn);
        for target in [ours, "wgpu_core"] {
            assert_eq!(level_for(target, asked(Some("debug"))), LevelFilter::Debug);
        }
    }
}
