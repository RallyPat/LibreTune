//! The log and the tune, linked (PLAN "Logging: one Log tab, four
//! lenses"): the Log tab whose cursor moved last publishes its log and the
//! cursor's time here; open tables follow it, their live cell and trail
//! read from the log at the cursor instead of from the ECU. A table can
//! send a cell back: its visits are marked on that Log tab.
//!
//! Not kept between launches: it follows a cursor, which the Log tab
//! keeps; the first move after a launch links them again.

use std::path::PathBuf;
use std::rc::Rc;

use gpui_kit::{App, Global, WeakEntity};
use libretune_core::datalog::view::LogChannel;

use crate::log_timeline::Timeline;

/// The log being followed.
#[derive(Clone)]
pub struct Linked {
    pub path: PathBuf,
    /// The log's name, for "Following 2026-12-17_08.48.19.ltlog".
    pub name: String,
    pub channels: Rc<Vec<LogChannel>>,
    /// Seconds from the log's start.
    pub cursor: f64,
    pub timeline: WeakEntity<Timeline>,
}

#[derive(Default)]
pub struct LogLink(Option<Linked>);

impl Global for LogLink {}

/// The log tables follow now, if its Log tab is still open.
pub fn linked(cx: &App) -> Option<Linked> {
    cx.try_global::<LogLink>()
        .and_then(|l| l.0.clone())
        .filter(|l| l.timeline.upgrade().is_some())
}

/// Follow this log (or none).
pub fn link(linked: Option<Linked>, cx: &mut App) {
    cx.set_global(LogLink(linked));
}
