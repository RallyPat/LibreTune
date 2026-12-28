//! The window's layout, so the app reopens as it was left: the window's
//! place and size and the sidebar (saved as `layout.json` beside
//! `appearance.json`), the sidebar folders open in each project; and which
//! title-bar items keep their labels at a given window width.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// The canvas's sidebar width.
pub const SIDEBAR_DEFAULT: f32 = 240.0;
pub const SIDEBAR_MIN: f32 = 180.0;
pub const SIDEBAR_MAX: f32 = 420.0;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub sidebar_width: f32,
    pub sidebar_visible: bool,
    pub sidebar_side: Side,
    /// Where the window was last; `None` until it has been moved or sized.
    pub window: Option<SavedWindow>,
    /// The demo ECU was open last: the next start opens it again (a
    /// project is reopened from the backend's `last_project_path`).
    pub demo: bool,
    /// The AI assistant's panel, at the window's right: shown, and how wide.
    pub assistant_open: bool,
    pub assistant_width: f32,
    /// The assistant is in a window of its own, and where that window was.
    pub assistant_popped: bool,
    pub assistant_window: Option<SavedWindow>,
}

/// The window's place and size (its size when not maximized or full
/// screen), in screen coordinates, and whether it was maximized or full
/// screen.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct SavedWindow {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub state: WindowState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindowState {
    #[default]
    Normal,
    Maximized,
    FullScreen,
}

impl SavedWindow {
    /// Whether the window would open where it can be reached: enough of its
    /// title bar (120 × 20 px) on one of `displays` (`[x, y, width, height]`)
    /// to grab it. Not when the display it was on is gone.
    pub fn reachable(&self, displays: &[[f32; 4]]) -> bool {
        let sane = [self.x, self.y, self.width, self.height]
            .iter()
            .all(|v| v.is_finite())
            && self.width > 0.0
            && self.height > 0.0;
        sane && displays.iter().any(|&[dx, dy, dw, dh]| {
            let across = (self.x + self.width).min(dx + dw) - self.x.max(dx);
            let down = (self.y + TITLE_STRIP).min(dy + dh) - self.y.max(dy);
            across >= 120.0 && down >= 20.0
        })
    }
}

/// The part of the window's top that counts as its title bar.
const TITLE_STRIP: f32 = 32.0;

/// Which side of the window the sidebar is on.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    #[default]
    Left,
    Right,
}

impl Side {
    /// The sidebar's width with its outer edge at the window's side and its
    /// inner edge at `pointer_x` (where the resize drag is).
    pub fn width_at(self, pointer_x: f32, window_width: f32) -> f32 {
        match self {
            Side::Left => pointer_x,
            Side::Right => window_width - pointer_x,
        }
    }
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            sidebar_width: SIDEBAR_DEFAULT,
            sidebar_visible: true,
            sidebar_side: Side::Left,
            window: None,
            demo: false,
            assistant_open: false,
            assistant_width: crate::assistant::WIDTH_DEFAULT,
            assistant_popped: false,
            assistant_window: None,
        }
    }
}

impl Layout {
    pub fn path(app_data: &Path) -> PathBuf {
        app_data.join("layout.json")
    }

    /// The saved layout, or the default when there is none or it can't be
    /// read. A width out of range is brought back in.
    pub fn load(app_data: &Path) -> Self {
        let mut layout: Self = std::fs::read_to_string(Self::path(app_data))
            .ok()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();
        layout.sidebar_width = clamp_sidebar(layout.sidebar_width);
        layout.assistant_width = crate::assistant::clamp_width(layout.assistant_width);
        layout
    }

    pub fn save(&self, app_data: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(app_data)?;
        let json = serde_json::to_string_pretty(self).expect("a Layout always serializes");
        std::fs::write(Self::path(app_data), json)
    }
}

/// A per-project file: `<app_data>/<folder>/<project>.json`, the project key
/// made safe for a file name. Letters outside ASCII all become `_`, so a key
/// with any also gets a hash of the whole key: two such projects would share
/// a file otherwise. The file one had before the hash goes to the first of
/// them opened.
pub fn project_file(app_data: &Path, folder: &str, project_key: &str) -> PathBuf {
    let safe: String = project_key
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    let folder = app_data.join(folder);
    let plain = folder.join(format!("{safe}.json"));
    if project_key.is_ascii() {
        return plain;
    }
    let file = folder.join(format!("{safe}-{:016x}.json", stable_hash(project_key)));
    if !file.exists() && plain.exists() {
        let _ = std::fs::rename(&plain, &file);
    }
    file
}

/// FNV-1a: the standard library's hash may change between Rust versions,
/// and these are file names.
fn stable_hash(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

/// The sidebar folders open in one project (`sidebar/<project>.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OpenFolders {
    pub open: BTreeSet<String>,
}

impl OpenFolders {
    /// The project's open folders among `folders` (the INI's, now): ids the
    /// INI no longer has are dropped. With nothing saved, all are open.
    pub fn load(app_data: &Path, project_key: &str, folders: &BTreeSet<String>) -> Self {
        let saved: Option<Self> =
            std::fs::read_to_string(project_file(app_data, "sidebar", project_key))
                .ok()
                .and_then(|json| serde_json::from_str(&json).ok());
        match saved {
            Some(saved) => Self {
                open: saved.open.intersection(folders).cloned().collect(),
            },
            None => Self {
                open: folders.clone(),
            },
        }
    }

    pub fn save(&self, app_data: &Path, project_key: &str) -> std::io::Result<()> {
        let path = project_file(app_data, "sidebar", project_key);
        std::fs::create_dir_all(path.parent().expect("in a folder"))?;
        let json = serde_json::to_string_pretty(self).expect("folders always serialize");
        std::fs::write(path, json)
    }
}

/// A sidebar width the user can drag to; not-a-number gives the default.
pub fn clamp_sidebar(width: f32) -> f32 {
    if width.is_nan() {
        SIDEBAR_DEFAULT
    } else {
        width.clamp(SIDEBAR_MIN, SIDEBAR_MAX)
    }
}

/// Which title-bar items show their text at a window width. As the window
/// narrows, text goes in this order: the command search's prompt, the
/// Dashboard/AutoTune/Log labels, the Burn label, then the ECU signature
/// and the undo/redo pair. Icons stay. (The connection state is the status
/// bar's.)
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TitleFit {
    pub search_prompt: bool,
    pub view_labels: bool,
    pub burn_label: bool,
    pub signature: bool,
    pub history: bool,
}

/// Window widths (px) below which each step of [`TitleFit`] applies, at the
/// default text size: what the M1 title bar measured to need at each step,
/// plus about 20 px.
const FIT_STEPS: [f32; 4] = [1120.0, 965.0, 660.0, 625.0];

/// What the menus and the window's own buttons take beyond macOS's traffic
/// lights, where the menus are in the title bar (Windows, Linux).
const MENUS_WIDTH: f32 = 290.0;

pub fn title_fit(window_width: f32, text_scale: f32, menus: bool) -> TitleFit {
    let taken = if menus { MENUS_WIDTH } else { 0.0 };
    // Larger text takes more room, so each step comes at a wider window.
    let at = |step: usize| window_width >= (FIT_STEPS[step] + taken) * text_scale.max(1.0);
    TitleFit {
        search_prompt: at(0),
        view_labels: at(1),
        burn_label: at(2),
        signature: at(3),
        history: at(3),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::{
        clamp_sidebar, project_file, title_fit, Layout, OpenFolders, SavedWindow, Side,
        WindowState, SIDEBAR_DEFAULT, SIDEBAR_MAX, SIDEBAR_MIN,
    };

    fn at(x: f32, y: f32) -> SavedWindow {
        SavedWindow {
            x,
            y,
            width: 1200.0,
            height: 800.0,
            state: WindowState::Normal,
        }
    }

    #[test]
    fn projects_named_in_other_alphabets_keep_their_own_files() {
        let dir = tempfile::tempdir().unwrap();
        let file = |key: &str| project_file(dir.path(), "locks", key);
        let folder = dir.path().join("locks");

        // As it always was, so nobody loses a layout.
        assert_eq!(
            file("project-Track Car_2.1"),
            folder.join("project-Track_Car_2.1.json")
        );

        // Same length, other letters.
        assert_ne!(file("project-Нива"), file("project-Лада"));
        assert_eq!(file("project-Нива"), file("project-Нива"));

        // The file from before goes to one of them, and stays there.
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("project-____.json"), "mine").unwrap();
        assert_eq!(
            std::fs::read_to_string(file("project-Нива")).unwrap(),
            "mine"
        );
        assert!(!file("project-Лада").exists());
        assert_eq!(
            std::fs::read_to_string(file("project-Нива")).unwrap(),
            "mine"
        );
    }

    #[test]
    fn menus_in_the_title_bar_leave_less_room_for_its_labels() {
        assert!(title_fit(1200.0, 1.0, false).search_prompt);
        assert!(!title_fit(1200.0, 1.0, true).search_prompt);
        assert!(title_fit(1440.0, 1.0, true).search_prompt);
    }

    #[test]
    fn a_window_reopens_only_where_its_title_bar_can_be_grabbed() {
        let laptop = [0.0, 0.0, 1512.0, 982.0];
        let external = [1512.0, -200.0, 2560.0, 1440.0];
        assert!(at(100.0, 40.0).reachable(&[laptop]));
        assert!(at(2000.0, 0.0).reachable(&[laptop, external]));
        assert!(
            !at(2000.0, 0.0).reachable(&[laptop]),
            "its display is unplugged"
        );
        assert!(
            !at(1400.0, 40.0).reachable(&[laptop]),
            "only 112 px showing"
        );
        assert!(at(1300.0, 40.0).reachable(&[laptop]), "212 px showing");
        assert!(
            !at(100.0, 970.0).reachable(&[laptop]),
            "title bar below the screen"
        );
        assert!(
            !at(100.0, -500.0).reachable(&[laptop]),
            "title bar above it"
        );
        assert!(!SavedWindow {
            width: f32::NAN,
            ..at(0.0, 0.0)
        }
        .reachable(&[laptop]));
        assert!(!SavedWindow {
            height: 0.0,
            ..at(0.0, 0.0)
        }
        .reachable(&[laptop]));
    }

    #[test]
    fn open_folders_are_per_project_and_forget_what_the_ini_lost() {
        let dir = std::env::temp_dir().join(format!("lt-folders-{}", std::process::id()));
        let folders: BTreeSet<String> = ["m0", "m1", "m1/2"].map(String::from).into();
        assert_eq!(
            OpenFolders::load(&dir, "demo", &folders).open,
            folders,
            "nothing saved: all open"
        );
        let saved = OpenFolders {
            open: ["m1", "m9"].map(String::from).into(),
        };
        saved.save(&dir, "demo").unwrap();
        assert_eq!(
            OpenFolders::load(&dir, "demo", &folders).open,
            ["m1"].map(String::from).into(),
            "m9 is gone from the INI"
        );
        assert_eq!(
            OpenFolders::load(&dir, "other", &folders).open,
            folders,
            "another project has its own"
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_sidebar_side_is_saved_and_sets_which_way_a_drag_resizes() {
        assert_eq!(Side::Left.width_at(300.0, 1200.0), 300.0);
        assert_eq!(Side::Right.width_at(900.0, 1200.0), 300.0);
        assert_eq!(Layout::default().sidebar_side, Side::Left);
        let old: Layout = serde_json::from_str(r#"{"sidebar_width": 260}"#).unwrap();
        assert_eq!(
            old.sidebar_side,
            Side::Left,
            "older layout files default to the left"
        );
        let right: Layout = serde_json::from_str(r#"{"sidebar_side": "right"}"#).unwrap();
        assert_eq!(right.sidebar_side, Side::Right);
    }

    #[test]
    fn the_sidebar_width_stays_in_range() {
        assert_eq!(clamp_sidebar(100.0), SIDEBAR_MIN);
        assert_eq!(clamp_sidebar(9000.0), SIDEBAR_MAX);
        assert_eq!(clamp_sidebar(300.0), 300.0);
        assert_eq!(clamp_sidebar(f32::NAN), SIDEBAR_DEFAULT);
    }

    #[test]
    fn a_layout_survives_a_save_and_load() {
        let dir = std::env::temp_dir().join(format!("lt-layout-{}", std::process::id()));
        assert_eq!(Layout::load(&dir), Layout::default());
        let layout = Layout {
            sidebar_width: 312.0,
            sidebar_visible: false,
            sidebar_side: Side::Right,
            window: Some(SavedWindow {
                state: WindowState::FullScreen,
                ..at(-1800.0, 120.0)
            }),
            demo: true,
            assistant_open: true,
            assistant_width: 512.0,
            assistant_popped: true,
            assistant_window: Some(at(40.0, 60.0)),
        };
        layout.save(&dir).unwrap();
        assert_eq!(Layout::load(&dir), layout);
        std::fs::write(
            Layout::path(&dir),
            r#"{"sidebar_width": 5000, "assistant_width": 9000}"#,
        )
        .unwrap();
        let loaded = Layout::load(&dir);
        assert_eq!(
            (
                loaded.sidebar_width,
                loaded.sidebar_visible,
                loaded.assistant_open,
                loaded.assistant_width
            ),
            (SIDEBAR_MAX, true, false, crate::assistant::WIDTH_MAX)
        );
        std::fs::write(Layout::path(&dir), "not json").unwrap();
        assert_eq!(Layout::load(&dir), Layout::default());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn title_text_goes_step_by_step_as_the_window_narrows() {
        let wide = title_fit(1440.0, 1.0, false);
        assert!(
            wide.search_prompt
                && wide.view_labels
                && wide.burn_label
                && wide.signature
                && wide.history
        );
        let count = |w: f32| {
            let f = title_fit(w, 1.0, false);
            [
                f.search_prompt,
                f.view_labels,
                f.burn_label,
                f.signature,
                f.history,
            ]
            .iter()
            .filter(|on| **on)
            .count()
        };
        let mut last = usize::MAX;
        for width in (700..=1500).rev().step_by(20) {
            let now = count(width as f32);
            assert!(
                now <= last,
                "nothing comes back as the window narrows ({width} px)"
            );
            last = now;
        }
        assert_eq!(count(600.0), 0, "a very narrow window shows icons only");
        let min_window = title_fit(720.0, 1.0, false);
        assert!(min_window.burn_label && min_window.history && !min_window.view_labels);
        assert!(!title_fit(1080.0, 1.0, false).search_prompt);
        assert!(title_fit(1080.0, 1.0, false).view_labels);
        assert!(
            !title_fit(1250.0, 1.2, false).search_prompt,
            "larger text narrows earlier"
        );
        assert!(
            title_fit(1250.0, 0.93, false).search_prompt,
            "smaller text never widens the steps"
        );
    }
}
