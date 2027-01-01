//! What our crates print, sent to the log.
//!
//! A packaged app has no console: on Windows and macOS anything printed is
//! gone. Each of our crates defines its own `eprintln!` (at the top of its
//! root) that calls [`line`], so those messages reach the log file too.

use std::fmt::Arguments;

use log::Level;

/// Log one printed message. A `[WARN]`, `[INFO]`, `[DEBUG]` or `[ERROR]` in
/// front of it is its level; without one it is information.
pub fn line(target: &str, message: Arguments) {
    let text = message.to_string();
    let (level, text) = level_of(&text);
    log::log!(target: target, level, "{text}");
}

fn level_of(text: &str) -> (Level, &str) {
    let text = text.trim();
    for (tag, level) in [
        ("[ERROR]", Level::Error),
        ("[WARN]", Level::Warn),
        ("Warning:", Level::Warn),
        ("[INFO]", Level::Info),
        ("[DEBUG]", Level::Debug),
    ] {
        if let Some(rest) = text.strip_prefix(tag) {
            return (level, rest.trim_start());
        }
    }
    (Level::Info, text)
}

#[cfg(test)]
mod tests {
    use super::level_of;
    use log::Level;

    #[test]
    fn a_tag_in_front_is_the_level() {
        assert_eq!(level_of("[WARN] no page 3"), (Level::Warn, "no page 3"));
        assert_eq!(level_of("\n[DEBUG] x"), (Level::Debug, "x"));
        assert_eq!(level_of("[curve] y"), (Level::Info, "[curve] y"));
        assert_eq!(level_of("Warning: z"), (Level::Warn, "z"));
    }
}
