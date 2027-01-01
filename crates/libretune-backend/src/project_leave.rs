//! Leaving a project: closing it, or going to another one, a new one or the
//! demo. It is done here for all of them, because anything of the old
//! project that stays behind ends up in the next one's files.
//!
//! In two steps, so nothing is lost when the first can't be done:
//! [`Backend::save_open_project`] writes what isn't on disk yet, and only
//! when that worked (and whatever comes next is known to be readable) does
//! [`Backend::let_project_go`] empty the session.

use crate::events::Event;
use crate::{Backend, BackendResult};
use libretune_core::tune::history::Source;
use std::sync::atomic::Ordering;

impl Backend {
    /// Write the open project's unsaved changes, and its change history.
    /// Returns whether the tune had any. The caller holds
    /// [`Backend::project_switch`].
    pub(crate) async fn save_open_project(&self) -> BackendResult<bool> {
        // What changed since the last look goes into the change history
        // first, and the history is kept with the tune.
        self.record_history(Source::You).await;
        let saved = self.save_project_tune().await;
        let history = self.save_history().await;
        let saved = saved?;
        history?;
        Ok(saved)
    }

    /// Empty the session: no project, definition, tune, history, connection,
    /// nor anything worked out from them. Nothing is written. The caller
    /// holds [`Backend::project_switch`] and
    /// [`Backend::connection_transition`].
    pub(crate) async fn let_project_go(&self) {
        self.session_generation.fetch_add(1, Ordering::SeqCst);
        self.stop_recording_on_definition_change().await;
        self.stop_streaming_on_definition_change().await;
        self.stop_metrics_task().await;
        *self.connection.lock().await = None;
        // Its simulator was that connection.
        let was_demo = std::mem::take(&mut *self.demo_mode.lock().await);
        if was_demo {
            self.host.emit(Event::DemoChanged(false));
        }

        // The history first: it records whatever it finds in the cache.
        *self.history.lock().await = None;
        *self.definition.lock().await = None;
        *self.tune_cache.lock().await = None;
        *self.current_tune.lock().await = None;
        *self.current_tune_path.lock().await = None;
        *self.tune_modified.lock().await = false;
        *self.loaded_file.lock().await = None;
        *self.current_project.lock().await = None;
        *self.project_lock.lock().await = None;

        *self.tune_mismatch_snapshot.lock().await = None;
        *self.migration_report.lock().await = None;
        self.load_audit.lock().await.clear();
        self.math_channels.lock().await.clear();
        self.ecu_unconfirmed.lock().await.clear();
        *self.evaluator.lock().await = None;
        *self.cached_output_channels.lock().await = None;
        *self.lua_proposal.lock().await = None;
    }

    /// Close the project, saving it first. If that fails it stays open.
    pub async fn close_project(&self) -> BackendResult<()> {
        let _switch = self.project_switch.lock().await;
        self.save_open_project().await?;
        let _transition = self.connection_transition.lock().await;
        self.let_project_go().await;
        Ok(())
    }

    /// Give up the changes that couldn't be saved, so the project can be
    /// left all the same. Only for a user who was told and chose that.
    pub async fn forget_unsaved_changes(&self) {
        let _switch = self.project_switch.lock().await;
        *self.tune_modified.lock().await = false;
        *self.history.lock().await = None;
    }
}
