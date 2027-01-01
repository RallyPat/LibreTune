//! What is inside each view as it was left, so the app reopens with it
//! (PLAN "The app reopens as it was left"): scroll positions, a table's
//! view mode, angle and selection, Settings' section. Saved per project as
//! `view_state/<project>.json`, keyed by the view (a tab's content and
//! copy number); the workspace asks the open views every few seconds and
//! on quit, and writes when something changed.

use std::cell::Cell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::{
    div, point, px, Div, ElementId, InteractiveElement as _, IntoElement, ParentElement as _,
    Pixels, Point, ScrollHandle, StatefulInteractiveElement as _, Styled as _, Window,
};
use serde::{Deserialize, Serialize};

/// Every view's state, by its key.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewStates {
    pub views: BTreeMap<String, ViewState>,
}

/// One view's state; each view fills what it has.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewState {
    /// The scroll offset (x, y), as the view's scroll handle has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scroll: Option<(f32, f32)>,
    /// A table shown as a 3D surface (else the grid).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub surface: Option<bool>,
    /// A table's slice under its grid shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slice: Option<bool>,
    /// The surface's angle: yaw, pitch (radians) and zoom.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub camera: Option<(f64, f64, f64)>,
    /// The selected cells: (column, row) of the corners being drawn, and
    /// blocks added before them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub selection: Option<SavedSelection>,
    /// A section or page by name (Settings').
    #[serde(skip_serializing_if = "Option::is_none")]
    pub section: Option<String>,
    /// Views inside this one, by their key ("table:veTableTbl"): a
    /// dialog's tables and curves.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub parts: BTreeMap<String, ViewState>,
    /// The Trigger tab: its logger, settings and captures.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trigger: Option<crate::trigger_view::SavedTrigger>,
    /// The CAN bus tab: its adapter and filter.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub can: Option<crate::can_view::SavedCan>,
    /// The AutoTune tab: the tables picked and the picked cell.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autotune: Option<crate::autotune_view::SavedAutoTune>,
    /// The AFR delay test tab: the test's set-up.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delay: Option<crate::afr_delay_view::SavedDelay>,
    /// The Warm-up AutoTune tab: its settings and the log it was on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warmup: Option<crate::warmup_view::SavedWarmup>,
    /// The ECU console tab: its transcript and the commands sent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub console: Option<crate::console_view::SavedConsole>,
    /// The Lua script tab: the editor's text, the output, the reference.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lua: Option<crate::lua_view::SavedLua>,
    /// The math channels tab: the channel open, a formula being typed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub math: Option<crate::math_view::SavedMath>,
    /// The dyno tab: its runs' files, the runs drawn, units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dyno: Option<crate::dyno_view::SavedDyno>,
    /// The manual: the page, where on it, the search, the contents column.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub manual: Option<crate::manual_view::SavedManual>,
    /// Start Here: the step looked at, the sensor check.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub guide: Option<crate::guide_view::SavedGuide>,
    /// The firmware tab: the mode, files, address, and the last write's log.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firmware: Option<crate::firmware_view::SavedFirmware>,
    /// Table Compare: the two tables.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub table_compare: Option<crate::table_compare_view::SavedCompare>,
    /// Tune File Diff: the files and how the list is shown.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file_diff: Option<crate::file_diff_view::SavedDiff>,
    /// The command palette: what it picked lately, latest first.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub recent: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedSelection {
    pub anchor: (usize, usize),
    pub focus: (usize, usize),
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<((usize, usize), (usize, usize))>,
}

impl ViewStates {
    pub fn path(app_data: &Path, project_key: &str) -> PathBuf {
        crate::layout::project_file(app_data, "view_state", project_key)
    }

    /// The saved states, or none when there are none or they can't be read.
    pub fn load(app_data: &Path, project_key: &str) -> Self {
        std::fs::read_to_string(Self::path(app_data, project_key))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, app_data: &Path, project_key: &str) -> std::io::Result<()> {
        let path = Self::path(app_data, project_key);
        std::fs::create_dir_all(path.parent().expect("in a folder"))?;
        let json = serde_json::to_string_pretty(self).expect("view states always serialize");
        std::fs::write(path, json)
    }
}

/// How long a restored scroll offset waits for the content to be tall
/// enough for it (the content may still be loading), in frames.
const WAIT_FRAMES: u8 = 120;

/// An offset waiting to be put back, and the frames it has waited.
type Pending = Option<(Point<Pixels>, u8)>;

/// A scroll handle that can be saved and put back: a restored offset waits
/// until the content is laid out far enough to take it.
#[derive(Clone, Default)]
pub struct KeptScroll {
    handle: ScrollHandle,
    /// An offset to put back, and the frames waited for it.
    pending: Rc<Cell<Pending>>,
}

impl KeptScroll {
    /// Keeps a handle something else made (a list's).
    pub fn on(handle: ScrollHandle) -> Self {
        Self {
            handle,
            pending: Rc::default(),
        }
    }

    pub fn handle(&self) -> &ScrollHandle {
        &self.handle
    }

    /// The offset to save: the one waiting to be put back, else the
    /// current one; none at the top-left.
    pub fn saved(&self) -> Option<(f32, f32)> {
        let at = self
            .pending
            .get()
            .map_or_else(|| self.handle.offset(), |(p, _)| p);
        let (x, y) = (f32::from(at.x), f32::from(at.y));
        (x != 0.0 || y != 0.0).then_some((x, y))
    }

    pub fn restore(&self, saved: Option<(f32, f32)>) {
        self.pending
            .set(saved.map(|(x, y)| (point(px(x), px(y)), 0)));
    }

    /// Puts a restored offset back once it fits; call while drawing. Asks
    /// for another frame while it waits.
    pub fn apply(&self, window: &mut Window) {
        let Some((want, waited)) = self.pending.get() else {
            return;
        };
        let max = self.handle.max_offset();
        // Offsets run negative: down and right are below zero.
        let fits = -want.y <= max.y + px(0.5) && -want.x <= max.x + px(0.5);
        if fits || waited >= WAIT_FRAMES {
            let x = want.x.max(-max.x);
            let y = want.y.max(-max.y);
            self.handle.set_offset(point(x, y));
            self.pending.set(None);
        } else {
            self.pending.set(Some((want, waited + 1)));
            window.request_animation_frame();
        }
    }
}

/// A vertically scrolling area whose offset `kept` keeps, with the kit's
/// scrollbar. Style the returned area for its place (`flex_1`, `min_h_0`,
/// ...); `content` is what scrolls.
pub fn scroll_y(id: impl Into<ElementId>, kept: &KeptScroll, content: impl IntoElement) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .overflow_hidden()
        .child(
            div()
                .id(id)
                .size_full()
                .overflow_y_scroll()
                .track_scroll(kept.handle())
                .child(content),
        )
        .vertical_scrollbar(kept.handle())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn states_are_saved_and_read_back_and_a_bad_file_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();
        let mut states = ViewStates::default();
        states.views.insert(
            "table:veTable1Tbl#0".into(),
            ViewState {
                scroll: Some((0.0, -120.0)),
                surface: Some(true),
                camera: Some((0.6, 0.5, 1.2)),
                selection: Some(SavedSelection {
                    anchor: (1, 2),
                    focus: (3, 4),
                    kept: vec![((0, 0), (0, 1))],
                }),
                section: None,
                parts: BTreeMap::new(),
                ..Default::default()
            },
        );
        states.views.insert(
            "dialog:veTableDialog#0".into(),
            ViewState {
                scroll: Some((0.0, -40.0)),
                parts: [(
                    "table:veTableTbl".to_string(),
                    ViewState {
                        surface: Some(false),
                        ..Default::default()
                    },
                )]
                .into(),
                ..Default::default()
            },
        );
        states.views.insert(
            "trigger::#0".into(),
            ViewState {
                trigger: Some(crate::trigger_view::SavedTrigger {
                    logger: Some("tooth".into()),
                    seconds: Some(20),
                    ..Default::default()
                }),
                ..Default::default()
            },
        );
        states.views.insert(
            "settings".into(),
            ViewState {
                section: Some("Units".into()),
                ..Default::default()
            },
        );
        states.save(dir.path(), "My Car").unwrap();
        assert_eq!(ViewStates::load(dir.path(), "My Car"), states);
        assert_eq!(ViewStates::load(dir.path(), "Other"), ViewStates::default());
        std::fs::write(ViewStates::path(dir.path(), "My Car"), "[").unwrap();
        assert_eq!(
            ViewStates::load(dir.path(), "My Car"),
            ViewStates::default()
        );
    }

    #[test]
    fn a_scroll_at_the_top_is_not_saved_and_a_restored_one_is_saved_as_is() {
        let kept = KeptScroll::default();
        assert_eq!(kept.saved(), None);
        kept.restore(Some((0.0, -300.0)));
        // Not put back yet (nothing laid out): still saved as it was.
        assert_eq!(kept.saved(), Some((0.0, -300.0)));
    }
}
