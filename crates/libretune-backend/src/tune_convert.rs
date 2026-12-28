//! Taking a tune along when the definition under it changes: a new firmware
//! version, another definition picked for the project, or a project whose
//! definition was replaced since its tune was saved.
//!
//! Pages laid out the old way are left behind and their values taken by
//! name ([`libretune_core::tune::layout`]). The tune as it was stays among
//! the project's restore points, and the change history starts anew: it
//! holds bytes of the old layout.

use crate::events::Event;
use crate::{Backend, BackendResult};
use libretune_core::ini::EcuDefinition;
use libretune_core::project::Project;
use libretune_core::tune::layout::{fit_to, mark_layout};
use libretune_core::tune::migration::compare_manifests;
use libretune_core::tune::{MigrationReport, TuneFile};

/// Make `tune` one of `def`'s. If that took leaving pages behind, what
/// differs between the two definitions; `None` if everything fits.
pub(crate) fn convert(
    def: &EcuDefinition,
    tune: &mut TuneFile,
) -> Result<Option<MigrationReport>, String> {
    let report = match &tune.constant_manifest {
        Some(saved) => compare_manifests(saved, def),
        None => MigrationReport::empty(),
    };
    Ok(fit_to(def, tune)?.then_some(report))
}

/// Keep `old`, the project's tune before it was converted, as a restore
/// point.
pub(crate) fn keep_the_old_one(project: &mut Project, old: TuneFile) -> Result<(), String> {
    let converted = project.current_tune.replace(old);
    let kept = project.create_restore_point();
    project.current_tune = converted;
    kept.map_err(|e| {
        format!("Couldn't keep a copy of the tune before changing it to the new definition: {e}")
    })?;
    let most = project.config.settings.max_restore_points;
    if most > 0 {
        let _ = project.prune_restore_points(most as usize);
    }
    Ok(())
}

impl Backend {
    /// The open tune with every edit in it, marked with the definition it is
    /// laid out by: what to convert from when that definition goes.
    pub(crate) async fn tune_as_it_is(&self) -> Option<TuneFile> {
        let def = self.definition.lock().await;
        let cache = self.tune_cache.lock().await;
        let mut tune = self.current_tune.lock().await.clone()?;
        if let Some(def) = def.as_ref() {
            if let Some(cache) = cache.as_ref() {
                crate::save_tune::copy_cache_into_tune(&mut tune, cache, def);
            }
            mark_layout(&mut tune, def, "definition.ini");
        }
        Some(tune)
    }

    /// After a converted tune is in place: it has to be saved, and the user
    /// told about values that may read differently.
    pub(crate) async fn tune_was_converted(&self, report: MigrationReport) {
        *self.tune_modified.lock().await = true;
        let tell = report.requires_user_review;
        *self.migration_report.lock().await = report.has_changes().then(|| report.clone());
        if tell {
            self.host.emit(Event::MigrationNeeded(report));
        }
    }

    /// Start the change history anew after the layout changed, and keep the
    /// old one's file.
    pub(crate) async fn restart_history(&self) -> BackendResult<()> {
        let Some(file) = self.history.lock().await.as_ref().map(|k| k.file.clone()) else {
            return Ok(());
        };
        let saved = self.save_history().await;
        *self.history.lock().await = None;
        crate::history::keep_aside(&file, "other-definition");
        self.start_history().await;
        saved
    }
}
