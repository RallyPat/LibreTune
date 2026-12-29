//! Find my ECU: the Connect wizard ("Guidance · Connect" board), for who
//! doesn't know which port the ECU is on. Four steps in a dialog: plug it
//! in, find it (every USB port is asked and says who answered), match its
//! definition, read its tune. The last two are the workspace's own connect,
//! which asks when the firmware isn't the project's.
//!
//! Opens from Start Here's Connect step and from the Connect dialog's "Find
//! My ECU…". Ports are only opened once the user has come here: other
//! things live on serial ports too.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::component::button::ButtonVariants as _;
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::identify::Probe;
use libretune_backend::system::SerialPortEntry;
use libretune_backend::types::SignatureMatchType;
use libretune_core::protocol::serial::PortKind;

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::connect::{ConnectRequest, Start, Via, BAUDS};
use crate::look::Lt;
use crate::theme::text;
use crate::ui::{
    button, divided, menu_row, note, primary_button, progress, section_box, step_mark, tag,
    warn_note, StepMark, Tone,
};
use crate::workspace::Workspace;

const STEPS: [&str; 4] = [
    "Plug it in",
    "Find the ECU",
    "Match its definition",
    "Read the tune",
];

/// How often the list of ports is read while the dialog waits for one.
const LOOK: Duration = Duration::from_millis(1000);

/// "Yours not in the list?": what usually is the matter.
const HELP: [(&str, &str); 4] = [
    (
        "Is the ECU powered?",
        "Some boards answer over USB alone, others only with the ignition on. Turn the ignition \
         on, wait a few seconds and press Look Again.",
    ),
    (
        "Another program has the port",
        "Only one program can use a port. Close other tuning software, a firmware updater or a \
         serial monitor, then unplug the ECU, plug it in again and press Look Again.",
    ),
    (
        "The board needs a USB driver",
        "Speeduino boards with a CH340 chip need its driver on Windows and older macOS. If no \
         port shows up when you plug the ECU in, install the CH340 driver, or try another \
         cable: many only charge.",
    ),
    (
        "It answers, but not as an ECU",
        "The board may have no firmware yet, or one that stopped. Tools › Update ECU Firmware… shows what's \
         on it and how to put one there.",
    ),
];

/// Where a port stands.
#[derive(Debug, Clone, PartialEq)]
enum Asked {
    /// Not a USB port: left alone until it's pressed.
    No,
    Asking,
    Said(Probe),
}

#[derive(Debug, Clone, PartialEq)]
enum Stage {
    /// Waiting for a USB port.
    Plug,
    /// Asking the ports, and what they said.
    Find,
    /// The workspace is connecting.
    Connect,
    Done(String),
}

pub struct ConnectWizard {
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    start: Start,
    stage: Stage,
    ports: Vec<SerialPortEntry>,
    asked: HashMap<String, Asked>,
    /// Bumped to drop answers to questions no longer wanted.
    round: usize,
    /// At the slower speeds, after nobody answered at the usual ones.
    slower: bool,
    picked: Option<String>,
    help: Option<usize>,
    /// The definition's timeout, for the real connect.
    timeout_ms: Option<u64>,
    problem: Option<String>,
}

/// Whether a port may be asked without being pointed at: a USB one. Linux
/// lists some USB ports by their name alone.
fn is_usb(p: &SerialPortEntry) -> bool {
    p.kind == PortKind::Usb
        || (p.kind == PortKind::Unknown && ["ttyACM", "ttyUSB"].iter().any(|n| p.name.contains(n)))
}

/// The speeds to ask at first (the project's, then the usual one), and the
/// others, for when nobody answers.
fn speeds(project: u32) -> (Vec<u32>, Vec<u32>) {
    let mut first = vec![BAUDS[0]];
    if project > 0 && project != BAUDS[0] {
        first.insert(0, project);
    }
    let rest = BAUDS.into_iter().filter(|b| !first.contains(b)).collect();
    (first, rest)
}

/// The [`HELP`] entry for ports none of which answered as an ECU; `None`
/// when one may not be used, which the page says by itself.
fn help_for<'a>(asked: impl Iterator<Item = &'a Asked> + Clone) -> Option<usize> {
    if not_allowed(asked.clone()).is_some() {
        return None;
    }
    let mut entry = 0;
    for a in asked {
        match a {
            Asked::Said(Probe::Busy) => return Some(1),
            Asked::Said(Probe::Garbled) => entry = 3,
            _ => {}
        }
    }
    Some(entry)
}

/// What to do about the first port the user isn't allowed to use.
fn not_allowed<'a>(mut asked: impl Iterator<Item = &'a Asked>) -> Option<&'a str> {
    asked.find_map(|a| match a {
        Asked::Said(Probe::NotAllowed(why)) => Some(why.as_str()),
        _ => None,
    })
}

/// "115 200", as speeds are read.
fn speed(baud: u32) -> String {
    let s = baud.to_string();
    match s.len() {
        n if n > 3 => format!("{} {}", &s[..n - 3], &s[n - 3..]),
        _ => s,
    }
}

/// A port's name without its folder.
fn short(name: &str) -> &str {
    let name = name.rsplit('/').next().unwrap_or(name);
    name.strip_prefix("cu.").unwrap_or(name)
}

impl ConnectWizard {
    fn new(
        backend: BackendHandle,
        workspace: WeakEntity<Workspace>,
        start: Start,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            backend,
            workspace: workspace.clone(),
            start,
            stage: Stage::Plug,
            ports: Vec::new(),
            asked: HashMap::new(),
            round: 0,
            slower: false,
            picked: None,
            help: None,
            timeout_ms: None,
            problem: None,
        };
        // The connect's progress is the workspace's.
        if let Some(w) = workspace.upgrade() {
            cx.observe(&w, |_, _, cx| cx.notify()).detach();
        }
        let defaults = this
            .backend
            .run(|b| async move { b.get_protocol_defaults().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(d)) = defaults.await {
                let _ = this.update(cx, |this, _| {
                    this.timeout_ms = Some(d.timeout_ms as u64).filter(|t| *t > 0);
                });
            }
        })
        .detach();
        #[cfg(debug_assertions)]
        if this.pretend() {
            return this;
        }
        this.watch(cx);
        this
    }

    /// Debug: `LIBRETUNE_DEBUG_PORTS=plug|asking|found|other|silent|refused` shows
    /// that state with made-up ports; no real one is listed or opened.
    #[cfg(debug_assertions)]
    fn pretend(&mut self) -> bool {
        let Ok(what) = std::env::var("LIBRETUNE_DEBUG_PORTS") else {
            // A screenshot run must not open what's plugged in.
            return crate::screenshot_run();
        };
        let port = |name: &str, kind, product: Option<&str>| SerialPortEntry {
            name: format!("/dev/cu.{name}"),
            kind,
            manufacturer: None,
            product: product.map(Into::into),
        };
        if what == "plug" {
            return true;
        }
        self.stage = Stage::Find;
        self.ports = vec![
            port("usbmodem1101", PortKind::Usb, Some("Arduino Mega 2560")),
            port("usbserial-A10K", PortKind::Usb, Some("FT232R USB UART")),
            port("Bluetooth-Incoming-Port", PortKind::Bluetooth, None),
        ];
        let (first, second) = match what.as_str() {
            "asking" => (Asked::Asking, Asked::Asking),
            "silent" => (Asked::Said(Probe::Busy), Asked::Said(Probe::Silent)),
            "refused" => (
                Asked::Said(Probe::NotAllowed(
                    "Permission denied: your user isn't allowed to use /dev/ttyACM0.\n\nOnly the \
                     \"dialout\" group may. Add yourself to it in a terminal:\n\nsudo usermod -aG \
                     dialout $USER\n\nThen log out and in again."
                        .into(),
                )),
                Asked::Said(Probe::Silent),
            ),
            _ => (
                Asked::Said(Probe::Answered {
                    signature: "speeduino 202501".into(),
                    baud: 115_200,
                    fits: Some(if what == "other" {
                        SignatureMatchType::Mismatch
                    } else {
                        SignatureMatchType::Exact
                    }),
                }),
                Asked::Said(Probe::Silent),
            ),
        };
        self.asked = [first, second, Asked::No]
            .into_iter()
            .zip(&self.ports)
            .map(|(a, p)| (p.name.clone(), a))
            .collect();
        self.pick_answer();
        if matches!(what.as_str(), "silent" | "refused") {
            self.suggest();
        }
        true
    }

    /// List the ports now and every [`LOOK`] while one is waited for: a USB
    /// port that shows up is asked at once.
    fn watch(&mut self, cx: &mut Context<Self>) {
        let backend = self.backend.clone();
        cx.spawn(async move |this, cx| loop {
            let ports = backend
                .run(|b| async move { b.get_serial_ports_detailed(Some(false)).await })
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default();
            if this.update(cx, |this, cx| this.seen(ports, cx)).is_err() {
                break;
            }
            cx.background_executor().timer(LOOK).await;
        })
        .detach();
    }

    fn seen(&mut self, ports: Vec<SerialPortEntry>, cx: &mut Context<Self>) {
        if !matches!(self.stage, Stage::Plug | Stage::Find) {
            return;
        }
        // Gone and back is a new port: asked again.
        self.asked
            .retain(|name, _| ports.iter().any(|p| &p.name == name));
        if self
            .picked
            .as_ref()
            .is_some_and(|p| !self.asked.contains_key(p))
        {
            self.picked = None;
        }
        let fresh: Vec<_> = ports
            .iter()
            .filter(|p| !self.asked.contains_key(&p.name))
            .cloned()
            .collect();
        for p in &fresh {
            self.asked.insert(p.name.clone(), Asked::No);
        }
        let changed = !fresh.is_empty() || ports.len() != self.ports.len();
        self.ports = ports;
        self.stage = if self.ports.iter().any(is_usb) {
            Stage::Find
        } else {
            Stage::Plug
        };
        let (first, _) = speeds(self.start.project_baud);
        for p in fresh.iter().filter(|p| is_usb(p)) {
            self.ask(p.name.clone(), first.clone(), cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn ask(&mut self, port: String, speeds: Vec<u32>, cx: &mut Context<Self>) {
        if self.asked.get(&port) == Some(&Asked::Asking) {
            return;
        }
        self.asked.insert(port.clone(), Asked::Asking);
        let round = self.round;
        let name = port.clone();
        let answer = self
            .backend
            .run(move |b| async move { b.probe_port(name, speeds).await });
        cx.spawn(async move |this, cx| {
            let said = answer.await.unwrap_or_else(Probe::Failed);
            let _ = this.update(cx, |this, cx| {
                if this.round != round || !this.asked.contains_key(&port) {
                    return;
                }
                this.asked.insert(port, Asked::Said(said));
                this.pick_answer();
                this.try_slower(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// The first port that answered, unless one is picked.
    fn pick_answer(&mut self) {
        if self.answer().is_some() {
            return;
        }
        self.picked = self
            .ports
            .iter()
            .map(|p| &p.name)
            .find(|n| {
                matches!(
                    self.asked.get(*n),
                    Some(Asked::Said(Probe::Answered { .. }))
                )
            })
            .cloned();
    }

    /// Nobody answered at the usual speeds: ask the quiet ones at the
    /// others.
    fn try_slower(&mut self, cx: &mut Context<Self>) {
        let done = !self.asked.values().any(|a| *a == Asked::Asking);
        if self.picked.is_some() || !done {
            return;
        }
        if self.slower {
            self.suggest();
            return;
        }
        let quiet: Vec<_> = self
            .asked
            .iter()
            .filter(|(_, a)| matches!(a, Asked::Said(Probe::Silent | Probe::Garbled)))
            .map(|(n, _)| n.clone())
            .collect();
        if quiet.is_empty() {
            self.suggest();
            return;
        }
        self.slower = true;
        let (_, rest) = speeds(self.start.project_baud);
        for port in quiet {
            self.ask(port, rest.clone(), cx);
        }
    }

    /// Nobody answered: open the help that fits what the ports said.
    fn suggest(&mut self) {
        if self.help.is_none() {
            self.help = help_for(self.asked.values());
        }
    }

    fn look_again(&mut self, cx: &mut Context<Self>) {
        self.round += 1;
        self.slower = false;
        self.picked = None;
        self.problem = None;
        // The next look at the list asks them all.
        self.asked.clear();
        self.ports.clear();
        cx.notify();
    }

    /// The picked port's answer: the signature, the speed, the fit.
    fn answer(&self) -> Option<(&str, u32, Option<&SignatureMatchType>)> {
        match self.asked.get(self.picked.as_ref()?)? {
            Asked::Said(Probe::Answered {
                signature,
                baud,
                fits,
            }) => Some((signature, *baud, fits.as_ref())),
            _ => None,
        }
    }

    fn connect(&mut self, cx: &mut Context<Self>) {
        let (Some(port), Some((_, baud, _))) = (self.picked.clone(), self.answer()) else {
            return;
        };
        let mut link = self.start.link.clone();
        link.via = Via::Serial;
        let req = ConnectRequest {
            via: Via::Serial,
            port,
            baud,
            host: link.host.clone(),
            tcp_port: link.tcp_port,
            timeout_ms: link.timeout_ms.or(self.timeout_ms).unwrap_or(2000),
            packet_mode: self.start.packet_mode.clone(),
        };
        self.stage = Stage::Connect;
        self.problem = None;
        cx.notify();
        let this = cx.entity().downgrade();
        let workspace = self.workspace.clone();
        cx.defer(move |cx| {
            let done = Box::new(move |result: Result<(), String>, cx: &mut App| {
                let _ = this.update(cx, |this, cx| {
                    match result {
                        Ok(()) => {
                            let who = this.answer().map(|(s, _, _)| s.to_string());
                            this.stage = Stage::Done(who.unwrap_or_default());
                        }
                        Err(e) => {
                            this.stage = Stage::Find;
                            this.problem = Some(e);
                        }
                    }
                    cx.notify();
                });
            });
            let _ = workspace.update(cx, |w, cx| w.connect(req, Some(link), done, cx));
        });
    }

    /// How far the tune is read, while it is.
    fn reading(&self, cx: &App) -> Option<u8> {
        self.workspace
            .upgrade()
            .and_then(|w| w.read(cx).sync_percent())
    }

    fn rail(&self, now: usize, lt: &Lt) -> impl IntoElement {
        let colors = lt.colors;
        v_flex()
            .w(px(200.))
            .flex_none()
            .p(px(18.))
            .gap(px(14.))
            .bg(colors.chrome)
            .border_r_1()
            .border_color(colors.border)
            .children(STEPS.iter().enumerate().map(|(i, name)| {
                let mark = match i.cmp(&now) {
                    std::cmp::Ordering::Less => StepMark::Done,
                    std::cmp::Ordering::Equal => StepMark::Now,
                    std::cmp::Ordering::Greater => StepMark::Todo,
                };
                h_flex()
                    .gap(px(10.))
                    .text_size(lt.text(text::BODY))
                    .text_color(if i == now { colors.text } else { colors.muted })
                    .when(i == now, |r| r.font_weight(FontWeight::SEMIBOLD))
                    .child(step_mark(i + 1, mark, lt))
                    .child(*name)
            }))
            .child(div().flex_1())
            .child(
                div()
                    .text_size(lt.text(text::SMALL))
                    .line_height(relative(1.5))
                    .text_color(colors.faint)
                    .child("Nothing is written to the ECU until you change something."),
            )
    }

    fn port_row(
        &self,
        i: usize,
        p: &SerialPortEntry,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = lt.colors;
        let asked = self.asked.get(&p.name).cloned().unwrap_or(Asked::No);
        let on = self.picked.as_ref() == Some(&p.name);
        let answered = matches!(asked, Asked::Said(Probe::Answered { .. }));
        let kind = match p.kind {
            PortKind::Usb => "USB",
            PortKind::Bluetooth => "Bluetooth",
            _ => "Serial port",
        };
        let detail = match p.product.as_deref().map(str::trim) {
            Some(product) if !product.is_empty() => format!("{product} · {kind}"),
            _ => kind.to_string(),
        };
        let quiet = |s: &'static str, color: Hsla| {
            div()
                .flex_none()
                .text_size(lt.text(text::SMALL))
                .text_color(color)
                .child(s)
                .into_any_element()
        };
        let says = match &asked {
            Asked::No => quiet("Press to ask it", colors.faint),
            Asked::Asking => quiet("Asking…", colors.muted),
            Asked::Said(Probe::Silent) => quiet("No answer", colors.faint),
            Asked::Said(Probe::Garbled) => quiet("Answers, but not as an ECU", colors.warn),
            Asked::Said(Probe::Busy) => quiet("Another program has it", colors.warn),
            Asked::Said(Probe::NotAllowed(_)) => quiet("Not allowed", colors.warn),
            Asked::Said(Probe::Failed(_)) => quiet("Couldn't be opened", colors.warn),
            Asked::Said(Probe::Answered {
                signature, fits, ..
            }) => tag(
                signature.clone(),
                match fits {
                    Some(SignatureMatchType::Mismatch) => Tone::Warn,
                    _ => Tone::Accent,
                },
                lt,
            )
            .into_any_element(),
        };
        let name = p.name.clone();
        let sign = match p.kind {
            PortKind::Bluetooth => icon::WIFI,
            _ => icon::USB,
        };
        divided(
            i,
            h_flex()
                .id(("find-port", i))
                .gap(px(12.))
                .px(px(16.))
                .py(px(11.))
                .when(on, |r| r.bg(colors.accent_tint))
                .when(asked != Asked::Asking, |r| {
                    r.cursor_pointer()
                        .when(!on, |r| r.hover(move |r| r.bg(colors.raised)))
                })
                .child(Icon::empty().path(sign).size(px(18.)).text_color(if on {
                    colors.accent
                } else {
                    colors.faint
                }))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(
                            div()
                                .text_size(lt.text(text::BODY))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(if answered { colors.text } else { colors.muted })
                                .truncate()
                                .child(short(&p.name).to_string()),
                        )
                        .child(
                            div()
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.faint)
                                .truncate()
                                .child(detail),
                        ),
                )
                .child(says)
                .on_click(cx.listener(move |this, _, _, cx| {
                    match this.asked.get(&name) {
                        Some(Asked::Said(Probe::Answered { .. })) => {
                            this.picked = Some(name.clone())
                        }
                        Some(Asked::Asking) | None => return,
                        // Not asked yet, or worth another try: every speed.
                        Some(_) => {
                            let (mut all, rest) = speeds(this.start.project_baud);
                            all.extend(rest);
                            this.ask(name.clone(), all, cx);
                        }
                    }
                    cx.notify();
                })),
            lt,
        )
    }

    fn find_page(&self, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let rows: Vec<_> = self
            .ports
            .iter()
            .enumerate()
            .map(|(i, p)| self.port_row(i, p, lt, cx).into_any_element())
            .collect();
        // The speed that worked, and asking the port at another.
        let at = self.answer().map(|(_, baud, _)| baud).map(|baud| {
            let port = self.picked.clone().unwrap_or_default();
            let menu_lt = lt.clone();
            h_flex()
                .gap(px(4.))
                .child(format!("Speed {}, found by asking", speed(baud)))
                .child(button("find-speed", "Change").ghost().dropdown_menu(
                    move |mut menu, _, _| {
                        for b in BAUDS {
                            let (this, port) = (this.clone(), port.clone());
                            menu = menu.item(
                                menu_row(speed(b), &menu_lt).checked(b == baud).on_click(
                                    move |_, _, cx| {
                                        let port = port.clone();
                                        let _ =
                                            this.update(cx, |this, cx| this.ask(port, vec![b], cx));
                                    },
                                ),
                            );
                        }
                        menu
                    },
                ))
        });
        // Another port answered: the refused one isn't the ECU's.
        let refused = not_allowed(self.asked.values())
            .filter(|_| self.answer().is_none())
            .map(str::to_string);
        let differs = self.answer().and_then(|(signature, _, fits)| {
            (fits == Some(&SignatureMatchType::Mismatch)).then(|| {
                format!(
                    "This project's definition is for another firmware than {signature}. Connect \
                     asks what to do about it before anything is read."
                )
            })
        });
        v_flex()
            .gap(px(14.))
            .when(!rows.is_empty(), |c| {
                c.child(section_box(lt).children(rows))
            })
            .children(differs.map(|d| warn_note(d, lt)))
            .children(refused.map(|why| warn_note(why, lt)))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap(px(8.))
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .children(at)
                    .child(div().flex_1())
                    .child(
                        button("find-address", "Connect over Wi-Fi…")
                            .ghost()
                            .icon(Icon::empty().path(icon::WIFI))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.by_address(window, cx)),
                            ),
                    ),
            )
            .child(self.help_list(lt, cx))
    }

    /// Leave for the Connect dialog, at its TCP page.
    fn by_address(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.close_dialog(cx);
        let workspace = self.workspace.clone();
        cx.defer(move |cx| {
            let _ = workspace.update(cx, |w, cx| w.open_connect_over(Some(Via::Tcp), cx));
        });
    }

    fn help_list(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        v_flex()
            .gap(px(8.))
            .child(
                div()
                    .text_size(lt.text(text::LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted)
                    .child("Yours not in the list?"),
            )
            .child(
                section_box(lt).children(HELP.iter().enumerate().map(|(i, (title, body))| {
                    let open = self.help == Some(i);
                    divided(
                        i,
                        v_flex()
                            .id(("find-help", i))
                            .px(px(16.))
                            .py(px(10.))
                            .gap(px(6.))
                            .cursor_pointer()
                            .child(
                                h_flex()
                                    .gap(px(8.))
                                    .text_size(lt.text(text::BODY))
                                    .child(div().flex_1().child(*title))
                                    .child(
                                        Icon::empty()
                                            .path(if open {
                                                icon::TAB_LIST
                                            } else {
                                                icon::CHEVRON_RIGHT
                                            })
                                            .size(px(14.))
                                            .text_color(colors.faint),
                                    ),
                            )
                            .when(open, |r| {
                                r.child(
                                    div()
                                        .text_size(lt.text(text::SMALL))
                                        .line_height(relative(1.5))
                                        .text_color(colors.muted)
                                        .child(*body),
                                )
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.help = (this.help != Some(i)).then_some(i);
                                cx.notify();
                            })),
                        lt,
                    )
                })),
            )
    }

    /// What the page is about, under its title.
    fn lead(&self) -> String {
        match &self.stage {
            Stage::Plug => "Connect it to this computer with a USB cable that carries data. It \
                            is asked who it is as soon as its port shows up."
                .into(),
            Stage::Find => {
                let answers = self
                    .asked
                    .values()
                    .filter(|a| matches!(a, Asked::Said(Probe::Answered { .. })))
                    .count();
                let asking = self.asked.values().any(|a| *a == Asked::Asking);
                match (answers, asking) {
                    (0, true) if self.slower => {
                        "No answer at the usual speed. Asking at the slower ones…".into()
                    }
                    (0, true) => "Asking every USB port if an ECU is on it…".into(),
                    (0, false) => "No ECU answered. What usually is the matter is below.".into(),
                    (1, _) => "Asked every USB port. One answered.".into(),
                    (n, _) => format!("Asked every USB port. {n} answered: pick yours."),
                }
            }
            Stage::Connect => "This takes a few seconds.".into(),
            Stage::Done(_) => "Its tune is read, and the readings are live.".into(),
        }
    }
}

impl Render for ConnectWizard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let reading = self.reading(cx);
        let (now, title) = match &self.stage {
            Stage::Plug => (0, "Plug the ECU in".to_string()),
            Stage::Find => (1, "Find the ECU".into()),
            Stage::Connect if reading.is_none() => (2, "Checking its firmware".into()),
            Stage::Connect => (3, "Reading its tune".into()),
            Stage::Done(who) if who.is_empty() => (4, "Connected".into()),
            Stage::Done(who) => (4, format!("Connected to {who}")),
        };
        let page = match &self.stage {
            Stage::Plug => v_flex()
                .gap(px(14.))
                .child(note("Waiting for a USB port…", &lt))
                .child(self.find_page(&lt, cx)),
            Stage::Find => self.find_page(&lt, cx),
            Stage::Connect => v_flex().gap(px(12.)).child(progress(
                f32::from(reading.unwrap_or(0)) / 100.,
                true,
                &lt,
            )),
            Stage::Done(_) => v_flex().child(note(
                "Next, check that its sensors read what they should, before the engine runs.",
                &lt,
            )),
        };
        h_flex()
            .items_stretch()
            .min_h(px(420.))
            .border_1()
            .border_color(colors.border)
            .rounded(px(10.))
            .overflow_hidden()
            .child(self.rail(now, &lt))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .p(px(20.))
                    .gap(px(16.))
                    .child(
                        v_flex()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(lt.text(text::TITLE))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(title),
                            )
                            .child(
                                div()
                                    .text_size(lt.text(text::BODY))
                                    .line_height(relative(1.45))
                                    .text_color(colors.muted)
                                    .child(self.lead()),
                            ),
                    )
                    .children(self.problem.clone().map(|p| warn_note(p, &lt)))
                    .child(page),
            )
    }
}

/// Open the wizard over `window`.
pub fn open(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    start: Start,
    window: &mut Window,
    cx: &mut App,
) -> WeakEntity<ConnectWizard> {
    let wizard = cx.new(|cx| ConnectWizard::new(backend, workspace.clone(), start, cx));
    let weak = wizard.downgrade();
    window.open_dialog(cx, move |dialog, _, cx| {
        let w = wizard.read(cx);
        let ready = w.answer().map(|(s, _, _)| s.to_string());
        let stage = w.stage.clone();
        // A port being asked is held open: it can't be asked again yet.
        let asking = w.asked.values().any(|a| *a == Asked::Asking);
        let (again, go) = (wizard.clone(), wizard.clone());
        let workspace = workspace.clone();
        let row = h_flex().w_full().gap(px(8.));
        let close = |label: &'static str| {
            button("find-close", label).on_click(|_, window, cx| window.close_dialog(cx))
        };
        let footer = match stage {
            Stage::Done(_) => row.child(div().flex_1()).child(close("Close")).child(
                primary_button("find-sensors", "Check the Sensors")
                    .icon(Icon::empty().path(icon::CHEVRON_RIGHT))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        let workspace = workspace.clone();
                        cx.defer(move |cx| {
                            let _ = workspace.update(cx, |w, cx| w.check_sensors(cx));
                        });
                    }),
            ),
            _ => {
                let busy = stage == Stage::Connect;
                row.child(
                    button("find-again", "Look Again")
                        .icon(Icon::empty().path(icon::REFRESH))
                        .disabled(busy || asking)
                        .on_click(move |_, _, cx| again.update(cx, |w, cx| w.look_again(cx))),
                )
                .child(div().flex_1())
                .child(close("Cancel"))
                .child(
                    primary_button(
                        "find-connect",
                        match (&ready, busy) {
                            (_, true) => "Connecting…".to_string(),
                            (Some(who), _) => format!("Connect to {who}"),
                            (None, _) => "Connect".into(),
                        },
                    )
                    .icon(Icon::empty().path(icon::CONNECTION))
                    .disabled(busy || ready.is_none())
                    .on_click(move |_, _, cx| go.update(cx, |w, cx| w.connect(cx))),
                )
            }
        };
        dialog
            .w(px(820.))
            .title("Connect to Your ECU")
            .child(wizard.clone())
            .footer(footer)
    });
    weak
}

#[cfg(test)]
mod tests {
    use super::{help_for, is_usb, not_allowed, short, speed, speeds, Asked, HELP};
    use libretune_backend::identify::Probe;
    use libretune_backend::system::SerialPortEntry;
    use libretune_core::protocol::serial::PortKind;

    #[test]
    fn the_projects_speed_is_asked_first_and_each_speed_once() {
        assert_eq!(speeds(0).0, vec![115_200]);
        assert_eq!(speeds(115_200).0, vec![115_200]);
        let (first, rest) = speeds(57_600);
        assert_eq!(first, vec![57_600, 115_200]);
        assert_eq!(rest, vec![38_400, 19_200, 9_600]);
        assert_eq!(
            (speed(115_200), speed(300)),
            ("115 200".into(), "300".into())
        );
    }

    #[test]
    fn the_help_fits_what_the_ports_said() {
        let said = |p: Probe| Asked::Said(p);
        let title = |asked: &[Asked]| HELP[help_for(asked.iter()).unwrap()].0;
        assert!(title(&[said(Probe::Silent), Asked::No]).contains("powered"));
        assert!(title(&[said(Probe::Garbled), said(Probe::Silent)]).contains("not as an ECU"));
        assert!(title(&[said(Probe::Garbled), said(Probe::Busy)]).contains("Another program"));
        // The page says what to do about a port that may not be used.
        let refused = [said(Probe::Silent), said(Probe::NotAllowed("Join".into()))];
        assert_eq!(help_for(refused.iter()), None);
        assert_eq!(not_allowed(refused.iter()), Some("Join"));
    }

    #[test]
    fn only_usb_ports_are_asked_unprompted() {
        let port = |name: &str, kind| SerialPortEntry {
            name: name.into(),
            kind,
            manufacturer: None,
            product: None,
        };
        assert!(is_usb(&port("/dev/cu.usbmodem1", PortKind::Usb)));
        assert!(is_usb(&port("/dev/ttyACM0", PortKind::Unknown)));
        assert!(!is_usb(&port("/dev/ttyS0", PortKind::Unknown)));
        assert!(!is_usb(&port("/dev/cu.BT", PortKind::Bluetooth)));
        assert_eq!(short("/dev/cu.usbmodem1"), "usbmodem1");
        assert_eq!(short("COM3"), "COM3");
        assert!(HELP.iter().all(|(t, b)| !t.is_empty() && !b.is_empty()));
    }
}
