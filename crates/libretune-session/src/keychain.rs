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

pub use backend::{delete, load, store};

/// The OS keychain.
#[cfg(not(any(test, feature = "test-support")))]
mod backend {
    /// Keychain service/account identifiers.
    const SERVICE: &str = "LibreTune";
    const ACCOUNT: &str = "ai_api_key";

    fn entry() -> Result<keyring::Entry, String> {
        keyring::Entry::new(SERVICE, ACCOUNT).map_err(|e| format!("keychain unavailable: {e}"))
    }

    /// Store `key` in the OS keychain, replacing any previous value.
    pub fn store(key: &str) -> Result<(), String> {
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
        let entry = entry().ok()?;
        match entry.get_password() {
            Ok(k) => Some(k),
            Err(keyring::Error::NoEntry) => None,
            Err(_) => None,
        }
    }

    /// Remove the key from the OS keychain (best-effort).
    pub fn delete() {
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
