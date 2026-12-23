//! ECU › Connect…: how to reach the ECU (a serial port and baud rate, or a
//! TCP address), the timeout and the runtime data mode. Connect hands a
//! [`ConnectRequest`] to the workspace, which connects, checks the
//! signature, reads the tune and starts the live data; the dialog shows
//! "Connecting…" until then, or why it failed.
//!
//! The TCP address and the timeout are remembered per project
//! (`links.json` in the app data); the port and baud rate go to the project,
//! as the other app keeps them.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::DropdownMenu as _;
use gpui_kit::component::{h_flex, v_flex, Disableable as _, WindowExt as _};
use gpui_kit::prelude::*;
use gpui_kit::*;
use libretune_backend::ini_metadata::ProtocolDefaults;
use libretune_backend::system::SerialPortEntry;
use libretune_core::protocol::serial::PortKind;
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::{AppData, Lt};
use crate::theme::text;
use crate::ui::{
    button, field_row, icon_path_button, menu_row, note, number_field, primary_button, segmented,
    select_button, text_field, tool_button,
};
use crate::workspace::Workspace;

/// What picking an item in one of the dialog's drop-downs does.
type Pick = Box<dyn Fn(&mut ConnectForm)>;

pub const BAUDS: [u32; 5] = [115_200, 57_600, 38_400, 19_200, 9_600];
pub const TIMEOUTS: [u64; 4] = [1000, 2000, 3000, 5000];
/// The runtime data modes: (`runtime_packet_mode` value, label).
pub const PACKET_MODES: [(&str, &str); 4] = [
    ("Auto", "Auto"),
    ("ForceBurst", "Burst"),
    ("ForceOCH", "OCH"),
    ("Disabled", "Off"),
];
const DEFAULT_HOST: &str = "192.168.4.1";
const DEFAULT_TCP_PORT: u16 = 29000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Via {
    #[default]
    Serial,
    Tcp,
}

/// How to reach the ECU, as Connect asks for it.
#[derive(Debug, Clone, PartialEq)]
pub struct ConnectRequest {
    pub via: Via,
    pub port: String,
    pub baud: u32,
    pub host: String,
    pub tcp_port: u16,
    pub timeout_ms: u64,
    pub packet_mode: String,
}

/// What a project remembers about its link beyond its port and baud rate.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LinkPrefs {
    pub via: Via,
    pub host: String,
    pub tcp_port: u16,
    /// `None`: the definition's suggestion.
    pub timeout_ms: Option<u64>,
}

impl Default for LinkPrefs {
    fn default() -> Self {
        Self {
            via: Via::Serial,
            host: DEFAULT_HOST.into(),
            tcp_port: DEFAULT_TCP_PORT,
            timeout_ms: None,
        }
    }
}

fn links_path(app_data: &Path) -> PathBuf {
    app_data.join("links.json")
}

/// The project's link preferences (by its layout key), or the defaults.
pub fn load_link(app_data: &Path, key: &str) -> LinkPrefs {
    std::fs::read_to_string(links_path(app_data))
        .ok()
        .and_then(|s| serde_json::from_str::<BTreeMap<String, LinkPrefs>>(&s).ok())
        .and_then(|mut all| all.remove(key))
        .unwrap_or_default()
}

pub fn save_link(app_data: &Path, key: &str, prefs: &LinkPrefs) -> std::io::Result<()> {
    let path = links_path(app_data);
    let mut all: BTreeMap<String, LinkPrefs> = std::fs::read_to_string(&path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default();
    all.insert(key.to_string(), prefs.clone());
    std::fs::create_dir_all(app_data)?;
    let text = serde_json::to_string_pretty(&all).map_err(std::io::Error::other)?;
    std::fs::write(path, text)
}

/// The port to offer first: the project's, else the last one that worked,
/// else the first USB port, else the first there is.
pub fn preferred_port(
    ports: &[SerialPortEntry],
    project: Option<&str>,
    last: Option<&str>,
) -> Option<String> {
    let has = |name: &str| ports.iter().any(|p| p.name == name);
    project
        .filter(|p| has(p))
        .or(last.filter(|p| has(p)))
        .map(str::to_string)
        .or_else(|| {
            ports
                .iter()
                .find(|p| p.kind == PortKind::Usb)
                .or(ports.first())
                .map(|p| p.name.clone())
        })
}

/// A port as the picker lists it: its name, and what is on it.
pub fn port_label(p: &SerialPortEntry) -> String {
    let what = match (&p.product, p.kind) {
        (_, PortKind::Bluetooth) => Some("Bluetooth".to_string()),
        (Some(product), _) if !product.trim().is_empty() => Some(product.trim().to_string()),
        _ => None,
    };
    match what {
        Some(w) => format!("{} — {w}", p.name),
        None => p.name.clone(),
    }
}

/// What the dialog starts from: the project's port and baud rate, what it
/// remembers, the last port that worked, the global data mode.
#[derive(Debug, Clone, Default)]
pub struct Start {
    pub project_port: Option<String>,
    pub project_baud: u32,
    pub last_port: Option<String>,
    pub packet_mode: String,
    pub link: LinkPrefs,
}

pub struct ConnectForm {
    backend: BackendHandle,
    via: Via,
    ports: Option<Vec<SerialPortEntry>>,
    port: Option<String>,
    baud: u32,
    host: Entity<InputState>,
    tcp_port: Entity<InputState>,
    timeout_ms: Option<u64>,
    packet_mode: String,
    defaults: Option<ProtocolDefaults>,
    start: Start,
    connecting: bool,
    problem: Option<String>,
}

impl ConnectForm {
    pub(crate) fn new(
        backend: BackendHandle,
        start: Start,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let host = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(start.link.host.clone())
                .placeholder(DEFAULT_HOST)
        });
        let tcp_port = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(start.link.tcp_port.to_string())
                .validate(|t, _| t.chars().all(|c| c.is_ascii_digit()) && t.len() <= 5)
        });
        for input in [&host, &tcp_port] {
            cx.subscribe(input, |this: &mut Self, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Change) && this.problem.is_some() {
                    this.problem = None;
                    cx.notify();
                }
            })
            .detach();
        }
        let mut this = Self {
            backend,
            via: start.link.via,
            ports: None,
            port: None,
            baud: if start.project_baud > 0 {
                start.project_baud
            } else {
                BAUDS[0]
            },
            host,
            tcp_port,
            timeout_ms: start.link.timeout_ms,
            packet_mode: start.packet_mode.clone(),
            defaults: None,
            start,
            connecting: false,
            problem: None,
        };
        this.scan(cx);
        let defaults = this
            .backend
            .run(|b| async move { b.get_protocol_defaults().await });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(d)) = defaults.await {
                let _ = this.update(cx, |this, cx| {
                    this.defaults = Some(d);
                    cx.notify();
                });
            }
        })
        .detach();
        this
    }

    /// List the serial ports again, keeping the picked one if it's still there.
    fn scan(&mut self, cx: &mut Context<Self>) {
        let listed = self
            .backend
            .run(|b| async move { b.get_serial_ports_detailed(None).await });
        cx.spawn(async move |this, cx| {
            let ports = listed.await.ok().and_then(Result::ok).unwrap_or_default();
            let _ = this.update(cx, |this, cx| {
                let keep = this
                    .port
                    .clone()
                    .filter(|p| ports.iter().any(|e| &e.name == p));
                this.port = keep.or_else(|| {
                    preferred_port(
                        &ports,
                        this.start.project_port.as_deref(),
                        this.start.last_port.as_deref(),
                    )
                });
                this.ports = Some(ports);
                cx.notify();
            });
        })
        .detach();
    }

    /// Over TCP to `host`:`port` (debug runs).
    #[cfg(debug_assertions)]
    pub(crate) fn use_tcp(
        &mut self,
        host: &str,
        port: u16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.via = Via::Tcp;
        self.host
            .update(cx, |i, cx| i.set_value(host.to_string(), window, cx));
        self.tcp_port
            .update(cx, |i, cx| i.set_value(port.to_string(), window, cx));
        cx.notify();
    }

    /// The timeout to use: the one picked, else the definition's, else 2 s.
    fn timeout(&self) -> u64 {
        self.timeout_ms
            .or_else(|| {
                self.defaults
                    .as_ref()
                    .map(|d| d.timeout_ms as u64)
                    .filter(|t| *t > 0)
            })
            .unwrap_or(2000)
    }

    /// What Connect asks for, or why it can't yet.
    pub(crate) fn request(&mut self, cx: &mut Context<Self>) -> Option<ConnectRequest> {
        let host = self.host.read(cx).value().trim().to_string();
        let tcp_port = self.tcp_port.read(cx).value().trim().parse::<u16>().ok();
        let problem = match self.via {
            Via::Serial if self.port.is_none() => {
                Some("No serial port. Plug the ECU in, then Refresh.")
            }
            Via::Tcp if host.is_empty() => Some("Enter the ECU's address."),
            Via::Tcp if tcp_port.is_none_or(|p| p == 0) => Some("Enter the TCP port."),
            _ => None,
        };
        if let Some(p) = problem {
            self.problem = Some(p.into());
            cx.notify();
            return None;
        }
        Some(ConnectRequest {
            via: self.via,
            port: self.port.clone().unwrap_or_default(),
            baud: self.baud,
            host,
            tcp_port: tcp_port.unwrap_or(DEFAULT_TCP_PORT),
            timeout_ms: self.timeout(),
            packet_mode: self.packet_mode.clone(),
        })
    }

    /// What to remember for the project.
    pub(crate) fn link(&self, req: &ConnectRequest) -> LinkPrefs {
        LinkPrefs {
            via: req.via,
            host: req.host.clone(),
            tcp_port: req.tcp_port,
            timeout_ms: self.timeout_ms,
        }
    }

    fn connect(
        &mut self,
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.connecting {
            return;
        }
        let Some(req) = self.request(cx) else {
            return;
        };
        self.connecting = true;
        self.problem = None;
        cx.notify();
        let link = self.link(&req);
        let form = cx.entity().downgrade();
        let handle = window.window_handle();
        let _ = workspace.update(cx, move |w, cx| {
            w.connect(
                req,
                Some(link),
                Box::new(move |result, cx| {
                    let _ = form.update(cx, |f, cx| {
                        f.connecting = false;
                        match result {
                            Ok(()) => {
                                let _ = handle.update(cx, |_, window, cx| window.close_dialog(cx));
                            }
                            Err(e) => f.problem = Some(e),
                        }
                        cx.notify();
                    });
                }),
                cx,
            )
        });
    }
}

impl Render for ConnectForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let via = {
            let this = this.clone();
            segmented(
                "connect-via",
                vec![("USB / Serial", Via::Serial), ("WiFi / TCP", Via::Tcp)],
                self.via,
                &lt,
                move |v, cx| {
                    let _ = this.update(cx, |f, cx| {
                        f.via = v;
                        f.problem = None;
                        cx.notify();
                    });
                },
            )
            .icons(&[icon::USB, icon::WIFI])
        };
        let mut rows: Vec<AnyElement> =
            vec![field_row("Connect over", via, true, false, &lt).into_any_element()];
        let picker = |id: &'static str, shown: String, items: Vec<(String, Pick)>| {
            let lt = lt.clone();
            let this = this.clone();
            let items = std::rc::Rc::new(items);
            select_button(id, shown).dropdown_menu(move |popup, _, _| {
                let mut popup = popup.max_h(px(320.));
                for (i, (label, _)) in items.iter().enumerate() {
                    let (this, items) = (this.clone(), items.clone());
                    popup = popup.item(menu_row(label.clone(), &lt).on_click(move |_, _, cx| {
                        let _ = this.update(cx, |f, cx| {
                            (items[i].1)(f);
                            cx.notify();
                        });
                    }));
                }
                popup
            })
        };
        match self.via {
            Via::Serial => {
                let ports = self.ports.clone().unwrap_or_default();
                let shown = match (&self.ports, &self.port) {
                    (None, _) => "Looking…".to_string(),
                    (Some(_), Some(p)) => ports
                        .iter()
                        .find(|e| &e.name == p)
                        .map(port_label)
                        .unwrap_or_else(|| p.clone()),
                    (Some(_), None) => "No ports found".into(),
                };
                let items = ports
                    .iter()
                    .map(|p| {
                        let name = p.name.clone();
                        (
                            port_label(p),
                            Box::new(move |f: &mut ConnectForm| f.port = Some(name.clone()))
                                as Pick,
                        )
                    })
                    .collect();
                let port_row = h_flex()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(picker("connect-port", shown, items)),
                    )
                    .child(
                        icon_path_button("connect-refresh", icon::REFRESH, "Look for ports again")
                            .on_click(cx.listener(|this, _, _, cx| this.scan(cx))),
                    );
                rows.push(field_row("Port", port_row, false, false, &lt).into_any_element());
                let bauds = BAUDS
                    .iter()
                    .map(|&b| {
                        (
                            b.to_string(),
                            Box::new(move |f: &mut ConnectForm| f.baud = b) as Pick,
                        )
                    })
                    .collect();
                rows.push(
                    field_row(
                        "Baud rate",
                        picker("connect-baud", self.baud.to_string(), bauds),
                        false,
                        false,
                        &lt,
                    )
                    .into_any_element(),
                );
                let bluetooth = self.port.as_ref().is_some_and(|p| {
                    ports
                        .iter()
                        .any(|e| &e.name == p && e.kind == PortKind::Bluetooth)
                });
                if bluetooth {
                    rows.push(
                        div()
                            .px(px(16.))
                            .py(px(6.))
                            .child(note(
                                "Bluetooth: pair the ECU in the system settings first. Its \
                                 latency varies more than USB's, so live data may stutter.",
                                &lt,
                            ))
                            .into_any_element(),
                    );
                }
            }
            Via::Tcp => {
                rows.push(
                    field_row(
                        "Address",
                        text_field(&self.host, false, &lt),
                        false,
                        false,
                        &lt,
                    )
                    .into_any_element(),
                );
                rows.push(
                    field_row(
                        "TCP port",
                        number_field(&self.tcp_port, "", false, &lt),
                        false,
                        false,
                        &lt,
                    )
                    .into_any_element(),
                );
            }
        }
        let timeouts = TIMEOUTS
            .iter()
            .map(|&t| {
                (
                    format!("{t} ms"),
                    Box::new(move |f: &mut ConnectForm| f.timeout_ms = Some(t)) as Pick,
                )
            })
            .collect();
        rows.push(
            field_row(
                "Timeout",
                picker(
                    "connect-timeout",
                    format!("{} ms", self.timeout()),
                    timeouts,
                ),
                false,
                false,
                &lt,
            )
            .into_any_element(),
        );
        let modes = PACKET_MODES
            .iter()
            .map(|&(value, label)| {
                (
                    label.to_string(),
                    Box::new(move |f: &mut ConnectForm| f.packet_mode = value.to_string()) as Pick,
                )
            })
            .collect();
        let mode_label = PACKET_MODES
            .iter()
            .find(|(v, _)| *v == self.packet_mode)
            .map_or("Auto", |(_, l)| l);
        rows.push(
            field_row(
                "Runtime data",
                picker("connect-mode", mode_label.to_string(), modes),
                false,
                false,
                &lt,
            )
            .into_any_element(),
        );
        // The definition's suggestion, when it differs from what's picked.
        let suggestion = self.defaults.as_ref().and_then(|d| {
            let baud = (self.via == Via::Serial
                && d.default_baud_rate > 0
                && d.default_baud_rate != self.baud)
                .then_some(d.default_baud_rate);
            let timeout = (self.timeout_ms.is_some() && d.timeout_ms > 0)
                .then_some(d.timeout_ms as u64)
                .filter(|t| Some(*t) != self.timeout_ms);
            (baud.is_some() || timeout.is_some()).then_some((baud, timeout))
        });
        let content = v_flex()
            .gap(px(12.))
            .child(
                crate::ui::section_box(&lt).children(
                    rows.into_iter()
                        .enumerate()
                        .map(|(i, r)| crate::ui::divided(i, r, &lt)),
                ),
            )
            .children(suggestion.map(|(baud, timeout)| {
                let what = match (baud, timeout) {
                    (Some(b), Some(t)) => format!("{b} baud and a {t} ms timeout"),
                    (Some(b), None) => format!("{b} baud"),
                    (None, Some(t)) => format!("a {t} ms timeout"),
                    (None, None) => String::new(),
                };
                h_flex()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex_1()
                            .text_size(lt.text(text::SMALL))
                            .text_color(colors.muted)
                            .child(format!("The definition suggests {what}.")),
                    )
                    .child(
                        button("connect-defaults", "Use These").on_click(cx.listener(
                            move |this, _, _, cx| {
                                if let Some(b) = baud {
                                    this.baud = b;
                                }
                                if timeout.is_some() {
                                    this.timeout_ms = None;
                                }
                                cx.notify();
                            },
                        )),
                    )
            }))
            .children(self.problem.clone().map(|p| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.danger)
                    .line_height(relative(1.4))
                    .child(p)
            }));
        content
    }
}

/// Open the Connect dialog over `window`.
pub fn open(
    backend: BackendHandle,
    workspace: WeakEntity<Workspace>,
    start: Start,
    window: &mut Window,
    cx: &mut App,
) {
    let form = cx.new(|cx| ConnectForm::new(backend, start, window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let (form2, workspace) = (form.clone(), workspace.clone());
        let connecting = form.read(cx).connecting;
        let find = workspace.clone();
        dialog
            .w(px(540.))
            .title("Connect to the ECU")
            .child(form.clone())
            .footer(
                div()
                    .w_full()
                    .flex()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        tool_button("connect-find", icon::SEARCH, "Find My ECU…")
                            .disabled(connecting)
                            .on_click(move |_, window, cx| {
                                window.close_dialog(cx);
                                let find = find.clone();
                                cx.defer(move |cx| {
                                    let _ = find.update(cx, |w, cx| w.find_ecu(cx));
                                });
                            }),
                    )
                    .child(div().flex_1())
                    .child(
                        button("connect-cancel", "Cancel")
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        primary_button(
                            "connect-go",
                            if connecting {
                                "Connecting…"
                            } else {
                                "Connect"
                            },
                        )
                        .on_click(move |_, window, cx| {
                            let workspace = workspace.clone();
                            form2.update(cx, |f, cx| f.connect(workspace, window, cx));
                        }),
                    ),
            )
    });
}

/// Remember `prefs` for the project with this layout key.
pub fn remember(key: &str, prefs: &LinkPrefs, cx: &App) {
    if let Some(AppData(dir)) = cx.try_global::<AppData>() {
        if let Err(e) = save_link(dir, key, prefs) {
            eprintln!("[connect] couldn't save the link settings: {e}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{load_link, port_label, preferred_port, save_link, LinkPrefs, Via};
    use libretune_backend::system::SerialPortEntry;
    use libretune_core::protocol::serial::PortKind;

    fn port(name: &str, kind: PortKind, product: Option<&str>) -> SerialPortEntry {
        SerialPortEntry {
            name: name.into(),
            kind,
            manufacturer: None,
            product: product.map(Into::into),
        }
    }

    #[test]
    fn the_projects_port_comes_first_then_the_last_then_usb() {
        let ports = vec![
            port("/dev/cu.Bluetooth", PortKind::Bluetooth, None),
            port("/dev/cu.usbmodem1", PortKind::Usb, Some("STM32")),
            port("/dev/cu.usbserial", PortKind::Usb, None),
        ];
        let pick = |project, last| preferred_port(&ports, project, last);
        assert_eq!(
            pick(Some("/dev/cu.usbserial"), None).as_deref(),
            Some("/dev/cu.usbserial")
        );
        assert_eq!(
            pick(Some("/dev/gone"), Some("/dev/cu.Bluetooth")).as_deref(),
            Some("/dev/cu.Bluetooth")
        );
        assert_eq!(
            pick(None, Some("/dev/gone")).as_deref(),
            Some("/dev/cu.usbmodem1")
        );
        assert_eq!(preferred_port(&[], Some("/dev/x"), None), None);
        let only_bt = vec![port("/dev/cu.BT", PortKind::Bluetooth, None)];
        assert_eq!(
            preferred_port(&only_bt, None, None).as_deref(),
            Some("/dev/cu.BT")
        );
    }

    #[test]
    fn ports_say_what_is_on_them() {
        assert_eq!(
            port_label(&port("COM3", PortKind::Usb, Some("STM32 Virtual ComPort "))),
            "COM3 — STM32 Virtual ComPort"
        );
        assert_eq!(
            port_label(&port("COM4", PortKind::Bluetooth, Some("x"))),
            "COM4 — Bluetooth"
        );
        assert_eq!(
            port_label(&port("COM5", PortKind::Unknown, Some(" "))),
            "COM5"
        );
    }

    #[test]
    fn each_project_remembers_its_link() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(load_link(dir.path(), "project-A"), LinkPrefs::default());
        let tcp = LinkPrefs {
            via: Via::Tcp,
            host: "10.0.0.7".into(),
            tcp_port: 29001,
            timeout_ms: Some(3000),
        };
        save_link(dir.path(), "project-A", &tcp).unwrap();
        save_link(dir.path(), "project-B", &LinkPrefs::default()).unwrap();
        assert_eq!(load_link(dir.path(), "project-A"), tcp);
        assert_eq!(load_link(dir.path(), "project-B"), LinkPrefs::default());
        std::fs::write(dir.path().join("links.json"), "not json").unwrap();
        assert_eq!(load_link(dir.path(), "project-A"), LinkPrefs::default());
    }
}
