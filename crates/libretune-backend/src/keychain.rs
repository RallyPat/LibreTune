//! OS keychain storage for the AI assistant's API key.
//!
//! The key grants access to a paid LLM account, so it should not sit in
//! plaintext `settings.json` next to everything else. When a keychain
//! backend is available (Windows Credential Manager, macOS Keychain,
//! Linux Secret Service), the key lives there and the settings file keeps
//! an empty string.
//!
//! Every operation degrades gracefully: on headless Linux, locked-down
//! sessions, or any backend failure, callers fall back to the previous
//! plaintext behavior rather than breaking the assistant. Settings tells the
//! user when that is so ([`holds`]).
//!
//! The settings are read often, and on Linux each look into the keychain is
//! a talk with another program that may ask the user to unlock it. So what
//! it answered is remembered for as long as the app runs.

use os::with_kept;

/// What is known of the keychain in this process.
#[derive(Default)]
struct Kept {
    /// Never touch the OS keychain: `known` is all there is.
    memory: bool,
    /// The key it holds (or that it holds none), once asked.
    known: Option<Option<String>>,
    /// The key it would not take.
    refused: Option<String>,
}

/// Never touch the OS keychain in this process: a run on scratch data
/// keeps its key in memory, so it can't read or replace the user's.
pub fn keep_in_memory() {
    with_kept(|kept| {
        *kept = Kept {
            memory: true,
            known: Some(None),
            refused: None,
        }
    });
}

/// Store `key` in the OS keychain, replacing any previous value.
pub fn store(key: &str) -> Result<(), String> {
    with_kept(|kept| {
        let stored = if kept.memory { Ok(()) } else { os::store(key) };
        kept.known = Some(stored.is_ok().then(|| key.to_string()));
        kept.refused = stored.is_err().then(|| key.to_string());
        stored
    })
}

/// Move a key found in the settings file into the keychain; whether it is
/// there now. One it refused is not offered again until the next start.
pub fn take_over(key: &str) -> bool {
    let refused = with_kept(|kept| kept.refused.as_deref() == Some(key));
    !refused && (holds(key) || store(key).is_ok())
}

/// Read the key from the OS keychain. `None` when absent or unavailable.
pub fn load() -> Option<String> {
    with_kept(|kept| kept.known.get_or_insert_with(os::load).clone())
}

/// Whether the keychain has `key`: if not, it is in the settings file.
pub fn holds(key: &str) -> bool {
    load().as_deref() == Some(key)
}

/// Remove the key from the OS keychain (best-effort).
pub fn delete() {
    with_kept(|kept| {
        if !kept.memory {
            os::delete();
        }
        kept.known = Some(None);
        kept.refused = None;
    });
}

/// The OS keychain.
#[cfg(not(any(test, feature = "test-support")))]
mod os {
    use std::sync::Mutex;
    use std::time::Duration;

    use super::Kept;

    /// Keychain service/account identifiers.
    const SERVICE: &str = "LibreTune";
    const ACCOUNT: &str = "ai_api_key";

    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);

    pub fn with_kept<R>(f: impl FnOnce(&mut Kept) -> R) -> R {
        let mut kept = KEPT.lock().unwrap_or_else(|p| p.into_inner());
        f(kept.get_or_insert_with(Kept::default))
    }

    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| format!("keychain unavailable: {e}"))
    }

    /// Run `ask` for at most `wait` on Linux, where a keychain service that
    /// hangs would hang the app with it. `None` if it took longer. Its own
    /// thread also keeps its blocking calls off the async runtime's.
    fn ask<T: Send + 'static>(
        wait: Duration,
        ask: impl FnOnce() -> T + Send + 'static,
    ) -> Option<T> {
        if !cfg!(target_os = "linux") {
            return Some(ask());
        }
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || tx.send(ask()));
        rx.recv_timeout(wait).ok()
    }

    pub fn store(key: &str) -> Result<(), String> {
        let key = key.to_string();
        // Long enough to type the password that unlocks it.
        ask(Duration::from_secs(60), move || {
            let entry = entry()?;
            // set_password overwrites on every mainstream backend, but a few map it
            // onto create-only semantics; delete-then-set is portable and cheap.
            let _ = entry.delete_credential();
            entry
                .set_password(&key)
                .map_err(|e| format!("keychain write failed: {e}"))
        })
        .unwrap_or_else(|| Err("the keychain did not answer".into()))
    }

    pub fn load() -> Option<String> {
        ask(Duration::from_secs(20), || {
            entry().ok()?.get_password().ok()
        })
        .flatten()
    }

    pub fn delete() {
        ask(Duration::from_secs(20), || {
            if let Ok(entry) = entry() {
                let _ = entry.delete_credential();
            }
        });
    }
}

/// Tests get a keychain of their own, one per thread, so no test reads,
/// overwrites or deletes the key saved on the machine running it. (A
/// `#[tokio::test]` runs on one thread, so each test sees only its own.)
#[cfg(any(test, feature = "test-support"))]
mod os {
    use std::cell::{Cell, RefCell};
    // Built for tests, this crate leaves the OS keychain alone.
    use keyring as _;

    use super::Kept;

    thread_local! {
        static KEPT: RefCell<Kept> = RefCell::new(Kept::default());
        static KEY: RefCell<Option<String>> = const { RefCell::new(None) };
        /// There is no keychain, and how often one was asked for.
        static MISSING: Cell<bool> = const { Cell::new(false) };
        static ASKED: Cell<usize> = const { Cell::new(0) };
    }

    pub fn with_kept<R>(f: impl FnOnce(&mut Kept) -> R) -> R {
        KEPT.with(|k| f(&mut k.borrow_mut()))
    }

    pub fn store(key: &str) -> Result<(), String> {
        ASKED.set(ASKED.get() + 1);
        if MISSING.get() {
            return Err("no keychain".into());
        }
        KEY.with(|k| *k.borrow_mut() = Some(key.to_string()));
        Ok(())
    }

    pub fn load() -> Option<String> {
        ASKED.set(ASKED.get() + 1);
        KEY.with(|k| k.borrow().clone())
    }

    pub fn delete() {
        KEY.with(|k| *k.borrow_mut() = None);
    }

    /// Start the app anew, on a machine with a keychain or without.
    #[cfg(test)]
    pub fn restart(missing: bool) {
        with_kept(|kept| *kept = Kept::default());
        MISSING.set(missing);
        ASKED.set(0);
    }

    #[cfg(test)]
    pub fn asked() -> usize {
        ASKED.get()
    }
}

#[cfg(test)]
pub(crate) use os::restart;

#[cfg(test)]
mod tests {
    use super::{delete, holds, keep_in_memory, load, os, restart, store, take_over};

    #[test]
    fn a_stored_key_is_read_back_until_deleted() {
        assert_eq!(load(), None);
        store("first").unwrap();
        store("second").unwrap();
        assert_eq!(load().as_deref(), Some("second"));
        restart(false);
        assert_eq!(load().as_deref(), Some("second"));
        delete();
        assert_eq!(load(), None);
        restart(false);
        assert_eq!(load(), None);
    }

    #[test]
    fn each_test_thread_has_its_own_keychain() {
        store("this thread").unwrap();
        let other = std::thread::spawn(load).join().unwrap();
        assert_eq!(other, None);
        assert_eq!(load().as_deref(), Some("this thread"));
    }

    #[test]
    fn the_keychain_is_asked_once_not_at_every_look_at_the_settings() {
        restart(false);
        for _ in 0..3 {
            assert_eq!(load(), None);
        }
        assert_eq!(os::asked(), 1);

        restart(true);
        for _ in 0..3 {
            assert!(!take_over("in the file"));
        }
        assert_eq!(os::asked(), 2, "one look, one try to store");
        assert!(!holds("in the file"));
        // Saving it by hand does try again.
        assert!(store("in the file").is_err());
        assert_eq!(os::asked(), 3);
        // As does the next start, now that there is one.
        restart(false);
        assert!(take_over("in the file") && holds("in the file"));
    }

    #[test]
    fn a_scratch_run_leaves_the_real_one_alone() {
        store("the user's").unwrap();
        restart(false);
        keep_in_memory();
        assert_eq!(load(), None);
        store("scratch").unwrap();
        assert_eq!(load().as_deref(), Some("scratch"));
        delete();
        restart(false);
        assert_eq!(load().as_deref(), Some("the user's"));
    }
}
