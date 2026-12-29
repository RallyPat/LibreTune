//! The firmware tab (Tools › Update ECU Firmware…), at parity with main's
//! dialog, laid out like the "Firmware" board. Two modes:
//!
//! - **Update**: LibreTune asks the ECU to restart into its bootloader, then
//!   writes the file itself: through OpenBLT, the usual way, or over DFU, the
//!   chip's own USB loader. Either also works when the ECU is already in its
//!   bootloader. The backend's guidance (`get_firmware_update_guidance`) says what the file
//!   is and whether it fits the method.
//!   Above the file, the releases with a build for this board (backend
//!   `firmware_releases`; FOME and rusEFI): Download fetches one and picks
//!   its file for the method.
//! - **Recovery**: the ECU no longer starts; the board is put in DFU mode by
//!   hand and the bootloader and the application are written back.
//!
//! On the right, how the file is written: by LibreTune, and for DFU with
//! another program when the system doesn't let LibreTune open the board. The progress streams into the log as it comes
//! (`Event::FirmwareUpdateLog`); after a successful update the workspace
//! connects again (when Settings says so). Writing always asks first.

use futures::StreamExt as _;
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::{h_flex, v_flex, Disableable as _, Icon};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use libretune_backend::firmware_releases::FirmwareChoice;
use libretune_backend::firmware_update::{
    recovery_blocker, update_blocker, FirmwareCompanionSuggestion, FirmwareFlasherInfo,
    FirmwareUpdateGuidance, FirmwareUpdateResult,
};
use libretune_core::firmware_releases::{FirmwareFiles, FirmwareRelease, ReleaseKind};
use serde::{Deserialize, Serialize};

use crate::assets::icon;
use crate::bridge::BackendHandle;
use crate::look::Lt;
use crate::theme::text;
use crate::ui::motion::spinner;
use crate::ui::{
    button, divided, icon_path_button, note, primary_button, progress, section_box, section_header,
    segmented, tag, text_field, warn_note, Tone,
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
    Dfu,
    #[default]
    Openblt,
}

impl Method {
    fn name(self) -> &'static str {
        match self {
            Method::Dfu => "dfu",
            Method::Openblt => "openblt",
        }
    }

    /// The file for this method in a downloaded release.
    fn file_of(self, files: &FirmwareFiles) -> Option<String> {
        match self {
            Method::Dfu => files.dfu.as_ref(),
            Method::Openblt => files.openblt.as_ref(),
        }
        .map(|p| p.to_string_lossy().into_owned())
    }

    /// What to say when a release has none.
    fn no_file(self) -> &'static str {
        match self {
            Method::Openblt => {
                "This release has no OpenBLT update file for your board. Use DFU instead."
            }
            Method::Dfu => "This release has no file for DFU for your board. Use OpenBLT instead.",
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
    /// The method picked, where the ECU has both. (`method` was saved as DFU
    /// for everyone while OpenBLT was refused.)
    #[serde(rename = "update_method")]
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
            method: Method::Openblt,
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
    /// The firmware was written, and the user starts the ECU again.
    Written,
    /// The update failed, perhaps after the ECU was let go.
    Stopped,
}

impl EventEmitter<FirmwareEvent> for FirmwareView {}

/// What to write, as it was when Write was pressed: nothing that changes
/// while the question is open changes it.
struct Job {
    picks: SavedFirmware,
    method: Method,
    /// A `.bin`'s flash address.
    address: Option<String>,
}

pub struct FirmwareView {
    backend: BackendHandle,
    saved: SavedFirmware,
    tools: Option<FirmwareFlasherInfo>,
    guidance: Option<FirmwareUpdateGuidance>,
    companion: Option<FirmwareCompanionSuggestion>,
    /// Where the picked `.bin` says it belongs; typed when it doesn't.
    bin_address: Option<String>,
    /// The releases for the board; `None` while they are being read.
    releases: Option<Result<FirmwareChoice, String>>,
    /// The release being downloaded, and how much of it is here (0–1).
    downloading: Option<(String, f32)>,
    /// Why the last download, or the release's file, can't be used.
    release_problem: Option<String>,
    /// The picked release's files, when none is for the method in use:
    /// changing the method takes the other.
    other_method: Option<FirmwareFiles>,
    releases_read: Task<()>,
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
            releases: None,
            downloading: None,
            release_problem: None,
            other_method: None,
            releases_read: Task::ready(()),
            writing: false,
            connected: false,
            demo: false,
            address: None,
            _subs: Vec::new(),
        };
        view.find_tools(cx);
        view.read_guidance(cx);
        view.read_companion(cx);
        view.find_releases(false, cx);
        view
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
            // Another ECU may be another board.
            self.find_releases(false, cx);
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
        let asked = self.method();
        let (file, method) = (self.saved.file.clone(), asked.name().to_string());
        let about = file.clone();
        let read = self
            .backend
            .run(move |b| async move { b.get_firmware_update_guidance(file, method).await });
        cx.spawn(async move |this, cx| {
            let guidance = read.await.ok().and_then(|r| r.ok());
            let _ = this.update(cx, |this, cx| {
                // Another file was picked meanwhile, and asked about.
                if this.saved.file != about {
                    return;
                }
                this.guidance = guidance;
                // Only the answer says which methods the ECU has.
                if this.guidance.is_some() && this.method() != asked {
                    this.read_guidance(cx);
                }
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
        let about = file.clone();
        let read = self
            .backend
            .run(move |b| async move { b.suggest_firmware_companion(file).await });
        cx.spawn(async move |this, cx| {
            let companion = read.await.ok().and_then(|r| r.ok());
            let _ = this.update(cx, |this, cx| {
                if this.saved.file.as_deref() != Some(&*about) {
                    return;
                }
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
        self.release_problem = None;
        self.read_guidance(cx);
        self.swap_file(cx);
        cx.notify();
    }

    /// A downloaded release has a file for each method: take the one for
    /// the method in use.
    fn swap_file(&mut self, cx: &mut Context<Self>) {
        if let Some(files) = self.other_method.take() {
            return self.use_files(&files, cx);
        }
        let Some(file) = self.saved.file.clone() else {
            return;
        };
        let was = file.clone();
        let read = self
            .backend
            .run(move |b| async move { b.downloaded_with(file.as_ref()) });
        cx.spawn(async move |this, cx| {
            let Ok(Some(files)) = read.await else { return };
            let _ = this.update(cx, |this, cx| {
                if this.saved.file.as_deref() == Some(&*was) {
                    this.use_files(&files, cx);
                }
            });
        })
        .detach();
    }

    /// Pick a downloaded release's file for the method in use.
    fn use_files(&mut self, files: &FirmwareFiles, cx: &mut Context<Self>) {
        let method = self.method();
        self.saved.file = method.file_of(files);
        let none = self.saved.file.is_none();
        self.release_problem = none.then(|| method.no_file().into());
        self.other_method = none.then(|| files.clone());
        self.read_guidance(cx);
        self.read_companion(cx);
        cx.notify();
    }

    /// Read the releases for the ECU's board; `again` asks GitHub anew.
    fn find_releases(&mut self, again: bool, cx: &mut Context<Self>) {
        self.releases = None;
        let read = self
            .backend
            .run(move |b| async move { b.firmware_releases(again).await });
        self.releases_read = cx.spawn(async move |this, cx| {
            let releases = match read.await {
                Ok(r) => r.map_err(|e| e.to_string()),
                Err(e) => Err(e),
            };
            let _ = this.update(cx, |this, cx| {
                this.releases = Some(releases);
                cx.notify();
            });
        });
    }

    fn download(&mut self, tag: String, cx: &mut Context<Self>) {
        if self.downloading.is_some() || self.writing {
            return;
        }
        self.downloading = Some((tag.clone(), 0.));
        self.release_problem = None;
        let picked = self.saved.file.clone();
        cx.notify();
        let (tell, mut heard) = futures::channel::mpsc::unbounded();
        let wanted = tag.clone();
        let run = self.backend.run(move |b| async move {
            // A word per percent, not per packet.
            let last = std::sync::atomic::AtomicU32::new(0);
            b.download_firmware(wanted, |f| {
                let percent = (f * 100.) as u32;
                if last.swap(percent, std::sync::atomic::Ordering::Relaxed) != percent {
                    let _ = tell.unbounded_send(f);
                }
            })
            .await
        });
        cx.spawn(async move |this, cx| {
            while let Some(f) = heard.next().await {
                let _ = this.update(cx, |this, cx| {
                    if let Some((_, here)) = &mut this.downloading {
                        *here = f;
                    }
                    cx.notify();
                });
            }
            let done = run.await;
            let _ = this.update(cx, |this, cx| {
                this.downloading = None;
                match done {
                    Ok(Ok(files)) => {
                        if let Some(Ok(FirmwareChoice::Releases { downloaded, .. })) =
                            &mut this.releases
                        {
                            downloaded.retain(|(t, _)| *t != tag);
                            downloaded.push((tag, files.clone()));
                        }
                        // Not over a file picked meanwhile: Use takes it.
                        if this.saved.file == picked {
                            this.use_files(&files, cx);
                        }
                    }
                    Ok(Err(e)) => this.release_problem = Some(e.to_string()),
                    Err(e) => this.release_problem = Some(e),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The downloaded release the picked file is from.
    fn picked_release(&self) -> Option<&FirmwareRelease> {
        let Some(Ok(FirmwareChoice::Releases {
            found, downloaded, ..
        })) = &self.releases
        else {
            return None;
        };
        let file = std::path::Path::new(self.saved.file.as_deref()?);
        let (tag, _) = downloaded.iter().find(|(_, files)| {
            [&files.openblt, &files.dfu]
                .into_iter()
                .flatten()
                .any(|f| f == file)
        })?;
        found.releases.iter().find(|r| r.tag == *tag)
    }

    /// The picked file, as it is shown. A download's path is long and says
    /// little, so it goes by its release.
    fn shown_file(&self) -> Option<String> {
        let file = self.saved.file.as_deref()?;
        let name = std::path::Path::new(file).file_name();
        Some(match (self.picked_release(), name) {
            (Some(r), Some(name)) => format!("{} from {}", name.to_string_lossy(), r.name),
            _ => file.to_string(),
        })
    }

    /// The method in use: the one picked, or the only one the ECU has.
    fn method(&self) -> Method {
        match &self.guidance {
            Some(g) if !g.openblt_available => Method::Dfu,
            Some(g) if !g.dfu_available => Method::Openblt,
            _ => self.saved.method,
        }
    }

    pub fn is_writing(&self) -> bool {
        self.writing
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
                    this.release_problem = None;
                    this.other_method = None;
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
        // It picks its file when it is done.
        if self.downloading.is_some() {
            return Some("Wait for the download to finish.".into());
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
                    self.saved.file.as_deref(),
                    self.method().name(),
                    Some(guidance),
                    self.flash_address(),
                )
            }
            Mode::Recovery => recovery_blocker(
                self.saved.bootloader.as_deref(),
                self.saved.file.as_deref(),
                self.flash_address(),
            ),
        }
    }

    /// Ask, then write.
    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocker().is_some() {
            return;
        }
        let job = Job {
            picks: self.saved.clone(),
            method: self.method(),
            address: self.is_bin().then(|| self.flash_address().to_string()),
        };
        let (title, detail, yes) = match self.saved.mode {
            Mode::Update => (
                "Write the new firmware to the ECU?",
                "Switch the engine off first. The ECU restarts into its bootloader and the \
                 connection drops. Keep it plugged in and powered until it has reconnected.",
                "Write firmware",
            ),
            Mode::Recovery => (
                "Write the bootloader and the application?",
                "The board must be in DFU mode. Keep it plugged in and powered until the \
                 write has finished.",
                "Recover ECU",
            ),
        };
        let file = self.shown_file().unwrap_or_default();
        let answer = window.prompt(
            PromptLevel::Warning,
            title,
            Some(&format!("{file}\n\n{detail}")),
            &[yes, "Cancel"],
            cx,
        );
        cx.spawn(async move |this, cx| {
            if answer.await != Ok(0) {
                return;
            }
            let _ = this.update(cx, |this, cx| this.write(job, cx));
        })
        .detach();
    }

    fn write(&mut self, job: Job, cx: &mut Context<Self>) {
        // The question can be open in two windows.
        if self.writing {
            return;
        }
        self.writing = true;
        self.saved.log.clear();
        self.saved.result = None;
        cx.notify();
        let Job {
            picks: s,
            method,
            address,
        } = job;
        let run = self.backend.run(move |b| async move {
            match s.mode {
                Mode::Update => {
                    b.update_ecu_firmware(s.file.unwrap_or_default(), method.name().into(), address)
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
                        if r.success {
                            cx.emit(if r.should_reconnect {
                                FirmwareEvent::Reconnect
                            } else {
                                FirmwareEvent::Written
                            });
                        }
                    }
                    Err(e) => {
                        this.saved.result = Some((false, e));
                        cx.emit(FirmwareEvent::Stopped);
                    }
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
                    vec![("OpenBLT", Method::Openblt), ("DFU", Method::Dfu)],
                    self.method(),
                    lt,
                    move |m, cx| {
                        let _ = this.update(cx, |v, cx| v.set_method(m, cx));
                    },
                )),
                Some(
                    match self.method() {
                        Method::Openblt => "The usual way. The ECU's bootloader stays.",
                        Method::Dfu => {
                            "The chip's own USB loader. It works on any board, also with a \
                             broken bootloader."
                        }
                    }
                    .into(),
                ),
                lt,
            ));
        }
        form = form.child(self.releases_field(lt, cx));
        form = form.child(Self::field(
            "Firmware file",
            self.file_row("fw-file", self.shown_file().as_deref(), false, lt, cx),
            Some(g.suggested_file_hint.clone().into()),
            lt,
        ));
        if let Some(problem) = &g.problem {
            form = form.child(warn_note(problem.clone(), lt));
        } else if let Some(c) = &self.companion {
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
        if !self.connected && !self.demo {
            form = form.child(note(
                match self.method() {
                    Method::Openblt => {
                        "Not connected. LibreTune looks for an ECU already in its OpenBLT \
                         bootloader, where an update that stopped halfway leaves it. If the ECU \
                         runs, connect first."
                    }
                    Method::Dfu => {
                        "Not connected. LibreTune looks for a board already in DFU mode. If the \
                         ECU runs, connect first; if it doesn't, hold PROG while powering it."
                    }
                },
                lt,
            ));
        }
        if self.method() == Method::Dfu {
            form = form.children(self.address_field(lt));
        }
        form
    }

    /// The releases with a build for the ECU's board, newest first.
    fn releases_field(&self, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let colors = lt.colors;
        let again = |label: &'static str, cx: &mut Context<Self>| {
            button("fw-releases-again", label)
                .icon(Icon::empty().path(icon::REFRESH))
                .disabled(self.downloading.is_some())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.find_releases(true, cx);
                    cx.notify();
                }))
        };
        let (build, from_ecu, found, downloaded, page) = match &self.releases {
            None => {
                return Self::field(
                    "Releases",
                    h_flex()
                        .gap(px(8.))
                        .text_size(lt.text(text::CONTROL))
                        .text_color(colors.muted)
                        .child(spinner("fw-releases", 14., colors.accent))
                        .child("Looking for firmware for your board…"),
                    None,
                    lt,
                )
            }
            Some(Err(e)) => {
                return Self::field(
                    "Releases",
                    v_flex()
                        .gap(px(8.))
                        .child(warn_note(e.clone(), lt))
                        .child(h_flex().child(again("Try again", cx))),
                    None,
                    lt,
                )
            }
            Some(Ok(FirmwareChoice::NoList(why))) => {
                return Self::field("Releases", note(why.clone(), lt), None, lt)
            }
            Some(Ok(FirmwareChoice::Releases {
                build,
                from_ecu,
                found,
                downloaded,
                page,
            })) => (build, *from_ecu, found, downloaded, page.clone()),
        };
        let picked = self.picked_release().map(|r| r.tag.as_str());
        let rows = found.releases.iter().enumerate().map(|(i, r)| {
            let here = downloaded.iter().find(|(t, _)| *t == r.tag);
            let coming = self.downloading.as_ref().filter(|(t, _)| *t == r.tag);
            let notes = r.page.clone();
            let action: AnyElement = if picked == Some(r.tag.as_str()) {
                h_flex()
                    .h(px(32.))
                    .px(px(8.))
                    .gap(px(6.))
                    .text_size(lt.text(text::CONTROL))
                    .text_color(colors.ok)
                    .child(Icon::empty().path(icon::CHECK).size(px(15.)))
                    .child("Chosen")
                    .into_any_element()
            } else if let Some((_, files)) = here {
                let files = files.clone();
                button(("fw-use", i), "Use")
                    .icon(Icon::empty().path(icon::CHECK))
                    .disabled(self.writing || self.downloading.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| this.use_files(&files, cx)))
                    .into_any_element()
            } else {
                let release = r.tag.clone();
                button(("fw-download", i), "Download")
                    .icon(Icon::empty().path(icon::DOWNLOAD))
                    .disabled(self.writing || self.downloading.is_some())
                    .on_click(cx.listener(move |this, _, _, cx| this.download(release.clone(), cx)))
                    .into_any_element()
            };
            let row = v_flex()
                .px(px(12.))
                .py(px(8.))
                .gap(px(8.))
                .child(
                    h_flex()
                        .gap(px(8.))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .gap(px(2.))
                                .child(
                                    h_flex()
                                        .gap(px(8.))
                                        .child(
                                            div()
                                                .min_w_0()
                                                .truncate()
                                                .text_size(lt.text(text::ROW))
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(r.name.clone()),
                                        )
                                        .children(match r.kind {
                                            ReleaseKind::Stable => None,
                                            // rusEFI's say it in the name.
                                            _ if r.name.starts_with("Nightly") => None,
                                            ReleaseKind::PreRelease => {
                                                Some(tag("Pre-release", Tone::Warn, lt))
                                            }
                                            ReleaseKind::Nightly => {
                                                Some(tag("Nightly", Tone::Neutral, lt))
                                            }
                                        })
                                        .when(r.current, |d| {
                                            let says = if from_ecu {
                                                "On your ECU"
                                            } else {
                                                "Your project's"
                                            };
                                            d.child(tag(says, Tone::Accent, lt))
                                        }),
                                )
                                .child(
                                    div()
                                        .font_family(text::NUM_FONT)
                                        .text_size(lt.text(text::SMALL))
                                        .text_color(colors.faint)
                                        .child(about(r)),
                                ),
                        )
                        .child(
                            icon_path_button(("fw-notes", i), icon::EXTERNAL, "Release notes")
                                .on_click(move |_, _, cx| cx.open_url(&notes)),
                        )
                        // One width, so the rows line up.
                        .child(h_flex().w(px(116.)).justify_end().child(action)),
                )
                .children(coming.map(|(_, f)| progress(*f, true, lt)));
            divided(i, row, lt)
        });
        let list = div()
            .id("fw-releases-list")
            .max_h(px(290.))
            .overflow_y_scroll()
            .rounded(px(8.))
            .border_1()
            .border_color(colors.border)
            .children(rows);
        let body = v_flex()
            .gap(px(8.))
            .children(found.newest_without.as_ref().map(|newest| {
                note(
                    format!(
                        "{newest}, the newest, has no build for a {}.",
                        build.board_name()
                    ),
                    lt,
                )
            }))
            .map(|b| {
                if found.releases.is_empty() {
                    b.child(note(
                        format!(
                            "No recent {} release has a build for the {} board.",
                            build.project.name(),
                            build.board
                        ),
                        lt,
                    ))
                } else {
                    b.child(list)
                }
            })
            .children(self.release_problem.clone().map(|p| warn_note(p, lt)))
            .child(
                h_flex().gap(px(8.)).child(again("Check again", cx)).child(
                    button("fw-all-releases", "All releases")
                        .icon(Icon::empty().path(icon::EXTERNAL))
                        .on_click(move |_, _, cx| cx.open_url(&page)),
                ),
            );
        let whose = if from_ecu {
            "the connected ECU"
        } else {
            "your project's definition"
        };
        Self::field(
            "Releases",
            body,
            Some(
                format!(
                    "Builds for the {} only, the board {whose} names.",
                    build.board_name()
                )
                .into(),
            ),
            lt,
        )
    }

    fn recovery_form(&self, lt: &Lt, cx: &mut Context<Self>) -> Div {
        let mut form = v_flex()
            .gap(px(16.))
            .child(note(
                "Recovery writes the bootloader and the application. A file that holds both, \
                 such as FOME's fome.bin, needs no bootloader file.",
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
                .label("Erase the whole chip first (the tune on the ECU goes too)")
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
        let openblt = self.saved.mode == Mode::Update && self.method() == Method::Openblt;
        let name = if openblt { "OpenBLT" } else { "DFU" };
        let mut list = vec![(name, Some("Built into LibreTune".to_string()), "")];
        if !openblt {
            let cube = t.and_then(|t| t.stm32_programmer_cli.clone());
            // Its driver is what Windows needs to open a board in DFU mode.
            if cube.is_some() || cfg!(windows) {
                list.push(("STM32CubeProgrammer", cube, STM32_URL));
            }
            if let Some(found) = t.and_then(|t| t.dfu_util.clone()) {
                list.push(("dfu-util", Some(found), ""));
            }
        }
        let more = (list.len() > 1).then_some(if cfg!(windows) {
            "Windows may need the driver that STM32CubeProgrammer installs. The program itself \
             is used only if LibreTune can't open the board."
        } else {
            "The other programs are used only if LibreTune can't open the board."
        });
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
            .children(more.map(|m| {
                div()
                    .px(px(16.))
                    .py(px(10.))
                    .border_t_1()
                    .border_color(colors.border)
                    .text_size(lt.text(text::SMALL))
                    .text_color(colors.muted)
                    .child(m)
            }))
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
                .child(div().flex_1().min_w_0().child(message))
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

/// A release's date and the size of its download: "20 Dec 2026 · 19 MB".
fn about(r: &FirmwareRelease) -> String {
    let mb = (r.bundle.size as f64 / 1e6).max(1.);
    format!("{} · {mb:.0} MB", r.date.format("%-d %b %Y"))
}

/// What a finished DFU update says, for the screenshots' made-up one.
const DFU_DONE: &str = "Firmware update complete. Power-cycle the ECU, then reconnect and verify \
                        the new firmware version.";
const STM32_URL: &str = "https://www.st.com/en/development-tools/stm32cubeprog.html";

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
            .child(section_box(&lt).child(div().p(px(20.)).child(form)))
            .child(action)
            .children(self.log_box(&lt));
        let right = v_flex()
            .w(px(320.))
            .flex_shrink_0()
            .gap(px(16.))
            .child(self.tools_box(&lt, cx))
            .child(note(
                if self.saved.mode == Mode::Update && self.method() == Method::Openblt {
                    "Keep the ECU plugged in and powered until it has reconnected. If a write \
                     stops halfway, the ECU stays in its bootloader: write it again."
                } else {
                    "Keep the ECU plugged in and powered until the write has finished. If it \
                     stops halfway, write it again; if the board lost its power, hold PROG \
                     while powering it first."
                },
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
    /// Made-up releases, one of them on its way (`Firmware:releases`).
    fn debug_releases(&mut self) {
        use libretune_core::firmware_releases::{BoardReleases, Bundle, FirmwareBuild};
        let release =
            |tag: &str, name: &str, date: (i32, u32, u32), kind, current| FirmwareRelease {
                tag: tag.into(),
                name: name.into(),
                date: chrono::NaiveDate::from_ymd_opt(date.0, date.1, date.2).unwrap_or_default(),
                kind,
                page: "https://example.invalid".into(),
                bundle: Bundle {
                    url: String::new(),
                    size: 19_200_000,
                    sha256: None,
                },
                current,
            };
        let files = FirmwareFiles {
            definition: "/made-up/fome_proteus_f4.ini".into(),
            openblt: Some("/made-up/fome_update.srec".into()),
            dfu: Some("/made-up/fome.bin".into()),
        };
        self.releases_read = Task::ready(());
        self.saved.file = Method::Openblt.file_of(&files);
        self.downloading = Some(("release_251103_01".into(), 0.4));
        self.releases = Some(Ok(FirmwareChoice::Releases {
            build: FirmwareBuild::read("rusEFI (FOME) .2026.06.03.proteus_f4.1")
                .unwrap_or_else(|e| panic!("{e}")),
            from_ecu: true,
            found: BoardReleases {
                releases: vec![
                    release(
                        "release_261210_02",
                        "December 2026 Release",
                        (2026, 12, 20),
                        ReleaseKind::PreRelease,
                        false,
                    ),
                    release(
                        "release_260501_02",
                        "May 2026 Release Patch 1",
                        (2026, 6, 4),
                        ReleaseKind::Stable,
                        true,
                    ),
                    release(
                        "release_251103_01",
                        "November 2025 Release!",
                        (2025, 11, 3),
                        ReleaseKind::PreRelease,
                        false,
                    ),
                    release(
                        "release_250220_04",
                        "February 2025 Release!",
                        (2025, 2, 20),
                        ReleaseKind::Stable,
                        false,
                    ),
                ],
                newest_without: None,
            },
            downloaded: vec![("release_261210_02".into(), files)],
            page: "https://example.invalid".into(),
        }));
    }

    pub fn debug_seed(&mut self, what: &str, cx: &mut Context<Self>) {
        match what {
            "log" => {
                self.saved.file = Some("/Users/me/Downloads/fome_update.srec".into());
                self.saved.log = [
                    "Preparing firmware update…",
                    "Sending cmd_openblt to ECU…",
                    "Waiting for the OpenBLT bootloader…",
                    "Found the bootloader on /dev/cu.usbmodem1401. Writing 696 kB at 0x08008000…",
                    "Erasing: 50%",
                    "Erasing: 100%",
                    "Writing: 50%",
                    "Writing: 100%",
                    "Firmware update complete. The ECU is starting its new firmware.",
                ]
                .map(String::from)
                .to_vec();
                self.saved.result = Some((
                    true,
                    "Firmware update complete. The ECU is starting its new firmware.".into(),
                ));
                // The file is made up too, so the guidance isn't asked about it.
            }
            "recovery" => self.saved.mode = Mode::Recovery,
            "releases" => self.debug_releases(),
            "dfu" => self.set_method(Method::Dfu, cx),
            // "Firmware:dfulog" with a made-up finished DFU write.
            "dfulog" => {
                self.saved.method = Method::Dfu;
                self.saved.file = Some("/Users/me/Downloads/fome.hex".into());
                self.read_guidance(cx);
                self.saved.log = [
                    "Preparing firmware update…",
                    "Sending cmd_dfu to ECU…",
                    "Waiting for the board in DFU mode…",
                    "Found the board. Writing 728 kB at 0x08000000…",
                    "Erasing: 100%",
                    "Writing: 100%",
                    "Checking: 100%",
                    DFU_DONE,
                ]
                .map(String::from)
                .to_vec();
                self.saved.result = Some((true, DFU_DONE.into()));
            }
            // "Firmware:get=<tag>" downloads that release for real.
            get if get.starts_with("get=") => self.download(get[4..].into(), cx),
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
    use libretune_core::firmware_releases::FirmwareFiles;

    #[test]
    fn each_method_takes_its_own_file_of_a_release() {
        let files = FirmwareFiles {
            definition: "a.ini".into(),
            openblt: Some("fome_update.srec".into()),
            dfu: None,
        };
        assert_eq!(
            Method::Openblt.file_of(&files).as_deref(),
            Some("fome_update.srec")
        );
        assert_eq!(Method::Dfu.file_of(&files), None);
        assert!(Method::Dfu.no_file().contains("Use OpenBLT"));
    }

    #[test]
    fn the_tab_keeps_its_picks_and_the_last_write() {
        let saved = SavedFirmware {
            mode: Mode::Recovery,
            method: Method::Dfu,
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
        // Nor is the method everyone was left with.
        let old: SavedFirmware = serde_json::from_str(r#"{"method":"dfu"}"#).unwrap();
        assert_eq!(old.method, Method::Openblt);
    }
}
