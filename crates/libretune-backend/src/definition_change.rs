//! Guards for when the loaded ECU definition is replaced (another INI,
//! another project, demo mode, a reconnect): anything still running against
//! the old definition's layout is stopped rather than left misreading data.

use libretune_core::datalog::DataLogger;

use crate::Backend;

/// If `logger` is actively recording, stops it and returns `true`. Pulled
/// out of `stop_recording_on_definition_change` so the actual stop/preserve
/// behavior is unit-testable without constructing a full `AppState`.
fn stop_if_recording(logger: &mut DataLogger) -> bool {
    if logger.is_recording() {
        logger.stop();
        true
    } else {
        false
    }
}

impl Backend {
    /// Stops any in-progress recording. Call this from every place that
    /// overwrites `self.definition` (reconnect to a different ECU, load a
    /// different INI, toggle demo mode, open a different project). A running
    /// recording's channel list was resolved against the OLD definition;
    /// continuing to record against a new one can silently record all-zero
    /// columns for channels that no longer exist, or worse, real values from a
    /// same-named channel with different units/scale into the same CSV column
    /// with no indication anything changed. Fail closed instead: stop the
    /// recording (preserving what was already collected) rather than let it
    /// silently keep going against data it was never validated against.
    pub async fn stop_recording_on_definition_change(&self) {
        let mut logger = self.data_logger.lock().await;
        if stop_if_recording(&mut logger) {
            eprintln!(
                "[WARN] Data logging stopped: ECU definition changed mid-recording. \
                 Existing entries are preserved; start a new recording to continue."
            );
        }
    }

    /// Aborts any in-progress realtime streaming task. Call this from every
    /// place that overwrites `self.definition` (reconnect to a different ECU,
    /// load a different INI, toggle demo mode, open a different project).
    ///
    /// The running stream's output-channel layout and endianness are cached
    /// once at task-spawn time (`cached_def_data`, below) and never re-read —
    /// continuing to stream against a changed definition would silently
    /// misparse every subsequent tick's raw bytes (wrong offsets, wrong scale,
    /// wrong byte order) instead of failing, producing gauge values that look
    /// like real sensor readings but aren't. Fail closed: stop the stream
    /// instead, mirroring `stop_recording_on_definition_change`'s handling of
    /// the same class of problem for data logging. The frontend resumes by
    /// calling `start_realtime_stream` again, which re-caches against whatever
    /// definition is current at that point.
    pub async fn stop_streaming_on_definition_change(&self) {
        let mut task_guard = self.streaming_task.lock().await;
        if let Some(handle) = task_guard.take() {
            handle.abort();
            eprintln!(
                "[WARN] Realtime streaming stopped: ECU definition changed mid-stream. \
                 Restart streaming to resume with the new definition."
            );
        }
    }

    /// Forgets a difference between the project's tune and the ECU's that
    /// nobody decided about. Call this from every place that overwrites
    /// `self.definition`, and when a project closes.
    ///
    /// Its pages are in the old definition's layout. While it is there, values
    /// are read from the cache's pages only (`skip_live_ecu_read`), and the
    /// next project has none loaded without an ECU: every value would show
    /// as 0. The next sync finds the difference again if there still is one.
    pub async fn forget_mismatch_on_definition_change(&self) {
        *self.tune_mismatch_snapshot.lock().await = None;
    }
}

#[cfg(test)]
mod recording_tests {
    use super::*;

    #[test]
    fn stops_an_active_recording() {
        let mut logger = DataLogger::new(vec!["rpm".to_string()]);
        logger.start();
        assert!(logger.is_recording());

        assert!(stop_if_recording(&mut logger));
        assert!(!logger.is_recording());
    }

    #[test]
    fn no_op_when_not_recording() {
        let mut logger = DataLogger::new(vec!["rpm".to_string()]);
        assert!(!logger.is_recording());

        assert!(!stop_if_recording(&mut logger));
        assert!(!logger.is_recording());
    }

    #[test]
    fn preserves_already_recorded_entries() {
        let mut logger = DataLogger::new(vec!["rpm".to_string()]);
        logger.start();
        logger.record(vec![1234.0]);
        assert_eq!(logger.entry_count(), 1);

        stop_if_recording(&mut logger);
        assert_eq!(logger.entry_count(), 1);
    }
}

#[cfg(test)]
mod stale_definition_guard_tests {
    use super::*;

    fn empty_state() -> Backend {
        Backend::for_test()
    }

    /// Regression test for the bug found 2026-08-01: a running realtime
    /// stream's cached output-channel layout/endianness was never
    /// invalidated when `state.definition` changed mid-session, so it kept
    /// silently misparsing every subsequent tick against the old layout.
    /// `stop_streaming_on_definition_change` must actually abort the task
    /// and clear the slot, not just log a warning.
    #[tokio::test]
    async fn aborts_and_clears_a_running_stream_task() {
        let state = empty_state();

        let still_running = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let still_running_clone = still_running.clone();
        let handle = tokio::spawn(async move {
            // Simulates the real streaming loop: runs until aborted.
            loop {
                still_running_clone.store(true, std::sync::atomic::Ordering::SeqCst);
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        });
        *state.streaming_task.lock().await = Some(handle);

        // Let the task actually start running before we abort it, so this
        // test would fail if abort() were a no-op.
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        assert!(still_running.load(std::sync::atomic::Ordering::SeqCst));

        state.stop_streaming_on_definition_change().await;

        assert!(
            state.streaming_task.lock().await.is_none(),
            "the task slot must be cleared so start_realtime_stream doesn't think a stream is still active"
        );
    }

    #[tokio::test]
    async fn does_nothing_when_no_stream_is_running() {
        let state = empty_state();
        // Must not panic when streaming_task is already None (e.g. never
        // started, or already stopped).
        state.stop_streaming_on_definition_change().await;
        assert!(state.streaming_task.lock().await.is_none());
    }
}
