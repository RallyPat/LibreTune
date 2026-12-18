//! The Log tabs as they were left, so the app reopens with them (PLAN "The
//! app reopens as it was left"): for each Log tab (by its copy number) the
//! log it showed, its lanes, the stretch on screen and the side panel.
//! Saved per project as `log_tabs/<project>.json`, a moment after each
//! change.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use libretune_core::datalog::view::LogChannel;
use serde::{Deserialize, Serialize};

/// Every Log tab of a project, by copy number.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogTabs {
    pub tabs: BTreeMap<u32, LogTab>,
    /// Each log's lanes as it was last left, newest first, so a log opens
    /// again as it was (one never opened takes the last one's).
    pub lanes_by_log: Vec<(PathBuf, Vec<Vec<SavedChannel>>)>,
}

/// How many logs' lanes are kept.
const KEPT_LANES: usize = 100;

/// The project's [`LogTabs::lanes_by_log`] while it's open, for any Log
/// tab to read and add to.
#[derive(Default)]
pub struct KeptLanes(pub Vec<(PathBuf, Vec<Vec<SavedChannel>>)>);

impl gpui_kit::Global for KeptLanes {}

impl KeptLanes {
    /// `path`'s lanes, if it was left with some.
    pub fn of(&self, path: &Path) -> Option<Vec<Vec<SavedChannel>>> {
        self.0
            .iter()
            .find(|(p, _)| p == path)
            .map(|(_, l)| l.clone())
    }

    /// Keeps `lanes` as `path`'s, newest first; the oldest go past
    /// [`KEPT_LANES`].
    pub fn keep(&mut self, path: PathBuf, lanes: Vec<Vec<SavedChannel>>) {
        self.0.retain(|(p, _)| *p != path);
        self.0.insert(0, (path, lanes));
        self.0.truncate(KEPT_LANES);
    }

    /// A log renamed: its lanes go with it.
    pub fn rename(&mut self, from: &Path, to: &Path) {
        for (p, _) in &mut self.0 {
            if p == from {
                *p = to.to_path_buf();
            }
        }
    }
}

/// One Log tab.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LogTab {
    /// The log on the timeline; none for the list of logs.
    pub path: Option<PathBuf>,
    /// The lanes, top to bottom; none for the ones a log starts with.
    /// Kept while the list shows, for the next log opened.
    pub lanes: Option<Vec<Vec<SavedChannel>>>,
    /// The stretch on screen (seconds from the log's start).
    pub window: Option<(f64, f64)>,
    pub panel: Option<SavedPanel>,
    /// The lens shown ("timeline", "table", "scatter", "stats").
    pub lens: Option<String>,
    /// The filter bar's conditions and expression.
    pub filter: Option<libretune_backend::log_lens::FilterChoice>,
    /// The Stats lens's sort: its column, and whether smallest first.
    pub stats_sort: Option<(String, bool)>,
    /// The Stats lens lists the channels that never change too.
    pub stats_flat: Option<bool>,
    /// The Scatter lens's X and Y channels, and its colour's.
    pub scatter: Option<(String, String, Option<String>)>,
    /// The Table lens's choices and picked cell.
    pub table: Option<TableLensState>,
    /// A cell's visits marked on the timeline: the cell, the visits (start
    /// and end, seconds) and the one shown.
    pub visits: Option<Visits>,
    /// The log compared with, and where they line up.
    pub compare: Option<crate::log_timeline::SavedCompare>,
    /// How fast playing goes (1.0 real time).
    pub speed: Option<f64>,
}

/// A channel in a lane.
/// A table cell's visits marked on a timeline: the cell, each visit's
/// start and end (seconds), and the one shown.
pub type Visits = (String, Vec<(f64, f64)>, usize);

/// What the Table lens shows: the table whose axes bin the log, the value
/// ("AFR − target" or a channel), the statistic, the fewest samples a cell
/// is trusted with, the lambda delay, and the picked cell (column, row).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TableLensState {
    pub table: Option<String>,
    pub value: Option<String>,
    pub stat: Option<String>,
    pub few: Option<usize>,
    pub delay_ms: Option<u32>,
    pub pick: Option<(usize, usize)>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedChannel {
    pub label: String,
    pub name: String,
    pub unit: String,
    /// Its colour, as an index into the theme's series colours (so it
    /// follows a theme change).
    pub color: usize,
}

/// The timeline's side panel.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SavedPanel {
    pub open: bool,
    pub width: f32,
    /// The Channels tab (else Values).
    pub channels: bool,
}

impl LogTabs {
    pub fn path(app_data: &Path, project_key: &str) -> PathBuf {
        crate::layout::project_file(app_data, "log_tabs", project_key)
    }

    /// The saved tabs, or none when there are none or they can't be read.
    pub fn load(app_data: &Path, project_key: &str) -> Self {
        std::fs::read_to_string(Self::path(app_data, project_key))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, app_data: &Path, project_key: &str) -> std::io::Result<()> {
        let path = Self::path(app_data, project_key);
        std::fs::create_dir_all(path.parent().expect("in a folder"))?;
        let json = serde_json::to_string_pretty(self).expect("log tabs always serialize");
        std::fs::write(path, json)
    }
}

/// Saved lanes as they fit a log: its channels only, lanes left empty
/// dropped; none when nothing is left (the log then starts with its own).
pub fn lanes_for(
    saved: &[Vec<SavedChannel>],
    channels: &[LogChannel],
) -> Option<Vec<Vec<SavedChannel>>> {
    let lanes: Vec<Vec<SavedChannel>> = saved
        .iter()
        .map(|lane| {
            lane.iter()
                .filter(|s| channels.iter().any(|c| c.name == s.name))
                .cloned()
                .collect::<Vec<_>>()
        })
        .filter(|lane| !lane.is_empty())
        .collect();
    (!lanes.is_empty()).then_some(lanes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_log_keeps_its_own_lanes_newest_first() {
        let mut kept = KeptLanes::default();
        kept.keep("a.ltlog".into(), vec![vec![saved("rpm", 0)]]);
        kept.keep("b.ltlog".into(), vec![vec![saved("map", 1)]]);
        kept.keep("a.ltlog".into(), vec![vec![saved("tps", 2)]]);
        assert_eq!(kept.0.len(), 2);
        assert_eq!(kept.0[0].0, PathBuf::from("a.ltlog"));
        assert_eq!(kept.of(Path::new("a.ltlog")).unwrap()[0][0].name, "tps");
        assert_eq!(kept.of(Path::new("b.ltlog")).unwrap()[0][0].name, "map");
        assert!(kept.of(Path::new("c.ltlog")).is_none());
        for i in 0..150 {
            kept.keep(format!("{i}.ltlog").into(), vec![]);
        }
        assert_eq!(kept.0.len(), KEPT_LANES);
        assert_eq!(kept.0[0].0, PathBuf::from("149.ltlog"));
    }

    fn saved(name: &str, color: usize) -> SavedChannel {
        SavedChannel {
            label: name.to_uppercase(),
            name: name.into(),
            unit: String::new(),
            color,
        }
    }

    fn channel(name: &str) -> LogChannel {
        LogChannel {
            name: name.into(),
            unit: String::new(),
        }
    }

    #[test]
    fn lanes_keep_the_channels_a_log_has() {
        let lanes = vec![
            vec![saved("rpm", 0), saved("boost", 1)],
            vec![saved("egt1", 2)],
            vec![saved("tps", 3)],
        ];
        let log = [channel("rpm"), channel("tps"), channel("map")];
        assert_eq!(
            lanes_for(&lanes, &log),
            Some(vec![vec![saved("rpm", 0)], vec![saved("tps", 3)]])
        );
        assert_eq!(lanes_for(&lanes, &[channel("map")]), None);
        assert_eq!(lanes_for(&[], &log), None);
    }

    #[test]
    fn tabs_are_saved_and_read_back_and_a_bad_file_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        let mut tabs = LogTabs::default();
        tabs.tabs.insert(
            1,
            LogTab {
                path: Some(PathBuf::from("logs").join("a.ltlog")),
                lanes: Some(vec![vec![saved("rpm", 0)]]),
                window: Some((2.0, 8.5)),
                panel: Some(SavedPanel {
                    open: false,
                    width: 360.0,
                    channels: true,
                }),
                lens: Some("stats".into()),
                filter: Some(libretune_backend::log_lens::FilterChoice {
                    warm: true,
                    expr: "rpm > 2000".into(),
                    ..Default::default()
                }),
                stats_sort: Some(("mean".into(), false)),
                stats_flat: Some(true),
                scatter: Some(("rpm".into(), "map".into(), None)),
                table: Some(TableLensState {
                    table: Some("veTable1Tbl".into()),
                    value: Some("AFR − target".into()),
                    pick: Some((3, 4)),
                    ..Default::default()
                }),
                visits: Some(("cell".into(), vec![(1.0, 2.5)], 0)),
                compare: Some(crate::log_timeline::SavedCompare {
                    path: PathBuf::from("logs").join("b.ltlog"),
                    line_up: crate::log_timeline::LineUp::FirstPull,
                }),
                speed: Some(0.5),
            },
        );
        tabs.tabs.insert(0, LogTab::default());
        tabs.lanes_by_log.push((
            PathBuf::from("logs").join("c.ltlog"),
            vec![vec![saved("map", 1)]],
        ));
        tabs.save(dir.path(), "My Car").unwrap();
        assert_eq!(LogTabs::load(dir.path(), "My Car"), tabs);
        assert_eq!(LogTabs::load(dir.path(), "Other"), LogTabs::default());
        std::fs::write(LogTabs::path(dir.path(), "My Car"), "{ not json").unwrap();
        assert_eq!(LogTabs::load(dir.path(), "My Car"), LogTabs::default());
    }
}
