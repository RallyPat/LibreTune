//! The Data link tab (Tools › Data Link; was Output Channel Status): how the realtime
//! data comes from the ECU. Four numbers over their last minute (reads a
//! second, received, sent, failed reads), then the reads counted since the
//! stream started and what each read brings in (the INI's channels, the
//! block's size, how the reads are made and why).
//!
//! It asks the backend every second (`get_output_channel_status`) and takes
//! the link's traffic from the workspace's `ConnectionMetrics`. Nothing on
//! it is chosen, so nothing is saved with the app's state: it opens on the
//! link as it is.

use std::collections::VecDeque;
use std::time::Duration;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::channels::OutputChannelStatusInfo;
use libretune_backend::metrics::ConnectionMetrics;

use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    data_number, field_row, graph_card, note, page_heading, section_box, section_header, warn_note,
    History, Level, Reading,
};
use crate::workspace::Workspace;

/// Seconds of history under each number.
const KEPT: usize = 60;

/// One second's worth of the link.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Second {
    reads: f64,
    rx_bps: f64,
    tx_bps: f64,
    errors: f64,
}

pub struct LinkView {
    workspace: WeakEntity<Workspace>,
    status: Option<OutputChannelStatusInfo>,
    traffic: Option<ConnectionMetrics>,
    /// The counters at the last ask (successful and failed reads), and
    /// when it was.
    last: Option<((u64, u64), std::time::Instant)>,
    seconds: VecDeque<Second>,
    _poll: Task<()>,
}

impl LinkView {
    pub fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        cx: &mut Context<Self>,
    ) -> Self {
        let b = backend;
        let poll = cx.spawn(async move |this, cx| loop {
            let status = b
                .run(|b| async move { b.get_output_channel_status().await })
                .await
                .ok()
                .and_then(Result::ok);
            if this.update(cx, |this, cx| this.take(status, cx)).is_err() {
                return;
            }
            cx.background_executor().timer(Duration::from_secs(1)).await;
        });
        Self {
            workspace,
            status: None,
            traffic: None,
            last: None,
            seconds: VecDeque::new(),
            _poll: poll,
        }
    }

    /// A second's status: its counters against the last second's.
    fn take(&mut self, status: Option<OutputChannelStatusInfo>, cx: &mut Context<Self>) {
        let ws = self.workspace.upgrade();
        self.traffic = ws.as_ref().and_then(|w| w.read(cx).metrics().cloned());
        let streaming = status.as_ref().filter(|s| s.stream.started_at_ms > 0);
        match streaming {
            Some(s) => {
                let now = (s.stream.ticks_success, s.stream.ticks_error);
                let at = std::time::Instant::now();
                let second = self.last.and_then(|(then, when)| {
                    step(then, now, (at - when).as_secs_f64(), self.traffic.as_ref())
                });
                self.last = Some((now, at));
                if let Some(second) = second {
                    self.seconds.push_back(second);
                    while self.seconds.len() > KEPT {
                        self.seconds.pop_front();
                    }
                }
            }
            None => {
                self.last = None;
                self.seconds.clear();
            }
        }
        self.status = status;
        cx.notify();
    }

    fn connected(&self, cx: &App) -> bool {
        self.workspace
            .upgrade()
            .is_some_and(|w| w.read(cx).connected())
    }

    fn in_demo(&self, cx: &App) -> bool {
        self.workspace
            .upgrade()
            .is_some_and(|w| w.read(cx).in_demo())
    }

    /// The four numbers over their last minute.
    fn headline(&self, lt: &Lt, cx: &App) -> impl IntoElement {
        let now = self.seconds.back().copied().unwrap_or_default();
        let traffic = self.traffic.is_some();
        let series = |f: fn(&Second) -> f64, known: bool| -> History {
            let values: Vec<f64> = if known {
                self.seconds.iter().map(f).collect()
            } else {
                Vec::new()
            };
            History {
                points: fractions(&values),
                limits: Vec::new(),
            }
        };
        let simulated = !traffic && self.in_demo(cx);
        let rate = |bps: f64| {
            if traffic {
                bytes_rate(bps)
            } else {
                (
                    "–".to_string(),
                    if simulated { "simulated" } else { "" }.to_string(),
                )
            }
        };
        let (rx, rx_units) = rate(now.rx_bps);
        let (tx, tx_units) = rate(now.tx_bps);
        let failed = self.status.as_ref().map_or(0, |s| s.stream.ticks_error);
        let cards = [
            (
                Reading {
                    label: "Reads a second".into(),
                    value: format!("{:.0}", now.reads.round()).into(),
                    units: "/s".into(),
                    level: Level::Normal,
                },
                series(|s| s.reads, true),
            ),
            (
                Reading {
                    label: "Received".into(),
                    value: rx.into(),
                    units: rx_units.into(),
                    level: Level::Normal,
                },
                series(|s| s.rx_bps, traffic),
            ),
            (
                Reading {
                    label: "Sent".into(),
                    value: tx.into(),
                    units: tx_units.into(),
                    level: Level::Normal,
                },
                series(|s| s.tx_bps, traffic),
            ),
            (
                Reading {
                    label: "Failed reads".into(),
                    value: crate::trigger_view::group(failed as f64).into(),
                    units: "".into(),
                    level: if now.errors > 0.0 {
                        Level::Danger
                    } else if failed > 0 {
                        Level::Warn
                    } else {
                        Level::Normal
                    },
                },
                series(|s| s.errors, true),
            ),
        ];
        h_flex()
            .w_full()
            .gap(px(16.))
            .children(cards.into_iter().map(|(r, h)| {
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(132.))
                    .child(graph_card(&r, &h, lt))
            }))
    }

    /// The reads since the stream started.
    fn reads(&self, s: &OutputChannelStatusInfo, lt: &Lt) -> impl IntoElement {
        let st = &s.stream;
        let share = |n: u64| {
            if st.ticks_total == 0 {
                String::new()
            } else {
                format!("{:.1} %", n as f64 * 100.0 / st.ticks_total as f64)
            }
        };
        let row = |label: &'static str, value: String, detail: String| {
            field_row(
                label,
                h_flex()
                    .gap(px(10.))
                    .child(data_number(value, lt))
                    // Always there, so the numbers line up.
                    .child(
                        div()
                            .w(px(72.))
                            .text_size(lt.text(text::SMALL))
                            .text_color(lt.colors.muted)
                            .child(detail),
                    ),
                true,
                false,
                lt,
            )
        };
        let since = (chrono::Utc::now().timestamp_millis() - st.started_at_ms).max(0) as u64;
        section_box(lt)
            .child(section_header("Reads since connecting", lt))
            .child(row(
                "All",
                crate::trigger_view::group(st.ticks_total as f64),
                String::new(),
            ))
            .child(row(
                "Answered",
                crate::trigger_view::group(st.ticks_success as f64),
                share(st.ticks_success),
            ))
            .child(row(
                "Skipped (the link was busy)",
                crate::trigger_view::group(st.ticks_skipped as f64),
                share(st.ticks_skipped),
            ))
            .child(row(
                "Failed",
                crate::trigger_view::group(st.ticks_error as f64),
                share(st.ticks_error),
            ))
            .child(row(
                "On average",
                format!("{:.1}", s.records_per_second),
                "a second".into(),
            ))
            .child(row("Connected for", clock(since), String::new()))
            .when(st.samples_dropped > 0, |b| {
                b.child(row(
                    "Samples the log missed",
                    crate::trigger_view::group(st.samples_dropped as f64),
                    String::new(),
                ))
            })
    }

    /// What each read brings in, and how.
    fn what(&self, s: &OutputChannelStatusInfo, lt: &Lt) -> impl IntoElement {
        let row = |label: &'static str, value: String| {
            field_row(label, data_number(value, lt), true, false, lt)
        };
        let n = |v: usize| crate::trigger_view::group(v as f64);
        section_box(lt)
            .child(section_header("What a read brings in", lt))
            .child(row("Output channels", n(s.total_channels)))
            .child(row("Read from the data block", n(s.channels_consumed)))
            .child(row("Worked out from others", n(s.channels_computed)))
            .child(row("Your math channels", n(s.channels_math)))
            .child(row(
                "Block size",
                format!(
                    "{} bytes",
                    crate::trigger_view::group(f64::from(s.och_block_size))
                ),
            ))
            .child(row("Blocks a read", s.och_blocks_needed.to_string()))
            .child(row(
                "Unused bytes read through, at most",
                match s.max_unused_runtime_range {
                    0 => "Off".to_string(),
                    n => format!("{n} bytes"),
                },
            ))
            .child(row("Read mode", s.transfer_mode.clone()))
            .child(row("Asked every", format!("{} ms", s.stream.interval_ms)))
    }

    fn notes(&self, s: &OutputChannelStatusInfo, lt: &Lt) -> Vec<AnyElement> {
        let st = &s.stream;
        let mut out = Vec::new();
        if st.ticks_error > 0 && st.ticks_total > 0 {
            out.push(
                warn_note(
                    format!(
                        "{} of {} reads failed. A loose cable, the wrong baud rate or another \
                         program on the port shows up here; so does an ECU that restarted.",
                        crate::trigger_view::group(st.ticks_error as f64),
                        crate::trigger_view::group(st.ticks_total as f64)
                    ),
                    lt,
                )
                .into_any_element(),
            );
        }
        if st.ticks_total >= 100 && st.ticks_skipped * 10 > st.ticks_total {
            out.push(
                note(
                    "More than one read in ten was skipped: something else had the link \
                     (a table being written, a logger capturing). The live values pause \
                     while it does.",
                    lt,
                )
                .into_any_element(),
            );
        }
        if st.samples_dropped > 0 {
            out.push(
                warn_note(
                    "The log being recorded missed some samples: they came while it was \
                     being written to.",
                    lt,
                )
                .into_any_element(),
            );
        }
        out
    }
}

impl Render for LinkView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let connected = self.connected(cx);
        let status = self.status.clone();
        let streaming = status.as_ref().filter(|s| s.stream.started_at_ms > 0);
        let subtitle = match (connected, streaming) {
            (false, _) => "Not connected. Connect to the ECU to see its link.".to_string(),
            (true, None) => "Connected; the live values haven't started yet.".to_string(),
            (true, Some(s)) => how_read(&s.transfer_mode, &s.transfer_reason),
        };
        let mut page = v_flex()
            .w_full()
            .max_w(px(1160.))
            .gap(px(20.))
            .pb(px(24.))
            .child(page_heading("Data link", subtitle, &lt));
        if let Some(s) = streaming {
            page = page
                .child(self.headline(&lt, cx))
                .children(self.notes(s, &lt))
                .child(
                    h_flex()
                        .w_full()
                        .items_start()
                        .gap(px(20.))
                        .child(div().flex_1().min_w_0().child(self.reads(s, &lt)))
                        .child(div().flex_1().min_w_0().child(self.what(s, &lt))),
                );
        } else if let Some(s) = &status {
            // The definition's side is known before any read.
            page = page.child(div().w(px(560.)).child(self.what(s, &lt)));
        } else if connected {
            page = page.child(note("Waiting for the backend…", &lt));
        }
        div()
            .id("link-page")
            .size_full()
            .overflow_y_scroll()
            .bg(colors.bg)
            .child(
                v_flex()
                    .w_full()
                    .px(px(20.))
                    .py(px(18.))
                    .items_center()
                    .child(page),
            )
    }
}

/// How the reads are made, and why, said for the page: the backend's
/// mode (`Burst`, `OCH`, `Demo`) and its reason.
fn how_read(mode: &str, reason: &str) -> String {
    let how = match mode {
        "Burst" => "The whole data block is read at once (Burst)",
        "OCH" => "The data block is read in parts (OCH)",
        "Demo" => return "The demo ECU is simulated: no cable, no traffic.".into(),
        other => return format!("Reads: {other}."),
    };
    let why = if reason.starts_with("force: ForceBurst (") {
        ": Burst is set in Settings › Connection, but this ECU's protocol doesn't answer it"
            .to_string()
    } else if reason.starts_with("force: ForceOCH (") {
        ": OCH is set in Settings › Connection, but the definition has no command for it"
            .to_string()
    } else if reason.starts_with("force:") {
        ", as set in Settings › Connection".to_string()
    } else if reason.starts_with("override: Disabled") {
        ": the fast reads are off in Settings › Connection".to_string()
    } else if reason.contains("modern protocol") {
        ", as the ECU speaks the framed (CRC) protocol".to_string()
    } else if let Some(ecu) = reason
        .strip_prefix("auto: Burst (ecu=")
        .and_then(|r| r.strip_suffix(')'))
    {
        format!(", the usual way for {ecu}")
    } else if reason.contains("maxUnusedRuntimeRange") {
        ", as the definition asks (maxUnusedRuntimeRange)".to_string()
    } else {
        String::new()
    };
    format!("{how}{why}.")
}

/// The rates since the last ask, from the stream's counters then and now
/// and the seconds between (a late ask is no busier second); none when the
/// counters started again or no time passed.
fn step(
    then: (u64, u64),
    now: (u64, u64),
    secs: f64,
    traffic: Option<&ConnectionMetrics>,
) -> Option<Second> {
    let (ok, failed) = then;
    if now.0 < ok || now.1 < failed || secs <= 0.0 {
        return None;
    }
    Some(Second {
        reads: (now.0 - ok) as f64 / secs,
        errors: (now.1 - failed) as f64 / secs,
        rx_bps: traffic.map_or(0.0, |t| t.rx_bps),
        tx_bps: traffic.map_or(0.0, |t| t.tx_bps),
    })
}

/// A series as fractions of a little over its highest value, so a steady
/// line sits steady near the top rather than every wobble filling the
/// card (all 0 when it never rose).
fn fractions(values: &[f64]) -> Vec<f32> {
    let top = values.iter().copied().fold(0.0_f64, f64::max) * 1.25;
    values
        .iter()
        .map(|v| if top > 0.0 { (v / top) as f32 } else { 0.0 })
        .collect()
}

/// Bytes a second as a number and its units: "840" "B/s", "12.4" "kB/s".
fn bytes_rate(bps: f64) -> (String, String) {
    if bps < 1000.0 {
        (format!("{bps:.0}"), "B/s".into())
    } else if bps < 1_000_000.0 {
        (format!("{:.1}", bps / 1000.0), "kB/s".into())
    } else {
        (format!("{:.2}", bps / 1_000_000.0), "MB/s".into())
    }
}

/// A length as h:mm:ss, or m:ss under an hour.
fn clock(ms: u64) -> String {
    let s = ms / 1000;
    match s / 3600 {
        0 => format!("{}:{:02}", s / 60, s % 60),
        h => format!("{h}:{:02}:{:02}", (s / 60) % 60, s % 60),
    }
}

#[cfg(test)]
mod tests {
    use super::{bytes_rate, clock, fractions, how_read, step};

    #[test]
    fn the_read_mode_is_said_plainly() {
        assert_eq!(
            how_read("OCH", "auto: OCH (modern protocol negotiated)"),
            "The data block is read in parts (OCH), as the ECU speaks the framed (CRC) protocol."
        );
        assert_eq!(
            how_read("Burst", "auto: Burst (ecu=Speeduino)"),
            "The whole data block is read at once (Burst), the usual way for Speeduino."
        );
        assert_eq!(
            how_read("Burst", "force: ForceBurst"),
            "The whole data block is read at once (Burst), as set in Settings › Connection."
        );
        assert!(how_read(
            "OCH",
            "force: ForceBurst (burst is a no-op in new-comms; using OCH)"
        )
        .contains("doesn't answer it"));
        assert!(how_read("Demo", "demo mode").starts_with("The demo ECU"));
    }

    #[test]
    fn a_second_is_the_counters_against_the_last_ones() {
        let s = step((10, 1), (30, 3), 1.0, None).unwrap();
        assert_eq!((s.reads, s.errors), (20.0, 2.0));
        // An ask two seconds late: the same rate, not a busier second.
        let s = step((10, 1), (50, 1), 2.0, None).unwrap();
        assert_eq!(s.reads, 20.0);
        // The stream started again, or no time passed: nothing to say.
        assert_eq!(step((500, 0), (3, 0), 1.0, None), None);
        assert_eq!(step((1, 0), (3, 0), 0.0, None), None);
    }

    #[test]
    fn numbers_read_well() {
        assert_eq!(fractions(&[0.0, 5.0, 10.0]), [0.0, 0.4, 0.8]);
        assert_eq!(fractions(&[0.0, 0.0]), [0.0, 0.0]);
        assert_eq!(bytes_rate(840.0), ("840".into(), "B/s".into()));
        assert_eq!(bytes_rate(12_400.0), ("12.4".into(), "kB/s".into()));
        assert_eq!(bytes_rate(2_500_000.0), ("2.50".into(), "MB/s".into()));
        assert_eq!(clock(65_000), "1:05");
        assert_eq!(clock(3_725_000), "1:02:05");
    }
}
