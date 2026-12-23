//! What the libraries log (GPUI, the graphics driver layer), on stderr.
//!
//! Without this their errors are lost, and a window that stays black on
//! someone's machine leaves nothing to report. Warnings and errors by
//! default; `LIBRETUNE_LOG=info` (or `debug`, `off`…) changes that.

use log::{LevelFilter, Log, Metadata, Record};

struct Stderr;

impl Log for Stderr {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            eprintln!(
                "[{}] {}: {}",
                record.level(),
                record.target(),
                record.args()
            );
        }
    }

    fn flush(&self) {}
}

/// The level `LIBRETUNE_LOG` asks for; anything else means warnings.
fn level(asked: Option<&str>) -> LevelFilter {
    asked
        .and_then(|level| level.trim().parse().ok())
        .unwrap_or(LevelFilter::Warn)
}

pub fn install() {
    if log::set_logger(&Stderr).is_ok() {
        log::set_max_level(level(std::env::var("LIBRETUNE_LOG").ok().as_deref()));
    }
}

#[cfg(test)]
mod tests {
    use super::level;
    use log::LevelFilter;

    #[test]
    fn warnings_show_unless_another_level_is_asked_for() {
        assert_eq!(level(None), LevelFilter::Warn);
        assert_eq!(level(Some("nonsense")), LevelFilter::Warn);
        assert_eq!(level(Some("debug")), LevelFilter::Debug);
        assert_eq!(level(Some("OFF")), LevelFilter::Off);
    }
}
