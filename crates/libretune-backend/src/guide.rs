//! Start Here: how far a project is on the way from a first start to a
//! tuned engine, worked out from what the project already has.
//!
//! A step ticks itself: a project is open, the ECU has answered, a log is
//! there, AutoTune changed the table, the tune was burned and a checkpoint
//! named. Once seen it stays ticked (a deleted log doesn't undo it), kept
//! with what was skipped in `<app data>/guide/<project>.json`. Whether the
//! guide shows at all is the app's one "Getting Started done" setting.

use std::collections::BTreeSet;
use std::path::PathBuf;

use libretune_core::tune::history::{Mark, Source, What};
use serde::{Deserialize, Serialize};

use crate::{Backend, BackendResult};

/// The steps, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GuideStep {
    Project,
    Connect,
    Sensors,
    Log,
    AutoTune,
    Burn,
}

impl GuideStep {
    pub const ALL: [Self; 6] = [
        Self::Project,
        Self::Connect,
        Self::Sensors,
        Self::Log,
        Self::AutoTune,
        Self::Burn,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum StepState {
    Todo,
    Done,
    Skipped,
}

/// What is kept per project.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    done: BTreeSet<GuideStep>,
    skipped: BTreeSet<GuideStep>,
    /// The Start Here tab has opened by itself here.
    shown: bool,
}

/// How far the open project (or the demo) is.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Guide {
    pub steps: Vec<(GuideStep, StepState)>,
    pub demo: bool,
    /// The project's name and its definition's signature.
    pub project: Option<(String, String)>,
    /// The project's serial port and speed.
    pub port: Option<(String, u32)>,
    pub logs: usize,
    /// "Getting Started" is finished or turned off: nothing shows by itself.
    pub hidden: bool,
    /// The tab has opened by itself in this project.
    pub shown: bool,
}

impl Guide {
    pub fn state(&self, step: GuideStep) -> Option<StepState> {
        self.steps.iter().find(|(s, _)| *s == step).map(|(_, s)| *s)
    }

    /// The first step neither done nor skipped.
    pub fn next(&self) -> Option<GuideStep> {
        self.steps
            .iter()
            .find(|(_, s)| *s == StepState::Todo)
            .map(|(s, _)| *s)
    }

    /// How many steps are behind (done or skipped).
    pub fn behind(&self) -> usize {
        self.steps
            .iter()
            .filter(|(_, s)| *s != StepState::Todo)
            .count()
    }
}

/// What the change history shows was done.
#[derive(Default)]
struct Seen {
    connected: bool,
    tuned: bool,
    burned: bool,
    named: bool,
}

impl Backend {
    /// Where the open session's progress is kept; `None` with nothing open.
    async fn guide_file(&self) -> Option<PathBuf> {
        let name = match self.current_project.lock().await.as_ref() {
            Some(p) => format!("project-{}", p.path.file_name()?.to_string_lossy()),
            None => String::new(),
        };
        let name = if !name.is_empty() {
            name
        } else if self.get_demo_mode().await.unwrap_or(false) {
            "demo".into()
        } else {
            return None;
        };
        Some(
            self.app_data_dir()
                .join("guide")
                .join(format!("{name}.json")),
        )
    }

    async fn kept_guide(&self) -> Option<(PathBuf, Kept)> {
        let file = self.guide_file().await?;
        let kept = std::fs::read_to_string(&file)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        Some((file, kept))
    }

    async fn change_guide(&self, change: impl FnOnce(&mut Kept)) -> BackendResult<()> {
        let Some((file, mut kept)) = self.kept_guide().await else {
            return Err("No project is open.".into());
        };
        let before = kept.clone();
        change(&mut kept);
        if kept == before {
            return Ok(());
        }
        save(&file, &kept)?;
        Ok(())
    }

    /// How far the open project is; `None` with nothing open. What is newly
    /// done is kept.
    pub async fn guide(&self) -> Option<Guide> {
        let (file, mut kept) = self.kept_guide().await?;
        let demo = self.get_demo_mode().await.unwrap_or(false);
        let (project, port) = match self.current_project.lock().await.as_ref() {
            Some(p) => (
                Some((p.config.name.clone(), p.config.signature.clone())),
                p.config
                    .connection
                    .port
                    .clone()
                    .filter(|p| !p.is_empty())
                    .map(|port| (port, p.config.connection.baud_rate)),
            ),
            None => (None, None),
        };
        let logs = self.guide_logs().await;
        let before = kept.done.clone();
        kept.done.insert(GuideStep::Project);
        // Not from the port alone: an imported project has one that may
        // never have answered.
        let linked = self.connection.lock().await.is_some();
        let seen = self.guide_history().await;
        if demo || linked || seen.connected {
            kept.done.insert(GuideStep::Connect);
        }
        // The demo's logs are shared by every start of the demo.
        if logs > 0 {
            kept.done.insert(GuideStep::Log);
        }
        if seen.tuned {
            kept.done.insert(GuideStep::AutoTune);
        }
        if seen.burned && seen.named {
            kept.done.insert(GuideStep::Burn);
        }
        if kept.done != before {
            if let Err(e) = save(&file, &kept) {
                tracing::warn!("guide progress: {e}");
            }
        }
        let steps = GuideStep::ALL
            .into_iter()
            // The demo has no flash to burn to and no change history.
            .filter(|s| !(demo && *s == GuideStep::Burn))
            .map(|s| {
                let state = if kept.done.contains(&s) {
                    StepState::Done
                } else if kept.skipped.contains(&s) {
                    StepState::Skipped
                } else {
                    StepState::Todo
                };
                (s, state)
            })
            .collect();
        Some(Guide {
            steps,
            demo,
            project,
            port,
            logs,
            hidden: self.is_onboarding_completed(),
            shown: kept.shown,
        })
    }

    /// How many finished logs there are (their files aren't read).
    async fn guide_logs(&self) -> usize {
        let folder = self.log_folder().await;
        let recording = {
            let logger = self.data_logger.lock().await;
            logger
                .is_recording()
                .then(|| logger.log_path().map(|p| p.to_path_buf()))
                .flatten()
        };
        std::fs::read_dir(folder).map_or(0, |files| {
            files
                .flatten()
                .map(|f| f.path())
                .filter(|p| libretune_core::datalog::LogFormat::from_extension(p).is_some())
                .filter(|p| Some(p) != recording.as_ref())
                .count()
        })
    }

    /// What the project's change history shows was done.
    async fn guide_history(&self) -> Seen {
        let mut seen = Seen::default();
        if let Some(kept) = self.history.lock().await.as_ref() {
            for entry in kept.log.entries() {
                match &entry.what {
                    What::Edit { source, .. } => seen.tuned |= *source == Source::AutoTune,
                    What::Mark { mark } => match mark {
                        Mark::Connected => seen.connected = true,
                        Mark::Burned => seen.burned = true,
                        Mark::Checkpoint(_) => seen.named = true,
                        Mark::Disconnected => {}
                    },
                }
            }
        }
        seen
    }

    /// `step` was done in a way only its page knows (the sensor check, an
    /// AutoTune change in the demo).
    pub async fn guide_done(&self, step: GuideStep) -> BackendResult<()> {
        self.change_guide(|k| {
            k.done.insert(step);
        })
        .await
    }

    /// Skip `step`, or take it up again.
    pub async fn guide_skip(&self, step: GuideStep, skip: bool) -> BackendResult<()> {
        self.change_guide(|k| {
            if skip {
                k.skipped.insert(step);
            } else {
                k.skipped.remove(&step);
            }
        })
        .await
    }

    /// The Start Here tab opened by itself in this project: once is enough.
    pub async fn guide_shown(&self) -> BackendResult<()> {
        self.change_guide(|k| k.shown = true).await
    }
}

fn save(file: &std::path::Path, kept: &Kept) -> Result<(), String> {
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let json = serde_json::to_string_pretty(kept).map_err(|e| e.to_string())?;
    std::fs::write(file, json).map_err(|e| format!("Couldn't keep the guide's progress: {e}"))
}

#[cfg(test)]
mod tests {
    use super::{GuideStep, StepState};
    use crate::test_fixtures::{session_with_project, TEST_INI};
    use crate::Backend;
    use libretune_core::tune::history::Mark;
    use libretune_core::tune::TuneFile;

    #[tokio::test]
    async fn nothing_open_has_no_guide() {
        assert!(Backend::for_test().guide().await.is_none());
    }

    #[tokio::test]
    async fn steps_tick_from_what_the_project_has() {
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let g = session.guide().await.unwrap();
        assert_eq!(g.state(GuideStep::Project), Some(StepState::Done));
        assert_eq!(g.next(), Some(GuideStep::Connect));

        session.guide_skip(GuideStep::Connect, true).await.unwrap();
        session.guide_done(GuideStep::Sensors).await.unwrap();
        let g = session.guide().await.unwrap();
        assert_eq!(g.state(GuideStep::Connect), Some(StepState::Skipped));
        assert_eq!((g.next(), g.behind()), (Some(GuideStep::Log), 3));

        // A log ticks the step, and deleting it doesn't untick it.
        let logs = session.log_folder().await;
        std::fs::create_dir_all(&logs).unwrap();
        std::fs::write(logs.join("one.csv"), "Time,rpm\n0,1\n").unwrap();
        assert_eq!(
            session.guide().await.unwrap().next(),
            Some(GuideStep::AutoTune)
        );
        std::fs::remove_file(logs.join("one.csv")).unwrap();
        let g = session.guide().await.unwrap();
        assert_eq!(g.state(GuideStep::Log), Some(StepState::Done));
        assert_eq!(g.logs, 0);
    }

    #[tokio::test]
    async fn the_last_step_wants_a_burn_and_a_checkpoint() {
        let (session, _host, _dir) = session_with_project(TEST_INI).await;
        let mut tune = TuneFile::new("loader test 1");
        tune.pages.insert(0, vec![0; 16]);
        *session.current_tune.lock().await = Some(tune);
        session.start_history().await;
        session.mark_history(Mark::Burned).await;
        let g = session.guide().await.unwrap();
        assert_eq!(g.state(GuideStep::Burn), Some(StepState::Todo));
        session.add_checkpoint("First tune".into()).await.unwrap();
        let g = session.guide().await.unwrap();
        assert_eq!(g.state(GuideStep::Burn), Some(StepState::Done));
    }

    #[tokio::test]
    async fn the_demo_is_connected_and_never_burns() {
        let session = Backend::for_test();
        session.set_demo_mode(true).await.unwrap();
        let g = session.guide().await.unwrap();
        assert!(g.demo && !g.shown);
        assert_eq!(g.state(GuideStep::Connect), Some(StepState::Done));
        assert_eq!(g.state(GuideStep::Burn), None);
        session.guide_shown().await.unwrap();
        assert!(session.guide().await.unwrap().shown);
    }
}
