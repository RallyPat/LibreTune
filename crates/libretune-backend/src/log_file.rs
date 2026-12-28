//! The app's log file: one for each run, in the app data folder's `logs`.
//!
//! It is what a bug report can include. It stays small: the newest
//! [`KEPT_RUNS`] runs are kept, and a run that logs more than [`MAX_BYTES`]
//! moves on to a new file, keeping the one before it as `….old.log`.

use std::fs::{self, File};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// How many runs' files stay.
const KEPT_RUNS: usize = 10;
/// How big one file gets.
const MAX_BYTES: u64 = 5 * 1024 * 1024;

const PREFIX: &str = "libretune-";

/// Where the log files are.
pub fn folder(app_data: &Path) -> PathBuf {
    app_data.join("logs")
}

/// This run's log file, open for writing.
pub struct LogFile {
    path: PathBuf,
    max: u64,
    open: Mutex<Open>,
}

struct Open {
    file: File,
    written: u64,
}

impl LogFile {
    /// Start this run's file in `folder`, named after `started`
    /// (`2026-12-28-153012`), and remove the oldest runs' files.
    pub fn start(folder: &Path, started: &str) -> std::io::Result<Self> {
        Self::with_limit(folder, started, MAX_BYTES)
    }

    fn with_limit(folder: &Path, started: &str, max: u64) -> std::io::Result<Self> {
        fs::create_dir_all(folder)?;
        // The process id tells two copies started in the same second apart.
        let name = format!("{PREFIX}{started}-{}.log", std::process::id());
        let path = folder.join(name);
        let file = File::create(&path)?;
        remove_old(folder);
        Ok(Self {
            path,
            max,
            open: Mutex::new(Open { file, written: 0 }),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Add `line`. Written straight to the file, so a crash right after
    /// doesn't lose it. A log that can't be written never stops the app.
    pub fn write(&self, line: &str) {
        let mut open = match self.open.lock() {
            Ok(open) => open,
            Err(poisoned) => poisoned.into_inner(),
        };
        let size = line.len() as u64 + 1;
        if open.written > 0 && open.written + size > self.max {
            // Renaming an open file fails on Windows, so copy it aside.
            let _ = fs::copy(&self.path, self.path.with_extension("old.log"));
            if let Ok(file) = File::create(&self.path) {
                *open = Open { file, written: 0 };
            }
        }
        if open.file.write_all(format!("{line}\n").as_bytes()).is_ok() {
            open.written += size;
        }
    }
}

/// `text` with the home folder in it written as `~`: its name is often the
/// user's, and logs and crash reports get posted in public.
pub fn without_home(text: &str) -> String {
    match dirs::home_dir() {
        Some(home) => hide(text, &home.to_string_lossy()),
        None => text.to_string(),
    }
}

fn hide(text: &str, home: &str) -> String {
    let home = home.trim_end_matches(['/', '\\']);
    if home.is_empty() {
        return text.to_string();
    }
    // `{:?}` doubles a Windows path's backslashes.
    text.replace(&home.replace('\\', "\\\\"), "~")
        .replace(home, "~")
}

/// Keep the newest runs' files. Their names sort by the time they started.
fn remove_old(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.starts_with(PREFIX) && n.ends_with(".log"))
        .collect();
    let run = |name: &str| {
        name.trim_end_matches(".log")
            .trim_end_matches(".old")
            .to_string()
    };
    names.sort_by_key(|n| std::cmp::Reverse(run(n)));
    let mut runs: Vec<String> = names.iter().map(|n| run(n)).collect();
    runs.dedup();
    for name in &names {
        if !runs.iter().take(KEPT_RUNS).any(|r| *r == run(name)) {
            let _ = fs::remove_file(folder.join(name));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{folder, hide, LogFile, KEPT_RUNS};
    use std::fs;

    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn the_home_folder_is_not_named() {
        assert_eq!(hide("open /home/ann/a.msq", "/home/ann"), "open ~/a.msq");
        let home = r"C:\Users\Ann";
        assert_eq!(hide(r"open C:\Users\Ann\a.msq", home), r"open ~\a.msq");
        assert_eq!(hide(r#""C:\\Users\\Ann\\a.msq""#, home), r#""~\\a.msq""#);
        assert_eq!(hide("open /a.msq", "/"), "open /a.msq");
    }

    #[test]
    fn a_line_is_in_the_file_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let log = LogFile::start(&folder(dir.path()), "2026-12-28-153012").unwrap();
        log.write("first");
        log.write("second");
        assert_eq!(fs::read_to_string(log.path()).unwrap(), "first\nsecond\n");
    }

    #[test]
    fn only_the_newest_runs_stay_and_other_files_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("notes.txt"), "mine").unwrap();
        for run in 10..25 {
            let base = format!("libretune-2026-12-{run}-100000-1");
            fs::write(dir.path().join(format!("{base}.log")), "x").unwrap();
            fs::write(dir.path().join(format!("{base}.old.log")), "x").unwrap();
        }
        let log = LogFile::start(dir.path(), "2026-12-28-153012").unwrap();
        let names = names(dir.path());
        assert!(names.contains(&"notes.txt".to_string()));
        assert!(log.path().exists());
        // This run, the nine before it (two files each), and the note.
        assert_eq!(names.len(), 1 + 2 * (KEPT_RUNS - 1) + 1, "{names:?}");
        assert!(names[0].contains("2026-12-16"), "{names:?}");
    }

    #[test]
    fn a_run_that_logs_a_lot_keeps_its_newest_lines() {
        let dir = tempfile::tempdir().unwrap();
        let log = LogFile::with_limit(dir.path(), "2026-12-28-153012", 100).unwrap();
        for i in 0..1000 {
            log.write(&format!("line {i}"));
        }
        let now = fs::read_to_string(log.path()).unwrap();
        assert!(now.ends_with("line 999\n"));
        let total: u64 = fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().metadata().unwrap().len())
            .sum();
        assert!(total <= 200, "{total}");
        assert_eq!(names(dir.path()).len(), 2);
    }
}
