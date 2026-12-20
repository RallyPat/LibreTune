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
//! plaintext behavior rather than breaking the assistant.

pub use backend::{delete, keep_in_memory, load, store, use_service};

/// The OS keychain.
#[cfg(not(any(test, feature = "test-support")))]
mod backend {
    use std::sync::{Mutex, OnceLock};

    /// Keychain service/account identifiers.
    const SERVICE: &str = "LibreTune";
    const ACCOUNT: &str = "ai_api_key";

    /// The service name an app chose over [`SERVICE`].
    static CHOSEN: OnceLock<&'static str> = OnceLock::new();
    /// Set: the key is kept in this process only (a test run's).
    static MEMORY: OnceLock<Mutex<Option<String>>> = OnceLock::new();

    /// Keep the key under `service` instead of "LibreTune": an app with
    /// settings of its own keeps its key apart too. Call before any key
    /// is read; later calls change nothing.
    pub fn use_service(service: &'static str) {
        let _ = CHOSEN.set(service);
    }

    /// Never touch the OS keychain in this process: a run on scratch data
    /// keeps its key in memory, so it can't read or replace the user's.
    pub fn keep_in_memory() {
        let _ = MEMORY.set(Mutex::new(None));
    }

    fn memory() -> Option<std::sync::MutexGuard<'static, Option<String>>> {
        MEMORY
            .get()
            .map(|m| m.lock().unwrap_or_else(|p| p.into_inner()))
    }

    fn entry() -> Result<keyring::Entry, String> {
        let service = CHOSEN.get().copied().unwrap_or(SERVICE);
        keyring::Entry::new(service, ACCOUNT).map_err(|e| format!("keychain unavailable: {e}"))
    }

    /// Store `key` in the OS keychain, replacing any previous value.
    pub fn store(key: &str) -> Result<(), String> {
        if let Some(mut kept) = memory() {
            *kept = Some(key.to_string());
            return Ok(());
        }
        let entry = entry()?;
        // set_password overwrites on every mainstream backend, but a few map it
        // onto create-only semantics; delete-then-set is portable and cheap.
        let _ = entry.delete_credential();
        entry
            .set_password(key)
            .map_err(|e| format!("keychain write failed: {e}"))
    }

    /// Read the key from the OS keychain. `None` when absent or unavailable.
    pub fn load() -> Option<String> {
        if let Some(kept) = memory() {
            return kept.clone();
        }
        let entry = entry().ok()?;
        match entry.get_password() {
            Ok(k) => Some(k),
            Err(keyring::Error::NoEntry) => None,
            Err(_) => None,
        }
    }

    /// Remove the key from the OS keychain (best-effort).
    pub fn delete() {
        if let Some(mut kept) = memory() {
            *kept = None;
            return;
        }
        if let Ok(entry) = entry() {
            let _ = entry.delete_credential();
        }
    }
}

/// Tests get a keychain of their own, one per thread, so no test reads,
/// overwrites or deletes the key saved on the machine running it. (A
/// `#[tokio::test]` runs on one thread, so each test sees only its own.)
#[cfg(any(test, feature = "test-support"))]
mod backend {
    use std::cell::RefCell;
    // Built for tests, this crate leaves the OS keychain alone.
    use keyring as _;

    thread_local! {
        static KEY: RefCell<Option<String>> = const { RefCell::new(None) };
    }

    pub fn store(key: &str) -> Result<(), String> {
        KEY.with(|k| *k.borrow_mut() = Some(key.to_string()));
        Ok(())
    }

    pub fn load() -> Option<String> {
        KEY.with(|k| k.borrow().clone())
    }

    pub fn delete() {
        KEY.with(|k| *k.borrow_mut() = None);
    }

    /// Tests are always in memory: nothing to choose.
    pub fn use_service(_: &'static str) {}
    pub fn keep_in_memory() {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stored_key_is_read_back_until_deleted() {
        assert_eq!(load(), None);
        store("first").unwrap();
        store("second").unwrap();
        assert_eq!(load().as_deref(), Some("second"));
        delete();
        assert_eq!(load(), None);
    }

    #[test]
    fn each_test_thread_has_its_own_keychain() {
        store("this thread").unwrap();
        let other = std::thread::spawn(load).join().unwrap();
        assert_eq!(other, None);
        assert_eq!(load().as_deref(), Some("this thread"));
    }
}
