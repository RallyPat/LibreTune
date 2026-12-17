//! Playing a log: the cursor moves through it in real time (Space or the
//! bar's button), the window sliding along so the cursor stays on screen,
//! and tables following the log (`log_link`) move with it. A click or an
//! arrow while playing moves the cursor, and playing goes on from there.
//!
//! Whether it was playing isn't kept between launches: a log that starts
//! moving by itself on opening would surprise; the cursor is kept.

use std::time::{Duration, Instant};

use gpui_kit::*;

use super::Timeline;

/// How often the cursor moves while playing.
const TICK: Duration = Duration::from_millis(33);
/// Where the cursor rides in the window while the window slides.
const RIDE: f64 = 0.8;

impl Timeline {
    pub(super) fn playing(&self) -> bool {
        self.playing.is_some()
    }

    /// Play from the cursor (from the start at the end), or pause.
    pub(super) fn toggle_play(&mut self, cx: &mut Context<Self>) {
        if self.playing.take().is_some() || self.recording || !self.loaded {
            cx.notify();
            return;
        }
        let log = self.extent();
        let at = self.cursor.unwrap_or(self.window.0);
        let at = if at >= log.1 - 1e-6 { log.0 } else { at };
        self.cursor = Some(at);
        self.slide(at, cx);
        self.playing = Some(cx.spawn(async move |this, cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor().timer(TICK).await;
                let now = Instant::now();
                let dt = (now - last).as_secs_f64();
                last = now;
                let go_on = this.update(cx, |this, cx| this.advance(dt, cx));
                if !matches!(go_on, Ok(true)) {
                    return;
                }
            }
        }));
        cx.notify();
    }

    /// Moves the cursor on `dt` seconds; whether it plays on.
    fn advance(&mut self, dt: f64, cx: &mut Context<Self>) -> bool {
        let log = self.extent();
        let at = (self.cursor.unwrap_or(self.window.0) + dt).min(log.1);
        self.cursor = Some(at);
        self.slide(at, cx);
        cx.notify();
        if at >= log.1 {
            self.playing = None;
            return false;
        }
        true
    }

    /// Keeps the playing cursor on screen: the window slides once the
    /// cursor passes [`RIDE`] of it, and jumps to it when it's off screen
    /// behind.
    fn slide(&mut self, at: f64, cx: &mut Context<Self>) {
        let (a, z) = self.window;
        let span = z - a;
        if at < a || at > a + span * RIDE {
            let start = if at < a {
                at - span * (1.0 - RIDE)
            } else {
                at - span * RIDE
            };
            self.set_window((start, start + span), cx);
        }
    }
}
