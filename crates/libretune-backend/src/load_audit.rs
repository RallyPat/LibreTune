//! The project-load audit: what the INI parser and the tune load found worth
//! reviewing (registered TS's "There were N errors and M warnings during
//! Project load. Would you like to review them now?").

use libretune_core::load_audit::{counts, tune_issues, LoadIssue};

use crate::events::{Event, LoadAuditSummary};
use crate::Backend;

impl Backend {
    /// Collect the audit for the definition and tune now loaded, keep it for
    /// [`Backend::load_audit`], and tell the UI how many issues there are.
    /// Does nothing when no definition is loaded.
    pub async fn publish_load_audit(&self) {
        let issues = {
            let def_guard = self.definition.lock().await;
            let Some(def) = def_guard.as_ref() else {
                return;
            };
            let mut issues = def.load_issues.clone();
            if let Some(tune) = self.current_tune.lock().await.as_ref() {
                issues.extend(tune_issues(def, tune));
            }
            issues
        };
        let (errors, warnings) = counts(&issues);
        *self.load_audit.lock().await = issues;
        self.host
            .emit(Event::LoadAudit(LoadAuditSummary { errors, warnings }));
    }

    /// The issues found when the current project was loaded.
    pub async fn load_audit(&self) -> Vec<LoadIssue> {
        self.load_audit.lock().await.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::RecordingHost;
    use libretune_core::ini::EcuDefinition;

    #[tokio::test]
    async fn the_audit_is_kept_and_its_counts_sent_to_the_ui() {
        let host = RecordingHost::new();
        let mut session = Backend::new(host.clone());
        let def = EcuDefinition {
            load_issues: vec![
                LoadIssue::error("could not read `fuelTable`"),
                LoadIssue::warning("`outputPin` has 64 options for 6 bits"),
                LoadIssue::warning("`idleRpm` has no units"),
            ],
            ..Default::default()
        };
        *session.definition.get_mut() = Some(def);

        session.publish_load_audit().await;

        assert_eq!(session.load_audit().await.len(), 3);
        assert_eq!(
            host.events(),
            vec![Event::LoadAudit(LoadAuditSummary {
                errors: 1,
                warnings: 2
            })]
        );
    }

    #[tokio::test]
    async fn nothing_is_sent_without_a_definition() {
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        session.publish_load_audit().await;
        assert!(host.events().is_empty());
        assert!(session.load_audit().await.is_empty());
    }
}
