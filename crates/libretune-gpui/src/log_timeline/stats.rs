//! The Stats lens: every channel of the log summed up over the samples
//! that pass the filter (count, min, P5, median, mean, P95, max, σ) with a
//! small graph of how it spreads; searchable, sorted by any column.
//! Channels that never change (most of a rusEFI log's) are listed only on
//! request.

use std::sync::Arc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_core::datalog::lens::{bin_counts, channel_stats, ChannelStats};
use libretune_core::datalog::view::{matching_channels, LogChannel, LogColumns};

use super::filter::thousands;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{data_head, data_number, search_field, spread_bars};
use crate::view_state::{scroll_y, KeptScroll};

/// The steps in a row's spread graph.
const SPREAD_BINS: usize = 24;
/// The numbers' columns' width, and the spread graph's.
const NUM_W: f32 = 88.0;
const SPREAD_W: f32 = 120.0;

/// A column to sort by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Col {
    Name,
    Count,
    Min,
    P05,
    Median,
    Mean,
    P95,
    Max,
    Sd,
}

impl Col {
    const NUMBERS: [(Col, &'static str); 8] = [
        (Col::Count, "Samples"),
        (Col::Min, "Min"),
        (Col::P05, "P5"),
        (Col::Median, "Median"),
        (Col::Mean, "Mean"),
        (Col::P95, "P95"),
        (Col::Max, "Max"),
        (Col::Sd, "σ"),
    ];

    pub fn name(self) -> &'static str {
        match self {
            Col::Name => "name",
            Col::Count => "count",
            Col::Min => "min",
            Col::P05 => "p05",
            Col::Median => "median",
            Col::Mean => "mean",
            Col::P95 => "p95",
            Col::Max => "max",
            Col::Sd => "sd",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        std::iter::once(Col::Name)
            .chain(Self::NUMBERS.iter().map(|(c, _)| *c))
            .find(|c| c.name() == name)
    }

    fn of(self, s: &ChannelStats) -> f64 {
        match self {
            Col::Name => 0.0,
            Col::Count => s.count as f64,
            Col::Min => s.min,
            Col::P05 => s.p05,
            Col::Median => s.median,
            Col::Mean => s.mean,
            Col::P95 => s.p95,
            Col::Max => s.max,
            Col::Sd => s.sd,
        }
    }
}

struct Row {
    channel: LogChannel,
    stats: Option<ChannelStats>,
    spread: Vec<u32>,
}

impl Row {
    /// One value throughout (or none at all).
    fn flat(&self) -> bool {
        self.stats.is_none_or(|s| s.min == s.max)
    }
}

pub struct StatsLens {
    rows: Vec<Row>,
    /// The column sorted by, and whether up (smallest first).
    pub sort: (Col, bool),
    /// Channels that hold one value throughout are listed too.
    pub show_flat: bool,
    search: Entity<InputState>,
    scroll: KeptScroll,
    /// Summing up is under way (a new filter).
    working: bool,
    generation: u64,
}

impl StatsLens {
    pub fn new(
        sort: (Col, bool),
        show_flat: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Find a channel"));
        cx.subscribe(&search, |_, _, _: &InputEvent, cx| cx.notify())
            .detach();
        Self {
            rows: Vec::new(),
            sort,
            show_flat,
            search,
            scroll: KeptScroll::default(),
            working: true,
            generation: 0,
        }
    }

    /// Sums up every channel over the samples that pass (away from the UI
    /// thread).
    pub fn set(
        &mut self,
        data: Arc<LogColumns>,
        pass: Arc<Vec<bool>>,
        channels: Vec<LogChannel>,
        cx: &mut Context<Self>,
    ) {
        self.generation += 1;
        let generation = self.generation;
        self.working = true;
        let task = cx.background_executor().spawn(async move {
            channels
                .into_iter()
                .filter_map(|channel| {
                    let values = data.column(&channel.name)?;
                    let stats = channel_stats(values, &pass);
                    let spread = stats.map_or_else(Vec::new, |s| {
                        bin_counts(values, &pass, s.min, s.max, SPREAD_BINS)
                    });
                    Some(Row {
                        channel,
                        stats,
                        spread,
                    })
                })
                .collect::<Vec<_>>()
        });
        cx.spawn(async move |this, cx| {
            let rows = task.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation == generation {
                    this.rows = rows;
                    this.working = false;
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    fn sort_by(&mut self, col: Col, cx: &mut Context<Self>) {
        self.sort = if self.sort.0 == col {
            (col, !self.sort.1)
        } else {
            // Names A to Z; numbers biggest first.
            (col, col == Col::Name)
        };
        cx.emit(StatsChanged);
        cx.notify();
    }
}

/// The sort or what is listed changed: worth saving.
pub struct StatsChanged;
impl EventEmitter<StatsChanged> for StatsLens {}

/// A number as wide as it needs: whole above 1000, more decimals below.
fn num(v: f64) -> String {
    let a = v.abs();
    if a >= 1000.0 {
        format!("{v:.0}")
    } else if a >= 100.0 {
        format!("{v:.1}")
    } else if a >= 1.0 {
        format!("{v:.2}")
    } else if a == 0.0 {
        "0".into()
    } else {
        format!("{v:.3}")
    }
}

impl Render for StatsLens {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.scroll.apply(window);
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let query = self.search.read(cx).value().to_string();
        let channels: Vec<LogChannel> = self.rows.iter().map(|r| r.channel.clone()).collect();
        let shown: Vec<&str> = matching_channels(&channels, &query)
            .into_iter()
            .map(|c| c.name.as_str())
            .collect();
        let found: Vec<&Row> = self
            .rows
            .iter()
            .filter(|r| shown.contains(&r.channel.name.as_str()))
            .collect();
        let flat = found.iter().filter(|r| r.flat()).count();
        let mut rows: Vec<&Row> = found
            .into_iter()
            .filter(|r| self.show_flat || !r.flat())
            .collect();
        let listed = rows.len();
        let (col, up) = self.sort;
        rows.sort_by(|a, b| {
            let o = match col {
                Col::Name => a
                    .channel
                    .name
                    .to_lowercase()
                    .cmp(&b.channel.name.to_lowercase()),
                _ => {
                    // Channels with nothing to show go last either way.
                    match (&a.stats, &b.stats) {
                        (Some(x), Some(y)) => col.of(x).total_cmp(&col.of(y)),
                        (Some(_), None) => return std::cmp::Ordering::Less,
                        (None, Some(_)) => return std::cmp::Ordering::Greater,
                        (None, None) => std::cmp::Ordering::Equal,
                    }
                }
            };
            if up {
                o
            } else {
                o.reverse()
            }
        });
        let head = h_flex()
            .h(px(32.))
            .flex_shrink_0()
            .px(px(12.))
            .border_b_1()
            .border_color(colors.border)
            .child(
                data_head(
                    "stats-col-name",
                    "Channel",
                    false,
                    (col == Col::Name).then_some(up),
                    &lt,
                )
                .flex_1()
                .min_w(px(180.))
                .on_click(cx.listener(|this, _, _, cx| this.sort_by(Col::Name, cx))),
            )
            .children(Col::NUMBERS.iter().map(|(c, label)| {
                let c = *c;
                data_head(
                    ("stats-col", c as usize),
                    *label,
                    true,
                    (col == c).then_some(up),
                    &lt,
                )
                .w(px(NUM_W))
                .flex_shrink_0()
                .on_click(cx.listener(move |this, _, _, cx| this.sort_by(c, cx)))
            }))
            .child(
                div()
                    .w(px(SPREAD_W))
                    .flex_shrink_0()
                    .px(px(10.))
                    .text_size(lt.text(text::SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted)
                    .child("Spread"),
            );
        let list = v_flex().w_full().children(rows.into_iter().map(|r| {
            let numbers: Vec<AnyElement> = Col::NUMBERS
                .iter()
                .map(|(c, _)| {
                    let text_ = match (&r.stats, c) {
                        (Some(s), Col::Count) => thousands(s.count),
                        (Some(s), c) => num(c.of(s)),
                        (None, _) => "–".into(),
                    };
                    data_number(text_, &lt)
                        .w(px(NUM_W))
                        .flex_shrink_0()
                        .when(r.stats.is_none(), |d| d.text_color(colors.faint))
                        .into_any_element()
                })
                .collect();
            h_flex()
                .h(px(36.))
                .px(px(12.))
                .border_b_1()
                .border_color(colors.border)
                .hover(|s| s.bg(colors.raised))
                .child(
                    h_flex()
                        .flex_1()
                        .min_w(px(180.))
                        .px(px(10.))
                        .gap(px(8.))
                        .child(div().truncate().child(r.channel.name.clone()))
                        .when(!r.channel.unit.is_empty(), |d| {
                            d.child(
                                div()
                                    .flex_shrink_0()
                                    .text_size(lt.text(text::SMALL))
                                    .text_color(colors.faint)
                                    .child(r.channel.unit.clone()),
                            )
                        }),
                )
                .children(numbers)
                .child(
                    div()
                        .w(px(SPREAD_W))
                        .flex_shrink_0()
                        .px(px(10.))
                        .child(spread_bars(r.spread.clone(), colors.accent, 20.0)),
                )
        }));
        let list = list.when(flat > 0, |l| {
            let label = if self.show_flat {
                format!("Hide the {} channels that never change", thousands(flat))
            } else if flat == 1 {
                "Show 1 channel that never changes".to_string()
            } else {
                format!("Show {} channels that never change", thousands(flat))
            };
            l.child(h_flex().px(px(20.)).py(px(12.)).child(
                crate::ui::button("stats-flat", label).on_click(cx.listener(|this, _, _, cx| {
                    this.show_flat = !this.show_flat;
                    cx.emit(StatsChanged);
                    cx.notify();
                })),
            ))
        });
        let count = if self.working && self.rows.is_empty() {
            "Summing up…".to_string()
        } else if listed == 1 {
            "1 channel".to_string()
        } else {
            format!("{} channels", thousands(listed))
        };
        v_flex()
            .size_full()
            .text_size(lt.text(text::ROW))
            .child(
                h_flex()
                    .flex_shrink_0()
                    .px(px(20.))
                    .py(px(12.))
                    .gap(px(12.))
                    .child(div().w(px(300.)).child(search_field(&self.search, &lt)))
                    .child(div().text_color(colors.muted).child(count)),
            )
            .child(head)
            .child(
                scroll_y("stats-rows", &self.scroll, list)
                    .flex_1()
                    .min_h_0(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::{num, Col};

    #[test]
    fn numbers_get_the_decimals_their_size_needs() {
        assert_eq!(num(6512.4), "6512");
        assert_eq!(num(101.25), "101.2");
        assert_eq!(num(14.7), "14.70");
        assert_eq!(num(0.0), "0");
        assert_eq!(num(-0.0421), "-0.042");
    }

    #[test]
    fn sort_columns_are_saved_by_name() {
        for (c, _) in Col::NUMBERS.iter().chain([(Col::Name, "")].iter()) {
            assert_eq!(Col::from_name(c.name()), Some(*c));
        }
        assert_eq!(Col::from_name("nope"), None);
    }
}
