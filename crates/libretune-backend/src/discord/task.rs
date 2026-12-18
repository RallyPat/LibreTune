//! The background task that keeps Discord Rich Presence up to date.
//!
//! ## Shape
//!
//! [`DiscordPresenceState`] is one cell on the [`Backend`], like the MCP
//! server's. It holds the running task's handle and a shared
//! [`Snapshot`] — the latest channel values, project name and detail level,
//! which the realtime tick writes and the task reads. The task itself owns
//! the blocking IPC client and runs it on a blocking thread, so a hung pipe
//! never stalls the async runtime.
//!
//! ## Rate limit
//!
//! Discord accepts at most 15 `SET_ACTIVITY` frames a minute. The stream
//! ticks many times a second, so the task polls the snapshot on its own
//! cadence and only sends when the text changed *and* enough time has
//! passed ([`Throttle`]). A change that lands inside the window is sent at
//! the end of it, not dropped.
//!
//! ## Reconnect
//!
//! Discord being closed, restarted or updated is routine. The task treats
//! any write failure as "disconnected" and retries with a backoff that
//! grows to a ceiling, and a successful handshake resets it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::Serialize;
use tokio::task::JoinHandle;

use super::ipc::{self, FrameError};
use super::presence::{self, DetailLevel};

/// Discord's Application ID for LibreTune, from
/// <https://discord.com/developers/applications> (the application named
/// "LibreTune"). The Rich Presence art asset the status refers to
/// (`assets.large_image`) is uploaded on that application's page under
/// Rich Presence → Art Assets, with the key `libretune`.
///
/// This is an identifier, not a secret: it is sent in the clear to the
/// local Discord client and is visible to anyone who inspects the
/// application. It grants nothing on its own.
pub const DISCORD_APPLICATION_ID: &str = "1583334665295761590";

/// The asset key of the large icon, as uploaded in the Developer Portal.
const LARGE_IMAGE_KEY: &str = "libretune";

/// Discord's documented ceiling: 15 activity updates a minute. One every
/// four seconds stays under it with room for the clear on shutdown.
pub const MIN_UPDATE_INTERVAL: Duration = Duration::from_secs(4);

/// How often the task looks at the snapshot. Shorter than the update
/// interval so a change is noticed promptly, long enough to be free.
const POLL_INTERVAL: Duration = Duration::from_millis(500);

/// Backoff after a failed connect, growing to this ceiling.
const RECONNECT_MIN: Duration = Duration::from_secs(2);
const RECONNECT_MAX: Duration = Duration::from_secs(60);

/// What the task needs to know to render the status, written by the app
/// and read by the task. Cheap to clone (a small map), so the tick never
/// blocks on it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Snapshot {
    /// The latest realtime channels, if a stream is running.
    pub channels: Option<HashMap<String, f64>>,
    /// The open project's name.
    pub project: Option<String>,
    /// How much the status shows.
    pub level: DetailLevel,
    /// Whether an ECU or the simulator is connected.
    pub connected: bool,
    /// Whether demo mode is on. It closes the open project by design, so
    /// the status names the demo instead of reading "No project".
    pub demo: bool,
}

/// Status for the Settings UI (the `discord_status` payload).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DiscordStatus {
    /// Whether the feature is switched on in the settings.
    pub enabled: bool,
    /// Whether the task is talking to a Discord client right now.
    pub connected: bool,
    /// The detail level in force.
    pub detail: DetailLevel,
    /// Why the last connect attempt failed, when it did.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_error: Option<String>,
}

struct Running {
    shutdown: tokio::sync::watch::Sender<bool>,
    handle: JoinHandle<()>,
    /// Whether the task has a live pipe, and the last connect error.
    link: Arc<Mutex<LinkState>>,
}

/// Whether the task has a live pipe, and the last connect error. Public so
/// the Settings UI can show "Discord not running" with a reason.
#[derive(Debug, Default, Clone, PartialEq, Serialize)]
pub struct LinkState {
    pub connected: bool,
    pub last_error: Option<String>,
}

/// Managed app-wide: the running presence task, or `None` when off.
#[derive(Default)]
pub struct DiscordPresenceState {
    running: Mutex<Option<Running>>,
    snapshot: Arc<Mutex<Snapshot>>,
}

impl DiscordPresenceState {
    /// Overwrite the snapshot wholesale.
    pub fn replace_snapshot(&self, snapshot: Snapshot) {
        *self.lock_snapshot() = snapshot;
    }

    /// Update the snapshot in place.
    pub fn update_snapshot(&self, f: impl FnOnce(&mut Snapshot)) {
        f(&mut self.lock_snapshot());
    }

    /// The current snapshot (for tests and the status read).
    pub fn snapshot(&self) -> Snapshot {
        self.lock_snapshot().clone()
    }

    /// Whether a task is running and has a live pipe.
    pub fn link_state(&self) -> LinkState {
        self.running
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .as_ref()
            .map(|r| r.link.lock().unwrap_or_else(|p| p.into_inner()).clone())
            .unwrap_or_default()
    }

    pub fn is_running(&self) -> bool {
        self.running
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .is_some()
    }

    fn lock_snapshot(&self) -> std::sync::MutexGuard<'_, Snapshot> {
        self.snapshot.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn lock_running(&self) -> std::sync::MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// Re-read the parts of the status that are not the live channels: the open
/// project and whether an ECU is connected. The task calls this on every
/// poll, so loading a project while Rich Presence is already on (or with
/// no stream ticking) shows up on the next update instead of waiting for a
/// tick that may never come.
pub type Refresh = Arc<dyn Fn(&mut Snapshot) + Send + Sync>;

/// Start the task. `Err` without side effects when one is already running.
pub fn start_discord_presence(
    state: &DiscordPresenceState,
    initial: Snapshot,
    refresh: Refresh,
) -> Result<(), String> {
    let mut guard = state.lock_running();
    if guard.is_some() {
        return Err("Rich Presence is already running — stop it first".into());
    }
    state.replace_snapshot(initial);

    let (shutdown_tx, shutdown_rx) = tokio::sync::watch::channel(false);
    let link = Arc::new(Mutex::new(LinkState::default()));
    let task_link = Arc::clone(&link);
    let snapshot = Arc::clone(&state.snapshot);

    let handle = tokio::spawn(async move {
        run(snapshot, refresh, task_link, shutdown_rx).await;
    });
    *guard = Some(Running {
        shutdown: shutdown_tx,
        handle,
        link,
    });
    Ok(())
}

/// Stop the task, clearing the activity first so the profile does not keep
/// a stale status. Idempotent.
pub async fn stop_discord_presence(state: &DiscordPresenceState) {
    let running = state.lock_running().take();
    let Some(running) = running else {
        return;
    };
    let _ = running.shutdown.send(true);
    // Give the task a moment to clear the activity and close the pipe
    // cleanly before tearing it down.
    let _ = tokio::time::timeout(Duration::from_secs(2), running.handle).await;
}

/// Bring the task in line with the saved settings.
pub async fn reconcile_discord_presence(
    state: &DiscordPresenceState,
    desired_enabled: bool,
    initial: Snapshot,
    refresh: Refresh,
) -> Result<(), String> {
    match (desired_enabled, state.is_running()) {
        (false, false) => Ok(()),
        (false, true) => {
            stop_discord_presence(state).await;
            Ok(())
        }
        (true, false) => start_discord_presence(state, initial, refresh),
        (true, true) => {
            // Already running: the detail level changed, which the task
            // reads from the snapshot on its next poll.
            state.update_snapshot(|s| s.level = initial.level);
            Ok(())
        }
    }
}

/// Decide whether a status change should be sent now. Pure, so the rate
/// limit is tested without a clock: the caller passes the time since the
/// last send.
#[derive(Debug, Default, PartialEq)]
pub struct Throttle {
    last_sent: Option<String>,
}

impl Throttle {
    /// `changed` is whether the status differs from what was last sent.
    /// Returns `true` when a frame should go out now.
    pub fn should_send(&mut self, status: &presence::Status, since_last: Duration) -> bool {
        let key = format!("{}\n{}", status.details, status.state);
        if self.last_sent.as_deref() == Some(key.as_str()) {
            return false;
        }
        if since_last < MIN_UPDATE_INTERVAL {
            return false;
        }
        self.last_sent = Some(key);
        true
    }

    /// Whether a status has ever been sent.
    pub fn has_sent(&self) -> bool {
        self.last_sent.is_some()
    }
}

/// The activity object Discord wants, minus the fields the IPC layer adds.
fn activity(status: &presence::Status, since_ms: u64) -> serde_json::Value {
    serde_json::json!({
        "type": 0,
        "details": status.details,
        "state": status.state,
        "timestamps": { "start": since_ms / 1000 },
        "assets": {
            "large_image": LARGE_IMAGE_KEY,
            "large_text": "LibreTune",
        },
    })
}

enum Phase {
    Disconnected { next_attempt: Duration },
    Connected(ipc::IpcClient<ipc::Stream>),
}

async fn run(
    snapshot: Arc<Mutex<Snapshot>>,
    refresh: Refresh,
    link: Arc<Mutex<LinkState>>,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let mut phase = Phase::Disconnected {
        next_attempt: RECONNECT_MIN,
    };
    let mut throttle = Throttle::default();
    let mut last_sent_at: Option<std::time::Instant> = None;
    let pid = std::process::id();

    loop {
        if *shutdown.borrow() {
            if let Phase::Connected(mut client) = phase {
                let _ = client.clear_activity(pid);
                let _ = client.close();
            }
            return;
        }

        let status = {
            let mut snap = snapshot.lock().unwrap_or_else(|p| p.into_inner());
            // The project and connection come from live state every poll;
            // only the channels arrive from the tick.
            refresh(&mut snap);
            presence::build(
                snap.channels.as_ref(),
                snap.project.as_deref(),
                snap.level,
                snap.connected,
                snap.demo,
            )
        };

        // Long enough that the very first status always goes out at once.
        let since_last = last_sent_at
            .map(|t| t.elapsed())
            .unwrap_or(Duration::from_secs(MIN_UPDATE_INTERVAL.as_secs() * 2));

        match phase {
            Phase::Connected(client) => {
                if throttle.should_send(&status, since_last) {
                    let connected_at = client.connected_at_ms();
                    let activity = activity(&status, connected_at);
                    let result = tokio::task::spawn_blocking(move || {
                        let mut client = client;
                        let r = client.set_activity_and_drain(pid, &activity);
                        (client, r)
                    })
                    .await;
                    phase = match result {
                        Ok((client_back, Ok(errors))) => {
                            for e in errors {
                                tracing::debug!("Rich Presence: Discord answered {e}");
                            }
                            last_sent_at = Some(std::time::Instant::now());
                            Phase::Connected(client_back)
                        }
                        Ok((_, Err(e))) => {
                            tracing::debug!("Rich Presence: pipe lost ({e}); reconnecting");
                            set_link(&link, false, Some(e.to_string()));
                            Phase::Disconnected {
                                next_attempt: RECONNECT_MIN,
                            }
                        }
                        Err(join) => {
                            tracing::debug!("Rich Presence: IPC worker failed ({join})");
                            set_link(&link, false, Some("IPC worker failed".into()));
                            Phase::Disconnected {
                                next_attempt: RECONNECT_MIN,
                            }
                        }
                    };
                } else {
                    phase = Phase::Connected(client);
                }
            }
            Phase::Disconnected { next_attempt } => {
                let connected_at_ms = now_ms();
                let attempt = tokio::task::spawn_blocking(move || {
                    ipc::connect(DISCORD_APPLICATION_ID, connected_at_ms)
                })
                .await
                .unwrap_or_else(|join| {
                    Err(FrameError {
                        message: format!("IPC worker failed: {join}"),
                    })
                });
                let (next, wait) = match attempt {
                    Ok(client) => {
                        tracing::info!("Rich Presence: connected to Discord");
                        set_link(&link, true, None);
                        // Force the first send: the throttle has no key yet.
                        throttle = Throttle::default();
                        (Phase::Connected(client), None)
                    }
                    Err(e) => {
                        tracing::debug!("Rich Presence: not connected ({e})");
                        set_link(&link, false, Some(e.to_string()));
                        let backoff = (next_attempt * 2).min(RECONNECT_MAX);
                        (
                            Phase::Disconnected {
                                next_attempt: backoff,
                            },
                            Some(next_attempt),
                        )
                    }
                };
                phase = next;
                // A failed attempt waits out its backoff before the next
                // one, but still wakes for shutdown.
                if let Some(backoff) = wait {
                    if !sleep_or_stop(backoff, &mut shutdown).await {
                        return;
                    }
                }
            }
        }

        if !sleep_or_stop(POLL_INTERVAL, &mut shutdown).await {
            return;
        }
    }
}

/// Sleep for `duration`, returning `true` to keep going and `false` when
/// shutdown was requested meanwhile.
async fn sleep_or_stop(
    duration: Duration,
    shutdown: &mut tokio::sync::watch::Receiver<bool>,
) -> bool {
    tokio::select! {
        _ = tokio::time::sleep(duration) => true,
        _ = shutdown.wait_for(|stop| *stop) => false,
    }
}

fn set_link(link: &Arc<Mutex<LinkState>>, connected: bool, error: Option<String>) {
    let mut guard = link.lock().unwrap_or_else(|p| p.into_inner());
    guard.connected = connected;
    guard.last_error = error;
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn status(details: &str, state: &str) -> presence::Status {
        presence::Status {
            details: details.into(),
            state: state.into(),
        }
    }

    #[test]
    fn throttle_sends_when_the_text_changes_after_the_window() {
        let mut t = Throttle::default();
        assert!(t.should_send(&status("a", "1"), Duration::from_secs(10)));
        assert!(
            !t.should_send(&status("a", "2"), Duration::from_secs(1)),
            "too soon"
        );
        assert!(t.should_send(&status("a", "2"), Duration::from_secs(4)));
    }

    #[test]
    fn throttle_never_resends_an_unchanged_status() {
        let mut t = Throttle::default();
        assert!(t.should_send(&status("a", "1"), Duration::from_secs(10)));
        assert!(!t.should_send(&status("a", "1"), Duration::from_secs(100)));
        assert!(t.has_sent());
    }

    #[test]
    fn throttle_honours_the_four_second_floor() {
        let mut t = Throttle::default();
        assert!(!t.should_send(&status("a", "1"), Duration::from_millis(3_999)));
        assert!(t.should_send(&status("a", "1"), Duration::from_millis(4_000)));
    }

    #[test]
    fn a_change_inside_the_window_does_not_consume_it() {
        // The first send is refused for being too soon; the same status is
        // then sent once the window has passed.
        let mut t = Throttle::default();
        assert!(!t.should_send(&status("a", "1"), Duration::ZERO));
        assert!(t.should_send(&status("a", "1"), Duration::from_secs(5)));
    }

    #[test]
    fn activity_carries_the_fields_discord_shows() {
        let a = activity(&status("Tuning X", "3000 rpm"), 1_700_000_000_000);
        assert_eq!(a["type"], 0);
        assert_eq!(a["details"], "Tuning X");
        assert_eq!(a["state"], "3000 rpm");
        assert_eq!(a["timestamps"]["start"], 1_700_000_000u64);
        assert_eq!(a["assets"]["large_image"], "libretune");
    }

    /// A refresher that changes nothing, for the lifecycle tests.
    fn noop_refresh() -> Refresh {
        Arc::new(|_: &mut Snapshot| {})
    }

    #[tokio::test]
    async fn start_then_stop_is_clean_and_idempotent() {
        let state = DiscordPresenceState::default();
        assert!(!state.is_running());
        start_discord_presence(&state, Snapshot::default(), noop_refresh()).unwrap();
        assert!(state.is_running());
        assert!(
            start_discord_presence(&state, Snapshot::default(), noop_refresh()).is_err(),
            "no double start"
        );
        stop_discord_presence(&state).await;
        assert!(!state.is_running());
        stop_discord_presence(&state).await;
    }

    #[tokio::test]
    async fn reconcile_follows_the_setting() {
        let state = DiscordPresenceState::default();
        reconcile_discord_presence(&state, false, Snapshot::default(), noop_refresh())
            .await
            .unwrap();
        assert!(!state.is_running());
        reconcile_discord_presence(&state, true, Snapshot::default(), noop_refresh())
            .await
            .unwrap();
        assert!(state.is_running());
        reconcile_discord_presence(&state, false, Snapshot::default(), noop_refresh())
            .await
            .unwrap();
        assert!(!state.is_running());
    }

    #[tokio::test]
    async fn reconcile_while_running_updates_the_detail_level_without_a_restart() {
        let state = DiscordPresenceState::default();
        let initial = Snapshot {
            level: DetailLevel::Modest,
            ..Default::default()
        };
        reconcile_discord_presence(&state, true, initial, noop_refresh())
            .await
            .unwrap();
        let rich = Snapshot {
            level: DetailLevel::Rich,
            ..Default::default()
        };
        reconcile_discord_presence(&state, true, rich, noop_refresh())
            .await
            .unwrap();
        assert_eq!(state.snapshot().level, DetailLevel::Rich);
        stop_discord_presence(&state).await;
    }

    #[test]
    fn the_snapshot_is_shared_with_the_task() {
        let state = DiscordPresenceState::default();
        state.update_snapshot(|s| {
            s.project = Some("P".into());
            s.connected = true;
        });
        let snap = state.snapshot();
        assert_eq!(snap.project.as_deref(), Some("P"));
        assert!(snap.connected);
    }

    #[test]
    fn the_application_id_is_a_numeric_snowflake() {
        // A Discord Application ID is all digits. Pinning that here catches
        // a paste with a stray space or quote at compile-time test, rather
        // than as an opaque handshake refusal at runtime.
        assert!(
            !DISCORD_APPLICATION_ID.is_empty()
                && DISCORD_APPLICATION_ID.bytes().all(|b| b.is_ascii_digit()),
            "DISCORD_APPLICATION_ID must be a numeric snowflake, got {DISCORD_APPLICATION_ID:?}"
        );
    }
}
