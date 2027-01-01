//! The ECU connection's lifecycle around the handshake: disconnecting, the
//! connection status, and diagnostics of who holds the connection lock.

use std::path::Path;
use std::time::{Duration, Instant};

use libretune_core::protocol::{ConnectionState, RuntimePacketMode};

use crate::types::ConnectionStatus;
use crate::{Backend, BackendResult};

/// How long [`Backend::disconnect_ecu`] will wait for another connection
/// transition before going ahead without the lock. Deliberately shorter than
/// the connection-lock deadline: a user asking to disconnect wants the link
/// gone, not a spinner.
const TRANSITION_LOCK_BUDGET: Duration = Duration::from_secs(1);

/// How long [`Backend::disconnect_ecu`] polls the connection lock before it
/// falls back to waiting for it.
const CONNECTION_LOCK_DEADLINE: Duration = Duration::from_secs(3);

/// Who holds the connection lock right now. Diagnostics only: the realtime
/// stream logs it when it cannot get the lock, to name the command in the way.
static CONN_LOCK_HOLDER: std::sync::Mutex<&str> = std::sync::Mutex::new("(none)");

pub fn set_conn_lock_holder(who: &'static str) {
    if let Ok(mut guard) = CONN_LOCK_HOLDER.lock() {
        *guard = who;
    }
}

pub fn get_conn_lock_holder() -> String {
    CONN_LOCK_HOLDER
        .lock()
        .map(|g| g.to_string())
        .unwrap_or_else(|_| "(poisoned)".to_string())
}

/// Parse the UI's runtime packet mode setting. Anything unknown is `Auto`.
pub fn parse_runtime_packet_mode(mode: &str) -> RuntimePacketMode {
    match mode {
        "ForceBurst" => RuntimePacketMode::ForceBurst,
        "ForceOCH" => RuntimePacketMode::ForceOCH,
        "Disabled" => RuntimePacketMode::Disabled,
        _ => RuntimePacketMode::Auto,
    }
}

/// Take `lock`, giving up after `budget` rather than waiting for however
/// long its current holder needs.
async fn acquire_within(
    lock: &tokio::sync::Mutex<()>,
    budget: Duration,
) -> Option<tokio::sync::MutexGuard<'_, ()>> {
    let deadline = Instant::now() + budget;
    loop {
        // `try_lock` in a loop rather than `timeout(lock())`: the guard has to
        // outlive this function, and a timed-out `lock()` future can still be
        // holding a place in the queue when it is dropped.
        if let Ok(guard) = lock.try_lock() {
            return Some(guard);
        }
        if Instant::now() >= deadline {
            return None;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

impl Backend {
    /// Disconnect, and mark it in the change history.
    pub async fn disconnect_ecu(&self) -> BackendResult<()> {
        let was_connected = self.connection.try_lock().map_or(true, |c| c.is_some());
        let done = self.disconnect_ecu_inner().await;
        if done.is_ok() && was_connected {
            self.mark_history(libretune_core::tune::history::Mark::Disconnected)
                .await;
        }
        self.record_on_disconnect().await;
        if let Some(off) = self.rpm_state_tracker.lock().await.reset() {
            self.host.emit(crate::events::Event::KeyStateChanged(off));
        }
        done
    }

    /// Disconnect from the ECU: stop the metrics and realtime tasks and drop
    /// the connection. Always succeeds, even while another task is inside a
    /// blocking read (Issue #71).
    async fn disconnect_ecu_inner(&self) -> BackendResult<()> {
        // Issue #71: raise the connection's cancel flag FIRST. The task we need
        // out of the way is inside a blocking read holding `self.connection`,
        // so any signal that has to acquire that lock arrives too late by
        // construction. The flag is polled by `read_exact_by_deadline`, which
        // aborts the read.
        crate::state::request_ecu_cancel();
        // Every path that replaces `self.connection` takes this first, so a
        // teardown cannot race a demo transition or a connect that is midway
        // through installing its own connection.
        //
        // Bounded, though: `connect_to_ecu` holds it while its worker thread
        // blocks for up to 15 s, and waiting unconditionally here would put
        // Issue #71's "disconnect does nothing" hang straight back. Disconnect
        // must always work, so past the budget it proceeds without the lock
        // and accepts the race it guards.
        let transition = acquire_within(&self.connection_transition, TRANSITION_LOCK_BUDGET).await;
        // Even without the lock, a connect still handshaking will see this
        // bump and drop its connection instead of installing it over ours.
        self.connection_generation
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if transition.is_none() {
            tracing::warn!(
                "disconnect_ecu: another connection transition is still running after {}s, \
                 disconnecting anyway (Issue #71)",
                TRANSITION_LOCK_BUDGET.as_secs()
            );
        }

        self.stop_metrics_task().await;
        if let Some(handle) = self.streaming_task.lock().await.take() {
            handle.abort();
        }

        // Issue #71: the realtime stream task performs BLOCKING serial I/O
        // inside the connection lock. Tokio's abort only takes effect at the
        // next `.await`, so a mid-read task can hold the connection mutex for
        // up to one full read timeout. The cancel flag raised above cuts that
        // read short; polling the lock with a deadline covers what it cannot
        // interrupt (a burn, a multi-page write) so the UI never hangs.
        let deadline = Instant::now() + CONNECTION_LOCK_DEADLINE;
        let mut guard = loop {
            if let Ok(guard) = self.connection.try_lock() {
                break guard;
            }
            if Instant::now() >= deadline {
                tracing::warn!(
                    "disconnect_ecu: connection lock busy after {}s, waiting for it (Issue #71)",
                    CONNECTION_LOCK_DEADLINE.as_secs()
                );
                break self.connection.lock().await;
            }
            // Yield so the aborted streaming task can finish its current
            // tick and release the lock.
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        if let Some(conn) = guard.as_mut() {
            self.note_unburned(conn).await;
            conn.disconnect();
        }
        *guard = None;
        crate::state::clear_ecu_cancel_handle();
        Ok(())
    }

    /// The connection's state and signature, whether a definition is loaded,
    /// and whether demo mode is on.
    pub async fn get_connection_status(&self) -> BackendResult<ConnectionStatus> {
        // Take each lock on its own and release it before the next: holding
        // several at once deadlocks against the realtime stream task.
        let demo_mode = *self.demo_mode.lock().await;
        let streaming_active = self.streaming_task.lock().await.is_some();

        let (state, signature) = if demo_mode && streaming_active {
            (
                ConnectionState::Connected,
                Some("DEMO - Simulated epicEFI".to_string()),
            )
        } else {
            set_conn_lock_holder("get_connection_status");
            let result = match &*self.connection.lock().await {
                Some(conn) => (conn.state(), conn.signature().map(|s| s.to_string())),
                None => (ConnectionState::Disconnected, None),
            };
            set_conn_lock_holder("(none)");
            result
        };

        let (has_definition, ini_name) = {
            let def_guard = self.definition.lock().await;
            (
                def_guard.is_some(),
                def_guard.as_ref().map(|d| d.signature.clone()),
            )
        };

        Ok(ConnectionStatus {
            state,
            signature,
            has_definition,
            ini_name,
            demo_mode,
        })
    }

    /// The INI used last time, if the settings name one that still exists.
    /// The app loads it on startup.
    pub async fn auto_load_last_ini(&self) -> BackendResult<Option<String>> {
        Ok(self
            .load_settings()
            .last_ini_path
            .filter(|path| Path::new(path).exists()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::{clear_ecu_cancel_handle, request_ecu_cancel, set_ecu_cancel_handle};
    use crate::test_fixtures::{connect_simulator, parse, INI_SYMBOLS, TEST_INI};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use tokio::sync::Mutex;

    #[tokio::test]
    async fn a_free_lock_is_taken_immediately() {
        let lock = Mutex::new(());
        let started = Instant::now();

        let guard = acquire_within(&lock, TRANSITION_LOCK_BUDGET).await;

        assert!(guard.is_some());
        assert!(
            started.elapsed() < Duration::from_millis(200),
            "an uncontended lock must not wait"
        );
    }

    #[tokio::test]
    async fn a_held_lock_is_given_up_on_instead_of_waited_out() {
        // `connect_to_ecu` holds the transition lock while its worker thread
        // blocks for up to 15 s. Waiting that out would put Issue #71's
        // "disconnect does nothing" hang back, only longer.
        let lock = Mutex::new(());
        let held = lock.lock().await;
        let budget = Duration::from_millis(150);
        let started = Instant::now();

        let guard = acquire_within(&lock, budget).await;

        assert!(guard.is_none(), "the budget must expire, not the caller");
        let waited = started.elapsed();
        assert!(
            waited >= budget,
            "it must actually try for the whole budget"
        );
        assert!(
            waited < budget * 4,
            "it must not wait for the holder: gave up after {waited:?}"
        );
        drop(held);
    }

    /// Issue #71: `disconnect_ecu` raises the flag before it goes near the
    /// connection mutex. That is only possible while the handle lives outside
    /// that mutex, which is what this pins down.
    #[tokio::test]
    async fn the_cancel_flag_is_reachable_without_the_connection_lock() {
        let _handle = INI_SYMBOLS.lock().await;
        let flag = Arc::new(AtomicBool::new(false));
        set_ecu_cancel_handle(Arc::clone(&flag));

        request_ecu_cancel();
        assert!(
            flag.load(Ordering::Relaxed),
            "the in-flight read must see the cancellation"
        );

        // Once the connection is gone its flag must not be touched again.
        clear_ecu_cancel_handle();
        flag.store(false, Ordering::Relaxed);
        request_ecu_cancel();
        assert!(
            !flag.load(Ordering::Relaxed),
            "a later disconnect must not raise a dropped connection's flag"
        );
    }

    #[tokio::test]
    async fn disconnecting_drops_the_connection_and_stops_its_tasks() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Arc::new(Backend::for_test());
        *session.definition.lock().await = Some(parse(TEST_INI));
        connect_simulator(&session).await;
        *session.streaming_task.lock().await = Some(tokio::spawn(std::future::pending()));
        let generation = session.connection_generation.load(Ordering::SeqCst);

        session.disconnect_ecu().await.unwrap();

        assert!(session.connection.lock().await.is_none());
        assert!(session.metrics_task.lock().await.is_none());
        assert!(session.streaming_task.lock().await.is_none());
        assert_eq!(
            session.connection_generation.load(Ordering::SeqCst),
            generation + 1,
            "a connect still handshaking must see the disconnect"
        );
        let status = session.get_connection_status().await.unwrap();
        assert_eq!(status.state, ConnectionState::Disconnected);
        assert_eq!(status.signature, None);
    }

    /// Issue #71: a connect can hold the transition lock for up to 15 s.
    /// Disconnect gives up on it after a second and goes ahead anyway.
    #[tokio::test]
    async fn disconnecting_does_not_wait_out_a_running_transition() {
        let _handle = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let _held = session.connection_transition.lock().await;
        let started = Instant::now();

        session.disconnect_ecu().await.unwrap();

        assert!(started.elapsed() < TRANSITION_LOCK_BUDGET * 3);
        assert_eq!(session.connection_generation.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn the_status_names_the_loaded_ini_and_demo_mode() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();

        let status = session.get_connection_status().await.unwrap();
        assert!(!status.has_definition && status.ini_name.is_none() && !status.demo_mode);

        *session.definition.lock().await = Some(parse(TEST_INI));
        *session.demo_mode.lock().await = true;
        *session.streaming_task.lock().await = Some(tokio::spawn(std::future::pending()));
        let status = session.get_connection_status().await.unwrap();
        assert!(status.has_definition && status.demo_mode);
        assert_eq!(status.ini_name.as_deref(), Some("loader test 1"));
        assert_eq!(
            status.state,
            ConnectionState::Connected,
            "a streaming demo is connected"
        );
        assert_eq!(
            status.signature.as_deref(),
            Some("DEMO - Simulated epicEFI")
        );
    }

    #[tokio::test]
    async fn the_last_ini_is_offered_only_while_it_exists() {
        let session = Backend::for_test();
        assert_eq!(session.auto_load_last_ini().await.unwrap(), None);

        let ini = session.app_data_dir().join("last.ini");
        std::fs::write(&ini, "").unwrap();
        let ini = ini.to_string_lossy().into_owned();
        session.with_settings(|s| s.last_ini_path = Some(ini.clone()));
        assert_eq!(
            session.auto_load_last_ini().await.unwrap(),
            Some(ini.clone())
        );

        std::fs::remove_file(&ini).unwrap();
        assert_eq!(session.auto_load_last_ini().await.unwrap(), None);
    }

    #[test]
    fn runtime_packet_modes_parse_and_unknown_ones_mean_auto() {
        assert_eq!(
            parse_runtime_packet_mode("ForceBurst"),
            RuntimePacketMode::ForceBurst
        );
        assert_eq!(
            parse_runtime_packet_mode("ForceOCH"),
            RuntimePacketMode::ForceOCH
        );
        assert_eq!(
            parse_runtime_packet_mode("Disabled"),
            RuntimePacketMode::Disabled
        );
        assert_eq!(parse_runtime_packet_mode("Auto"), RuntimePacketMode::Auto);
        assert_eq!(parse_runtime_packet_mode("burst"), RuntimePacketMode::Auto);
    }
}
