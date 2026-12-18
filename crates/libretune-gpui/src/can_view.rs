//! Tools › CAN Traffic Monitor: the CAN bus tab. Listens through an SLCAN
//! adapter on its own serial port (the ECU's link is left alone) and lists
//! the frames heard, newest on top, with the bytes that changed since the
//! same ID's last frame lit. The IDs heard sit beside it; clicking one
//! narrows the list to it.
//!
//! The frames are kept by [`Monitor`] (the newest 10 000). While the list
//! is scrolled to the top it follows the newest; scrolled down, it holds
//! still and says how many came in since.

use std::ops::Range;
use std::time::{Duration, Instant};

use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_core::diagnostics::can::{to_text, CanFrame, Monitor, KEPT};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::trigger_view::group;
use crate::ui::{
    button, fold_side, menu_row, note, pill, search_field, select_button, side_edge, side_toggle,
    toolbar_divider, warn_note, SideColumn, SideDrag, SideFold,
};

/// How the tab was left (`ViewState.can`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedCan {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub baud: Option<u32>,
    /// kbit/s, as the adapter's command names it ("500").
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bitrate: Option<String>,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub filter: String,
    /// The one ID shown ("0x360"), if narrowed to one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// The panel of IDs heard.
    #[serde(skip_serializing_if = "SideColumn::is_default")]
    pub side: SideColumn,
}

/// The serial speeds SLCAN adapters take.
const BAUDS: [u32; 8] = [9600, 19200, 38400, 57600, 115200, 230400, 460800, 921600];
const DEFAULT_BAUD: u32 = 115200;
/// The bus speeds an SLCAN adapter can be set to, kbit/s.
const BITRATES: [&str; 9] = ["10", "20", "50", "100", "125", "250", "500", "800", "1000"];
const DEFAULT_BITRATE: &str = "500";
const ROW_H: f32 = 28.;

/// A dropdown's choice: what picking it sets.
type Choice = Box<dyn Fn(&mut CanView)>;

/// Column widths: time, ID, DLC, data, since last.
const COLS: [f32; 5] = [104., 112., 56., 300., 136.];

pub struct CanView {
    backend: BackendHandle,
    monitor: Monitor,
    /// The first frame's time: the Time column counts from it.
    t0: Option<u64>,
    /// `None` until the ports are listed.
    ports: Option<Vec<String>>,
    port: Option<String>,
    baud: u32,
    bitrate: String,
    filter: Entity<InputState>,
    /// The ID the list is narrowed to.
    id: Option<String>,
    /// The frame picked, by its number among all heard.
    selected: Option<u64>,
    listening: Option<Instant>,
    problem: Option<String>,
    /// Frames came in since the last redraw.
    dirty: bool,
    ticker: Option<Task<()>>,
    scroll: UniformListScrollHandle,
    /// Scrolled away from the top: the list shows only frames up to this
    /// number, so it holds still.
    held: Option<u64>,
    /// The panel of IDs heard: shown or hidden, its width (saved).
    side: SideColumn,
    /// Its edge being dragged.
    side_drag: Option<SideDrag>,
    /// It sliding in or out.
    side_fold: SideFold,
    _subs: Vec<Subscription>,
}

impl CanView {
    pub fn new(
        backend: BackendHandle,
        saved: Option<SavedCan>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let saved = saved.unwrap_or_default();
        let filter = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Filter by ID or bytes")
                .default_value(saved.filter.clone())
        });
        let subs = vec![
            cx.subscribe(&filter, |this: &mut Self, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) {
                    this.selected = None;
                    cx.notify();
                }
            }),
        ];
        let mut view = Self {
            backend,
            monitor: Monitor::default(),
            t0: None,
            ports: None,
            port: saved.port,
            baud: saved.baud.unwrap_or(DEFAULT_BAUD),
            bitrate: saved
                .bitrate
                .filter(|b| BITRATES.contains(&b.as_str()))
                .unwrap_or_else(|| DEFAULT_BITRATE.into()),
            filter,
            id: saved.id,
            selected: None,
            listening: None,
            problem: None,
            dirty: false,
            ticker: None,
            scroll: UniformListScrollHandle::new(),
            held: None,
            side: saved.side.restored(),
            side_drag: None,
            side_fold: SideFold::default(),
            _subs: subs,
        };
        view.list_ports(cx);
        view.pick_up(cx);
        #[cfg(debug_assertions)]
        view.debug_frames(cx);
        view
    }

    fn list_ports(&mut self, cx: &mut Context<Self>) {
        let read = self
            .backend
            .run(|b| async move { b.get_serial_ports(Some(false)).await.unwrap_or_default() });
        cx.spawn(async move |this, cx| {
            let Ok(ports) = read.await else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if this.port.is_none() {
                    this.port = ports.first().cloned();
                }
                this.ports = Some(ports);
                cx.notify();
            });
        })
        .detach();
    }

    /// A capture still running (the tab was closed and opened while it
    /// listened): carry on showing it.
    fn pick_up(&mut self, cx: &mut Context<Self>) {
        let read = self.backend.run(|b| async move { b.slcan_status() });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(status)) = read.await else {
                return;
            };
            if !status.running {
                return;
            }
            let _ = this.update(cx, |this, cx| {
                this.port = status.port.or(this.port.take());
                for frame in status.frames {
                    this.add_frame(frame);
                }
                this.listening = Some(Instant::now());
                this.start_ticker(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// A frame heard: kept, shown at the next redraw.
    pub fn add_frame(&mut self, frame: CanFrame) {
        self.t0.get_or_insert(frame.timestamp_ms);
        self.monitor.push(frame);
        self.dirty = true;
    }

    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        // Redraw what came in, 5 times a second: the bus can carry
        // thousands of frames a second.
        self.ticker = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(200))
                .await;
            let Ok(()) = this.update(cx, |this, cx| {
                if std::mem::take(&mut this.dirty) || this.listening.is_some() {
                    cx.notify();
                }
            }) else {
                return;
            };
        }));
    }

    fn start(&mut self, cx: &mut Context<Self>) {
        let Some(port) = self.port.clone() else {
            self.problem = Some("Plug in the SLCAN adapter, then pick its port.".into());
            cx.notify();
            return;
        };
        let (baud, bitrate) = (self.baud, self.bitrate.clone());
        self.problem = None;
        let run = self.backend.run(move |b| async move {
            b.slcan_start(port, baud, bitrate)
                .map_err(|e| e.to_string())
        });
        cx.spawn(async move |this, cx| {
            let result = run.await.and_then(|r| r);
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => {
                        this.listening = Some(Instant::now());
                        this.start_ticker(cx);
                    }
                    Err(e) => this.problem = Some(format!("Couldn't open the adapter: {e}")),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        // Runs at once; nothing to wait for.
        drop(self.backend.run(|b| async move { b.slcan_stop() }));
        self.listening = None;
        self.ticker = None;
        cx.notify();
    }

    fn clear(&mut self, cx: &mut Context<Self>) {
        self.monitor.clear();
        self.t0 = None;
        self.selected = None;
        self.held = None;
        self.id = None;
        cx.notify();
    }

    fn save_text(&mut self, cx: &mut Context<Self>) {
        let text = to_text(self.monitor.kept().iter().map(|h| h.frame.clone()));
        let dir = dirs::document_dir().unwrap_or_else(std::env::temp_dir);
        let name = format!(
            "CAN {}.txt",
            chrono::Local::now().format("%Y-%m-%d %H.%M.%S")
        );
        let picked = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(path))) = picked.await else {
                return;
            };
            let written = std::fs::write(&path, text);
            let _ = this.update(cx, |this, cx| {
                if let Err(e) = written {
                    this.problem = Some(format!("Couldn't save {}: {e}", path.display()));
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn narrow_to(&mut self, id: Option<String>, cx: &mut Context<Self>) {
        self.id = id;
        self.selected = None;
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    /// Whether it is listening on the bus (the tab's busy badge).
    pub fn listening(&self) -> bool {
        self.listening.is_some()
    }

    pub fn saved_state(&self, cx: &App) -> SavedCan {
        SavedCan {
            port: self.port.clone(),
            baud: Some(self.baud),
            bitrate: Some(self.bitrate.clone()),
            filter: self.filter.read(cx).value().to_string(),
            id: self.id.clone(),
            side: self.side,
        }
    }

    /// The number of the frame kept at `i`, among all heard.
    fn number(&self, i: usize) -> u64 {
        self.monitor.total - self.monitor.kept().len() as u64 + i as u64
    }

    /// Debug builds: `LIBRETUNE_DEBUG_CAN=1` hears a made-up bus, for
    /// screenshots (no adapter needed).
    #[cfg(debug_assertions)]
    fn debug_frames(&mut self, cx: &mut Context<Self>) {
        if std::env::var_os("LIBRETUNE_DEBUG_CAN").is_none() {
            return;
        }
        for frame in debug_bus(28_859) {
            self.add_frame(frame);
        }
        self.port
            .get_or_insert_with(|| "/dev/cu.usbmodem14201".into());
        self.listening = Some(Instant::now() - Duration::from_secs(134));
        self.selected = Some(self.monitor.total - 3);
        cx.notify();
    }

    // ---- the page ---------------------------------------------------------

    fn toolbar(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let busy = self.listening.is_some();
        let label = |s: &'static str| {
            div()
                .text_size(lt.text(text::SMALL))
                .text_color(colors.muted)
                .whitespace_nowrap()
                .child(s)
        };
        let picker =
            |id: &'static str, shown: String, width: f32, items: Vec<(String, Choice)>| {
                let lt = lt.clone();
                let this = this.clone();
                let items = std::rc::Rc::new(items);
                div()
                    .w(px(width))
                    .child(select_button(id, shown).disabled(busy).dropdown_menu(
                        move |popup, _, _| {
                            let mut popup = popup.max_h(px(320.));
                            for (i, (label, _)) in items.iter().enumerate() {
                                let (this, items) = (this.clone(), items.clone());
                                popup = popup.item(menu_row(label.clone(), &lt).on_click(
                                    move |_, _, cx| {
                                        let _ = this.update(cx, |v, cx| {
                                            (items[i].1)(v);
                                            cx.notify();
                                        });
                                    },
                                ));
                            }
                            popup
                        },
                    ))
            };
        let ports = self.ports.clone().unwrap_or_default();
        let port_shown = match (&self.ports, &self.port) {
            (None, _) => "Looking…".to_string(),
            (_, Some(p)) => p.trim_start_matches("/dev/").to_string(),
            (Some(_), None) => "No ports found".into(),
        };
        let port_items: Vec<(String, Choice)> = ports
            .into_iter()
            .map(|p| {
                let label = p.clone();
                (
                    label,
                    Box::new(move |v: &mut Self| v.port = Some(p.clone())) as Choice,
                )
            })
            .collect();
        let baud_items: Vec<(String, Choice)> = BAUDS
            .iter()
            .map(|&b| {
                (
                    group(f64::from(b)),
                    Box::new(move |v: &mut Self| v.baud = b) as Choice,
                )
            })
            .collect();
        let bitrate_items: Vec<(String, Choice)> = BITRATES
            .iter()
            .map(|&b| {
                (
                    format!("{b} kbit/s"),
                    Box::new(move |v: &mut Self| v.bitrate = b.to_string()) as Choice,
                )
            })
            .collect();
        h_flex()
            .min_h(px(52.))
            .flex_shrink_0()
            .flex_wrap()
            .px(px(12.))
            .py(px(8.))
            .gap(px(10.))
            .bg(colors.panel)
            .border_b_1()
            .border_color(colors.border)
            .map(|t| match self.listening {
                Some(since) => {
                    let secs = since.elapsed().as_secs();
                    t.child(
                        Button::new("can-stop")
                            .danger()
                            .icon(Icon::empty().path(icon::STOP))
                            .label("Stop")
                            .on_click(cx.listener(|this, _, _, cx| this.stop(cx))),
                    )
                    .child(
                        pill(
                            colors.ok,
                            format!(
                                "Listening {:02}:{:02} · {} frames/s",
                                secs / 60,
                                secs % 60,
                                group(self.monitor.rate_hz())
                            ),
                            false,
                            lt,
                        )
                        .font_family(text::NUM_FONT),
                    )
                }
                None => t.child(
                    Button::new("can-start")
                        .primary()
                        .icon(Icon::empty().path(icon::PLAY))
                        .label("Listen")
                        .disabled(self.port.is_none())
                        .on_click(cx.listener(|this, _, _, cx| this.start(cx))),
                ),
            })
            .child(toolbar_divider(lt))
            .child(label("Adapter port"))
            .child(picker("can-port", port_shown, 200., port_items))
            .child(label("Serial"))
            .child(picker(
                "can-baud",
                format!("{} baud", group(f64::from(self.baud))),
                128.,
                baud_items,
            ))
            .child(label("Bus"))
            .child(picker(
                "can-bitrate",
                format!("{} kbit/s", self.bitrate),
                120.,
                bitrate_items,
            ))
            .child(div().flex_1())
            .child(
                button("can-clear", "Clear")
                    .icon(gpui_kit::component::Icon::empty().path(icon::DELETE))
                    .disabled(self.monitor.total == 0)
                    .on_click(cx.listener(|this, _, _, cx| this.clear(cx))),
            )
            .child(
                crate::ui::tool_button("can-save", icon::DOWNLOAD, "Save as Text…")
                    .disabled(self.monitor.kept().is_empty())
                    .on_click(cx.listener(|this, _, _, cx| this.save_text(cx))),
            )
            .child(toolbar_divider(lt))
            .child(
                side_toggle("can-side-toggle", self.side.open).on_click(cx.listener(
                    |this, _, _, cx| {
                        fold_side(
                            &mut this.side,
                            &mut this.side_fold,
                            |v: &mut Self| &mut v.side_fold,
                            cx,
                        )
                    },
                )),
            )
    }

    /// The frames shown: matching the filter, newest first, up to the one
    /// the list holds at.
    fn rows(&self, cx: &App) -> Vec<usize> {
        let query = self.filter.read(cx).value().to_string();
        let mut rows = self.monitor.matching(&query, self.id.as_deref());
        if let Some(held) = self.held {
            rows.retain(|&i| self.number(i) <= held);
        }
        rows
    }

    fn table(&mut self, rows: Vec<usize>, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let head = |label: &'static str, w: f32, right: bool| {
            div()
                .w(px(w))
                .flex_shrink_0()
                .px(px(10.))
                .whitespace_nowrap()
                .when(right, |d| d.text_right())
                .child(label)
        };
        let filter_row = h_flex()
            .px(px(12.))
            .py(px(10.))
            .gap(px(8.))
            .flex_shrink_0()
            .child(
                div()
                    .flex_1()
                    .max_w(px(420.))
                    .child(search_field(&self.filter, lt)),
            )
            .children(self.id.clone().map(|id| {
                Button::new("can-id-chip")
                    .outline()
                    .label(format!("Only {id}"))
                    .icon(Icon::empty().path(icon::CLOSE))
                    .tooltip("Show every ID")
                    .on_click(cx.listener(|this, _, _, cx| this.narrow_to(None, cx)))
            }));
        let header = h_flex()
            .h(px(30.))
            .flex_shrink_0()
            .px(px(12.))
            .bg(colors.chrome)
            .border_y_1()
            .border_color(colors.border)
            .text_size(lt.text(text::SMALL))
            .text_color(colors.muted)
            .font_weight(FontWeight::MEDIUM)
            .child(head("Time (s)", COLS[0], true))
            .child(head("ID", COLS[1], false))
            .child(head("DLC", COLS[2], true))
            .child(head("Data", COLS[3], false))
            .child(head("Since last (ms)", COLS[4], true));
        let count = rows.len();
        let rows = std::rc::Rc::new(rows);
        let list = if count == 0 {
            div()
                .flex_1()
                .p(px(20.))
                .text_size(lt.text(text::ROW))
                .text_color(colors.muted)
                .child(if self.monitor.total == 0 {
                    if self.listening.is_some() {
                        "Listening. Nothing on the bus yet: check the bus speed and the wiring."
                    } else {
                        "Pick the adapter's port and the bus speed, then Listen."
                    }
                } else {
                    "No frames match."
                })
                .into_any_element()
        } else {
            let lt = lt.clone();
            uniform_list(
                "can-frames",
                count,
                cx.processor(move |this, range: Range<usize>, _, cx| {
                    range
                        .map(|r| this.row(r, rows[r], &lt, cx).into_any_element())
                        .collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.scroll)
            .flex_1()
            .into_any_element()
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(filter_row)
            .children(
                self.problem
                    .clone()
                    .map(|p| div().px(px(12.)).pb(px(10.)).child(warn_note(p, lt))),
            )
            .child(header)
            .child(list)
            .child(self.footer(count, lt))
    }

    fn row(&self, r: usize, i: usize, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let h = &self.monitor.kept()[i];
        let number = self.number(i);
        let picked = self.selected == Some(number);
        let t = (h.frame.timestamp_ms - self.t0.unwrap_or(h.frame.timestamp_ms)) as f64 / 1000.0;
        let bytes = h.frame.bytes();
        let cell = |w: f32, right: bool| {
            div()
                .w(px(w))
                .flex_shrink_0()
                .px(px(10.))
                .when(right, |d| d.text_right())
        };
        h_flex()
            .id(("can-row", r))
            .h(px(ROW_H))
            .px(px(12.))
            .font_family(text::NUM_FONT)
            .text_size(lt.text(text::CELL))
            .border_b_1()
            .border_color(colors.border)
            .when(picked, |d| d.bg(colors.accent_tint))
            .when(!picked, |d| d.hover(|s| s.bg(colors.raised)))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.selected = Some(number);
                cx.notify();
            }))
            .child(
                cell(COLS[0], true)
                    .text_color(colors.muted)
                    .child(format!("{t:.3}")),
            )
            .child(cell(COLS[1], false).child(h.frame.id_label()))
            .child(
                cell(COLS[2], true)
                    .text_color(colors.muted)
                    .child(bytes.len().to_string()),
            )
            .child(
                cell(COLS[3], false).child(h_flex().gap(px(4.)).children(
                    bytes.iter().enumerate().map(|(k, b)| {
                        let lit = k < 8 && h.changed & (1 << k) != 0;
                        div()
                            .px(px(3.))
                            .rounded(px(3.))
                            .when(lit, |d| d.bg(colors.warn_tint).text_color(colors.warn))
                            .child(format!("{b:02X}"))
                    }),
                )),
            )
            .child(
                cell(COLS[4], true)
                    .text_color(colors.muted)
                    .child(h.since_ms.map_or("–".into(), |s| group(s as f64))),
            )
    }

    fn footer(&self, shown: usize, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        let newer = self
            .held
            .map(|held| self.monitor.total.saturating_sub(held + 1))
            .unwrap_or(0);
        let state = match (self.held, newer) {
            (None, _) => "Following the newest".to_string(),
            (Some(_), 0) => "Held: scroll to the top to follow".to_string(),
            (Some(_), n) => format!(
                "Held · {} newer above: scroll to the top to follow",
                group(n as f64)
            ),
        };
        h_flex()
            .h(px(30.))
            .flex_shrink_0()
            .px(px(16.))
            .gap(px(6.))
            .bg(colors.chrome)
            .border_t_1()
            .border_color(colors.border)
            .text_size(lt.text(text::SMALL))
            .text_color(colors.muted)
            .child(format!(
                "{} frames{} · the newest {} are kept · {state}",
                group(self.monitor.total as f64),
                if shown as u64 != self.monitor.kept().len() as u64 {
                    format!(" ({} shown)", group(shown as f64))
                } else {
                    String::new()
                },
                group(KEPT as f64)
            ))
    }

    fn panel(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let heading = |s: &'static str| {
            div()
                .px(px(16.))
                .pt(px(16.))
                .pb(px(6.))
                .text_size(lt.text(text::SECTION))
                .font_weight(FontWeight::SEMIBOLD)
                .child(s)
        };
        let ids: Vec<_> = self.monitor.ids().cloned().collect();
        let id_rows = ids.into_iter().map(|s| {
            let on = self.id.as_deref() == Some(s.label.as_str());
            let label = s.label.clone();
            h_flex()
                .id(SharedString::from(format!("can-id-{}", s.label)))
                .h(px(28.))
                .px(px(16.))
                .gap(px(8.))
                .font_family(text::NUM_FONT)
                .text_size(lt.text(text::SMALL))
                .whitespace_nowrap()
                .cursor_pointer()
                .when(on, |d| d.bg(colors.accent_tint))
                .when(!on, |d| d.hover(|s| s.bg(colors.raised)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    let pick = (this.id.as_deref() != Some(label.as_str())).then(|| label.clone());
                    this.narrow_to(pick, cx)
                }))
                .child(div().w(px(84.)).child(s.label.clone()))
                .child(
                    div()
                        .w(px(56.))
                        .text_right()
                        .text_color(colors.muted)
                        .child(group(s.count as f64)),
                )
                .child(
                    div()
                        .w(px(48.))
                        .text_right()
                        .text_color(colors.muted)
                        .child(s.rate_hz().map_or("–".into(), |r| format!("{r:.0}"))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(colors.faint)
                        .child(
                            s.last
                                .iter()
                                .map(|b| format!("{b:02X}"))
                                .collect::<Vec<_>>()
                                .join(" "),
                        ),
                )
        });
        let picked = self.selected.and_then(|n| {
            let first = self.monitor.total - self.monitor.kept().len() as u64;
            let i = n.checked_sub(first)? as usize;
            self.monitor.kept().get(i)
        });
        v_flex()
            .pb(px(16.))
            .child(heading("IDs on the bus"))
            .child(
                h_flex()
                    .px(px(16.))
                    .pb(px(4.))
                    .gap(px(8.))
                    .text_size(lt.text(text::CAPTION))
                    .text_color(colors.faint)
                    .child(div().w(px(84.)).child("ID"))
                    .child(div().w(px(56.)).text_right().child("frames"))
                    .child(div().w(px(48.)).text_right().child("Hz"))
                    .child(div().flex_1().child("last bytes")),
            )
            .children(id_rows)
            .when(self.monitor.total == 0, |d| {
                d.child(
                    div()
                        .px(px(16.))
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.faint)
                        .child("None heard yet."),
                )
            })
            .child(heading("Picked frame"))
            .child(match picked {
                None => div()
                    .px(px(16.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .child("Click a frame to read its bytes.")
                    .into_any_element(),
                Some(h) => {
                    let bytes = h.frame.bytes();
                    v_flex()
                        .px(px(16.))
                        .gap(px(8.))
                        .child(
                            div()
                                .text_size(lt.text(text::ROW))
                                .font_family(text::NUM_FONT)
                                .child(format!(
                                    "{} · {} · {} bytes",
                                    h.frame.id_label(),
                                    if h.frame.extended {
                                        "extended"
                                    } else {
                                        "standard"
                                    },
                                    bytes.len()
                                )),
                        )
                        .child(h_flex().flex_wrap().gap(px(6.)).children(
                            bytes.iter().enumerate().map(|(k, b)| {
                                let lit = k < 8 && h.changed & (1 << k) != 0;
                                v_flex()
                                    .w(px(64.))
                                    .p(px(6.))
                                    .rounded(px(6.))
                                    .border_1()
                                    .border_color(if lit { colors.warn } else { colors.border })
                                    .bg(if lit { colors.warn_tint } else { colors.bg })
                                    .font_family(text::NUM_FONT)
                                    .child(
                                        div()
                                            .text_size(lt.text(text::TINY))
                                            .text_color(colors.faint)
                                            .child(format!("byte {k}")),
                                    )
                                    .child(
                                        div()
                                            .text_size(lt.text(text::ROW))
                                            .child(format!("{b:02X}")),
                                    )
                                    .child(
                                        div()
                                            .text_size(lt.text(text::SMALL))
                                            .text_color(colors.muted)
                                            .child(b.to_string()),
                                    )
                            }),
                        ))
                        .into_any_element()
                }
            })
            .child(div().px(px(16.)).pt(px(18.)).child(note(
                "Listens through an SLCAN adapter on its own serial port. \
                 The ECU connection is untouched.",
                lt,
            )))
    }
}

impl Render for CanView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        // Scrolled away from the top: hold the list still.
        let at_top = self.scroll.0.borrow().base_handle.offset().y > px(-2.);
        match (at_top, self.held) {
            (true, Some(_)) => self.held = None,
            (false, None) => self.held = self.monitor.total.checked_sub(1),
            _ => {}
        }
        let rows = self.rows(cx);
        let panel = self.side_fold.drawn(&self.side).then(|| {
            let me = cx.entity().downgrade();
            let reset = me.clone();
            let column = div()
                .relative()
                .w(px(self.side.width))
                .when(!self.side_fold.moving(), |c| c.max_w(relative(0.6)))
                .flex_shrink_0()
                .h_full()
                .border_l_1()
                .border_color(lt.colors.border)
                .bg(lt.colors.panel)
                .child(
                    div()
                        .id("can-panel")
                        .size_full()
                        .overflow_y_scroll()
                        .child(self.panel(&lt, cx)),
                )
                .child(side_edge(
                    "can-side-edge",
                    self.side_drag.is_some(),
                    &lt,
                    move |x, _, cx| {
                        let _ = me.update(cx, |this, cx| {
                            this.side_drag = Some(SideDrag::start(x, &this.side));
                            cx.notify();
                        });
                    },
                    move |_, cx| {
                        let _ = reset.update(cx, |this, cx| {
                            this.side.width = SideColumn::default().width;
                            cx.notify();
                        });
                    },
                ));
            self.side_fold
                .wrap("can-side-reveal", self.side.width, column)
        });
        v_flex()
            .size_full()
            .bg(lt.colors.bg)
            // Dragging the panel's edge: the pointer may be anywhere.
            .when(self.side_drag.is_some(), |page| {
                page.cursor(CursorStyle::ResizeLeftRight)
                    .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                        let Some(drag) = this.side_drag else { return };
                        if e.pressed_button != Some(MouseButton::Left) {
                            this.side_drag = None;
                        } else {
                            this.side.width = drag.width_at(e.position.x);
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.side_drag = None;
                            cx.notify();
                        }),
                    )
            })
            .child(self.toolbar(&lt, cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .child(self.table(rows, &lt, cx))
                    .children(panel),
            )
    }
}

impl Drop for CanView {
    /// The tab closed: stop listening (the adapter's port is let go).
    fn drop(&mut self) {
        if self.listening.is_some() {
            // Runs at once; nothing to wait for.
            drop(self.backend.run(|b| async move { b.slcan_stop() }));
        }
    }
}

/// A made-up bus: a few IDs at their usual rates, slowly changing bytes.
#[cfg(debug_assertions)]
fn debug_bus(total: usize) -> Vec<CanFrame> {
    // (id, period ms, bytes)
    let ids: [(&str, u64, usize); 6] = [
        ("360", 20, 8),
        ("361", 20, 8),
        ("362", 20, 6),
        ("368", 50, 8),
        ("369", 100, 4),
        ("3E0", 200, 8),
    ];
    let mut out = Vec::with_capacity(total);
    let mut t = 0u64;
    while out.len() < total {
        for (k, &(id, period, len)) in ids.iter().enumerate() {
            if !t.is_multiple_of(period) {
                continue;
            }
            let n = t / period;
            let data: String = (0..len)
                .map(|b| {
                    let v = match (k, b) {
                        (0, 0..=1) => ((900 + (n % 40) * 3) >> (8 * (1 - b))) as u8,
                        (0, 2..=3) => (98 + n % 3) as u8,
                        (1, 4) => (n / 7 % 256) as u8,
                        (3, 0) => (147 + n % 2) as u8,
                        (_, b) => (k * 17 + b * 5) as u8,
                    };
                    format!("{v:02X}")
                })
                .collect();
            out.push(CanFrame {
                timestamp_ms: 1_700_000_000_000 + t,
                id: id.into(),
                extended: false,
                remote: false,
                data,
            });
        }
        t += 10;
    }
    out.truncate(total);
    out
}

#[cfg(test)]
mod tests {
    use super::{SavedCan, BAUDS, BITRATES, DEFAULT_BAUD, DEFAULT_BITRATE};

    #[test]
    fn a_saved_tab_round_trips() {
        let saved = SavedCan {
            port: Some("/dev/cu.usbmodem1".into()),
            baud: Some(115200),
            bitrate: Some("500".into()),
            filter: "36".into(),
            id: Some("0x360".into()),
            side: crate::ui::SideColumn {
                open: false,
                width: 420.,
            },
        };
        let json = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<SavedCan>(&json).unwrap(), saved);
        assert_eq!(
            serde_json::from_str::<SavedCan>("{}").unwrap(),
            SavedCan::default()
        );
    }

    #[test]
    fn the_choices_name_what_the_adapter_takes() {
        assert!(BITRATES.contains(&DEFAULT_BITRATE));
        assert!(BAUDS.contains(&DEFAULT_BAUD));
    }
}
