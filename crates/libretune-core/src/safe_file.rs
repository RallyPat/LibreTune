//! Writing files that must survive a crash, a full disk or a power cut.
//!
//! `std::fs::write` empties the file first and then fills it, so anything
//! that stops it halfway leaves a cut-off file where the user's tune was.
//! [`write`] puts the new content in a second file in the same folder, waits
//! until it is on the disk, and only then gives it the real name: whatever
//! happens, the name points at the whole old file or the whole new one.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// Write `content` to `path`, replacing what is there in one step.
pub fn write(path: impl AsRef<Path>, content: impl AsRef<[u8]>) -> io::Result<()> {
    // Replacing a link would cut it loose from the file it stands for.
    let path = match fs::symlink_metadata(&path) {
        Ok(m) if m.file_type().is_symlink() => fs::canonicalize(&path)?,
        _ => path.as_ref().to_path_buf(),
    };
    let existing = fs::metadata(&path).ok();
    if let Some(meta) = &existing {
        // A rename would go past the protection the user put on the file.
        if meta.is_file() && meta.permissions().readonly() {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "the file is read-only",
            ));
        }
    }

    let (mut file, temp) = temp_beside(&path)?;
    let written = file
        .write_all(content.as_ref())
        .and_then(|()| sync(&file))
        .and_then(|()| {
            if let Some(meta) = &existing {
                let _ = fs::set_permissions(&temp, meta.permissions());
            }
            drop(file);
            rename(&temp, &path)
        });
    if written.is_err() {
        let _ = fs::remove_file(&temp);
        return written;
    }
    sync_folder(&path);
    Ok(())
}

/// A number for `text` to name a file by. FNV-1a: the standard library's
/// hash may change between Rust versions.
pub fn stable_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// Move a file that can't be used out of the way, beside where it was, so
/// what takes its place doesn't destroy it. Returns its new path.
pub fn set_aside(path: &Path, why: &str) -> io::Result<PathBuf> {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let ext = path
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    let day = chrono::Local::now().format("%Y-%m-%d_%H.%M.%S");
    let mut n = 1;
    let kept = loop {
        let count = if n == 1 {
            String::new()
        } else {
            format!("-{n}")
        };
        let kept = path.with_file_name(format!("{stem}.{why}-{day}{count}{ext}"));
        if !kept.exists() {
            break kept;
        }
        n += 1;
    };
    rename(path, &kept)?;
    Ok(kept)
}

/// A new, empty file in the folder of `path`: a rename is only one step
/// within one drive.
fn temp_beside(path: &Path) -> io::Result<(File, PathBuf)> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let name = path
        .file_name()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "not a file name"))?
        .to_string_lossy();
    loop {
        // Never shared: two writers on one temporary file mix their content.
        let n = COUNT.fetch_add(1, Ordering::Relaxed);
        let temp = path.with_file_name(format!(".{name}.{}-{n}.tmp", std::process::id()));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => return Ok((file, temp)),
            // Left by a crashed run that had this process id.
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
}

/// Wait until the content is on the disk. Some network and USB drives don't
/// offer that; the file is written all the same.
fn sync(file: &File) -> io::Result<()> {
    match file.sync_all() {
        Err(e)
            if matches!(
                e.kind(),
                io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput
            ) =>
        {
            Ok(())
        }
        other => other,
    }
}

/// Virus scanners and sync programs hold a file for a moment after it
/// appears, and Windows refuses to rename it, or over it, meanwhile.
fn rename(from: &Path, to: &Path) -> io::Result<()> {
    let mut tries = if cfg!(windows) { 10 } else { 0 };
    loop {
        match fs::rename(from, to) {
            // Sharing and lock violations have no `ErrorKind` of their own.
            Err(e)
                if tries > 0
                    && (e.kind() == io::ErrorKind::PermissionDenied
                        || matches!(e.raw_os_error(), Some(32 | 33))) =>
            {
                tries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            other => return other,
        }
    }
}

/// The new name itself also has to reach the disk. Best effort: the content
/// is safe either way, under one name or the other.
fn sync_folder(path: &Path) {
    #[cfg(unix)]
    if let Some(folder) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
        if let Ok(folder) = File::open(folder) {
            let _ = folder.sync_all();
        }
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
mod tests {
    use super::{set_aside, write};
    use std::fs;

    fn names(dir: &std::path::Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn a_file_is_replaced_whole_and_nothing_is_left_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("CurrentTune.msq");
        write(&path, "first, and longer").unwrap();
        write(&path, "second").unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "second");
        assert_eq!(names(dir.path()), ["CurrentTune.msq"]);
    }

    #[test]
    fn a_write_that_fails_leaves_the_old_file_and_no_scraps() {
        let dir = tempfile::tempdir().unwrap();
        // A folder with something in it can't be replaced by a file.
        let path = dir.path().join("CurrentTune.msq");
        fs::create_dir(&path).unwrap();
        fs::write(path.join("inside"), "kept").unwrap();
        assert!(write(&path, "new").is_err());
        assert_eq!(fs::read_to_string(path.join("inside")).unwrap(), "kept");
        assert_eq!(names(dir.path()), ["CurrentTune.msq"]);
    }

    #[test]
    fn a_reader_never_sees_half_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tune.msq");
        let (a, b) = ("a".repeat(400_000), "b".repeat(300_000));
        write(&path, &a).unwrap();
        std::thread::scope(|s| {
            let writer = s.spawn(|| {
                for i in 0..20 {
                    write(&path, if i % 2 == 0 { &b } else { &a }).unwrap();
                }
            });
            while !writer.is_finished() {
                // On Windows the name can be busy for a moment.
                if let Ok(seen) = fs::read_to_string(&path) {
                    assert!(seen == a || seen == b, "{} bytes", seen.len());
                }
            }
        });
    }

    #[test]
    fn a_read_only_file_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tune.msq");
        write(&path, "mine").unwrap();
        let mut protect = fs::metadata(&path).unwrap().permissions();
        protect.set_readonly(true);
        fs::set_permissions(&path, protect.clone()).unwrap();
        assert!(write(&path, "other").is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine");
        #[allow(clippy::permissions_set_readonly_false)]
        protect.set_readonly(false);
        fs::set_permissions(&path, protect).unwrap();
    }

    /// As a virus scanner does with the file just written.
    #[cfg(windows)]
    #[test]
    fn a_file_held_by_another_program_is_renamed_when_it_lets_go() {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let dir = tempfile::tempdir().unwrap();
        for held in ["new.msq", "tune.msq"] {
            let (new, path) = (dir.path().join("new.msq"), dir.path().join("tune.msq"));
            fs::write(&new, "new").unwrap();
            fs::write(&path, "old").unwrap();
            let scanner = fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(dir.path().join(held))
                .unwrap();
            let done = std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(100));
                drop(scanner);
            });
            super::rename(&new, &path).unwrap();
            assert_eq!(fs::read_to_string(&path).unwrap(), "new", "{held}");
            done.join().unwrap();
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_file_stays_a_link() {
        let dir = tempfile::tempdir().unwrap();
        let real = dir.path().join("real.msq");
        let link = dir.path().join("link.msq");
        write(&real, "old").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        write(&link, "new").unwrap();
        assert_eq!(fs::read_to_string(&real).unwrap(), "new");
        assert!(fs::symlink_metadata(&link)
            .unwrap()
            .file_type()
            .is_symlink());
    }

    #[test]
    fn a_file_set_aside_keeps_its_content_and_type() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("history.json");
        for content in ["one", "two"] {
            write(&path, content).unwrap();
            let kept = set_aside(&path, "damaged").unwrap();
            assert!(!path.exists());
            assert_eq!(fs::read_to_string(&kept).unwrap(), content);
            assert_eq!(kept.extension().unwrap(), "json");
        }
        assert_eq!(names(dir.path()).len(), 2);
    }
}
