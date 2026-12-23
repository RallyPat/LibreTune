//! Hotkey bindings and the first-run onboarding flag, both kept in the
//! settings.

use std::collections::HashMap;

use crate::events::Event;
use crate::Backend;

impl Backend {
    pub fn hotkey_bindings(&self) -> HashMap<String, String> {
        self.load_settings().hotkey_bindings
    }

    /// Save `bindings` and tell the UI they changed.
    pub fn save_hotkey_bindings(&self, bindings: HashMap<String, String>) {
        self.with_settings(|settings| settings.hotkey_bindings = bindings);
        self.host.emit(Event::HotkeysChanged);
    }

    pub fn mark_onboarding_completed(&self) {
        self.with_settings(|settings| settings.onboarding_completed = true);
    }

    /// Getting Started's "Don't show this at start": on marks it done, off
    /// shows it again at the next start.
    pub fn set_onboarding_completed(&self, done: bool) {
        self.with_settings(|settings| settings.onboarding_completed = done);
    }

    pub fn is_onboarding_completed(&self) -> bool {
        self.load_settings().onboarding_completed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::RecordingHost;

    #[test]
    fn saved_bindings_are_kept_and_the_ui_is_told() {
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let bindings = HashMap::from([("table.setEqual".to_string(), "=".to_string())]);

        session.save_hotkey_bindings(bindings.clone());

        assert_eq!(session.hotkey_bindings(), bindings);
        assert_eq!(host.events(), vec![Event::HotkeysChanged]);
    }

    #[test]
    fn onboarding_is_remembered() {
        let session = Backend::for_test();
        assert!(!session.is_onboarding_completed());
        session.mark_onboarding_completed();
        assert!(session.is_onboarding_completed());
    }
}
