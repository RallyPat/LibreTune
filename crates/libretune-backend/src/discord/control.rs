//! Turning Discord Rich Presence on and off, its detail level, and its
//! status for the Settings UI.
//!
//! Like the MCP toggle, these are NOT routed through the generic
//! `update_setting` command: flipping the switch has to start or stop a
//! real task, and that is async work the batch settings path cannot await.
//! The Settings dialog calls these directly instead.

use std::sync::Arc;

use super::presence::DetailLevel;
use super::task::{
    reconcile_discord_presence, stop_discord_presence, DiscordStatus, Snapshot,
};
use crate::{Backend, BackendResult};

impl Backend {
    /// The snapshot the presence task renders from, built from the live
    /// state: the open project, the current connection, and the detail
    /// level the user chose.
    pub fn discord_snapshot(&self) -> Snapshot {
        let settings = self.load_settings();
        let project = self
            .current_project
            .try_lock()
            .ok()
            .and_then(|g| g.as_ref().map(|p| p.config.name.clone()));
        let connected = self
            .connection
            .try_lock()
            .map(|g| g.is_some())
            .unwrap_or(false);
        // The latest channel values live in the task's snapshot: the stream
        // tick writes them there, and nothing else keeps them.
        let channels = self.discord_presence.snapshot().channels;
        Snapshot {
            channels,
            project,
            level: DetailLevel::parse(&settings.discord_presence_detail),
            connected,
        }
    }

    /// Whether Rich Presence is on, whether it is talking to a Discord
    /// client, and at what detail level.
    pub fn discord_status(&self) -> DiscordStatus {
        let settings = self.load_settings();
        let link = self.discord_presence.link_state();
        DiscordStatus {
            enabled: settings.discord_rich_presence,
            connected: link.connected,
            detail: DetailLevel::parse(&settings.discord_presence_detail),
            last_error: link.last_error,
        }
    }

    /// Enable or disable Rich Presence, persisting the choice and starting
    /// or stopping the task in one step.
    ///
    /// Unlike the MCP server, a Discord client that is not running is not
    /// an error: the task keeps retrying with a backoff, so the status
    /// shows "Discord not running" and recovers when Discord starts.
    pub async fn discord_set_enabled(self: &Arc<Self>, enabled: bool) -> BackendResult<DiscordStatus> {
        let snapshot = self.discord_snapshot();
        self.with_settings(|s| s.discord_rich_presence = enabled);
        reconcile_discord_presence(&self.discord_presence, enabled, snapshot)
            .await
            .map_err(crate::BackendError::from)?;
        Ok(self.discord_status())
    }

    /// Change how much the status shows. The running task (if any) picks the
    /// new level up on its next poll; no restart.
    pub async fn discord_set_detail_level(
        self: &Arc<Self>,
        level: String,
    ) -> BackendResult<DiscordStatus> {
        let level = DetailLevel::parse(&level);
        self.with_settings(|s| s.discord_presence_detail = level.as_str().to_string());
        // The running task (if any) reads the level from the snapshot on
        // its next poll; no restart.
        self.discord_presence.update_snapshot(|s| s.level = level);
        Ok(self.discord_status())
    }

    /// Start the task at launch when it was left enabled. A no-op — not an
    /// error — when disabled, which is every default install.
    pub async fn discord_start_on_boot(self: &Arc<Self>) -> BackendResult<()> {
        let settings = self.load_settings();
        if !settings.discord_rich_presence {
            return Ok(());
        }
        let snapshot = self.discord_snapshot();
        reconcile_discord_presence(&self.discord_presence, true, snapshot)
            .await
            .map_err(crate::BackendError::from)
    }

    /// The realtime tick's latest channels, for the presence task. Called
    /// from the stream tick; cheap (a small map clone), and it never blocks
    /// on the task.
    pub fn discord_feed_channels(&self, channels: &std::collections::HashMap<String, f64>) {
        if !self.discord_presence.is_running() {
            return;
        }
        let project = self
            .current_project
            .try_lock()
            .ok()
            .and_then(|g| g.as_ref().map(|p| p.config.name.clone()));
        let connected = self
            .connection
            .try_lock()
            .map(|g| g.is_some())
            .unwrap_or(false);
        self.discord_presence.update_snapshot(|s| {
            s.channels = Some(channels.clone());
            s.project = project;
            s.connected = connected;
        });
    }

    /// Stop the task (on disconnect, or app shutdown) so the profile does
    /// not keep a stale status.
    pub async fn discord_stop(&self) {
        stop_discord_presence(&self.discord_presence).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The two settings round-trip through the file, defaulting to off and
    /// modest.
    #[test]
    fn discord_settings_default_off_and_modest_and_round_trip() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("settings.json");
        let loaded = crate::settings::load_settings_from(&path);
        assert!(!loaded.discord_rich_presence);
        assert_eq!(loaded.discord_presence_detail, "modest");

        crate::settings::with_settings_at(&path, |s| {
            s.discord_rich_presence = true;
            s.discord_presence_detail = "rich".into();
        });
        let loaded = crate::settings::load_settings_from(&path);
        assert!(loaded.discord_rich_presence);
        assert_eq!(loaded.discord_presence_detail, "rich");
    }

    /// An unknown detail value in an old settings file is the default, not
    /// an error.
    #[test]
    fn an_unknown_detail_value_falls_back_to_modest() {
        assert_eq!(DetailLevel::parse("verbose"), DetailLevel::Modest);
    }

    #[tokio::test]
    async fn status_reflects_the_setting_and_the_link() {
        let session = std::sync::Arc::new(Backend::for_test());
        let status = session.discord_status();
        assert!(!status.enabled);
        assert!(!status.connected);
        assert_eq!(status.detail, DetailLevel::Modest);

        session
            .discord_set_detail_level("rich".into())
            .await
            .unwrap();
        assert_eq!(session.discord_status().detail, DetailLevel::Rich);
    }

    #[tokio::test]
    async fn enabling_without_discord_running_is_not_an_error() {
        // No Discord client is guaranteed on a test machine, and the
        // placeholder application id would be refused by a real one anyway.
        // Enabling must still succeed and report the link as down.
        let session = std::sync::Arc::new(Backend::for_test());
        let status = session.discord_set_enabled(true).await.unwrap();
        assert!(status.enabled);
        assert!(!status.connected);
        assert!(session.discord_presence.is_running());
        session.discord_set_enabled(false).await.unwrap();
        assert!(!session.discord_presence.is_running());
    }

    #[tokio::test]
    async fn boot_start_is_a_no_op_when_disabled() {
        let session = std::sync::Arc::new(Backend::for_test());
        session.discord_start_on_boot().await.unwrap();
        assert!(!session.discord_presence.is_running());
    }

    #[tokio::test]
    async fn feeding_channels_only_writes_while_running() {
        let session = std::sync::Arc::new(Backend::for_test());
        let channels = std::collections::HashMap::from([("rpm".to_string(), 1000.0)]);
        session.discord_feed_channels(&channels);
        assert!(session.discord_presence.snapshot().channels.is_none());

        session.discord_set_enabled(true).await.unwrap();
        session.discord_feed_channels(&channels);
        assert_eq!(
            session.discord_presence.snapshot().channels.as_ref().map(|c| c["rpm"]),
            Some(1000.0)
        );
        session.discord_set_enabled(false).await.unwrap();
    }

    #[tokio::test]
    async fn the_snapshot_reports_the_open_project_and_connection() {
        let session = std::sync::Arc::new(Backend::for_test());
        let snapshot = session.discord_snapshot();
        assert_eq!(snapshot.project, None);
        assert!(!snapshot.connected);
    }
}
