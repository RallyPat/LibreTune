//! File › Digitronic DGI. An offline document, deliberately outside the
//! active project. The workspace keeps it across dialog closes. Carrying
//! unverified settings or a sample interval into another run would mislead.
use std::path::PathBuf;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::digitronic::Document;
use libretune_core::datalog::stag_osc::Recording;
use libretune_core::digitronic::{Field, Group, Settings};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{button, held_button, note, number_field, tag, tool_button, warn_note, Tone};
use crate::workspace::Workspace;

pub struct Editor {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    source: Option<PathBuf>,
    document: Option<Document>,
    group: Group,
    selected: Option<usize>,
    input: Entity<InputState>,
    interval: Entity<InputState>,
    busy: bool,
    clear_interval: bool,
    message: Option<String>,
    problem: Option<String>,
    saved: Option<Vec<u8>>,
    review: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Export {
    Backup,
    Data,
    Timeline(u32),
}

pub fn show(view: Entity<Editor>, window: &mut Window, cx: &mut App) {
    let width = (f32::from(window.viewport_size().width) - 64.).clamp(340., 980.);
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title("Digitronic DGI · STAG-300")
            .w(px(width))
            .child(view.clone())
            .footer(h_flex().w_full().justify_end().child(
                button("dgi-close", "Close").on_click(|_, window, cx| window.close_dialog(cx)),
            ))
    });
}

fn number(n: f64) -> String {
    let s = format!("{n:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

fn label(f: &Field) -> String {
    f.index
        .map_or_else(|| f.name.clone(), |i| format!("{} [{i}]", f.name))
}

impl Editor {
    pub fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx));
        let interval = cx.new(|cx| InputState::new(window, cx).placeholder("Interval"));
        cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::PressEnter { .. }) {
                this.apply(cx);
            }
        })
        .detach();
        Self {
            backend,
            workspace,
            source: None,
            document: None,
            group: Group::Settings,
            selected: None,
            input,
            interval,
            busy: false,
            clear_interval: false,
            message: None,
            problem: None,
            saved: None,
            review: false,
        }
    }

    fn dirty(&self) -> bool {
        matches!(&self.document, Some(Document::Backup(s)) if !s.is_demo() && self.saved.as_deref()!=Some(s.bytes()))
    }

    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if self.dirty() {
            let answer = window.prompt(
                PromptLevel::Warning,
                "Replace this offline draft?",
                Some("Unsaved changes will be lost if you open another file."),
                &["Choose file", "Cancel"],
                cx,
            );
            cx.spawn(async move |this, cx| {
                if answer.await == Ok(0) {
                    let _ = this.update(cx, |this, cx| this.pick(cx));
                }
            })
            .detach();
        } else {
            self.pick(cx);
        }
    }

    fn pick(&mut self, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Open DGI backup or recording".into()),
        });
        let backend = self.backend.clone();
        self.busy = true;
        self.problem = None;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let path = picked
                .await
                .ok()
                .and_then(Result::ok)
                .flatten()
                .and_then(|v| v.into_iter().next());
            let loaded = if let Some(source) = path.clone() {
                Some(
                    backend
                        .run(move |b| async move { b.open_digitronic(source).await })
                        .await
                        .and_then(|r| r.map_err(String::from)),
                )
            } else {
                None
            };
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match loaded {
                    Some(Ok(doc)) => {
                        this.saved = match &doc {
                            Document::Backup(s) => Some(s.bytes().to_vec()),
                            _ => None,
                        };
                        this.document = Some(doc);
                        this.source = path;
                        this.selected = None;
                        this.group = Group::Settings;
                        this.review = false;
                        // Never carry timing from the previous recording.
                        this.clear_interval = true;
                    }
                    Some(Err(e)) => this.problem = Some(e),
                    None => {}
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn select(&mut self, id: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(Document::Backup(s)) = &self.document else {
            return;
        };
        let Some(value) = s.value(id) else { return };
        self.selected = Some(id);
        self.problem = None;
        self.input
            .update(cx, |state, cx| state.set_value(number(value), window, cx));
        self.input.read(cx).focus_handle(cx).focus(window, cx);
        cx.notify();
    }

    fn apply(&mut self, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (Some(Document::Backup(s)), Some(id)) = (&mut self.document, self.selected) else {
            return;
        };
        let value = self
            .input
            .read(cx)
            .value()
            .trim()
            .replace(',', ".")
            .parse::<f64>();
        self.problem = value
            .map_err(|_| "Enter a numeric value".to_string())
            .and_then(|v| s.set(id, v))
            .err();
        if self.problem.is_none() {
            self.message = None;
            self.selected = None;
        }
        cx.notify();
    }

    fn edit_history(&mut self, reset: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        if let Some(Document::Backup(s)) = &mut self.document {
            if reset {
                s.reset()
            } else {
                s.undo()
            }
            self.message = None;
            self.problem = None;
            self.selected = None;
            self.review = false;
            cx.notify();
        }
    }

    fn export(&mut self, kind: Export, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let (Some(source), Some(doc)) = (self.source.clone(), self.document.clone()) else {
            return;
        };
        let Some(parent) = source.parent() else {
            return;
        };
        let stem = source.file_stem().unwrap_or_default().to_string_lossy();
        let ext = if kind == Export::Backup { "ust" } else { "csv" };
        let suffix = match kind {
            Export::Backup => "copy",
            Export::Data => "data",
            Export::Timeline(_) => "timeline",
        };
        let target = cx.prompt_for_new_path(parent, Some(&format!("{stem}-{suffix}.{ext}")));
        let backend = self.backend.clone();
        let handle = window.window_handle();
        self.busy = true;
        self.problem = None;
        self.message = None;
        cx.notify();
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(mut path))) = target.await else {
                let _ = this.update(cx, |this, cx| {
                    this.busy = false;
                    cx.notify();
                });
                return;
            };
            if path.extension().is_none() {
                path.set_extension(ext);
            }
            let dest = path.clone();
            let result = if !dest
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case(ext))
            {
                Err(format!("Choose a new .{ext} file"))
            } else {
                backend
                    .run(move |b| async move {
                        match kind {
                            Export::Timeline(ms) => b.import_stag_osc(source, dest, ms).await,
                            _ => b.export_digitronic(dest, doc).await,
                        }
                    })
                    .await
                    .and_then(|r| r.map_err(String::from))
            };
            let _ = this.update(cx, |this, cx| {
                this.busy = false;
                match result {
                    Ok(()) => {
                        this.message = Some(format!("Saved {}", path.display()));
                        if let (Export::Backup, Some(Document::Backup(s))) = (kind, &this.document)
                        {
                            this.saved = Some(s.bytes().to_vec());
                        }
                        if matches!(kind, Export::Timeline(_)) {
                            let _ = handle.update(cx, |_, window, cx| window.close_dialog(cx));
                            let _ = this.workspace.update(cx, |w, cx| w.show_log_file(path, cx));
                        }
                    }
                    Err(e) => this.problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }
}

/// Two aligned traces. Do not mix the independent OSC map index with time.
fn traces(first: Vec<f64>, second: Vec<f64>, lt: &Lt) -> Div {
    let c = lt.colors;
    let (lo, hi) = first
        .iter()
        .chain(&second)
        .fold((f64::MAX, f64::MIN), |(l, h), &v| (l.min(v), h.max(v)));
    let span = (hi - lo).max(0.01);
    h_flex()
        .h(px(124.))
        .gap(px(8.))
        .p(px(8.))
        .bg(c.bg)
        .rounded(px(6.))
        .child(
            v_flex()
                .h_full()
                .justify_between()
                .text_color(c.muted)
                .child(number(hi))
                .child(number(lo)),
        )
        .child(
            canvas(
                |_, _, _| {},
                move |bounds, _, window, _| {
                    for (values, color) in [(&first, c.series[0]), (&second, c.series[1])] {
                        let mut path = PathBuilder::stroke(px(2.));
                        for (i, &v) in values.iter().enumerate() {
                            let x = i as f32 / (values.len() - 1).max(1) as f32;
                            let y = if lo == hi {
                                0.5
                            } else {
                                ((hi - v) / span) as f32
                            };
                            let p = point(
                                bounds.origin.x + bounds.size.width * x,
                                bounds.origin.y + bounds.size.height * y,
                            );
                            if i == 0 {
                                path.move_to(p)
                            } else {
                                path.line_to(p)
                            }
                        }
                        if let Ok(p) = path.build() {
                            window.paint_path(p, color);
                        }
                    }
                },
            )
            .flex_1()
            .h_full(),
        )
}

fn key_value(name: impl Into<SharedString>, value: impl Into<SharedString>, lt: &Lt) -> Div {
    h_flex()
        .justify_between()
        .gap(px(10.))
        .py(px(6.))
        .px(px(10.))
        .border_b_1()
        .border_color(lt.colors.border)
        .child(name.into())
        .child(div().font_family(text::NUM_FONT).child(value.into()))
}

impl Editor {
    fn recording(&self, r: &Recording, window: &Window, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let focused = self.interval.read(cx).focus_handle(cx).is_focused(window);
        v_flex().gap(px(8.))
            .child(h_flex().gap(px(10.)).flex_wrap()
                .child(tag(format!("OSC v{} · {} samples",r.version,r.samples),Tone::Accent,lt))
                .child("Sample interval")
                .child(div().w(px(120.)).child(number_field(&self.interval,"ms",focused,lt)))
                .child(tool_button("dgi-time",icon::PLAY,"Save CSV and open timeline…").disabled(self.busy)
                    .on_click(cx.listener(|this,_,window,cx|{
                        let ms=this.interval.read(cx).value().trim().parse::<u32>();
                        if let Ok(ms @ 1..)=ms {
                            this.export(Export::Timeline(ms),window,cx);
                        }else{
                            this.problem=Some("Enter the recorded sample interval in whole milliseconds.".into());
                            cx.notify();
                        }
                    }))))
            .child(h_flex().gap(px(12.))
                .child(v_flex().flex_1()
                    .child(key_value("Engine speed",format!("{} – {} rpm",r.rpm.0,r.rpm.1),lt))
                    .child(key_value("Gas pressure",format!("{:.2} – {:.2} bar",r.gas_bar.0,r.gas_bar.1),lt))
                    .child(key_value("Battery",format!("{:.2} – {:.2} V",r.battery_v.0,r.battery_v.1),lt)))
                .child(v_flex().flex_1()
                    .child(key_value("Gas",format!("{} – {} °C",r.gas_temp.0,r.gas_temp.1),lt))
                    .child(key_value("Reducer",format!("{} – {} °C",r.reducer_temp.0,r.reducer_temp.1),lt))))
            .child(h_flex().gap(px(14.)).child("Embedded curves · ms · index 0–255")
                .child(div().text_color(lt.colors.series[0]).child("● A"))
                .child(div().text_color(lt.colors.series[1]).child("● B")))
            .child(traces(r.maps[0].to_vec(),r.maps[1].to_vec(),lt))
            .child(note("A and B follow the file order. Verify their fuel assignment in DGI. Injector means count only nonzero pulses.",lt))
            .children(r.injectors.iter().enumerate().filter(|(_,v)|v.gas_count+v.petrol_count>0).map(|(i,v)|{
                let average=|mean:f64,n:u64|if n==0{"—".to_string()}else{format!("{mean:.2} ms ({n})")};
                key_value(format!("Injector {}",i+1),format!("Petrol {}     Gas {}",
                    average(v.petrol_mean_ms,v.petrol_count),average(v.gas_mean_ms,v.gas_count)),lt)
            }))
    }

    fn header(&self, s: &Settings, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let fw = s
            .firmware
            .map(|(a, b)| format!(" · FW {a}.{b}"))
            .unwrap_or_default();
        let n = s.change_count();
        v_flex()
            .gap(px(8.))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .child(tag(format!("{}{fw}", s.format), Tone::Neutral, lt))
                    .child(
                        held_button(
                            button("dgi-review", format!("{n} changed")),
                            self.review,
                            lt,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.review = !this.review;
                            this.selected = None;
                            cx.notify();
                        })),
                    )
                    .child(
                        tool_button("dgi-undo", icon::UNDO, "Undo")
                            .disabled(!s.can_undo() || self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.edit_history(false, cx))),
                    )
                    .child(
                        tool_button("dgi-revert", icon::REFRESH, "Revert all")
                            .disabled(n == 0 || self.busy)
                            .on_click(cx.listener(|_, _, window, cx| {
                                let answer = window.prompt(
                                    PromptLevel::Warning,
                                    "Revert all changes to the opened backup?",
                                    None,
                                    &["Revert", "Cancel"],
                                    cx,
                                );
                                cx.spawn(async move |this, cx| {
                                    if answer.await == Ok(0) {
                                        let _ =
                                            this.update(cx, |this, cx| this.edit_history(true, cx));
                                    }
                                })
                                .detach();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        tool_button("dgi-copy", icon::DOWNLOAD, "Save UST copy…")
                            .disabled(self.busy || s.is_demo())
                            .on_click(
                                cx.listener(|this, _, w, cx| this.export(Export::Backup, w, cx)),
                            ),
                    ),
            )
            .child(h_flex().gap(px(5.)).flex_wrap().children(
                Group::ALL.into_iter().enumerate().map(|(i, group)| {
                    held_button(
                        button(("dgi-group", i), group.label()),
                        !self.review && self.group == group,
                        lt,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.group = group;
                        this.review = false;
                        this.selected = None;
                        this.problem = None;
                        cx.notify();
                    }))
                }),
            ))
    }

    fn cells(&self, s: &Settings, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let c = lt.colors;
        let mut body = v_flex().gap(px(3.));
        let ids: Vec<_> = s
            .fields()
            .iter()
            .enumerate()
            .filter(|(i, f)| {
                if self.review {
                    s.changed(*i)
                } else {
                    f.group == self.group
                }
            })
            .map(|(i, _)| i)
            .collect();
        if self.review && ids.is_empty() {
            return body.child(note("No changes to review.", lt));
        }
        let is_grid = |id: usize| {
            !self.review && s.fields()[id].index.is_some() && self.group != Group::Temperature
        };
        if !self.review && self.group == Group::Multiplier {
            let curve = ids.iter().copied().filter(|&id| is_grid(id));
            body = body
                .child(
                    h_flex()
                        .gap(px(14.))
                        .child("Multiplier · index 0–255")
                        .child(div().text_color(c.series[0]).child("● Original"))
                        .child(div().text_color(c.series[1]).child("● Copy")),
                )
                .child(traces(
                    curve.clone().filter_map(|id| s.original(id)).collect(),
                    curve.filter_map(|id| s.value(id)).collect(),
                    lt,
                ));
        }
        let grid: Vec<_> = ids.iter().copied().filter(|&id| is_grid(id)).collect();
        if !grid.is_empty() {
            let columns = if self.group == Group::Rpm { 13 } else { 16 };
            body=body.child(note("Flat file indices, starting at the number on the left. Select a cell to inspect its exact value.",lt));
            for (row, chunk) in grid.chunks(columns).enumerate() {
                let cells = chunk.iter().map(|&id| {
                    let value = s.value(id).unwrap();
                    let f = &s.fields()[id];
                    let (lo, hi) = f.limits().unwrap();
                    let heat = ((value - lo) / (hi - lo) * 7.0).clamp(0.0, 7.0).round() as usize;
                    div()
                        .id(("dgi-cell", id))
                        .flex_1()
                        .min_w_0()
                        .h(px(26.))
                        .rounded(px(3.))
                        .cursor_pointer()
                        .text_center()
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::SMALL))
                        .bg(c.heat[heat])
                        .text_color(c.cell_text)
                        .border_1()
                        .border_color(if self.selected == Some(id) {
                            c.text
                        } else if s.changed(id) {
                            c.warn
                        } else {
                            c.heat[heat]
                        })
                        .hover(|r| r.border_color(c.accent))
                        .child(format!("{value:.2}"))
                        .on_click(cx.listener(move |this, _, w, cx| this.select(id, w, cx)))
                });
                body = body.child(
                    h_flex()
                        .gap(px(2.))
                        .child(
                            div()
                                .w(px(32.))
                                .text_color(c.muted)
                                .child((row * columns).to_string()),
                        )
                        .children(cells),
                );
            }
        }
        for id in ids.into_iter().filter(|&id| !is_grid(id)) {
            let f = &s.fields()[id];
            let value = number(s.value(id).unwrap());
            let value = if s.changed(id) {
                format!("{} → {value}", number(s.original(id).unwrap()))
            } else {
                value
            };
            let row = key_value(label(f), format!("{value} {}", f.units), lt)
                .id(("dgi-row", id))
                .when(s.changed(id), |r| r.text_color(c.accent))
                .when(self.selected == Some(id), |r| r.bg(c.accent_tint))
                .when(f.limits().is_some(), |r| {
                    r.cursor_pointer()
                        .hover(|r| r.bg(c.raised))
                        .on_click(cx.listener(move |this, _, w, cx| this.select(id, w, cx)))
                });
            body = body.child(row);
        }
        body
    }

    fn edit_bar(&self, s: &Settings, window: &Window, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let Some(id) = self.selected else {
            return div().child(note(
                if self.group == Group::Identification && !self.review {
                    "Read-only identifiers. Option codes depend on controller and wiring."
                } else {
                    "Select a setting or cell to edit the offline copy. Use Changed to review the differences."
                },
                lt,
            ));
        };
        let f = &s.fields()[id];
        let (min, max) = f.limits().unwrap();
        let focused = self.input.read(cx).focus_handle(cx).is_focused(window);
        let mut bar = h_flex()
            .gap(px(8.))
            .flex_wrap()
            .child(
                v_flex().child(label(f)).child(
                    div()
                        .text_color(lt.colors.muted)
                        .child(format!("{min} to {max} · step {}", number(f.step()))),
                ),
            )
            .child(div().flex_1())
            .child(
                div()
                    .w(px(160.))
                    .child(number_field(&self.input, f.units, focused, lt)),
            );
        for (i, delta) in [-1., 1.].into_iter().enumerate() {
            let step = f.step() * delta;
            bar = bar.child(
                button(("dgi-step", i), if i == 0 { "−" } else { "+" }).on_click(cx.listener(
                    move |this, _, w, cx| {
                        let value = this
                            .input
                            .read(cx)
                            .value()
                            .trim()
                            .replace(',', ".")
                            .parse::<f64>();
                        if let Ok(n) = value {
                            this.input
                                .update(cx, |m, cx| m.set_value(number(n + step), w, cx));
                        }
                    },
                )),
            );
        }
        bar.child(
            tool_button("dgi-apply", icon::CHECK, "Apply")
                .disabled(self.busy)
                .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
        )
        .child(
            button("dgi-cancel", "Cancel").on_click(cx.listener(|this, _, _, cx| {
                this.selected = None;
                this.problem = None;
                cx.notify();
            })),
        )
    }
}

impl Render for Editor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        if self.clear_interval {
            self.clear_interval = false;
            self.interval
                .update(cx, |m, cx| m.set_value("", window, cx));
        }
        let name = self
            .source
            .as_ref()
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let demo = matches!(&self.document, Some(Document::Backup(s)) if s.is_demo());
        let csv_label = if matches!(self.document, Some(Document::Osc(_))) {
            "Maps CSV…"
        } else {
            "Settings CSV…"
        };
        let toolbar = h_flex()
            .flex_wrap()
            .gap(px(8.))
            .child(
                tool_button("dgi-open", icon::OPEN, "Open UST or OSC…")
                    .disabled(self.busy)
                    .on_click(cx.listener(|this, _, w, cx| this.browse(w, cx))),
            )
            .when(self.document.is_none(), |r| {
                r.child(
                    tool_button("dgi-demo", icon::PLAY, "Try demo")
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.problem = None;
                            this.group = Group::Multiplier;
                            this.document = Some(Document::Backup(Settings::demo()));
                            cx.notify();
                        })),
                )
            })
            .child(div().flex_1().truncate().child(name))
            .when(demo, |r| {
                r.child(tag("Demo · export disabled", Tone::Warn, &lt))
            })
            .when(self.busy, |r| r.child("Working…"))
            .when(self.dirty(), |r| r.child(tag("Unsaved", Tone::Warn, &lt)))
            .when(self.source.is_some(), |r| {
                r.child(
                    tool_button("dgi-export", icon::DOWNLOAD, csv_label)
                        .disabled(self.busy)
                        .on_click(cx.listener(|this, _, w, cx| this.export(Export::Data, w, cx))),
                )
            });
        let hint = if demo {
            "Synthetic data. Select a cell, edit its value and press Enter. Use the change count to review edits."
        } else {
            "Experimental offline editor. Check values in DGI. Save a copy before quitting. No controller writes."
        };
        let mut panel = v_flex()
            .gap(px(9.))
            .text_size(lt.text(text::CONTROL))
            .child(toolbar)
            .child(note(hint, &lt))
            .children(self.problem.clone().map(|m| warn_note(m, &lt)))
            .children(self.message.clone().map(|m| note(m, &lt)));
        let height = f32::from(window.viewport_size().height);
        match &self.document {
            Some(Document::Backup(s)) => {
                panel = panel
                    .child(self.header(s, &lt, cx))
                    .child(
                        div()
                            .id((
                                "dgi-sheet",
                                if self.review { 6 } else { self.group as usize },
                            ))
                            .max_h(px((height - 456.).clamp(130., 440.)))
                            .overflow_y_scrollbar()
                            .child(self.cells(s, &lt, cx)),
                    )
                    .child(self.edit_bar(s, window, &lt, cx));
            }
            Some(Document::Osc(r)) => {
                panel = panel.child(
                    div()
                        .id("dgi-recording")
                        .max_h(px((height - 340.).clamp(170., 560.)))
                        .overflow_y_scrollbar()
                        .child(self.recording(r, window, &lt, cx)),
                );
            }
            None => {
                panel = panel
                    .child(key_value(
                        "Settings backup · .ust",
                        "Settings, injectors, multiplier and corrections",
                        &lt,
                    ))
                    .child(key_value(
                        "Oscilloscope recording · .osc",
                        "Channels, map curves and injector statistics",
                        &lt,
                    ));
            }
        }
        panel
    }
}
