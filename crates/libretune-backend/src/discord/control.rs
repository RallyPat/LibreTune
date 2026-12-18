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
    reconcile_discord_presence, stop_discord_presence, DiscordStatus, Refresh, Snapshot,
};
use crate::{Backend, BackendResult};

impl Backend {
    /// The snapshot the presence task starts from.
    pub fn discord_snapshot(&self) -> Snapshot {
        let settings = self.load_settings();
        // The latest channel values live in the task's snapshot: the stream
        // tick writes them there, and nothing else keeps them.
        Snapshot {
            channels: self.discord_presence.snapshot().channels,
            project: None,
            level: DetailLevel::parse(&settings.discord_presence_detail),
            connected: false,
            demo: false,
        }
    }

    /// Fill in the parts of the snapshot that come from live state rather
    /// than the tick: the open project and whether an ECU is connected.
    /// Both locks are `try_lock`ed — this runs on the task's poll, which
    /// must never wait on the stream or on a connect in progress; a busy
    /// lock just means the previous value is kept for one poll.
    fn discord_refresh(&self, snapshot: &mut Snapshot) {
        if let Ok(guard) = self.current_project.try_lock() {
            snapshot.project = guard.as_ref().map(|p| p.config.name.clone());
        }
        if let Ok(guard) = self.connection.try_lock() {
            snapshot.connected = guard.is_some();
        }
        if let Ok(guard) = self.demo_mode.try_lock() {
            snapshot.demo = *guard;
        }
    }

    /// The closure the task calls on every poll. It holds an `Arc` to the
    /// session, which is what keeps `Backend::discord_set_enabled` taking
    /// `self: &Arc<Self>` like its MCP counterparts.
    fn discord_refresher(self: &Arc<Self>) -> Refresh {
        let session = Arc::clone(self);
        Arc::new(move |snapshot: &mut Snapshot| session.discord_refresh(snapshot))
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
    pub async fn discord_set_enabled(
        self: &Arc<Self>,
        enabled: bool,
    ) -> BackendResult<DiscordStatus> {
        let snapshot = self.discord_snapshot();
        self.with_settings(|s| s.discord_rich_presence = enabled);
        reconcile_discord_presence(
            &self.discord_presence,
            enabled,
            snapshot,
            self.discord_refresher(),
        )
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
        tracing::info!("Rich Presence: detail level set to {}", level.as_str());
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
        reconcile_discord_presence(
            &self.discord_presence,
            true,
            snapshot,
            self.discord_refresher(),
        )
        .await
        .map_err(crate::BackendError::from)
    }

    /// The realtime tick's latest channels, for the presence task. Called
    /// from the stream tick; cheap (a small map clone), and it never blocks
    /// on the task. Only the channels come from here — the task reads the
    /// project and connection itself on each poll, so they stay current
    /// even when no stream is ticking.
    pub fn discord_feed_channels(&self, channels: &std::collections::HashMap<String, f64>) {
        if !self.discord_presence.is_running() {
            return;
        }
        self.discord_presence
            .update_snapshot(|s| s.channels = Some(channels.clone()));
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
    use crate::discord::presence;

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
            session
                .discord_presence
                .snapshot()
                .channels
                .as_ref()
                .map(|c| c["rpm"]),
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

    /// Regression: the status said "Tuning No project" with a project open
    /// and no ECU streaming. The project used to be captured once, when
    /// the feature was enabled, and only refreshed by a realtime tick — so
    /// a project loaded afterwards (or with nothing connected) never showed.
    /// The task now re-reads it on every poll.
    #[tokio::test]
    async fn a_project_opened_after_enabling_shows_up_without_a_tick() {
        let _symbols = crate::test_fixtures::INI_SYMBOLS.lock().await;
        let session = std::sync::Arc::new(Backend::for_test());

        // Enable with nothing open: the snapshot has no project.
        session.discord_set_enabled(true).await.unwrap();
        assert_eq!(session.discord_presence.snapshot().project, None);

        // Open a project — no realtime tick follows (nothing is connected).
        let (dir, project) = crate::test_fixtures::make_project(crate::test_fixtures::TEST_INI);
        session
            .open_project(project.path.to_string_lossy().into_owned())
            .await
            .unwrap();

        // What the task does on each poll: refresh, then build the status.
        let mut snapshot = session.discord_presence.snapshot();
        session.discord_refresh(&mut snapshot);
        let status = presence::build(
            snapshot.channels.as_ref(),
            snapshot.project.as_deref(),
            snapshot.level,
            snapshot.connected,
            snapshot.demo,
        );
        assert_eq!(status.details, "Tuning Fixture");
        assert_eq!(status.state, "ECU disconnected");

        session.discord_set_enabled(false).await.unwrap();
        drop(dir);
    }

    /// Regression: toggling demo mode on flipped the status to "Tuning No
    /// project" while the live data kept flowing. Demo mode closes the open
    /// project on purpose, so that was technically true and read like a
    /// failure. The refresh now reads `demo_mode` too, and the headline
    /// names the demo instead.
    #[tokio::test]
    async fn demo_mode_is_named_instead_of_reading_as_no_project() {
        let session = std::sync::Arc::new(Backend::for_test());
        session.discord_set_enabled(true).await.unwrap();

        *session.demo_mode.lock().await = true;

        let mut snapshot = session.discord_presence.snapshot();
        session.discord_refresh(&mut snapshot);
        let status = presence::build(
            snapshot.channels.as_ref(),
            snapshot.project.as_deref(),
            snapshot.level,
            snapshot.connected,
            snapshot.demo,
        );
        assert!(snapshot.demo, "the refresh reads demo_mode");
        assert_eq!(status.details, "Demo mode");

        *session.demo_mode.lock().await = false;
        session.discord_set_enabled(false).await.unwrap();
    }
}
