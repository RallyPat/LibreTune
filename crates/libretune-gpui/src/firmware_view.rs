//! The firmware tab (Tools › Update ECU Firmware…), at parity with main's
//! dialog, laid out like the "Firmware" board. Two modes:
//!
//! - **Update**: the ECU is connected; LibreTune asks it to restart into its
//!   bootloader, then writes the file over USB (DFU) with STM32CubeProgrammer
//!   or dfu-util. The backend's guidance (`get_firmware_update_guidance`)
//!   says what the file is and how risky the write is; a high risk needs
//!   ticking. Serial (OpenBLT) can be picked, as on main, but the backend
//!   refuses it as unsafe, and the tab says so.
//! - **Recovery**: the ECU no longer starts; the board is put in DFU mode by
//!   hand and the bootloader and the application are written back.
//!
//! On the right, the flash tools found on this computer, with links to get
//! the missing ones. The tool's output streams into the log as it comes
//! (`Event::FirmwareUpdateLog`); after a successful update the workspace
//! connects again (when Settings says so). Writing always asks first.

use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::firmware_update::{
    recovery_blocker, update_blocker, FirmwareCompanionSuggestion, FirmwareFlasherInfo,
    FirmwareUpdateGuidance, FirmwareUpdateResult,
};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::motion::spinner;
use crate::ui::{
    button, icon_path_button, note, primary_button, section_box, section_header, segmented,
    text_field, warn_note,
};

/// Update a running ECU, or bring back one that no longer starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    #[default]
    Update,
    Recovery,
}

/// How the update reaches the ECU (the backend's method names).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    #[default]
    Dfu,
    Openblt,
}

impl Method {
    fn name(self) -> &'static str {
        match self {
            Method::Dfu => "dfu",
            Method::Openblt => "openblt",
        }
    }
}

/// The most log lines kept with the tab.
const LOG_KEPT: usize = 400;

/// How the tab was left (`ViewState.firmware`): the picks, and the last
/// write's log and result.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedFirmware {
    pub mode: Mode,
    pub method: Method,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bootloader: Option<String>,
    /// The flash address typed for a `.bin` that doesn't say where it belongs.
    /// (`address` was once saved filled in with 0x08008000, right for few files.)
    #[serde(rename = "bin_address")]
    pub address: String,
    pub full_erase: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub log: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<(bool, String)>,
}

impl Default for SavedFirmware {
    fn default() -> Self {
        Self {
            mode: Mode::Update,
            method: Method::Dfu,
            file: None,
            bootloader: None,
            address: String::new(),
            full_erase: true,
            log: Vec::new(),
            result: None,
        }
    }
}

pub enum FirmwareEvent {
    /// The update asked for the ECU to be connected again.
    Reconnect,
}

impl EventEmitter<FirmwareEvent> for FirmwareView {}

pub struct FirmwareView {
    backend: BackendHandle,
    saved: SavedFirmware,
    tools: Option<FirmwareFlasherInfo>,
    guidance: Option<FirmwareUpdateGuidance>,
    companion: Option<FirmwareCompanionSuggestion>,
    /// Where the picked `.bin` says it belongs; typed when it doesn't.
    bin_address: Option<String>,
    acknowledged: bool,
    writing: bool,
    /// Connected to a real ECU (not the demo), and the demo.
    connected: bool,
    demo: bool,
    address: Option<Entity<InputState>>,
    _subs: Vec<Subscription>,
}

impl FirmwareView {
    pub fn new(
        backend: BackendHandle,
        saved: Option<SavedFirmware>,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut view = Self {
            backend,
            saved: saved.unwrap_or_default(),
            tools: None,
            guidance: None,
            companion: None,
            bin_address: None,
            acknowledged: false,
            writing: false,
            connected: false,
            demo: false,
            address: None,
            _subs: Vec::new(),
        };
        view.find_tools(cx);
        view.read_guidance(cx);
        view.read_companion(cx);
        view
    }

    /// Whether firmware is being written.
    pub fn writing(&self) -> bool {
        self.writing
    }

    pub fn saved_state(&self) -> SavedFirmware {
        self.saved.clone()
    }

    /// The workspace's word on the link: connected to a real ECU, the demo.
    pub fn set_link(&mut self, connected: bool, demo: bool, cx: &mut Context<Self>) {
        if (connected, demo) != (self.connected, self.demo) {
            self.connected = connected;
            self.demo = demo;
            self.read_guidance(cx);
            cx.notify();
        }
    }

    /// A line of the flash tool's output, as it comes.
    pub fn add_log(&mut self, line: String, cx: &mut Context<Self>) {
        if self.writing {
            self.saved.log.push(line);
            let over = self.saved.log.len().saturating_sub(LOG_KEPT);
            self.saved.log.drain(..over);
            cx.notify();
        }
    }

    fn find_tools(&mut self, cx: &mut Context<Self>) {
        let read = self
            .backend
            .run(|b| async move { b.get_firmware_flasher_info().await });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(tools)) = read.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.tools = Some(tools);
                cx.notify();
            });
        })
        .detach();
    }

    fn read_guidance(&mut self, cx: &mut Context<Self>) {
        let (file, method) = (
            self.saved.file.clone(),
            self.saved.method.name().to_string(),
        );
        let read = self
            .backend
            .run(move |b| async move { b.get_firmware_update_guidance(file, method).await });
        cx.spawn(async move |this, cx| {
            let guidance = read.await.ok().and_then(|r| r.ok());
            let _ = this.update(cx, |this, cx| {
                this.guidance = guidance;
                cx.notify();
            });
        })
        .detach();
    }

    fn read_companion(&mut self, cx: &mut Context<Self>) {
        self.companion = None;
        self.bin_address = None;
        let Some(file) = self.saved.file.clone() else {
            return;
        };
        let read = self
            .backend
            .run(move |b| async move { b.suggest_firmware_companion(file).await });
        cx.spawn(async move |this, cx| {
            let companion = read.await.ok().and_then(|r| r.ok());
            let _ = this.update(cx, |this, cx| {
                this.bin_address = companion.as_ref().and_then(|c| c.bin_address.clone());
                this.companion = companion.filter(|c| !c.message.is_empty());
                cx.notify();
            });
        })
        .detach();
    }

    fn set_mode(&mut self, mode: Mode, cx: &mut Context<Self>) {
        self.saved.mode = mode;
        cx.notify();
    }

    fn set_method(&mut self, method: Method, cx: &mut Context<Self>) {
        self.saved.method = method;
        self.acknowledged = false;
        self.read_guidance(cx);
        cx.notify();
    }

    /// Pick a file: the firmware (`bootloader` false) or the bootloader.
    fn pick(&mut self, bootloader: bool, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.first().map(|p| p.to_string_lossy().into_owned()) else {
                return;
            };
            let _ = this.update(cx, |this, cx| {
                if bootloader {
                    this.saved.bootloader = Some(path);
                } else {
                    this.saved.file = Some(path);
                    this.acknowledged = false;
                    this.read_guidance(cx);
                    this.read_companion(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn is_bin(&self) -> bool {
        self.saved
            .file
            .as_deref()
            .is_some_and(|f| f.to_ascii_lowercase().ends_with(".bin"))
    }

    /// The `.bin`'s flash address: the file's own, or the one typed.
    fn flash_address(&self) -> &str {
        self.bin_address.as_deref().unwrap_or(&self.saved.address)
    }

    /// Why the write can't start yet; `None` when it can.
    fn blocker(&self) -> Option<String> {
        if self.writing {
            return Some("Writing…".into());
        }
        match self.saved.mode {
            Mode::Update => {
                if self.demo {
                    return Some(
                        "The demo ECU is simulated: open a project with a real ECU to update \
                         its firmware."
                            .into(),
                    );
                }
                let Some(guidance) = &self.guidance else {
                    return Some("Reading the ECU's definition…".into());
                };
                update_blocker(
                    self.connected,
                    self.saved.file.as_deref(),
                    self.saved.method.name(),
                    Some(guidance),
                    self.tools.as_ref(),
                    self.acknowledged,
                    self.flash_address(),
                )
            }
            Mode::Recovery => recovery_blocker(
                self.saved.bootloader.as_deref(),
                self.saved.file.as_deref(),
                self.flash_address(),
                self.tools.as_ref(),
            ),
        }
    }

    /// Ask, then write.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocker().is_some() {
            return;
        }
        let (title, detail, yes) = match self.saved.mode {
            Mode::Update => (
                "Write the new firmware to the ECU?",
                "The ECU restarts into its bootloader and the connection drops. Keep it \
                 plugged in and powered until it has reconnected.",
                "Write firmware",
            ),
            Mode::Recovery => (
                "Write the bootloader and the application?",
                "The board must be in DFU mode. Keep it plugged in and powered until the \
                 write has finished.",
                "Recover ECU",
            ),
        };
        let answer = window.prompt(
            PromptLevel::Warning,
            title,
            Some(detail),
            &[yes, "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| this.write(cx));
        })
        .detach();
    }

    fn write(&mut self, cx: &mut Context<Self>) {
        self.writing = true;
        self.saved.log.clear();
        self.saved.result = None;
        cx.notify();
        let s = self.saved.clone();
        let address = self.is_bin().then(|| self.flash_address().to_string());
        let acknowledged = self.acknowledged;
        let run = self.backend.run(move |b| async move {
            match s.mode {
                Mode::Update => {
                    b.update_ecu_firmware(
                        s.file.unwrap_or_default(),
                        s.method.name().into(),
                        address,
                        acknowledged,
                    )
                    .await
                }
                Mode::Recovery => {
                    b.recover_ecu_firmware_dfu(
                        s.bootloader.unwrap_or_default(),
                        s.file.unwrap_or_default(),
                        address,
                        s.full_erase,
                    )
                    .await
                }
            }
        });
        cx.spawn(async move |this, cx| {
            let result: Result<FirmwareUpdateResult, String> = match run.await {
                Ok(Ok(r)) => Ok(r),
                Ok(Err(e)) => Err(e.to_string()),
                Err(e) => Err(e.to_string()),
            };
            let _ = this.update(cx, |this, cx| {
                this.writing = false;
                match result {
                    Ok(r) => {
                        if !r.log.is_empty() {
                            this.saved.log = r.log;
                        }
                        this.saved.result = Some((r.success, r.message));
                        if r.success && r.should_reconnect {
                            cx.emit(FirmwareEvent::Reconnect);
                        }
                    }
                    Err(e) => this.saved.result = Some((false, e)),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn make_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.address.is_some() {
            return;
        }
        let value = self.saved.address.clone();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("0x08000000")
                .default_value(value)
        });
        self._subs.push(
            cx.subscribe_in(&input, window, |this, input, e: &InputEvent, _, cx| {
                if let InputEvent::Change = e {
                    this.saved.address = input.read(cx).value().trim().to_string();
                    cx.notify();
                }
            }),
        );
        self.address = Some(input);
    }

    /// A labelled row: what it is, then the control.
    fn field(label: &str, body: impl IntoElement, hint: Option<SharedString>, lt: &Lt) -> Div {
        let colors = lt.colors;
        v_flex()
            .gap(px(6.))
            .child(
                div()
                    .text_size(lt.text(text::LABEL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.muted)
                    .child(label.to_string()),
            )
            .child(body)
            .children(hint.map(|h| {
                div()
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.faint)
                    .child(h)
            }))
    }

    fn file_row(
        &self,
        id: &'static str,
        path: Option<&str>,
        bootloader: bool,
        lt: &Lt,
        cx: &mut Context<Self>,
    ) -> Div {
        let colors = lt.colors;
        h_flex()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h(px(32.))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.bg)
                    .font_family(text::NUM_FONT)
                    .text_size(lt.text(text::SMALL))
                    .text_color(if path.is_some() {
                        colors.text
                    } else {
                        colors.faint
                    })
                    .child(
                        div().truncate().child(
                            path.map(str::to_string)
                                .unwrap_or_else(|| "No file chosen".into()),
                        ),
                    ),
            )
            .child(
                button(id, "Choose…")
                    .icon(Icon::empty().path(icon::FOLDER))
                    .disabled(self.writing)
                    .on_click(cx.listener(move |this, _, _, cx| this.pick(bootloader, cx))),
            )
    }

    /// Asks for the flash address, for a `.bin` that doesn't say.
    fn address_field(&self, lt: &Lt) -> Option<Div> {
        let input = self.address.as_ref()?;
        (self.is_bin() && self.bin_address.is_none()).then(|| {
            Self::field(
                "Flash address",
                div().w(px(220.)).child(text_field(input, false, lt)),
                Some("This .bin doesn't say where it belongs; a .hex file does.".into()),
                lt,
            )
        })
    }

    fn update_form(&self, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let mut form = v_flex().gap(px(16.));
        let Some(g) = &self.guidance else {
            return form;
        };
        if !g.dfu_available && !g.openblt_available {
            return form.child(warn_note(
                "This ECU's definition has no firmware update command (cmd_dfu or \
                 cmd_openblt), so LibreTune can't put it in its bootloader. Use the firmware \
                 project's own tool, or Recovery if the board is in DFU mode.",
                lt,
            ));
        }
        if g.dfu_available && g.openblt_available {
            let this = cx.entity().downgrade();
            form = form.child(Self::field(
                "Method",
                h_flex().child(segmented(
                    "fw-method",
                    vec![
                        ("DFU (USB)", Method::Dfu),
                        ("Serial (OpenBLT)", Method::Openblt),
                    ],
                    self.saved.method,
                    lt,
                    move |m, cx| {
                        let _ = this.update(cx, |v, cx| v.set_method(m, cx));
                    },
                )),
                None,
                lt,
            ));
        }
        form = form.child(Self::field(
            "Firmware file",
            self.file_row("fw-file", self.saved.file.as_deref(), false, lt, cx),
            Some(format!("From your build folder: {}", g.suggested_file_hint).into()),
            lt,
        ));
        if let Some(c) = &self.companion {
            form = form.child(note(c.message.clone(), lt));
        }
        if !g.warnings.is_empty() && self.saved.file.is_some() {
            let label = match g.risk_level.as_str() {
                "high" => "High risk",
                "medium" => "Caution",
                _ => "Note",
            };
            form = form.child(warn_note(format!("{label}: {}", g.warnings.join(" ")), lt));
        }
        if self.saved.method != Method::Dfu && g.dfu_available {
            form = form.child(
                div().child(
                    button("fw-switch", "Use DFU instead (recommended)")
                        .on_click(cx.listener(|this, _, _, cx| this.set_method(Method::Dfu, cx))),
                ),
            );
        }
        if self.saved.method == Method::Dfu {
            form = form.children(self.address_field(lt));
        }
        if g.requires_risk_acknowledgement {
            form = form.child(
                Checkbox::new("fw-ack")
                    .checked(self.acknowledged)
                    .label(
                        "I understand this write is high risk and can leave the ECU unable to \
                         start if its bootloader is missing or damaged.",
                    )
                    .disabled(self.writing)
                    .on_click(cx.listener(|this, checked: &bool, _, cx| {
                        this.acknowledged = *checked;
                        cx.notify();
                    })),
            );
        }
        let _ = colors;
        form
    }

    fn recovery_form(&self, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let mut form = v_flex()
            .gap(px(16.))
            .child(note(
                "Recovery writes the OpenBLT bootloader and the application. A .bin that holds \
                 both, such as FOME's fome.bin, needs no bootloader file.",
                lt,
            ))
            .child(Self::field(
                "OpenBLT bootloader",
                self.file_row("fw-boot", self.saved.bootloader.as_deref(), true, lt, cx),
                Some("From your build: firmware/bootloader/blbuild/openblt_<board>.bin".into()),
                lt,
            ))
            .child(Self::field(
                "Application firmware",
                self.file_row("fw-app", self.saved.file.as_deref(), false, lt, cx),
                Some("Recommended: firmware/build/rusefi.hex".into()),
                lt,
            ));
        if let Some(c) = &self.companion {
            form = form.child(note(c.message.clone(), lt));
        }
        form.children(self.address_field(lt)).child(
            Checkbox::new("fw-erase")
                .checked(self.saved.full_erase)
                .label("Erase the whole chip first (recommended on STM32F7; needed after a failed write)")
                .disabled(self.writing)
                .on_click(cx.listener(|this, checked: &bool, _, cx| {
                    this.saved.full_erase = *checked;
                    cx.notify();
                })),
        )
    }

    fn tools_box(&self, lt: &Lt, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = lt.colors;
        let t = self.tools.as_ref();
        let list: Vec<(&str, Option<String>, &str)> = match (self.saved.mode, self.saved.method) {
            (Mode::Recovery, _) => vec![(
                "STM32CubeProgrammer",
                t.and_then(|t| t.stm32_programmer_cli.clone()),
                STM32_URL,
            )],
            (Mode::Update, Method::Dfu) => vec![
                (
                    "STM32CubeProgrammer",
                    t.and_then(|t| t.stm32_programmer_cli.clone()),
                    STM32_URL,
                ),
                ("dfu-util", t.and_then(|t| t.dfu_util.clone()), DFU_UTIL_URL),
            ],
            (Mode::Update, Method::Openblt) => vec![
                (
                    "BootCommander",
                    t.and_then(|t| t.bootcommander.clone()),
                    BOOTCOMMANDER_URL,
                ),
                (
                    "arm-none-eabi-objcopy",
                    t.and_then(|t| t.objcopy.clone()),
                    OBJCOPY_URL,
                ),
            ],
        };
        let rows = list.into_iter().enumerate().map(|(i, (name, found, url))| {
            let ok = found.is_some();
            h_flex()
                .px(px(16.))
                .py(px(10.))
                .gap(px(10.))
                .items_start()
                .when(i > 0, |r| r.border_t_1().border_color(colors.border))
                .child(
                    Icon::empty()
                        .path(if ok { icon::CHECK } else { icon::WARNING })
                        .size(px(15.))
                        .mt(px(2.))
                        .text_color(if ok { colors.ok } else { colors.warn }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap(px(2.))
                        .child(
                            div()
                                .text_size(lt.text(text::ROW))
                                .font_weight(FontWeight::MEDIUM)
                                .child(name.to_string()),
                        )
                        .child(
                            div()
                                .font_family(text::NUM_FONT)
                                .text_size(lt.text(text::SMALL))
                                .text_color(colors.faint)
                                .truncate()
                                .child(found.unwrap_or_else(|| {
                                    if t.is_some() {
                                        "Not found".into()
                                    } else {
                                        "Looking…".into()
                                    }
                                })),
                        ),
                )
                .when(!ok && t.is_some(), |r| {
                    r.child(
                        button(("fw-get", i), "Get it")
                            .icon(Icon::empty().path(icon::EXTERNAL))
                            .on_click(move |_, _, cx| cx.open_url(url)),
                    )
                })
        });
        section_box(lt)
            .child(
                section_header("Flash tools", lt).child(div().ml_auto().child(
                    icon_path_button("fw-tools-again", icon::REFRESH, "Look again").on_click(
                        cx.listener(|this, _, _, cx| {
                            this.tools = None;
                            this.find_tools(cx);
                            cx.notify();
                        }),
                    ),
                )),
            )
            .children(rows)
    }

    fn log_box(&self, lt: &Lt) -> Option<impl IntoElement> {
        if self.saved.log.is_empty() && self.saved.result.is_none() && !self.writing {
            return None;
        }
        let colors = lt.colors;
        let result = self.saved.result.clone().map(|(ok, message)| {
            h_flex()
                .mx(px(16.))
                .mt(px(12.))
                .px(px(12.))
                .py(px(10.))
                .gap(px(10.))
                .rounded(px(8.))
                .bg(if ok {
                    colors.ok_tint
                } else {
                    colors.danger_tint
                })
                .text_size(lt.text(text::BODY))
                .child(
                    Icon::empty()
                        .path(if ok { icon::CHECK } else { icon::ALERT })
                        .size(px(15.))
                        .text_color(if ok { colors.ok } else { colors.danger }),
                )
                .child(div().flex_1().child(message))
        });
        Some(
            section_box(lt)
                .child(
                    section_header(if self.writing { "Writing…" } else { "Log" }, lt)
                        .when(self.writing, |h| {
                            h.child(spinner("firmware-writing", 14., colors.accent))
                        }),
                )
                .children(result)
                .child(
                    div()
                        .id("fw-log")
                        .m(px(16.))
                        .p(px(12.))
                        .max_h(px(280.))
                        .overflow_y_scroll()
                        .rounded(px(6.))
                        .bg(colors.bg)
                        .border_1()
                        .border_color(colors.border)
                        .font_family(text::NUM_FONT)
                        .text_size(lt.text(text::SMALL))
                        .text_color(colors.muted)
                        .children(self.saved.log.iter().map(|l| div().child(l.clone())))
                        .when(self.saved.log.is_empty(), |d| {
                            d.child(
                                div()
                                    .text_color(colors.faint)
                                    .child("Waiting for the tool…"),
                            )
                        }),
                ),
        )
    }
}

const STM32_URL: &str = "https://www.st.com/en/development-tools/stm32cubeprog.html";
const DFU_UTIL_URL: &str = "https://dfu-util.sourceforge.net/";
const BOOTCOMMANDER_URL: &str = "https://www.feaser.com/openblt/doku.php?id=manual:bootcommander";
const OBJCOPY_URL: &str = "https://developer.arm.com/downloads/-/arm-gnu-toolchain-downloads";

impl Render for FirmwareView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.make_inputs(window, cx);
        let lt = Lt::get(cx).clone();
        let colors = lt.colors;
        let this = cx.entity().downgrade();
        let mode = segmented(
            "fw-mode",
            vec![("Update", Mode::Update), ("Recovery", Mode::Recovery)],
            self.saved.mode,
            &lt,
            move |m, cx| {
                let _ = this.update(cx, |v, cx| v.set_mode(m, cx));
            },
        );
        let subtitle = match self.saved.mode {
            Mode::Update => {
                "Write new firmware to a running ECU. It restarts into its bootloader, so the \
                 connection drops until the write is done."
            }
            Mode::Recovery => {
                "Bring back an ECU that no longer starts. Put the board in DFU mode by hand \
                 (hold PROG while powering it); no connection is needed."
            }
        };
        let blocker = self.blocker();
        let (label, ready) = match self.saved.mode {
            Mode::Update => ("Write firmware", blocker.is_none()),
            Mode::Recovery => ("Recover ECU", blocker.is_none()),
        };
        let form = match self.saved.mode {
            Mode::Update => self.update_form(&lt, cx),
            Mode::Recovery => self.recovery_form(&lt, cx),
        };
        let action = h_flex()
            .gap(px(12.))
            .child(
                primary_button("fw-write", label)
                    .icon(Icon::empty().path(icon::DOWNLOAD))
                    .disabled(!ready)
                    .on_click(cx.listener(|this, _, window, cx| this.start(window, cx))),
            )
            .children(blocker.filter(|_| !self.writing).map(|b| {
                div()
                    .flex_1()
                    .text_size(lt.text(text::CONTROL))
                    .text_color(colors.muted)
                    .child(b)
            }));
        let left = v_flex()
            .flex_1()
            .min_w_0()
            .gap(px(18.))
            .child(
                v_flex()
                    .gap(px(6.))
                    .child(
                        h_flex()
                            .gap(px(12.))
                            .child(
                                div()
                                    .flex_1()
                                    .text_size(lt.text(text::DISPLAY))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Firmware"),
                            )
                            .child(mode),
                    )
                    .child(
                        div()
                            .text_size(lt.text(text::CONTROL))
                            .text_color(colors.muted)
                            .child(subtitle),
                    ),
            )
            .when(self.saved.mode == Mode::Update, |l| {
                l.child(warn_note(
                    "Serial updates (OpenBLT) are switched off in LibreTune: they can leave the \
                     ECU unable to start. Write over USB (DFU) here, or use the firmware \
                     project's own tool for a serial update.",
                    &lt,
                ))
            })
            .child(section_box(&lt).child(div().p(px(20.)).child(form)))
            .child(action)
            .children(self.log_box(&lt));
        let right = v_flex()
            .w(px(320.))
            .flex_shrink_0()
            .gap(px(16.))
            .child(self.tools_box(&lt, cx))
            .child(note(
                "Keep the ECU plugged in and powered until it has reconnected. If a write \
                 stops halfway, the board stays in its bootloader: Recovery writes it again.",
                &lt,
            ));
        div()
            .id("firmware-page")
            .size_full()
            .overflow_y_scroll()
            .bg(colors.bg)
            .child(
                h_flex()
                    .max_w(px(1100.))
                    .mx_auto()
                    .px(px(28.))
                    .py(px(28.))
                    .gap(px(22.))
                    .items_start()
                    .child(left)
                    .child(right),
            )
    }
}

/// A made-up finished write for the screenshots
/// (`LIBRETUNE_DEBUG_OPEN=Firmware:log`); nothing is written.
#[cfg(debug_assertions)]
impl FirmwareView {
    pub fn debug_seed(&mut self, what: &str, cx: &mut Context<Self>) {
        match what {
            "log" => {
                self.saved.file = Some("/Users/me/fome-fw/firmware/build/fome.hex".into());
                self.saved.log = [
                    "Asking the ECU to restart into its DFU bootloader…",
                    "Waiting for the STM32 bootloader on USB…",
                    "Found STM32 BOOTLOADER (0483:df11)",
                    "STM32_Programmer_CLI -c port=USB1 -w fome.hex -v -rst",
                    "Erasing memory corresponding to segment 0: sectors 2 to 11",
                    "Download in Progress: 100%",
                    "File download complete",
                    "Download verified successfully",
                    "MCU Reset",
                ]
                .map(String::from)
                .to_vec();
                self.saved.result = Some((
                    true,
                    "Firmware written. The ECU is restarting; LibreTune connects again in a \
                     few seconds."
                        .into(),
                ));
                self.read_guidance(cx);
            }
            "recovery" => self.saved.mode = Mode::Recovery,
            // Any other word is a file to pick.
            file if !file.is_empty() => {
                self.saved.file = Some(file.into());
                self.read_guidance(cx);
                self.read_companion(cx);
            }
            _ => {}
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Method, Mode, SavedFirmware};

    #[test]
    fn the_tab_keeps_its_picks_and_the_last_write() {
        let saved = SavedFirmware {
            mode: Mode::Recovery,
            method: Method::Openblt,
            file: Some("/b/rusefi.hex".into()),
            bootloader: Some("/b/openblt.bin".into()),
            log: vec!["Download verified successfully".into()],
            result: Some((true, "Done".into())),
            ..Default::default()
        };
        let back: SavedFirmware =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        assert_eq!(back, saved);
        let old: SavedFirmware = serde_json::from_str("{}").unwrap();
        assert_eq!(old.address, "");
        // The address once filled in for every file isn't taken for a typed one.
        let old: SavedFirmware = serde_json::from_str(r#"{"address":"0x08008000"}"#).unwrap();
        assert_eq!(old.address, "");
        assert!(old.full_erase);
    }
}
