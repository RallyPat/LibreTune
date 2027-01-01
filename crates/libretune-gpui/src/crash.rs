//! When the app crashes: a report kept for the next start.
//!
//! A panic on the main thread ends a GPUI app: the window's state can't be
//! trusted after one unwinds through a render, so there is nothing like a
//! per-tab error boundary to catch it in. Instead the panic hook writes what
//! happened (message, where, backtrace) to `last-crash.txt` in the app data
//! folder, and the next start shows it in the error dialog, with "Copy for
//! Bug Report".
//!
//! A panic on another thread (the backend's tasks) usually leaves the app
//! running, with that task gone: it is shown right away ([`show_background`]).
//! Some still end it (a panic on a system worker thread), so it is kept in
//! the file as well, until it has been shown.

use std::backtrace::Backtrace;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use futures::channel::mpsc::{unbounded, UnboundedReceiver, UnboundedSender};
use futures::StreamExt as _;
use gpui_kit::{AnyWindowHandle, App};
use libretune_backend::log_file::without_home;

const FILE: &str = "last-crash.txt";

/// Panics on other threads, on their way to the window.
static BACKGROUND: OnceLock<UnboundedSender<Background>> = OnceLock::new();

/// A panic that didn't end the app.
pub struct Background {
    /// Where in the code, to show each only once.
    place: String,
    report: String,
}

/// Keep the report of a panic in `dir`, then let the default hook print it
/// as usual. The panics on other threads come out of the receiver.
pub fn install(dir: PathBuf) -> UnboundedReceiver<Background> {
    let (sender, receiver) = unbounded();
    let _ = BACKGROUND.set(sender);
    let default = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current().name().map(str::to_string);
        let message = info.payload_as_str().unwrap_or("(no message)");
        let place = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "(unknown)".into());
        let trace = from_the_panic(&Backtrace::force_capture().to_string());
        let report = without_home(&report(message, &place, &trace));
        keep(&dir, &report);
        log::error!(
            "crash on thread {}\n{report}",
            thread.as_deref().unwrap_or("(unnamed)")
        );
        if thread.as_deref() != Some("main") {
            if let Some(sender) = BACKGROUND.get() {
                let _ = sender.unbounded_send(Background { place, report });
            }
        }
        default(info);
    }));
    receiver
}

/// Show the panics on other threads as they happen, each place in the code
/// once: a task that is started again can fail the same way every second.
pub fn show_background(
    mut panics: UnboundedReceiver<Background>,
    dir: PathBuf,
    window: AnyWindowHandle,
    cx: &mut App,
) {
    cx.spawn(async move |cx| {
        let mut shown = HashSet::new();
        while let Some(panic) = panics.next().await {
            // The app is still running, so the next start has nothing to say.
            let _ = take(&dir);
            if !shown.insert(panic.place) {
                continue;
            }
            cx.update(|cx| {
                crate::notify::error_dialog(
                    window,
                    "Something went wrong in the background",
                    "A part of LibreTune stopped because of a bug. The rest keeps running, \
                     but what you were doing may not have finished. Restart LibreTune when \
                     you can.",
                    Some(panic.report),
                    cx,
                );
            });
        }
    })
    .detach();
}

/// What a crash report says.
pub fn report(message: &str, place: &str, trace: &str) -> String {
    format!("Panic: {message}\nAt: {place}\n\nBacktrace:\n{trace}")
}

/// `trace` from the code that panicked on: the frames on top of it are
/// the standard library's (backtrace, panic handling, `unwrap`) and this
/// hook.
pub fn from_the_panic(trace: &str) -> String {
    let lines: Vec<&str> = trace.lines().collect();
    // A frame starts with its number: "  12: name".
    let is_frame = |l: &str| {
        let t = l.trim_start();
        t.split_once(": ")
            .is_some_and(|(n, _)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    };
    let machinery = |l: &str| {
        let n = frame_name(l).trim_start_matches('<');
        [
            "std::",
            "core::",
            "alloc::",
            "__rustc::",
            "libretune::crash::",
        ]
        .iter()
        .any(|p| n.starts_with(p))
    };
    // Skip the frames on top that are the machinery; the rest of the stack
    // has its own `std::panicking` frames (`main`'s catch_unwind) and stays.
    let first = lines.iter().position(|l| is_frame(l) && !machinery(l));
    match first {
        Some(i) if i > 0 => lines[i..].join("\n"),
        _ => trace.to_string(),
    }
}

/// A backtrace frame's name, without its number: "std::panicking::...".
fn frame_name(line: &str) -> &str {
    line.trim_start().split_once(": ").map_or("", |(_, n)| n)
}

/// Write `report` for the next start. Never panics: this runs in the hook.
fn keep(dir: &Path, report: &str) {
    let _ = fs::create_dir_all(dir);
    let _ = fs::write(dir.join(FILE), report);
}

/// The last crash's report, once: taking it removes it.
pub fn take(dir: &Path) -> Option<String> {
    let path = dir.join(FILE);
    let report = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    (!report.trim().is_empty()).then_some(report)
}

#[cfg(test)]
mod tests {
    use super::{from_the_panic, keep, report, take};

    #[test]
    fn the_backtrace_starts_where_the_panic_happened() {
        let trace = "   0: std::backtrace_rs::backtrace::libunwind::trace\n\
                     \x20            at /rustc/library/backtrace.rs:1\n\
                     \x20  1: libretune::crash::install::{{closure}}\n\
                     \x20  2: <alloc::boxed::Box<dyn Fn(&PanicHookInfo)> as Fn>::call\n\
                     \x20  3: std::panicking::panic_with_hook\n\
                     \x20  4: __rustc::rust_begin_unwind\n\
                     \x20  5: core::panicking::panic_fmt\n\
                     \x20  6: libretune::table::edit\n\
                     \x20            at src/table.rs:10:5\n\
                     \x20  7: std::panicking::catch_unwind::do_call\n\
                     \x20  8: main";
        let kept = from_the_panic(trace);
        assert!(
            kept.trim_start().starts_with("6: libretune::table::edit"),
            "{kept}"
        );
        assert!(kept.contains("src/table.rs:10:5") && kept.contains("8: main"));
        // Nothing recognisable: kept whole.
        assert_eq!(from_the_panic("0: main"), "0: main");
    }

    #[test]
    fn a_kept_report_is_shown_once() {
        let dir = std::env::temp_dir().join(format!("lt-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(take(&dir), None, "nothing before a crash");
        let text = report("index out of bounds", "src/table.rs:10:5", "0: main");
        keep(&dir, &text);
        let shown = take(&dir).expect("the crash is reported");
        assert!(shown.contains("index out of bounds"));
        assert!(shown.contains("src/table.rs:10:5"));
        assert!(shown.contains("Backtrace:\n0: main"));
        assert_eq!(take(&dir), None, "and only once");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
