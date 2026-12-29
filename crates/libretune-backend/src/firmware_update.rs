//! ECU firmware update, and DFU recovery. OpenBLT updates are written by
//! LibreTune itself (`openblt_update`), and so is DFU (`dfu_update`); there
//! STM32CubeProgrammer or dfu-util steps in when the system doesn't let
//! LibreTune open the board.

use crate::dfu_update::{load_dfu_image, DfuFile};
use crate::dfu_usb::{DfuPorts, SystemDfu};
use crate::events::Event;
use crate::openblt_update::{load_image, openblt_available, SystemPorts};
use crate::{Backend, BackendResult};
use libretune_core::firmware_image::{bin_start_address, FLASH_START, HEADER_LEN};
use serde::Serialize;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareFlasherInfo {
    pub stm32_programmer_cli: Option<String>,
    pub dfu_util: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareUpdateResult {
    pub success: bool,
    pub log: Vec<String>,
    pub message: String,
    pub should_reconnect: bool,
}

/// Add a line to the update's log and send it to the frontend as it happens.
pub(crate) fn push_log(session: &Backend, log: &mut Vec<String>, line: impl Into<String>) {
    let line = line.into();
    session.host.emit(Event::FirmwareUpdateLog(line.clone()));
    log.push(line);
}

fn path_search_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(path) = std::env::var("PATH") {
        dirs.extend(std::env::split_paths(&path));
    }
    #[cfg(windows)]
    if let Some(user_path) = windows_user_path_from_registry() {
        dirs.extend(std::env::split_paths(&user_path));
    }
    dirs
}

#[cfg(windows)]
fn windows_user_path_from_registry() -> Option<std::ffi::OsString> {
    let output = Command::new("reg")
        .args(["query", r"HKCU\Environment", "/v", "Path"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    for line in text.lines() {
        let value = if let Some((_, rest)) = line.split_once("REG_EXPAND_SZ") {
            expand_windows_env_path(rest.trim())
        } else if let Some((_, rest)) = line.split_once("REG_SZ") {
            rest.trim().to_string()
        } else {
            continue;
        };
        if !value.is_empty() {
            return Some(std::ffi::OsString::from(value));
        }
    }
    None
}

#[cfg(windows)]
fn expand_windows_env_path(path: &str) -> String {
    let mut out = path.to_string();
    if let Ok(profile) = std::env::var("USERPROFILE") {
        out = out.replace("%USERPROFILE%", &profile);
    }
    if let Ok(appdata) = std::env::var("LOCALAPPDATA") {
        out = out.replace("%LOCALAPPDATA%", &appdata);
    }
    out
}

fn find_on_path(name: &str) -> Option<PathBuf> {
    path_search_dirs().into_iter().find_map(|dir| {
        let candidate = dir.join(name);
        candidate.is_file().then_some(candidate)
    })
}

#[cfg(windows)]
fn find_via_where(name: &str) -> Option<PathBuf> {
    let output = Command::new("where.exe")
        .arg(name)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = stdout.lines().next()?.trim();
    if line.is_empty() {
        return None;
    }
    let path = PathBuf::from(line);
    path.is_file().then_some(path)
}

#[cfg(not(windows))]
fn find_via_where(_name: &str) -> Option<PathBuf> {
    None
}

/// Resolve a flash tool: PATH first, then known install dirs, then `tools/` next to the app.
/// Tests point tool lookup at a folder of fake tools, and only there, so a
/// test never runs a real flasher (or finds one installed on the machine).
#[cfg(test)]
static TOOL_DIR_FOR_TEST: std::sync::Mutex<Option<PathBuf>> = std::sync::Mutex::new(None);

fn resolve_tool(candidates: &[&str], extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(dir) = TOOL_DIR_FOR_TEST
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
    {
        return candidates.iter().map(|n| dir.join(n)).find(|p| p.is_file());
    }

    for name in candidates {
        if let Some(found) = find_on_path(name) {
            return Some(found);
        }
    }

    for dir in extra_dirs {
        for name in candidates {
            let candidate = dir.join(name);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }

    if let Ok(exe) = std::env::current_exe() {
        if let Some(exe_dir) = exe.parent() {
            for sub in ["tools", "bin", "resources/tools"] {
                let dir = exe_dir.join(sub);
                for name in candidates {
                    let candidate = dir.join(name);
                    if candidate.is_file() {
                        return Some(candidate);
                    }
                }
            }
        }
    }

    for name in candidates {
        if let Some(found) = find_via_where(name) {
            return Some(found);
        }
    }

    None
}

#[cfg(windows)]
fn stm32_programmer_search_dirs() -> Vec<PathBuf> {
    let mut dirs = vec![
        PathBuf::from(r"C:\Program Files\STMicroelectronics\STM32Cube\STM32CubeProgrammer\bin"),
        PathBuf::from(
            r"C:\Program Files (x86)\STMicroelectronics\STM32Cube\STM32CubeProgrammer\bin",
        ),
    ];
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        dirs.push(
            PathBuf::from(local)
                .join("Programs")
                .join("STMicroelectronics")
                .join("STM32Cube")
                .join("STM32CubeProgrammer")
                .join("bin"),
        );
    }
    dirs
}

#[cfg(not(windows))]
fn stm32_programmer_search_dirs() -> Vec<PathBuf> {
    vec![
        PathBuf::from("/usr/local/STMicroelectronics/STM32Cube/STM32CubeProgrammer/bin"),
        PathBuf::from("/opt/stm32cubeprog/bin"),
    ]
}

#[cfg(windows)]
fn dfu_util_search_dirs() -> Vec<PathBuf> {
    vec![
        PathBuf::from(r"C:\Program Files\dfu-util"),
        PathBuf::from(r"C:\Program Files (x86)\dfu-util"),
    ]
}

#[cfg(not(windows))]
fn dfu_util_search_dirs() -> Vec<PathBuf> {
    vec![
        PathBuf::from("/usr/local/bin"),
        PathBuf::from("/opt/homebrew/bin"),
    ]
}

#[cfg(windows)]
fn find_stm32_programmer_cli() -> Option<PathBuf> {
    resolve_tool(
        &["STM32_Programmer_CLI.exe", "STM32_Programmer_CLI"],
        &stm32_programmer_search_dirs(),
    )
}

#[cfg(not(windows))]
fn find_stm32_programmer_cli() -> Option<PathBuf> {
    resolve_tool(&["STM32_Programmer_CLI"], &stm32_programmer_search_dirs())
}

fn find_dfu_util() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        resolve_tool(&["dfu-util.exe", "dfu-util"], &dfu_util_search_dirs())
    }
    #[cfg(not(windows))]
    {
        resolve_tool(&["dfu-util"], &dfu_util_search_dirs())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareCompanionSuggestion {
    pub companion_path: Option<String>,
    pub companion_kind: String,
    pub message: String,
    /// Where a raw `.bin` was built to start ("0x08008000"), when the file
    /// says; the flash address needn't be typed then.
    pub bin_address: Option<String>,
}

fn ini_prefer_prefix(signature: Option<&str>) -> Option<String> {
    let s = signature?.to_ascii_lowercase();
    if s.contains("epicefi") || s.contains("epicecu") {
        Some("epicefi".into())
    } else if s.contains("rusefi") {
        Some("rusefi".into())
    } else if s.contains("speeduino") {
        Some("speeduino".into())
    } else if s.contains("fome") {
        Some("fome".into())
    } else {
        None
    }
}

async fn current_ini_prefer_prefix(state: &Backend) -> Option<String> {
    let def = state.definition.lock().await;
    def.as_ref()
        .and_then(|d| ini_prefer_prefix(Some(d.signature.as_str())))
}

/// INI sitting next to a `.bin` / `.hex` in a firmware bundle.
fn find_bundled_ini(firmware: &Path, prefer: Option<&str>) -> Option<PathBuf> {
    let dir = firmware.parent()?;
    let stem = firmware.file_stem()?.to_string_lossy().to_ascii_lowercase();
    let mut inis: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("ini"))
        })
        .collect();
    if inis.is_empty() {
        return None;
    }
    inis.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    let name = |p: &Path| {
        p.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
    };
    if let Some(p) = inis.iter().find(|p| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(&stem))
    }) {
        return Some(p.clone());
    }
    if let Some(pref) = prefer {
        if let Some(p) = inis.iter().find(|p| name(p).starts_with(pref)) {
            return Some(p.clone());
        }
    }
    inis.into_iter().next()
}

pub(crate) async fn install_bundled_ini(state: &Backend, firmware: &Path, log: &mut Vec<String>) {
    let prefer = current_ini_prefer_prefix(state).await;
    let Some(ini) = find_bundled_ini(firmware, prefer.as_deref()) else {
        return;
    };
    let name = ini
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| ini.display().to_string());
    match state
        .update_project_ini(ini.to_string_lossy().into_owned(), false)
        .await
    {
        Ok(()) => push_log(
            state,
            log,
            format!("Copied {name} from the firmware folder into the project."),
        ),
        Err(e) => push_log(
            state,
            log,
            format!("Could not install bundled INI {name}: {e}"),
        ),
    }
}

pub(crate) fn resolve_bootloader_command(
    def: &libretune_core::ini::EcuDefinition,
    method: &str,
) -> Result<String, String> {
    match method {
        "dfu" => def
            .controller_commands
            .keys()
            .find(|k| k.eq_ignore_ascii_case("cmd_dfu"))
            .cloned()
            .ok_or_else(|| "This INI has no cmd_dfu controller command".to_string()),
        "openblt" => def
            .controller_commands
            .keys()
            .find(|k| k.eq_ignore_ascii_case("cmd_openblt"))
            .cloned()
            .ok_or_else(|| "This INI has no cmd_openblt controller command".to_string()),
        other => Err(format!("Unknown firmware update method: {}", other)),
    }
}

/// Run a synchronous flash step on a blocking worker.
///
/// The external flashers (`STM32_Programmer_CLI`, `dfu-util`) are driven with `std::process::Command::output()`,
/// which parks the calling thread for the whole multi-minute flash. Called
/// straight from an `async` Tauri command that parks a tokio worker thread;
/// work-stealing migrates queued tasks off it, but the runtime loses a worker
/// for the duration. Hand each step to `spawn_blocking` instead, where parking
/// is what the pool is for.
pub(crate) async fn blocking_flash_step<T, F>(step: F) -> Result<T, String>
where
    F: FnOnce() -> Result<T, String> + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(step)
        .await
        .map_err(|e| format!("Firmware tool task failed: {e}"))?
}

fn run_command_capture(tool: &Path, args: &[&str]) -> Result<(bool, String), String> {
    let output = Command::new(tool)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("Failed to run {}: {}", tool.display(), e))?;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let combined = format!("{}{}", stdout, stderr);
    Ok((output.status.success(), combined))
}

fn detect_stm32_usb_port(cli: &Path) -> Option<String> {
    let (_, listing) = run_command_capture(cli, &["-l"]).ok()?;
    for line in listing.lines() {
        let trimmed = line.trim();
        if trimmed.contains("USB") && trimmed.contains(':') {
            if let Some(port) = trimmed.split(':').nth(1).map(str::trim) {
                if port.starts_with("USB") {
                    return Some(port.to_string());
                }
            }
        }
        if trimmed.starts_with("USB") && trimmed.len() <= 8 {
            return Some(trimmed.to_string());
        }
    }
    None
}

pub(crate) fn firmware_extension(path: &Path) -> String {
    path.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn parse_flash_address(value: Option<&str>) -> Result<Option<u32>, String> {
    let Some(raw) = value.map(str::trim).filter(|s| !s.is_empty()) else {
        return Ok(None);
    };
    let normalized = raw.strip_prefix("0x").unwrap_or(raw);
    u32::from_str_radix(normalized, 16)
        .map(Some)
        .map_err(|_| format!("Invalid flash address: {}", raw))
}

/// The address a raw `.bin` was built for, read from the file itself.
fn read_bin_address(path: &Path) -> Option<u32> {
    let mut header = Vec::with_capacity(HEADER_LEN);
    std::fs::File::open(path)
        .ok()?
        .take(HEADER_LEN as u64)
        .read_to_end(&mut header)
        .ok()?;
    bin_start_address(&header)
}

/// Where to write a raw `.bin`: the address the file was built for, or the
/// one `typed` when the file doesn't say. The two disagreeing is refused, as
/// the ECU wouldn't start.
pub(crate) fn resolve_bin_address(path: &Path, typed: Option<&str>) -> Result<u32, String> {
    let typed = parse_flash_address(typed)?;
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    match (read_bin_address(path), typed) {
        (Some(built_for), Some(typed)) if typed != built_for => Err(format!(
            "{name} is built to start at 0x{built_for:08X}, not 0x{typed:08X}. Written there, \
             the ECU would not start."
        )),
        (Some(address), _) | (None, Some(address)) => Ok(address),
        (None, None) => Err(format!(
            "LibreTune can't read from {name} where it belongs. Use the .hex file, or give the \
             flash address."
        )),
    }
}

fn stm32_programmer_port(cli: &Path) -> String {
    detect_stm32_usb_port(cli).unwrap_or_else(|| "USB1".to_string())
}

fn stm32_full_chip_erase(cli: &Path, port: &str) -> Result<String, String> {
    let port_arg = format!("port={}", port);
    let args = ["-c", port_arg.as_str(), "-e", "all"];
    let (ok, output) = run_command_capture(cli, &args)?;
    if ok {
        Ok(output)
    } else {
        Err(format!(
            "Full chip erase failed (port={}):\n{}",
            port, output
        ))
    }
}

/// Write `files` in one go; each comes with its address when it is a raw
/// `.bin`, which carries none.
fn flash_with_stm32_programmer(cli: &Path, files: &[DfuFile]) -> Result<String, String> {
    let port = stm32_programmer_port(cli);
    let mut args = vec!["-c".to_string(), format!("port={port}")];
    for (path, address) in files {
        let path = path
            .to_str()
            .ok_or_else(|| "Invalid firmware path".to_string())?;
        args.extend(["-w".to_string(), path.to_string()]);
        args.extend(address.map(|a| format!("0x{a:08X}")));
    }
    args.extend(["-v".to_string(), "-s".to_string()]);
    let args: Vec<&str> = args.iter().map(String::as_str).collect();

    let (ok, output) = run_command_capture(cli, &args)?;
    if ok {
        Ok(output)
    } else {
        Err(format!(
            "STM32_Programmer_CLI failed (port={port}):\n{output}"
        ))
    }
}

/// Write `files` with another program, as LibreTune can't open the board:
/// `why` is what to tell the user when there is none to do it.
pub(crate) async fn flash_with_tool(
    session: &Backend,
    log: &mut Vec<String>,
    files: Vec<DfuFile>,
    erase_all: bool,
    why: String,
) -> Result<(), String> {
    // It reads .bin and .dfu files, one at a time.
    let one = match files.as_slice() {
        [(path, address)] if !erase_all => {
            let ext = firmware_extension(path);
            matches!(ext.as_str(), "bin" | "dfu").then(|| (path.clone(), *address))
        }
        _ => None,
    };
    let (cli, dfu_util) =
        blocking_flash_step(|| Ok((find_stm32_programmer_cli(), find_dfu_util()))).await?;
    let output = if let Some(cli) = cli {
        push_log(
            session,
            log,
            format!("{why} Using {} instead…", cli.display()),
        );
        if erase_all {
            push_log(session, log, "Erasing the whole chip…");
        }
        blocking_flash_step(move || {
            let erased = if erase_all {
                stm32_full_chip_erase(&cli, &stm32_programmer_port(&cli))?
            } else {
                String::new()
            };
            Ok(erased + &flash_with_stm32_programmer(&cli, &files)?)
        })
        .await?
    } else if let Some((tool, (path, address))) = dfu_util.zip(one) {
        push_log(
            session,
            log,
            format!("{why} Using {} instead…", tool.display()),
        );
        blocking_flash_step(move || flash_with_dfu_util(&tool, &path, address)).await?
    } else {
        return Err(why);
    };
    for line in output.lines().map(str::trim).filter(|l| !l.is_empty()) {
        push_log(session, log, line);
    }
    Ok(())
}

fn flash_with_dfu_util(
    tool: &Path,
    firmware_path: &Path,
    bin_address: Option<u32>,
) -> Result<String, String> {
    let firmware = firmware_path
        .to_str()
        .ok_or_else(|| "Invalid firmware path".to_string())?;

    let ext = firmware_extension(firmware_path);
    let (ok, output) = if ext == "bin" {
        let address = bin_address.ok_or("Binary (.bin) files require a flash start address")?;
        let sector = format!("0x{:X}:leave", address);
        let args = ["-a", "0", "-s", sector.as_str(), "-D", firmware];
        run_command_capture(tool, &args)?
    } else {
        // A .dfu carries its addresses.
        let args = ["-a", "0", "-s", ":leave", "-D", firmware];
        run_command_capture(tool, &args)?
    };

    if ok {
        Ok(output)
    } else {
        Err(format!("dfu-util failed:\n{}", output))
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareUpdateGuidance {
    pub recommended_method: String,
    pub file_kind: String,
    pub risk_level: String,
    pub warnings: Vec<String>,
    pub suggested_file_hint: String,
    pub openblt_available: bool,
    pub dfu_available: bool,
    /// Why this file can't be written to this ECU with this method.
    pub problem: Option<String>,
}

/// Stop talking to an ECU that was told to restart into its bootloader, and
/// let go of its port. The stream goes first: left running it would report
/// an error every tick, for the whole write.
pub(crate) async fn release_ecu(session: &Backend) {
    session.stop_metrics_task().await;
    if let Some(handle) = session.streaming_task.lock().await.take() {
        handle.abort();
    }
    let _transition = session.connection_transition.lock().await;
    if session.connection.lock().await.take().is_some() {
        session.host.emit(Event::EcuReleased);
    }
}

/// Marks a firmware update as running, so nothing connects to the ECU (or
/// its bootloader) meanwhile; the mark goes when this does.
struct UpdateMark<'a>(&'a AtomicBool);

impl<'a> UpdateMark<'a> {
    /// Waits for a connect under way: the update then restarts the ECU it
    /// reached, instead of meeting it on the port.
    async fn set(session: &'a Backend) -> Result<Self, String> {
        let _transition = session.connection_transition.lock().await;
        let running = &session.firmware_update_running;
        if running.swap(true, Ordering::SeqCst) {
            return Err("A firmware update is already running.".into());
        }
        Ok(Self(running))
    }
}

impl Drop for UpdateMark<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

pub(crate) fn ini_has_command(def: &libretune_core::ini::EcuDefinition, name: &str) -> bool {
    def.controller_commands
        .keys()
        .any(|k| k.eq_ignore_ascii_case(name))
}

/// Which file of a release to choose for `method`.
fn file_hint(method: &str) -> &'static str {
    if method == "openblt" {
        "From the release: the file ending in _update.srec, such as fome_update.srec."
    } else {
        "From the release: the .hex or .bin, such as rusefi.hex or fome.bin."
    }
}

fn classify_firmware_file(path: &Path, method: &str) -> FirmwareUpdateGuidance {
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let ext = firmware_extension(path);

    let file_kind = if file_name.contains("_update") && matches!(ext.as_str(), "srec" | "s19") {
        "update_srec"
    } else if ext == "dfu" {
        "dfu_package"
    } else if ext == "bin" {
        "raw_bin"
    } else if matches!(ext.as_str(), "srec" | "s19") {
        "srec"
    } else if ext == "hex" {
        "hex"
    } else {
        "unknown"
    };

    let mut warnings = Vec::new();
    let mut risk_level = "low";

    if method == "dfu" && file_kind == "raw_bin" && read_bin_address(path).is_none() {
        risk_level = "medium";
        warnings.push(
            "LibreTune can't read from this .bin where it belongs, and at the wrong \
                     address the ECU won't start. Use the .hex file if there is one: it carries \
                     its addresses."
                .into(),
        );
    }

    FirmwareUpdateGuidance {
        recommended_method: "openblt".into(),
        file_kind: file_kind.into(),
        risk_level: risk_level.into(),
        warnings,
        suggested_file_hint: file_hint(method).into(),
        openblt_available: false,
        dfu_available: false,
        problem: None,
    }
}

fn validate_firmware_file(path: &Path, method: &str) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("Firmware file not found: {}", path.display()));
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match method {
        "dfu" if !matches!(ext.as_str(), "dfu" | "hex" | "bin" | "s19" | "srec") => {
            return Err(
                "DFU update expects a .dfu, .hex, .bin, or .srec firmware file".to_string(),
            );
        }
        _ => {}
    }
    Ok(())
}

impl Backend {
    /// Whether firmware is being written: the ECU must keep its power, and
    /// the app must stay open.
    pub fn firmware_is_written(&self) -> bool {
        self.firmware_update_running.load(Ordering::SeqCst)
    }

    /// Why no port may be opened now: one of them is being written through.
    pub(crate) fn ports_free(&self) -> Result<(), String> {
        if self.firmware_is_written() {
            return Err(
                "New firmware is being written to the ECU. Connect when that is done.".into(),
            );
        }
        Ok(())
    }

    /// Detect available external flash tools on the system.
    pub async fn get_firmware_flasher_info(&self) -> BackendResult<FirmwareFlasherInfo> {
        // The find_* helpers shell out (`where` on Windows) and stat many
        // directories, so they belong on a blocking worker too.
        Ok(blocking_flash_step(|| {
            Ok(FirmwareFlasherInfo {
                stm32_programmer_cli: find_stm32_programmer_cli().map(|p| p.display().to_string()),
                dfu_util: find_dfu_util().map(|p| p.display().to_string()),
            })
        })
        .await?)
    }

    /// Optional hint when the user picks a firmware file.
    pub async fn suggest_firmware_companion(
        &self,
        firmware_path: String,
    ) -> BackendResult<FirmwareCompanionSuggestion> {
        let path = PathBuf::from(&firmware_path);
        if !path.is_file() {
            return Err("Firmware file not found".to_string().into());
        }

        let ext = firmware_extension(&path);
        let bin_address = (ext == "bin").then(|| read_bin_address(&path)).flatten();
        let mut message = match ext.as_str() {
            "bin" => match bin_address {
                Some(FLASH_START) => {
                    "This .bin holds the bootloader and the application, so it is written from the \
                     start of the flash (0x08000000)."
                        .into()
                }
                Some(address) => format!(
                    "This .bin holds the application alone, written at 0x{address:08X}. The \
                     bootloader already on the ECU stays."
                ),
                None => String::new(),
            },
            "hex" => "A .hex carries its flash addresses: good for DFU. For a \
                 routine update, use OpenBLT with the release's _update.srec."
                .into(),
            "srec" | "s19" => {
                let file = path.clone();
                match blocking_flash_step(move || load_image(&file)).await {
                    Ok(image) => format!(
                        "This update holds the application alone, {} kB at 0x{:08X}. The \
                         bootloader already on the ECU stays.",
                        image.size() / 1024,
                        image.start()
                    ),
                    Err(_) => String::new(),
                }
            }
            "dfu" => "A .dfu file carries its flash addresses and is made for DFU.".into(),
            _ => String::new(),
        };

        let prefer = current_ini_prefer_prefix(self).await;
        let companion_path =
            find_bundled_ini(&path, prefer.as_deref()).map(|p| p.display().to_string());
        if let Some(ref ini) = companion_path {
            let name = Path::new(ini)
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| ini.clone());
            let note = format!(
                " Found {name} next to the firmware — it will be copied into the project after a successful flash."
            );
            if message.is_empty() {
                message = note.trim().to_string();
            } else {
                message.push_str(&note);
            }
        }

        Ok(FirmwareCompanionSuggestion {
            companion_path,
            companion_kind: ext,
            message,
            bin_address: bin_address.map(|a| format!("0x{a:08X}")),
        })
    }

    /// Analyze a firmware file and return safety guidance for the chosen update method.
    pub async fn get_firmware_update_guidance(
        &self,
        firmware_path: Option<String>,
        method: String,
    ) -> BackendResult<FirmwareUpdateGuidance> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("No INI definition loaded")?;
        let openblt_available = openblt_available(def);
        let dfu_available = ini_has_command(def, "cmd_dfu");
        drop(def_guard);

        let mut guidance = if let Some(path) = firmware_path.filter(|p| !p.is_empty()) {
            let mut guidance = classify_firmware_file(Path::new(&path), &method);
            guidance.problem = self.wrong_board(Path::new(&path)).await;
            if method == "openblt" && guidance.problem.is_none() {
                let read = blocking_flash_step(move || load_image(Path::new(&path))).await;
                guidance.problem = read.err();
            } else if guidance.problem.is_none() && Path::new(&path).is_file() {
                let read = blocking_flash_step(move || {
                    let path = Path::new(&path);
                    let address = read_bin_address(path);
                    if firmware_extension(path) == "bin" && address.is_none() {
                        // The user may know where it belongs.
                        return Ok(());
                    }
                    load_dfu_image(path, address).map(|_| ())
                })
                .await;
                guidance.problem = read.err();
            }
            guidance
        } else {
            FirmwareUpdateGuidance {
                recommended_method: String::new(),
                file_kind: "none".into(),
                risk_level: "low".into(),
                warnings: Vec::new(),
                suggested_file_hint: file_hint(&method).into(),
                openblt_available,
                dfu_available,
                problem: None,
            }
        };

        // OpenBLT is how the firmware projects' own tools update a running
        // ECU: it keeps the bootloader and checks the result.
        guidance.recommended_method = if openblt_available { "openblt" } else { "dfu" }.into();
        guidance.openblt_available = openblt_available;
        guidance.dfu_available = dfu_available;
        if method == "dfu" && openblt_available && guidance.file_kind != "none" {
            guidance.warnings.push(
                "OpenBLT is the usual way to update this ECU: it leaves the bootloader alone, \
                 so an update that stops halfway can always be run again."
                    .into(),
            );
        }

        Ok(guidance)
    }

    /// Have the ECU restart into its bootloader and write a firmware file.
    pub async fn update_ecu_firmware(
        &self,
        firmware_path: String,
        method: String,
        bin_flash_address: Option<String>,
    ) -> BackendResult<FirmwareUpdateResult> {
        self.update_firmware_on(
            firmware_path,
            method,
            bin_flash_address,
            Arc::new(SystemDfu),
        )
        .await
    }

    pub(crate) async fn update_firmware_on(
        &self,
        firmware_path: String,
        method: String,
        bin_flash_address: Option<String>,
        dfu: Arc<dyn DfuPorts>,
    ) -> BackendResult<FirmwareUpdateResult> {
        let path = PathBuf::from(&firmware_path);
        validate_firmware_file(&path, &method)?;
        if let Some(why) = self.wrong_board(&path).await {
            return Err(why.into());
        }
        let _mark = UpdateMark::set(self).await?;
        if method == "openblt" {
            return self.update_over_openblt(path, Arc::new(SystemPorts)).await;
        }

        if method != "dfu" {
            return Err(format!("Unknown firmware update method: {method}").into());
        }
        let address = (firmware_extension(&path) == "bin")
            .then(|| resolve_bin_address(&path, bin_flash_address.as_deref()))
            .transpose()?;
        self.update_over_dfu(path, address, dfu).await
    }

    /// DFU recovery for ECUs that no longer boot after an app-only flash.
    /// Does not require an ECU connection — put the board in DFU manually first.
    /// A `.bin` that holds the bootloader too is written alone, and
    /// `bootloader_path` isn't looked at.
    pub async fn recover_ecu_firmware_dfu(
        &self,
        bootloader_path: String,
        app_firmware_path: String,
        app_flash_address: Option<String>,
        full_erase: bool,
    ) -> BackendResult<FirmwareUpdateResult> {
        self.recover_firmware_on(
            bootloader_path,
            app_firmware_path,
            app_flash_address,
            full_erase,
            Arc::new(SystemDfu),
        )
        .await
    }

    pub(crate) async fn recover_firmware_on(
        &self,
        bootloader_path: String,
        app_firmware_path: String,
        app_flash_address: Option<String>,
        full_erase: bool,
        dfu: Arc<dyn DfuPorts>,
    ) -> BackendResult<FirmwareUpdateResult> {
        let app = PathBuf::from(&app_firmware_path);
        if let Some(why) = self.wrong_board(&app).await {
            return Err(why.into());
        }
        let _mark = UpdateMark::set(self).await?;
        let bootloader = PathBuf::from(&bootloader_path);
        self.recover_over_dfu(bootloader, app, app_flash_address, full_erase, dfu)
            .await
    }
}

/// Why a normal update can't start yet, in words for the button's hint;
/// `None` when it can. `file` is the picked firmware file, `method` "dfu" or
/// "openblt", `address` a raw `.bin`'s flash address, read from it or typed.
pub fn update_blocker(
    file: Option<&str>,
    method: &str,
    guidance: Option<&FirmwareUpdateGuidance>,
    address: &str,
) -> Option<String> {
    let guidance = guidance?;
    if !guidance.dfu_available && !guidance.openblt_available {
        return Some("This ECU's definition has no firmware update command.".into());
    }
    let file = file.filter(|f| !f.trim().is_empty());
    // Not being connected is fine: the ECU may be in its bootloader, or in
    // DFU mode, already.
    if method == "openblt" {
        return if !guidance.openblt_available {
            Some("This ECU's definition has no OpenBLT command.".into())
        } else if file.is_none() {
            Some("Choose a firmware file.".into())
        } else {
            // The page says why beside the file.
            guidance
                .problem
                .as_ref()
                .map(|_| "Choose another file: this one can't be written with OpenBLT.".into())
        };
    }
    if !guidance.dfu_available {
        return Some("This ECU's definition has no DFU command.".into());
    }
    let Some(file) = file else {
        return Some("Choose a firmware file.".into());
    };
    if guidance.problem.is_some() {
        return Some("Choose another file: this one can't be written to this ECU.".into());
    }
    if file.to_ascii_lowercase().ends_with(".bin") {
        if let Err(e) =
            parse_flash_address(Some(address)).and_then(|a| a.ok_or_else(|| NO_ADDRESS.to_string()))
        {
            return Some(e);
        }
    }
    None
}

/// The hint for a `.bin` with no address, read or typed.
const NO_ADDRESS: &str = "Give the flash address for a .bin file.";

/// Why a DFU recovery can't start yet; `None` when it can. `address` is the
/// application's when it is a raw `.bin`, read from the file or typed.
pub fn recovery_blocker(
    bootloader: Option<&str>,
    app: Option<&str>,
    address: &str,
) -> Option<String> {
    let Some(app) = app.filter(|a| !a.trim().is_empty()) else {
        return Some("Choose the application firmware file.".into());
    };
    // Only a .bin's address says so here that it needs a bootloader file;
    // the other kinds are read when the write starts.
    if app.to_ascii_lowercase().ends_with(".bin") {
        match parse_flash_address(Some(address)) {
            Ok(Some(FLASH_START)) => {}
            Ok(Some(_)) if bootloader.is_none_or(|b| b.trim().is_empty()) => {
                return Some("Choose the bootloader file.".into())
            }
            Ok(Some(_)) => {}
            Ok(None) => return Some(NO_ADDRESS.into()),
            Err(e) => return Some(e),
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::fs;
    use std::path::PathBuf;

    fn write(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        fs::write(&p, b"x").unwrap();
        p
    }

    /// A `.bin` built to start at `start`: a vector table's first words.
    fn image(dir: &Path, name: &str, start: u32) -> PathBuf {
        let p = dir.join(name);
        let words = [0x2000_1020, start + 0x351, start + 0x3d95, start + 0x391];
        let bytes: Vec<u8> = words.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
        fs::write(&p, bytes).unwrap();
        p
    }

    #[test]
    fn a_bin_goes_where_it_was_built_for() {
        let dir = tempfile::tempdir().unwrap();
        let whole = image(dir.path(), "fome.bin", 0x0800_0000);
        let h7 = image(dir.path(), "app_h7.bin", 0x0802_0000);
        let unknown = write(dir.path(), "unknown.bin");
        assert_eq!(resolve_bin_address(&whole, None), Ok(0x0800_0000));
        assert_eq!(resolve_bin_address(&h7, None), Ok(0x0802_0000));
        assert_eq!(
            resolve_bin_address(&h7, Some("0x08020000")),
            Ok(0x0802_0000)
        );
        assert_eq!(
            resolve_bin_address(&whole, Some("0x08008000")),
            Err(
                "fome.bin is built to start at 0x08000000, not 0x08008000. Written there, the \
                 ECU would not start."
                    .into()
            )
        );
        assert_eq!(
            resolve_bin_address(&unknown, Some("0x08008000")),
            Ok(0x0800_8000)
        );
        assert!(resolve_bin_address(&unknown, None)
            .unwrap_err()
            .starts_with("LibreTune can't read from unknown.bin where it belongs."));
    }

    #[test]
    fn bundled_ini_same_stem_wins() {
        let dir = tempfile::tempdir().unwrap();
        let bin = write(dir.path(), "rusefi.bin");
        write(dir.path(), "epicefi_board.ini");
        write(dir.path(), "rusefi.ini");
        let found = find_bundled_ini(&bin, Some("epicefi")).unwrap();
        assert_eq!(found.file_name().unwrap(), "rusefi.ini");
    }

    #[test]
    fn bundled_ini_prefers_signature_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let bin = write(dir.path(), "rusefi.bin");
        write(dir.path(), "epicefi_alphax-8chan.ini");
        write(dir.path(), "rusefi_alphax-8chan.ini");
        let found = find_bundled_ini(&bin, Some("epicefi")).unwrap();
        assert_eq!(found.file_name().unwrap(), "epicefi_alphax-8chan.ini");
        let found = find_bundled_ini(&bin, Some("rusefi")).unwrap();
        assert_eq!(found.file_name().unwrap(), "rusefi_alphax-8chan.ini");
    }

    #[test]
    fn bundled_ini_none_without_sidecar() {
        let dir = tempfile::tempdir().unwrap();
        let bin = write(dir.path(), "rusefi.bin");
        assert!(find_bundled_ini(&bin, Some("epicefi")).is_none());
    }

    #[test]
    fn ini_prefer_prefix_from_signature() {
        assert_eq!(
            ini_prefer_prefix(Some("epicEFI master.2026.09.02.epicECUv1.1")).as_deref(),
            Some("epicefi")
        );
        assert_eq!(
            ini_prefer_prefix(Some("rusEFI master.2026.09.02")).as_deref(),
            Some("rusefi")
        );
    }

    use crate::dfu_update::DfuFile;
    use crate::events::Event;
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS};
    use crate::testing::RecordingHost;
    use libretune_core::simulator::firmware_file::{self, application};

    /// A rusEFI-style INI with the two bootloader commands.
    const FIRMWARE_INI: &str = r#"
[MegaTune]
signature = "rusEFI master.2026.09.02 test"

[TunerStudio]
signature = "rusEFI master.2026.09.02 test"

[Constants]
endianness = little
nPages = 1
pageSize = 16

page = 1
reqFuel = scalar, U08, 0, "ms", 0.1, 0, 0, 25.5, 1

[ControllerCommands]
cmd_dfu = "Z\x00\xba\x00\x00"
cmd_openblt = "Z\x00\xbc\x00\x00"
"#;

    /// Not rusEFI's: that has OpenBLT without the command.
    fn dfu_only_ini() -> String {
        FIRMWARE_INI
            .replace("cmd_openblt = \"Z\\x00\\xbc\\x00\\x00\"\n", "")
            .replace("rusEFI master.2026.09.02 test", "FOME test 1")
    }

    fn no_commands_ini() -> String {
        dfu_only_ini().replace("cmd_dfu = \"Z\\x00\\xba\\x00\\x00\"\n", "")
    }

    /// Points tool lookup at `dir` (and only there) until dropped. Hold
    /// [`INI_SYMBOLS`] while it lives: the setting is process-wide.
    pub(crate) struct FakeTools;

    impl FakeTools {
        pub(crate) fn in_dir(dir: &Path) -> Self {
            *TOOL_DIR_FOR_TEST.lock().unwrap() = Some(dir.to_path_buf());
            FakeTools
        }
    }

    impl Drop for FakeTools {
        fn drop(&mut self) {
            *TOOL_DIR_FOR_TEST.lock().unwrap() = None;
        }
    }

    /// A stand-in flasher: records its arguments, one call a line, in
    /// `calls.log`, lists one STM32 device on `-l`, and otherwise prints a
    /// line and exits with `exit_code`.
    #[cfg(unix)]
    fn fake_tool(dir: &Path, name: &str, exit_code: i32) {
        use std::os::unix::fs::PermissionsExt;
        let script = format!(
            "#!/bin/sh\necho \"$@\" >> \"{log}\"\n\
             if [ \"$1\" = \"-l\" ]; then echo \"  Device Index : USB2\"; exit 0; fi\n\
             echo \"Download verified successfully\"\nexit {exit_code}\n",
            log = dir.join("calls.log").display()
        );
        let path = dir.join(name);
        fs::write(&path, script).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(unix)]
    fn calls(dir: &Path) -> Vec<String> {
        fs::read_to_string(dir.join("calls.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    fn log_events(host: &RecordingHost) -> Vec<String> {
        host.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::FirmwareUpdateLog(line) => Some(line),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn flash_addresses_parse_as_hex_with_or_without_0x() {
        assert_eq!(parse_flash_address(None), Ok(None));
        assert_eq!(parse_flash_address(Some("  ")), Ok(None));
        assert_eq!(
            parse_flash_address(Some("0x08010000")),
            Ok(Some(0x0801_0000))
        );
        assert_eq!(
            parse_flash_address(Some(" 8008000 ")),
            Ok(Some(0x0800_8000))
        );
        assert_eq!(
            parse_flash_address(Some("0xZZ")),
            Err("Invalid flash address: 0xZZ".to_string())
        );
    }

    #[test]
    fn each_method_and_file_kind_gets_its_risk() {
        let cases = [
            ("openblt", "app.bin", "raw_bin", "low", 0),
            ("openblt", "rusefi_update.srec", "update_srec", "low", 0),
            ("openblt", "rusefi.elf", "unknown", "low", 0),
            ("dfu", "rusefi.hex", "hex", "low", 0),
            ("dfu", "rusefi.dfu", "dfu_package", "low", 0),
            ("dfu", "rusefi.bin", "raw_bin", "medium", 1),
            ("dfu", "rusefi.srec", "srec", "low", 0),
            ("dfu", "rusefi.elf", "unknown", "low", 0),
        ];
        for (method, file, kind, risk, warnings) in cases {
            let g = classify_firmware_file(Path::new(file), method);
            assert_eq!(
                (g.file_kind.as_str(), g.risk_level.as_str()),
                (kind, risk),
                "{method} {file}"
            );
            assert_eq!(g.warnings.len(), warnings, "{method} {file}");
        }
        assert!(file_hint("openblt").contains("_update.srec"));
        assert!(file_hint("dfu").contains("rusefi.hex"));
    }

    #[test]
    fn a_firmware_file_is_checked_before_anything_is_sent() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.bin");
        assert!(validate_firmware_file(&missing, "dfu")
            .unwrap_err()
            .starts_with("Firmware file not found"));
        let elf = write(dir.path(), "rusefi.elf");
        assert!(validate_firmware_file(&elf, "dfu")
            .unwrap_err()
            .starts_with("DFU update expects"));
        for name in ["a.dfu", "a.hex", "a.bin", "a.s19", "a.srec"] {
            let file = write(dir.path(), name);
            assert_eq!(validate_firmware_file(&file, "dfu"), Ok(()), "{name}");
        }
    }

    #[test]
    fn the_bootloader_command_is_found_whatever_its_case() {
        let _lock = INI_SYMBOLS.blocking_lock();
        let def = crate::test_fixtures::parse(&FIRMWARE_INI.replace("cmd_dfu", "CMD_DFU"));
        assert_eq!(
            resolve_bootloader_command(&def, "dfu").as_deref(),
            Ok("CMD_DFU")
        );
        assert_eq!(
            resolve_bootloader_command(&def, "openblt").as_deref(),
            Ok("cmd_openblt")
        );
        assert_eq!(
            resolve_bootloader_command(&def, "jtag"),
            Err("Unknown firmware update method: jtag".to_string())
        );
        let def = crate::test_fixtures::parse(&no_commands_ini());
        assert_eq!(
            resolve_bootloader_command(&def, "dfu"),
            Err("This INI has no cmd_dfu controller command".to_string())
        );
        assert_eq!(
            resolve_bootloader_command(&def, "openblt"),
            Err("This INI has no cmd_openblt controller command".to_string())
        );
    }

    #[test]
    fn the_stm32_port_comes_from_the_device_listing() {
        // A tool that cannot run lists nothing, so the first USB port is used.
        assert_eq!(stm32_programmer_port(Path::new("/nonexistent/cli")), "USB1");
        assert!(ini_prefer_prefix(Some("speeduino 202501")).as_deref() == Some("speeduino"));
        assert!(ini_prefer_prefix(Some("FOME 2026")).as_deref() == Some("fome"));
        assert!(ini_prefer_prefix(Some("MS3 Format 0566")).is_none());
        assert!(ini_prefer_prefix(None).is_none());
    }

    #[tokio::test]
    async fn flasher_info_lists_the_tools_found() {
        let _lock = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let tools = tempfile::tempdir().unwrap();
        let _fake = FakeTools::in_dir(tools.path());
        let info = session.get_firmware_flasher_info().await.unwrap();
        assert_eq!((info.stm32_programmer_cli, info.dfu_util), (None, None));

        for name in ["STM32_Programmer_CLI", "dfu-util"] {
            write(tools.path(), name);
        }
        let info = session.get_firmware_flasher_info().await.unwrap();
        let shown = |name: &str| Some(tools.path().join(name).display().to_string());
        assert_eq!(info.stm32_programmer_cli, shown("STM32_Programmer_CLI"));
        assert_eq!(info.dfu_util, shown("dfu-util"));
    }

    #[tokio::test]
    async fn a_companion_suggestion_explains_the_file_and_names_the_bundled_ini() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir) = session_with_project(FIRMWARE_INI).await;
        let bundle = tempfile::tempdir().unwrap();

        let missing = bundle.path().join("rusefi.bin").display().to_string();
        assert_eq!(
            session
                .suggest_firmware_companion(missing)
                .await
                .unwrap_err()
                .to_string(),
            "Firmware file not found"
        );

        let bin = image(bundle.path(), "firmware.bin", 0x0800_0000);
        write(bundle.path(), "epicefi_board.ini");
        write(bundle.path(), "rusefi_board.ini");
        let hint = session
            .suggest_firmware_companion(bin.display().to_string())
            .await
            .unwrap();
        assert_eq!(hint.companion_kind, "bin");
        // The loaded INI is rusEFI's, so its INI wins over epicEFI's.
        assert_eq!(
            hint.companion_path,
            Some(bundle.path().join("rusefi_board.ini").display().to_string())
        );
        assert!(hint
            .message
            .starts_with("This .bin holds the bootloader and the application"));
        assert_eq!(hint.bin_address.as_deref(), Some("0x08000000"));
        assert!(hint.message.ends_with(
            " Found rusefi_board.ini next to the firmware — it will be copied into the project after a successful flash."
        ));

        let lone = tempfile::tempdir().unwrap();
        let app = image(lone.path(), "app.bin", 0x0800_8000);
        let hint = session
            .suggest_firmware_companion(app.display().to_string())
            .await
            .unwrap();
        assert!(hint
            .message
            .starts_with("This .bin holds the application alone, written at 0x08008000."));
        let unknown = write(lone.path(), "unknown.bin");
        let hint = session
            .suggest_firmware_companion(unknown.display().to_string())
            .await
            .unwrap();
        assert_eq!((hint.message.as_str(), hint.bin_address), ("", None));
        for (name, start) in [
            ("rusefi.hex", "A .hex carries its flash addresses"),
            ("rusefi.dfu", "A .dfu file carries"),
        ] {
            let file = write(lone.path(), name);
            let hint = session
                .suggest_firmware_companion(file.display().to_string())
                .await
                .unwrap();
            assert!(hint.message.starts_with(start), "{name}: {}", hint.message);
            assert_eq!(hint.companion_path, None);
        }

        // With no advice for the file kind, the INI note is the whole message.
        let other = write(bundle.path(), "rusefi.elf");
        let hint = session
            .suggest_firmware_companion(other.display().to_string())
            .await
            .unwrap();
        assert_eq!(hint.companion_kind, "elf");
        assert!(hint.message.starts_with("Found rusefi_board.ini next to"));
    }

    #[tokio::test]
    async fn guidance_follows_the_bootloaders_the_ini_offers() {
        let _lock = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        assert_eq!(
            session
                .get_firmware_update_guidance(None, "dfu".into())
                .await
                .unwrap_err()
                .to_string(),
            "No INI definition loaded"
        );

        // Both offered: OpenBLT is recommended, and DFU says so once a file
        // is picked.
        let (session, _host, _dir) = session_with_project(FIRMWARE_INI).await;
        let ask = |file: &str, method: &str| {
            session.get_firmware_update_guidance(Some(file.to_string()), method.to_string())
        };
        let g = ask("", "openblt").await.unwrap();
        assert_eq!(g.file_kind, "none");
        assert_eq!(g.recommended_method, "openblt");
        assert!(g.suggested_file_hint.contains("_update.srec"));
        assert!(g.openblt_available && g.dfu_available);
        assert_eq!((g.warnings.len(), g.problem), (0, None));
        assert!(ask("", "dfu").await.unwrap().warnings.is_empty());
        let g = ask("rusefi.hex", "dfu").await.unwrap();
        assert!(g.warnings[0].starts_with("OpenBLT is the usual way"));
        assert_eq!(g.problem, None);

        // A file OpenBLT can't take says why.
        let files = tempfile::tempdir().unwrap();
        let whole = image(files.path(), "fome.bin", 0x0800_0000);
        let app = image(files.path(), "app.bin", 0x0800_8000);
        let problem = |file: PathBuf| {
            let guidance = ask(&file.display().to_string(), "openblt");
            async move { guidance.await.unwrap().problem }
        };
        assert!(problem(whole)
            .await
            .unwrap()
            .contains("holds the bootloader"));
        assert_eq!(problem(app).await, None);
        // The same over DFU; a .bin the user must give the address of is fine.
        let problem = |file: PathBuf| {
            let guidance = ask(&file.display().to_string(), "dfu");
            async move { guidance.await.unwrap().problem }
        };
        let damaged = write(files.path(), "damaged.hex");
        assert!(problem(damaged).await.unwrap().contains("damaged.hex: "));
        assert_eq!(problem(write(files.path(), "unknown.bin")).await, None);

        let (session, _host, _dir) = session_with_project(&dfu_only_ini()).await;
        let g = session
            .get_firmware_update_guidance(Some("rusefi.hex".into()), "dfu".into())
            .await
            .unwrap();
        assert_eq!(g.recommended_method, "dfu");
        assert!(!g.openblt_available && g.dfu_available);
        assert!(g.warnings.is_empty());

        let (session, _host, _dir) = session_with_project(&no_commands_ini()).await;
        let g = session
            .get_firmware_update_guidance(None, "dfu".into())
            .await
            .unwrap();
        assert_eq!(g.recommended_method, "dfu");
        assert!(!g.openblt_available && !g.dfu_available);
    }

    async fn refusal(session: &Backend, path: &str, method: &str, address: Option<&str>) -> String {
        session
            .update_ecu_firmware(path.into(), method.into(), address.map(Into::into))
            .await
            .unwrap_err()
            .to_string()
    }

    #[tokio::test]
    async fn an_update_is_refused_before_anything_is_sent() {
        let _lock = INI_SYMBOLS.lock().await;
        let files = tempfile::tempdir().unwrap();
        let damaged = write(files.path(), "damaged.hex").display().to_string();
        let hex = files.path().join("rusefi.hex");
        let program = application(0x0800_0000, 2000);
        fs::write(&hex, firmware_file::hex(0x0800_0000, &program)).unwrap();
        let hex = hex.display().to_string();
        let bin = write(files.path(), "rusefi.bin").display().to_string();
        let whole = image(files.path(), "fome.bin", 0x0800_0000)
            .display()
            .to_string();
        let session = Backend::for_test();
        assert!(refusal(&session, &bin, "openblt", None)
            .await
            .starts_with("This isn't firmware for an STM32 ECU"));
        assert!(refusal(&session, &whole, "openblt", None)
            .await
            .starts_with("This file holds the bootloader"));
        // While one update runs, another can't start.
        session
            .firmware_update_running
            .store(true, Ordering::SeqCst);
        assert_eq!(
            refusal(&session, &hex, "dfu", None).await,
            "A firmware update is already running."
        );
        session
            .firmware_update_running
            .store(false, Ordering::SeqCst);
        assert!(refusal(&session, "/nonexistent/rusefi.hex", "dfu", None)
            .await
            .starts_with("Firmware file not found"));
        assert_eq!(
            refusal(&session, &bin, "dfu", Some("0xnope")).await,
            "Invalid flash address: 0xnope"
        );
        assert!(refusal(&session, &bin, "dfu", None)
            .await
            .starts_with("LibreTune can't read from rusefi.bin where it belongs."));
        assert!(refusal(&session, &whole, "dfu", Some("0x08008000"))
            .await
            .starts_with("fome.bin is built to start at 0x08000000"));
        assert!(refusal(&session, &damaged, "dfu", None)
            .await
            .starts_with("damaged.hex: "));
        assert_eq!(
            refusal(&session, &hex, "dfu", None).await,
            "No INI definition loaded"
        );

        let (session, host, _dir) = session_with_project(&no_commands_ini()).await;
        assert_eq!(
            refusal(&session, &hex, "dfu", None).await,
            "This INI has no cmd_dfu controller command"
        );
        let (session, host2, _dir2) = session_with_project(FIRMWARE_INI).await;
        assert_eq!(
            refusal(&session, &hex, "dfu", None).await,
            "No board in DFU mode was found. If the ECU runs, connect to it first. If it doesn't, put it in DFU mode by hand, usually by holding its PROG button while you power it."
        );
        // Nothing was sent or written.
        assert!(log_events(&host).is_empty());
        assert_eq!(
            log_events(&host2),
            [
                "Preparing firmware update…",
                "Not connected: looking for a board already in DFU mode…"
            ]
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn another_program_writes_when_the_board_cant_be_opened() {
        let _lock = INI_SYMBOLS.lock().await;
        let tools = tempfile::tempdir().unwrap();
        let _fake = FakeTools::in_dir(tools.path());
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let file = |name: &str| tools.path().join(name);
        let write = |files: Vec<DfuFile>, erase_all: bool| {
            let session = &session;
            async move {
                let mut log = Vec::new();
                let why = "No driver.".to_string();
                let done = flash_with_tool(session, &mut log, files, erase_all, why).await;
                (done, log)
            }
        };
        let bin = vec![(file("a.bin"), Some(0x0800_8000))];
        let hex = vec![(file("a.hex"), None)];
        let both = vec![(file("boot.bin"), Some(0x0800_0000)), (file("a.hex"), None)];

        // With none installed, the reason is the answer.
        let (done, log) = write(bin.clone(), false).await;
        assert_eq!((done, log.len()), (Err("No driver.".to_string()), 0));

        // dfu-util reads no .hex and writes one file.
        fake_tool(tools.path(), "dfu-util", 0);
        assert!(write(hex.clone(), false).await.0.is_err());
        assert!(write(both.clone(), false).await.0.is_err());
        assert!(write(bin.clone(), true).await.0.is_err());
        let (done, log) = write(bin.clone(), false).await;
        done.unwrap();
        let shown = file("dfu-util").display().to_string();
        assert_eq!(log[0], format!("No driver. Using {shown} instead…"));
        assert_eq!(log[1], "Download verified successfully");
        assert_eq!(log_events(&host), log);
        let dfu = vec![(file("a.dfu"), None)];
        write(dfu, false).await.0.unwrap();
        assert_eq!(
            calls(tools.path()),
            [
                format!("-a 0 -s 0x8008000:leave -D {}", file("a.bin").display()),
                format!("-a 0 -s :leave -D {}", file("a.dfu").display()),
            ]
        );

        // STM32CubeProgrammer is preferred, and writes anything.
        fs::remove_file(file("calls.log")).unwrap();
        fake_tool(tools.path(), "STM32_Programmer_CLI", 0);
        write(both, true).await.0.unwrap();
        assert_eq!(
            calls(tools.path()),
            [
                "-l".to_string(),
                "-c port=USB2 -e all".to_string(),
                "-l".to_string(),
                format!(
                    "-c port=USB2 -w {} 0x08000000 -w {} -v -s",
                    file("boot.bin").display(),
                    file("a.hex").display()
                ),
            ]
        );
        fake_tool(tools.path(), "STM32_Programmer_CLI", 1);
        let failed = |e: Result<(), String>| e.unwrap_err();
        assert!(failed(write(hex.clone(), false).await.0)
            .starts_with("STM32_Programmer_CLI failed (port=USB2):"));
        assert!(failed(write(hex, true).await.0).starts_with("Full chip erase failed (port=USB2):"));
        assert!(run_command_capture(&file("absent"), &[])
            .unwrap_err()
            .starts_with("Failed to run"));
    }

    #[test]
    fn an_update_says_what_it_still_needs() {
        use super::{update_blocker, FirmwareUpdateGuidance};
        let guidance = FirmwareUpdateGuidance {
            recommended_method: "dfu".into(),
            file_kind: "hex".into(),
            risk_level: "low".into(),
            warnings: Vec::new(),
            suggested_file_hint: String::new(),
            openblt_available: true,
            dfu_available: true,
            problem: None,
        };
        let check = |file, method, address| update_blocker(file, method, Some(&guidance), address);
        assert!(check(None, "openblt", "").unwrap().contains("Choose"));
        assert_eq!(check(Some("a.srec"), "openblt", ""), None);
        let wrong_file = FirmwareUpdateGuidance {
            problem: Some("It holds the bootloader.".into()),
            ..guidance.clone()
        };
        assert_eq!(
            update_blocker(Some("a.bin"), "openblt", Some(&wrong_file), "").as_deref(),
            Some("Choose another file: this one can't be written with OpenBLT.")
        );
        assert!(update_blocker(Some("a.hex"), "dfu", Some(&wrong_file), "")
            .unwrap()
            .starts_with("Choose another file"));
        let dfu_only = FirmwareUpdateGuidance {
            openblt_available: false,
            ..guidance.clone()
        };
        assert!(
            update_blocker(Some("a.srec"), "openblt", Some(&dfu_only), "")
                .unwrap()
                .contains("no OpenBLT command")
        );
        assert!(check(None, "dfu", "").unwrap().contains("Choose"));
        assert_eq!(check(Some("a.hex"), "dfu", ""), None);
        assert!(check(Some("a.BIN"), "dfu", "").unwrap().contains("address"));
        assert!(check(Some("a.bin"), "dfu", "zz").is_some());
        assert_eq!(check(Some("a.bin"), "dfu", "0x08008000"), None);
        assert_eq!(
            update_blocker(Some("a.hex"), "dfu", None, ""),
            None,
            "nothing is said before the guidance has come"
        );
    }

    #[test]
    fn a_recovery_says_what_it_still_needs() {
        use super::recovery_blocker;
        let boot = Some("b.bin");
        let app = Some("a.bin");
        assert!(recovery_blocker(None, app, "0x08008000")
            .unwrap()
            .contains("bootloader"));
        assert!(recovery_blocker(boot, None, "0x08008000")
            .unwrap()
            .contains("application"));
        assert!(recovery_blocker(boot, app, "").is_some());
        assert!(recovery_blocker(boot, app, "zz").is_some());
        assert_eq!(
            recovery_blocker(None, Some("fome.bin"), "0x08000000"),
            None,
            "the file holds the bootloader"
        );
        assert_eq!(
            recovery_blocker(None, Some("a.hex"), ""),
            None,
            "a .hex is read when the write starts"
        );
        assert_eq!(recovery_blocker(boot, app, "0x08008000"), None);
    }
}
