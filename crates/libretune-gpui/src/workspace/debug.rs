//! Debug builds only: the `LIBRETUNE_DEBUG_*` hooks that open things,
//! connect and create projects at start, for screenshots and hand tests
//! without synthetic clicks. A release build has none of this.

use super::*;
use libretune_core::ini::EcuType;

impl Workspace {
    /// New Project without an ECU: the definition first. (Debug hooks; the
    /// wizard opens it itself.)
    fn new_project_offline(&mut self, cx: &mut Context<Self>) {
        let this = cx.entity().downgrade();
        let backend = self.backend.clone();
        let handle = self.window;
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                crate::new_project::open(backend, this, window, cx);
            });
        });
    }

    /// Debug: `LIBRETUNE_DEBUG_NEW_PROJECT=1` opens New Project on the
    /// welcome screen; `LIBRETUNE_DEBUG_CREATE=<name>,<ini file>` imports the
    /// INI, makes a project with it and opens it (once per run), printing
    /// `[project]` lines.
    pub(super) fn debug_welcome(&mut self, cx: &mut Context<Self>) {
        static DONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        if DONE.swap(true, std::sync::atomic::Ordering::Relaxed) {
            return;
        }
        match std::env::var("LIBRETUNE_DEBUG_NEW_PROJECT").as_deref() {
            Ok("offline") => self.new_project_offline(cx),
            Ok(_) => self.new_project(cx),
            Err(_) => {}
        }
        if let Ok(folder) = std::env::var("LIBRETUNE_DEBUG_IMPORT_TS") {
            let (this, backend) = (cx.entity().downgrade(), self.backend.clone());
            cx.defer(move |cx| crate::ts_import::preview(backend, this, folder, cx));
        }
        let Some((name, ini)) = std::env::var("LIBRETUNE_DEBUG_CREATE").ok().and_then(|v| {
            v.split_once(',')
                .map(|(n, i)| (n.to_string(), i.to_string()))
        }) else {
            return;
        };
        let made = self.backend.run(move |b| async move {
            let entry = b.import_ini(ini).await?;
            b.create_project(name, entry.id, None).await
        });
        cx.spawn(async move |this, cx| {
            let result = made.await.and_then(|r| r.map_err(String::from));
            eprintln!("[project] create {:?}", result.as_ref().map(|p| &p.path));
            if let Ok(info) = result {
                let _ = this.update(cx, |this, cx| this.open(Opening::Project(info.path), cx));
            }
        })
        .detach();
    }

    /// Debug: `LIBRETUNE_DEBUG_CONNECT=dialog` opens the Connect dialog once a
    /// project is open; `LIBRETUNE_DEBUG_CONNECT=tcp:<host>:<port>` connects
    /// there (`…,disconnect:<seconds>` disconnects that long after). Prints
    /// `[connect]` lines.
    pub(super) fn debug_connect(&mut self, cx: &mut Context<Self>) {
        let Ok(how) = std::env::var("LIBRETUNE_DEBUG_CONNECT") else {
            return;
        };
        if self.project.is_none() {
            return;
        }
        if how == "dialog" {
            self.open_connect(cx);
            return;
        }
        let mut parts = how.split(',');
        let Some(addr) = parts.next().and_then(|a| a.strip_prefix("tcp:")) else {
            return;
        };
        let Some((host, port)) = addr.rsplit_once(':') else {
            return;
        };
        let later = parts
            .find_map(|p| p.strip_prefix("disconnect:"))
            .and_then(|s| s.parse::<u64>().ok());
        let req = ConnectRequest {
            via: Via::Tcp,
            port: String::new(),
            baud: 115_200,
            host: host.to_string(),
            tcp_port: port.parse().unwrap_or(29000),
            timeout_ms: 2000,
            packet_mode: "Auto".into(),
        };
        self.connect(req, None, Box::new(|r, _| eprintln!("[connect] {r:?}")), cx);
        if let Some(secs) = later {
            cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_secs(secs))
                    .await;
                let _ = this.update(cx, |this, cx| this.disconnect(cx));
            })
            .detach();
        }
    }

    /// Debug builds: `LIBRETUNE_DEBUG_OPEN="Trigger,Settings:Units"` opens
    /// those at start (sidebar labels, or Settings at a section),
    /// for screenshots.
    pub(super) fn debug_open(&mut self, cx: &mut Context<Self>) {
        // LIBRETUNE_DEBUG_ALERTS=warning|danger|muted: the bar of a sound
        // alert, without the sound.
        if let Ok(which) = std::env::var("LIBRETUNE_DEBUG_ALERTS") {
            use libretune_core::alerts::{Alert, Level, Side};
            let alert = |label: &str, units: &str, digits, level, side, limit, value| Alert {
                // No channel's name, so the values stay as given.
                channel: format!("debug {label}"),
                label: label.into(),
                units: units.into(),
                digits,
                level,
                side,
                limit,
                value,
                muted: which == "muted",
            };
            let hot = alert("Coolant temp", "C", 0, Level::Warning, Side::High, 95., 98.);
            let oil = alert("Oil Pressure", "kPa", 0, Level::Danger, Side::Low, 35., 21.);
            self.alerts = match which.as_str() {
                "warning" => vec![hot],
                _ => vec![oil, hot],
            };
        }
        // LIBRETUNE_DEBUG_TOAST=1: one toast of each kind, a long one, and
        // the error dialog.
        if std::env::var_os("LIBRETUNE_DEBUG_TOAST").is_some() {
            let w = self.window;
            notify::toast(w, Toast::Info, "Opened the demo tune", cx);
            notify::toast(w, Toast::Success, "Burned to the ECU", cx);
            notify::toast(w, Toast::Warning, "VE Table changed by more than 10 %", cx);
            notify::toast_for(
                w,
                Toast::Error,
                "Couldn't write to the ECU: the connection was lost (stays 10 s)",
                Duration::from_secs(10),
                cx,
            );
            notify::error_dialog(
                w,
                "Could not open the project",
                "The tune file couldn't be read.",
                Some("tune.msq: line 12: expected </page>, found end of file".into()),
                cx,
            );
        }
        // LIBRETUNE_DEBUG_WHEEL="900,500,-600": after some seconds, turn the
        // mouse wheel by that much at that point of the window.
        if let Ok(at) = std::env::var("LIBRETUNE_DEBUG_WHEEL") {
            let n: Vec<f32> = at
                .split(',')
                .filter_map(|v| v.trim().parse().ok())
                .collect();
            if let [x, y, by] = n[..] {
                let handle = self.window;
                cx.spawn(async move |_, cx| {
                    cx.background_executor().timer(Duration::from_secs(8)).await;
                    let _ = handle.update(cx, |_, window, cx| {
                        let position = gpui_kit::point(px(x), px(y));
                        let moved = gpui_kit::MouseMoveEvent {
                            position,
                            ..Default::default()
                        };
                        let turned = gpui_kit::ScrollEvent {
                            position,
                            delta: gpui_kit::ScrollDelta::Pixels(gpui_kit::point(px(0.), px(by))),
                            ..Default::default()
                        };
                        window.dispatch_event(gpui_kit::PlatformInput::MouseMove(moved), cx);
                        window.dispatch_event(gpui_kit::PlatformInput::Scroll(turned), cx);
                    });
                })
                .detach();
            }
        }
        // LIBRETUNE_DEBUG_SEARCH="fuel": start with that in the sidebar search.
        if let Ok(query) = std::env::var("LIBRETUNE_DEBUG_SEARCH") {
            let filter = self.filter.clone();
            let handle = self.window;
            let this = cx.entity().downgrade();
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    filter.update(cx, |input, cx| input.set_value(query, window, cx))
                });
                // Setting the text from code sends no Change event.
                let _ = this.update(cx, |w, cx| w.refresh_tree(cx));
            });
        }
        // LIBRETUNE_DEBUG_CHECKPOINT=<name>: add one, 3 s in.
        if let Ok(name) = std::env::var("LIBRETUNE_DEBUG_CHECKPOINT") {
            let backend = self.backend.clone();
            cx.spawn(async move |_, cx| {
                cx.background_executor().timer(Duration::from_secs(3)).await;
                let added = backend
                    .run(|b| async move { b.add_checkpoint(name).await })
                    .await;
                eprintln!("[checkpoint] {added:?}");
            })
            .detach();
        }
        // LIBRETUNE_DEBUG_LOAD_TUNE=<file>: load it as Load Tune would.
        if let Ok(path) = std::env::var("LIBRETUNE_DEBUG_LOAD_TUNE") {
            let done = crate::tune_files::debug_load(&self.backend, path.clone());
            cx.spawn(async move |this, cx| {
                let result = done.await;
                eprintln!("[load-tune] {result:?}");
                if result.is_ok() {
                    let _ = this.update(cx, |w, cx| w.tune_file_loaded(&path, cx));
                }
            })
            .detach();
        }
        let Ok(list) = std::env::var("LIBRETUNE_DEBUG_OPEN") else {
            return;
        };
        for label in list.split(',').map(str::trim) {
            // "NewTab" or "NewTab:ve": a new tab, with that in its search.
            if let Some(rest) = label.strip_prefix("NewTab") {
                let query = rest.trim_start_matches(':').to_string();
                self.open_new_tab(cx);
                let this = cx.entity().downgrade();
                let handle = self.window;
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        let view = this.upgrade().and_then(|w| w.read(cx).new_tab.clone());
                        if let Some(view) = view {
                            view.update(cx, |v, cx| v.debug_search(&query, window, cx));
                        }
                    });
                });
                continue;
            }
            if label == "LoadTune" {
                self.load_tune(cx);
                continue;
            }
            // "Delay" or "Delay:running": the AFR delay test, with made-up
            // tests (no engine needed), a run playing when "running".
            if let Some(rest) = label.strip_prefix("Delay") {
                let running = rest == ":running";
                self.open_tool(views::DELAY_TAB, cx);
                let backend = self.backend.clone();
                cx.spawn(async move |this, cx| {
                    let _ = backend
                        .run(|b| async move { b.debug_delay_measurements(debug_tests()).await })
                        .await;
                    if !running {
                        return;
                    }
                    for p in crate::afr_delay_view::debug_run(3) {
                        cx.background_executor()
                            .timer(Duration::from_millis(300))
                            .await;
                        let _ = this.update(cx, |w, cx| {
                            if let Some(v) = &w.views.delay {
                                v.update(cx, |v, cx| v.on_progress(p, cx));
                            }
                        });
                    }
                })
                .detach();
                continue;
            }
            // "AssistantOut": the assistant in a window of its own.
            if label == "AssistantOut" {
                self.pop_out_assistant(cx);
                continue;
            }
            // "Assistant" or "Assistant:<which>": the AI assistant's panel,
            // with a made-up chat ("review", "new", "chats", "working",
            // "applied", "lua" with a script for the Lua tab; "setup" leaves
            // it not set up).
            if let Some(rest) = label.strip_prefix("Assistant") {
                self.layout.assistant_open = true;
                let which = rest.strip_prefix(':').unwrap_or("review").to_string();
                self.assistant.update(cx, |a, cx| a.debug_seed(which, cx));
                continue;
            }
            // "Lua": the Lua tab with a made-up FOME script that stopped;
            // "Lua:help" one with problems underlined and completions open;
            // "Lua:rusEFI" (or "epicEFI") the reference of that firmware.
            // "Plugins": the plugins tab with a made-up plugin run once;
            // "Plugins:consent" with its consent step open.
            if let Some(rest) = label.strip_prefix("Plugins") {
                self.open_tool(views::PLUGINS_TAB, cx);
                if let Some((v, _)) = &self.views.plugins {
                    v.update(cx, |v, cx| v.debug_seed(rest == ":consent", cx));
                }
                continue;
            }
            // "Find:<constant>" goes to that field as the palette's Enter
            // does: its dialog opens, scrolled to it, and it lights.
            if let Some(name) = label.strip_prefix("Find:") {
                if let Some(found) = self
                    .findables
                    .iter()
                    .find(|f| f.field.as_deref() == Some(name))
                    .cloned()
                {
                    self.go_to_found(&found, false, cx);
                } else {
                    eprintln!("[debug] no field {name} in the index");
                }
                continue;
            }
            // "PopOut" pops the focused pane's tab out into its own window.
            if label == "PopOut" {
                let pane = self.panes.focused();
                let index = self.panes.focused_tabs().active_index();
                if self.panes.pop_out(pane, index) {
                    self.panes_changed(cx);
                }
                continue;
            }
            // "Dock" puts every popped tab back (after a moment: their
            // windows open first).
            if label == "Dock" {
                cx.spawn(async |this, cx| {
                    cx.background_executor()
                        .timer(std::time::Duration::from_secs(3))
                        .await;
                    let _ = this.update(cx, |w, cx| {
                        let keys: Vec<_> = w.panes.popped().iter().map(|p| p.key()).collect();
                        for key in keys {
                            w.dock(&key, cx);
                        }
                    });
                })
                .detach();
                continue;
            }
            // "Palette:words" opens the command palette with those words
            // typed ("Palette" alone: empty).
            if let Some(rest) = label.strip_prefix("Palette") {
                let query = rest.strip_prefix(':').map(str::to_string);
                let handle = self.window;
                let this = cx.entity().downgrade();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ =
                            this.update(cx, |w, cx| w.toggle_palette(query.as_deref(), window, cx));
                    });
                });
                continue;
            }
            // "Wizard" opens the Connect wizard; what it shows is up to
            // LIBRETUNE_DEBUG_PORTS (connect_wizard.rs). On the demo too,
            // which has nothing to connect to.
            if label == "Wizard" {
                let backend = self.backend.clone();
                let handle = self.window;
                let this = cx.entity().downgrade();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        let start = crate::connect::Start::default();
                        crate::connect_wizard::open(backend, this, start, window, cx);
                    });
                });
                continue;
            }
            // "Tour:2" shows the tour's second stop; "Show:4:2" the second
            // hint of Start Here's fourth step.
            let mut parts = label.split(':');
            if let Some(kind @ ("Tour" | "Show")) = parts.next() {
                let mut numbers = parts.filter_map(|n| n.parse::<usize>().ok());
                if kind == "Tour" {
                    self.show_tour(cx);
                } else if let Some(step) = numbers.next().and_then(|n| {
                    libretune_backend::guide::GuideStep::ALL
                        .get(n.wrapping_sub(1))
                        .copied()
                }) {
                    self.show_step(step, cx);
                }
                let on = numbers.next().unwrap_or(1);
                let handle = self.window;
                let this = cx.entity().downgrade();
                cx.defer(move |cx| {
                    let _ = handle.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |w, cx| {
                            for _ in 1..on {
                                w.step_hint(false, window, cx);
                            }
                        });
                    });
                });
                continue;
            }
            // "Start" opens Start Here; "Start:sensors" its sensor check;
            // "Start:N" at step N (from 1).
            if let Some(rest) = label.strip_prefix("Start") {
                use libretune_backend::guide::GuideStep;
                self.panes.open(views::guide_tab(), "Start Here");
                self.panes_changed(cx);
                if let Some(view) = &self.views.guide {
                    let step = rest
                        .strip_prefix(':')
                        .and_then(|n| n.parse::<usize>().ok())
                        .and_then(|n| GuideStep::ALL.get(n.wrapping_sub(1)).copied());
                    view.update(cx, |v, cx| v.show(step, rest == ":sensors", cx));
                }
                continue;
            }
            // "Quit:<seconds>": quit as the menu does, to see what quitting
            // does (an update installed by itself).
            if let Some(after) = label.strip_prefix("Quit:") {
                let after = Duration::from_secs(after.parse().unwrap_or(10));
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(after).await;
                    let _ = this.update(cx, |this, cx| this.leave(None, cx));
                })
                .detach();
                continue;
            }
            // "Update" shows the bar for a made-up newer version (nothing is
            // fetched), "Update:nightly" for a nightly, "Update:later" the
            // reminder after Later; "Update:getting", "Update:failed" those.
            if let Some(rest) = label.strip_prefix("Update") {
                use crate::about::{set_install, Install};
                let nightly = rest == ":nightly";
                let version = if nightly {
                    "0.3.0-nightly.20270102"
                } else {
                    "0.3.0"
                };
                cx.set_global(crate::about::Updates(crate::about::Check::Done(
                    libretune_core::updates::UpdateCheck::Available(debug_release(version)),
                )));
                match rest {
                    ":later" => crate::about::later(cx),
                    ":getting" => set_install(
                        Install::Downloading {
                            done: 0.43,
                            background: false,
                        },
                        cx,
                    ),
                    ":failed" => set_install(
                        Install::Failed("Couldn't download the update: no network".into()),
                        cx,
                    ),
                    _ => {}
                }
                continue;
            }
            // "About" opens Settings › About; "About:new" with a made-up newer
            // release found (nothing is fetched); "About:install" installs
            // what the feed has, for a copy built with a test feed and key.
            if let Some(rest) = label.strip_prefix("About") {
                if rest == ":install" && option_env!("LIBRETUNE_UPDATE_FEED").is_some() {
                    let run = self.backend.run(|b| async move {
                        b.check_for_update(env!("LIBRETUNE_VERSION").into()).await
                    });
                    cx.spawn(async move |this, cx| {
                        let found = run.await.and_then(|r| r.map_err(String::from));
                        eprintln!("[update] check: {found:?}");
                        let _ = this.update(cx, |this, cx| {
                            if let Ok(found) = found {
                                cx.set_global(crate::about::Updates(crate::about::Check::Done(
                                    found,
                                )));
                                this.install_update(cx);
                            }
                        });
                    })
                    .detach();
                }
                if rest == ":new" {
                    cx.set_global(crate::about::Updates(crate::about::Check::Done(
                        libretune_core::updates::UpdateCheck::Available(debug_release("0.3.0")),
                    )));
                }
                self.open_settings_at(Some(Section::About), cx);
                continue;
            }
            // "Compare:A+B" opens Table Compare on tables A and B; "Diff" opens
            // Tune File Diff with a made-up comparison (nothing is merged).
            if let Some(rest) = label.strip_prefix("Compare") {
                self.open_tool(views::COMPARE_TAB, cx);
                if let (Some(v), Some((a, b))) = (
                    &self.views.table_compare,
                    rest.strip_prefix(':').and_then(|r| r.split_once('+')),
                ) {
                    let (a, b) = (a.to_string(), b.to_string());
                    v.update(cx, |v, cx| v.debug_pick(a, b, cx));
                }
                continue;
            }
            if label == "Diff" {
                self.open_tool(views::DIFF_TAB, cx);
                if let Some((v, _)) = &self.views.file_diff {
                    v.update(cx, |v, cx| v.debug_seed(cx));
                }
                continue;
            }
            // "Firmware" opens the firmware tab; "Firmware:log" with a made-up
            // finished write, "Firmware:recovery" in recovery. Nothing is written.
            if let Some(rest) = label.strip_prefix("Firmware") {
                self.open_tool(views::FIRMWARE_TAB, cx);
                if let (Some((v, _)), Some(what)) = (&self.views.firmware, rest.strip_prefix(':')) {
                    let what = what.to_string();
                    v.update(cx, |v, cx| v.debug_seed(&what, cx));
                }
                continue;
            }
            // "Manual" opens the manual; "Manual:tuning/tables#the-axes"
            // at that page and heading.
            if let Some(rest) = label.strip_prefix("Manual") {
                self.open_tool(views::MANUAL_TAB, cx);
                if let (Some(v), Some(at)) = (&self.views.manual, rest.strip_prefix(':')) {
                    let (page, anchor) = match at.split_once('#') {
                        Some((p, a)) => (p.to_string(), Some(a.to_string())),
                        None => (at.to_string(), None),
                    };
                    v.update(cx, |v, cx| v.open(&page, anchor.as_deref(), cx));
                }
                if let (Some(v), Some(q)) = (&self.views.manual, rest.strip_prefix('?')) {
                    v.update(cx, |v, cx| v.debug_search(q, cx));
                }
                continue;
            }
            // "Dyno": the dyno tab with two made-up runs, compared;
            // "Dyno:empty" as it opens with none.
            if label == "Dyno" || label == "Dyno:empty" {
                self.open_tool(views::DYNO_TAB, cx);
                if let (Some(v), false) = (&self.views.dyno, label == "Dyno:empty") {
                    v.update(cx, |v, cx| v.debug_seed(cx));
                }
                continue;
            }
            // "Math": the math channels tab with made-up channels;
            // "Math:typo" with one that reads a name the demo hasn't.
            if let Some(rest) = label.strip_prefix("Math") {
                self.open_tool(views::MATH_TAB, cx);
                let open = if rest == ":typo" {
                    "afrSpread"
                } else {
                    "lambdaError"
                };
                if let Some((v, _)) = &self.views.math {
                    v.update(cx, |v, cx| v.debug_seed(open.into(), cx));
                }
                continue;
            }
            if let Some(which) = label
                .strip_prefix("Lua")
                .filter(|w| matches!(*w, "" | ":help" | ":rusEFI" | ":epicEFI"))
            {
                self.open_tool(views::LUA_TAB, cx);
                let help = which == ":help";
                let ecu = match which {
                    ":rusEFI" => EcuType::RusEFI,
                    ":epicEFI" => EcuType::EpicEFI,
                    _ => EcuType::FOME,
                };
                if let Some(v) = &self.views.lua {
                    v.update(cx, |v, cx| v.debug_seed(help, ecu, cx));
                }
                continue;
            }
            // "Console" or "Console:fuel": the ECU console with a made-up
            // FOME session; "fuel" types it on the line (the completions).
            if let Some(rest) = label.strip_prefix("Console") {
                self.open_tool(views::CONSOLE_TAB, cx);
                let typed = rest.strip_prefix(':').map(str::to_string);
                if let Some(v) = &self.views.console {
                    v.update(cx, |v, cx| v.debug_seed(typed, cx));
                }
                continue;
            }
            if label == "BaseMap" {
                self.open_tool("base_map", cx);
                continue;
            }
            if label == "Checkpoint" {
                self.add_checkpoint(cx);
                continue;
            }
            if label == "History" {
                // After the start-up edits (LIBRETUNE_DEBUG_TABLE_OP) and a
                // checkpoint (LIBRETUNE_DEBUG_CHECKPOINT) are in.
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(4)).await;
                    let _ = this.update(cx, |w, cx| w.show_history(cx));
                })
                .detach();
                continue;
            }
            if label == "NewProject" {
                self.new_project_offline(cx);
                continue;
            }
            if label == "Audit" {
                let backend = self.backend.clone();
                let window = self.window;
                cx.spawn(async move |_, cx| {
                    // The audit is kept a moment after the project opens.
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                    let issues = backend.run(|b| async move { b.load_audit().await });
                    if let Ok(issues) = issues.await {
                        let _ = window.update(cx, |_, window, cx| {
                            crate::tune_files::show_audit(issues, window, cx)
                        });
                    }
                })
                .detach();
                continue;
            }
            if label == "Sidebar" || label == "Folders" {
                // Toggles the sidebar, or opens/closes every folder, once
                // the window has settled (with LIBRETUNE_DEBUG_SLOW_MOTION,
                // to see it move).
                let folders = label == "Folders";
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                    let _ = this.update(cx, |w, cx| {
                        if folders {
                            w.toggle_expand_all(cx)
                        } else {
                            w.toggle_sidebar(cx)
                        }
                    });
                })
                .detach();
            } else if let Some(name) = label.strip_prefix("Table:") {
                // Any table by its INI name, menu entry or not.
                self.panes.open(
                    Content::Ini {
                        kind: Kind::Table,
                        target: name.to_string(),
                    },
                    name,
                );
                self.panes_changed(cx);
            } else if let Some(name) = label.strip_prefix("Curve:") {
                self.panes.open(
                    Content::Ini {
                        kind: Kind::Curve,
                        target: name.to_string(),
                    },
                    name,
                );
                self.panes_changed(cx);
            } else if let Some(name) = label.strip_prefix("Std:") {
                self.leave_settings_window(cx);
                self.panes.open(
                    Content::Ini {
                        kind: Kind::Builtin,
                        target: name.to_string(),
                    },
                    name,
                );
                self.panes_changed(cx);
            } else if let Some(name) = label.strip_prefix("Help:") {
                self.panes.open(
                    Content::Ini {
                        kind: Kind::Help,
                        target: name.to_string(),
                    },
                    name,
                );
                self.panes_changed(cx);
            } else if let Some(name) = label.strip_prefix("Dialog:") {
                self.panes.open(
                    Content::Ini {
                        kind: Kind::Dialog,
                        target: name.to_string(),
                    },
                    name,
                );
                self.panes_changed(cx);
            } else if label == "Burn" {
                // "Burn": burn once the connection is up.
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                    let _ = this.update(cx, |this, cx| this.burn(cx));
                })
                .detach();
            } else if let Some(op) = label.strip_prefix("Tab:") {
                // A tab menu's command on the focused pane's tab:
                // "Tab:duplicate@2", pin, unpin, left, right, pane, close,
                // others.
                let (name, index) = op.split_once('@').unwrap_or((op, "0"));
                let command = match name {
                    "duplicate" => Some(TabCommand::Duplicate),
                    "pin" => Some(TabCommand::Pin(true)),
                    "unpin" => Some(TabCommand::Pin(false)),
                    "left" => Some(TabCommand::Shift(false)),
                    "right" => Some(TabCommand::Shift(true)),
                    "pane" => Some(TabCommand::NewPane),
                    "close" => Some(TabCommand::Close),
                    "others" => Some(TabCommand::CloseOthers),
                    _ => None,
                };
                if let (Some(command), Ok(index)) = (command, index.parse()) {
                    let pane = self.panes.focused();
                    self.tab_command(pane, index, command, cx);
                }
            } else if let Some(rest) = label.strip_prefix("Log") {
                // "Log", or "Log:record" to start a recording too;
                // "Log:mark" also puts markers in it at 3 and 6 s;
                // "Log:name" asks for the newest log's name, as after Stop.
                self.open_log(cx);
                if rest == ":record" || rest == ":mark" {
                    self.toggle_logging(cx);
                }
                if rest == ":mark" {
                    cx.spawn(async move |this, cx| {
                        for _ in 0..2 {
                            cx.background_executor()
                                .timer(std::time::Duration::from_secs(3))
                                .await;
                            let _ = this.update(cx, |w, cx| w.add_marker(cx));
                        }
                    })
                    .detach();
                }
                if rest == ":name" {
                    let newest = self.backend.run(|b| async move { b.recent_logs().await });
                    cx.spawn(async move |this, cx| {
                        let Ok(logs) = newest.await else { return };
                        if let Some(log) = logs.into_iter().find(|l| !l.recording) {
                            let _ = this.update(cx, |w, cx| {
                                w.ask_log_name(log.path, crate::log_rename::Asked::Stopped, cx)
                            });
                        }
                    })
                    .detach();
                }
            } else if let Some(rest) = label.strip_prefix("AutoTune:setup") {
                // The AutoTune tab, "Before starting" open, and a row of it
                // (`AutoTune:setup:Samples`).
                let row = serde_json::from_value(serde_json::Value::String(
                    rest.trim_start_matches(':').to_string(),
                ))
                .ok();
                self.open_tool(views::AUTOTUNE_TAB, cx);
                if let Some(view) = &self.views.autotune {
                    view.update(cx, |v, cx| v.setup_when_ready(row, cx));
                }
            } else if let Some(secs) = label
                .strip_prefix("AutoTune:review@")
                .and_then(|s| s.parse::<u64>().ok())
            {
                // A session started, stopped after `secs`: the review.
                self.open_tool(views::AUTOTUNE_TAB, cx);
                if let Some(view) = self.views.autotune.clone() {
                    view.update(cx, |v, cx| v.start_when_ready(cx));
                    cx.spawn(async move |_, cx| {
                        cx.background_executor()
                            .timer(std::time::Duration::from_secs(secs))
                            .await;
                        view.update(cx, |v, cx| v.stop(cx));
                    })
                    .detach();
                }
            } else if let Some(rest) = label.strip_prefix("AutoTune:log") {
                // The AutoTune tab run on a log: the one named
                // (`AutoTune:log:/path/to.csv`), else the newest finished.
                let named = rest.strip_prefix(':').map(std::path::PathBuf::from);
                let newest = self.backend.run(|b| async move { b.recent_logs().await });
                cx.spawn(async move |this, cx| {
                    let path = match named {
                        Some(p) => Some(p),
                        None => newest
                            .await
                            .ok()
                            .and_then(|logs| logs.into_iter().find(|l| !l.recording))
                            .map(|l| l.path),
                    };
                    if let Some(path) = path {
                        let _ = this.update(cx, |w, cx| w.autotune_log(path, cx));
                    }
                })
                .detach();
            } else if label == "AutoTune:start" {
                // The AutoTune tab, a session started once its tables load.
                self.open_tool(views::AUTOTUNE_TAB, cx);
                if let Some(view) = &self.views.autotune {
                    view.update(cx, |v, cx| v.start_when_ready(cx));
                }
            } else if let Some(id) = label.strip_prefix("Tool:") {
                let tool = libretune_core::tools_menu::all()
                    .into_iter()
                    .find(|t| t.id == id);
                if let Some(tool) = tool {
                    self.open_tool(tool.id, cx);
                }
            } else if let Some(rest) = label.strip_prefix("Settings") {
                let wanted = rest.trim_start_matches(':').trim();
                let section = Section::ALL.into_iter().find(|s| s.label() == wanted);
                self.open_settings_at(section, cx);
            } else if let Some(path) = menu_tree::path_to_label(&self.nodes, label) {
                self.open_node(path.last().expect("a path ends at the node"), cx);
            }
        }
    }
}

/// Made-up delay tests across the table: long at idle, short with flow.
fn debug_tests() -> Vec<(f64, f64, f64)> {
    let mut out = Vec::new();
    let points = [
        (900.0, 32.0, 6),
        (950.0, 48.0, 3),
        (1600.0, 35.0, 7),
        (1500.0, 52.0, 8),
        (1700.0, 70.0, 4),
        (1800.0, 90.0, 1),
        (2500.0, 36.0, 3),
        (2400.0, 50.0, 11),
        (2600.0, 72.0, 9),
        (2700.0, 88.0, 5),
        (2800.0, 105.0, 2),
        (3500.0, 52.0, 5),
        (3600.0, 70.0, 7),
        (3800.0, 90.0, 6),
        (3900.0, 110.0, 4),
        (5000.0, 75.0, 1),
        (5200.0, 92.0, 2),
        (5400.0, 112.0, 3),
    ];
    for (i, (rpm, load, n)) in points.into_iter().enumerate() {
        for k in 0..n {
            let ms = 74.0 + 6_400_000.0 / (rpm * load) + ((i * 7 + k * 13) % 21) as f64 - 10.0;
            out.push((rpm + k as f64 * 15.0, load, ms));
        }
    }
    out
}

/// A made-up newer version, for the update bar and Settings › About.
fn debug_release(version: &str) -> libretune_core::updates::Release {
    let package = |ending: &str| libretune_core::updates::Package {
        url: format!("https://example.invalid/a{ending}"),
        signature: String::new(),
    };
    libretune_core::updates::Release {
        version: version.into(),
        notes: Some(
            "### Added\n\n- Table Compare and Tune File Diff as tabs\n\
             - The firmware tab, with **DFU recovery**\n\n\
             ### Fixed\n\n- The 3D view starts from the low end ([#455](https://github.com/RallyPat/LibreTune/pull/455))"
                .into(),
        ),
        date: None,
        // For a Mac app, to see its button.
        packages: ["aarch64", "x86_64"]
            .map(|arch| (format!("darwin-{arch}"), package(".app.tar.gz")))
            .into(),
    }
}
