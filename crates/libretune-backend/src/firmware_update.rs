//! ECU firmware update via DFU or OpenBLT bootloaders, and DFU recovery.

use crate::events::Event;
use crate::tune_io::{resolve_controller_command, send_controller_command_bytes};
use crate::{Backend, BackendResult};
use libretune_core::firmware_image::{bin_start_address, FLASH_START, HEADER_LEN};
use serde::Serialize;
use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;
use tokio::time::sleep;

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareFlasherInfo {
    pub stm32_programmer_cli: Option<String>,
    pub dfu_util: Option<String>,
    pub bootcommander: Option<String>,
    pub objcopy: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareUpdateResult {
    pub success: bool,
    pub log: Vec<String>,
    pub message: String,
    pub should_reconnect: bool,
}

/// Add a line to the update's log and send it to the frontend as it happens.
fn push_log(session: &Backend, log: &mut Vec<String>, line: impl Into<String>) {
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

#[cfg(windows)]
fn user_downloads_dir() -> Option<PathBuf> {
    std::env::var_os("USERPROFILE").map(|home| PathBuf::from(home).join("Downloads"))
}

#[cfg(not(windows))]
fn user_downloads_dir() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

fn collect_openblt_host_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    #[cfg(windows)]
    {
        dirs.push(PathBuf::from(r"C:\OpenBLT\Host\Binaries"));
        dirs.push(PathBuf::from(r"C:\OpenBLT\Host"));
        dirs.push(PathBuf::from(r"C:\Program Files\OpenBLT\Host\Binaries"));
        dirs.push(PathBuf::from(r"C:\Program Files\OpenBLT\Host"));
    }
    #[cfg(not(windows))]
    {
        dirs.push(PathBuf::from("/usr/local/bin"));
        dirs.push(PathBuf::from("/opt/openblt/bin"));
    }

    if let Some(downloads) = user_downloads_dir() {
        if let Ok(entries) = std::fs::read_dir(downloads) {
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_dir() {
                    continue;
                }
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !name.contains("openblt") {
                    continue;
                }
                dirs.push(path.join("Host"));
                if let Ok(sub_entries) = std::fs::read_dir(&path) {
                    for sub in sub_entries.flatten() {
                        let sub_path = sub.path();
                        if sub_path.is_dir() {
                            dirs.push(sub_path.join("Host"));
                        }
                    }
                }
            }
        }
    }

    dirs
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

fn openblt_search_dirs() -> Vec<PathBuf> {
    collect_openblt_host_dirs()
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

fn find_bootcommander() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        resolve_tool(
            &["BootCommander.exe", "BootCommander"],
            &openblt_search_dirs(),
        )
    }
    #[cfg(not(windows))]
    {
        resolve_tool(&["BootCommander"], &openblt_search_dirs())
    }
}

fn find_objcopy() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        resolve_tool(&["arm-none-eabi-objcopy.exe", "arm-none-eabi-objcopy"], &[])
    }
    #[cfg(not(windows))]
    {
        resolve_tool(&["arm-none-eabi-objcopy"], &[])
    }
}

/// BootCommander expects S-records; convert a raw `.bin` (same as rusEFI Console uses).
fn convert_bin_to_srec(bin_path: &Path, load_address: u32) -> Result<PathBuf, String> {
    let objcopy = find_objcopy().ok_or(
        "arm-none-eabi-objcopy not found on PATH. Install the ARM GCC toolchain (same as the \
         rusEFI build) or use DFU mode with rusefi.hex instead.",
    )?;
    let temp_dir = std::env::temp_dir();
    let stem = bin_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("firmware");
    let srec_path = temp_dir.join(format!("libretune_{}_{:x}.srec", stem, load_address));
    let bin_str = bin_path
        .to_str()
        .ok_or_else(|| "Invalid firmware path".to_string())?;
    let srec_str = srec_path
        .to_str()
        .ok_or_else(|| "Invalid temporary path".to_string())?;
    let address = format!("0x{:08X}", load_address);
    let (ok, output) = run_command_capture(
        &objcopy,
        &[
            "-I",
            "binary",
            "-O",
            "srec",
            &format!("--change-addresses={}", address),
            bin_str,
            srec_str,
        ],
    )?;
    if ok && srec_path.is_file() {
        Ok(srec_path)
    } else {
        Err(format!(
            "Failed to convert .bin to .srec for BootCommander:\n{}",
            output
        ))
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

/// The signature of the definition in use.
async fn current_signature(state: &Backend) -> Option<String> {
    let def = state.definition.lock().await;
    def.as_ref().map(|d| d.signature.clone())
}

/// INI sitting next to a `.bin` / `.hex` in a firmware bundle, for the ECU
/// `current` is the signature of, or the one the firmware makes of it. A
/// download folder can hold the definition of any other ECU too: those are
/// never the project's.
fn find_bundled_ini(firmware: &Path, current: &str) -> Option<PathBuf> {
    let dir = firmware.parent()?;
    let written = crate::firmware_checks::signature_in(firmware);
    let ecu = written.as_deref().unwrap_or(current);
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
        .filter(|p| {
            crate::firmware_checks::signature_of(p)
                .is_some_and(|s| crate::firmware_checks::definition_fits(&s, ecu))
        })
        .collect();
    if inis.is_empty() {
        return None;
    }
    inis.sort_by(|a, b| a.file_name().cmp(&b.file_name()));
    if let Some(p) = inis.iter().find(|p| {
        p.file_stem()
            .and_then(|s| s.to_str())
            .is_some_and(|s| s.eq_ignore_ascii_case(&stem))
    }) {
        return Some(p.clone());
    }
    inis.into_iter().next()
}

async fn install_bundled_ini(state: &Backend, firmware: &Path, log: &mut Vec<String>) {
    let Some(current) = current_signature(state).await else {
        return;
    };
    let Some(ini) = find_bundled_ini(firmware, &current) else {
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

fn resolve_bootloader_command(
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
/// The external flashers (`STM32_Programmer_CLI`, `dfu-util`, `BootCommander`,
/// `arm-none-eabi-objcopy`) are driven with `std::process::Command::output()`,
/// which parks the calling thread for the whole multi-minute flash. Called
/// straight from an `async` Tauri command that parks a tokio worker thread;
/// work-stealing migrates queued tasks off it, but the runtime loses a worker
/// for the duration. Hand each step to `spawn_blocking` instead, where parking
/// is what the pool is for.
async fn blocking_flash_step<T, F>(step: F) -> Result<T, String>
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

fn firmware_extension(path: &Path) -> String {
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
fn resolve_bin_address(path: &Path, typed: Option<&str>) -> Result<u32, String> {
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

/// How long to give the ECU to reboot into its bootloader and show up as a
/// USB device. The tests' simulated ECU needs no time.
const BOOTLOADER_WAIT: Duration = if cfg!(test) {
    Duration::ZERO
} else {
    Duration::from_secs(3)
};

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

fn flash_with_stm32_programmer(
    cli: &Path,
    firmware_path: &Path,
    bin_address: Option<u32>,
) -> Result<String, String> {
    let port = stm32_programmer_port(cli);
    let port_arg = format!("port={}", port);
    let firmware = firmware_path
        .to_str()
        .ok_or_else(|| "Invalid firmware path".to_string())?;

    let ext = firmware_extension(firmware_path);
    let address_arg = if ext == "bin" {
        let address = bin_address.ok_or("Binary (.bin) files require a flash start address")?;
        format!("0x{:08X}", address)
    } else {
        String::new()
    };

    let (ok, output) = if ext == "bin" {
        let args = [
            "-c",
            port_arg.as_str(),
            "-w",
            firmware,
            address_arg.as_str(),
            "-v",
            "-s",
        ];
        run_command_capture(cli, &args)?
    } else {
        let args = ["-c", port_arg.as_str(), "-w", firmware, "-v", "-s"];
        run_command_capture(cli, &args)?
    };

    if ok {
        Ok(output)
    } else {
        Err(format!(
            "STM32_Programmer_CLI failed (port={}):\n{}",
            port, output
        ))
    }
}

/// The program a DFU update is written with.
enum DfuFlasher {
    Stm32Programmer(PathBuf),
    DfuUtil(PathBuf),
}

/// Looked for before the ECU is sent into its bootloader: there, with nothing
/// to write it with, it would only stop answering.
fn dfu_flasher(ext: &str) -> Result<DfuFlasher, String> {
    if let Some(cli) = find_stm32_programmer_cli() {
        return Ok(DfuFlasher::Stm32Programmer(cli));
    }
    match find_dfu_util() {
        Some(_) if !dfu_util_takes(ext) => Err(NEEDS_STM32_PROGRAMMER.into()),
        Some(tool) => Ok(DfuFlasher::DfuUtil(tool)),
        None => Err("No DFU flasher found. Install STM32CubeProgrammer \
                     (STM32_Programmer_CLI) or dfu-util and ensure it is on PATH."
            .into()),
    }
}

/// dfu-util writes a file as it is: a `.hex` or `.srec` is text that spells
/// the firmware out.
fn dfu_util_takes(ext: &str) -> bool {
    matches!(ext, "bin" | "dfu")
}

const NEEDS_STM32_PROGRAMMER: &str = "dfu-util can't read this kind of file. Choose the .bin or \
                                      .dfu, or install STM32CubeProgrammer.";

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
        // A .dfu carries its own load address.
        let args = ["-a", "0", "-s", ":leave", "-D", firmware];
        run_command_capture(tool, &args)?
    };

    if ok {
        Ok(output)
    } else {
        Err(format!("dfu-util failed:\n{}", output))
    }
}

fn flash_with_bootcommander(
    tool: &Path,
    firmware_path: &Path,
    serial_port: &str,
    baud_rate: u32,
) -> Result<String, String> {
    let firmware = firmware_path
        .to_str()
        .ok_or_else(|| "Invalid firmware path".to_string())?;
    let device_arg = format!("-d={}", serial_port);
    let baud_arg = format!("-b={}", baud_rate);

    let args = vec![
        "-s=xcp",
        "-t=xcp_rs232",
        device_arg.as_str(),
        baud_arg.as_str(),
        firmware,
    ];
    let (ok, output) = run_command_capture(tool, &args)?;
    if ok {
        Ok(output)
    } else {
        Err(format!("BootCommander failed:\n{}", output))
    }
}

/// BootCommander can keep COM ports open after a failed serial flash attempt.
fn kill_stale_bootcommander_processes() {
    #[cfg(windows)]
    {
        let _ = Command::new("taskkill")
            .args(["/IM", "BootCommander.exe", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct FirmwareUpdateGuidance {
    pub recommended_method: String,
    pub file_kind: String,
    pub risk_level: String,
    pub warnings: Vec<String>,
    pub requires_risk_acknowledgement: bool,
    pub suggested_file_hint: String,
    pub openblt_available: bool,
    pub dfu_available: bool,
}

fn ini_has_command(def: &libretune_core::ini::EcuDefinition, name: &str) -> bool {
    def.controller_commands
        .keys()
        .any(|k| k.eq_ignore_ascii_case(name))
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
    let mut requires_risk_acknowledgement = false;

    match (method, file_kind) {
        ("openblt", "raw_bin") => {
            risk_level = "low";
        }
        ("openblt", "hex") => {
            risk_level = "medium";
            warnings.push(
                "For serial updates, rusefi.bin from firmware/build/ is preferred (same as rusEFI Console). \
                 .hex can work if BootCommander accepts it."
                    .into(),
            );
        }
        ("openblt", "update_srec" | "srec") => {
            risk_level = "low";
        }
        ("openblt", "dfu_package" | "unknown") => {
            risk_level = "high";
            requires_risk_acknowledgement = true;
            warnings.push("Use firmware/build/rusefi.bin for serial updates.".into());
        }
        ("dfu", "hex") => {
            risk_level = "low";
        }
        ("dfu", "dfu_package") => {
            risk_level = "low";
        }
        ("dfu", "raw_bin") => {
            if read_bin_address(path).is_none() {
                risk_level = "medium";
                warnings.push(
                    "LibreTune can't read from this .bin where it belongs, and at the wrong \
                     address the ECU won't start. Use the .hex file if there is one: it carries \
                     its addresses."
                        .into(),
                );
            }
        }
        ("dfu", "srec" | "update_srec") => {
            risk_level = "medium";
            warnings.push(
                "DFU mode works best with rusefi.hex or a .dfu package. Use serial update for routine flashes."
                    .into(),
            );
        }
        _ => {}
    }

    let suggested_file_hint = if method == "openblt" {
        "firmware/build/rusefi.bin".into()
    } else {
        "firmware/build/rusefi.hex (or deliver/*.dfu)".into()
    };

    FirmwareUpdateGuidance {
        recommended_method: "openblt".into(),
        file_kind: file_kind.into(),
        risk_level: risk_level.into(),
        warnings,
        requires_risk_acknowledgement,
        suggested_file_hint,
        openblt_available: false,
        dfu_available: false,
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
        "openblt" if !matches!(ext.as_str(), "srec" | "s19" | "hex" | "bin") => {
            return Err(
                "Serial update expects firmware/build/rusefi.bin (or .hex / .srec if you have one)"
                    .to_string(),
            );
        }
        _ => {}
    }
    Ok(())
}

fn validate_recovery_image(path: &Path, label: &str) -> Result<(), String> {
    if !path.is_file() {
        return Err(format!("{} file not found: {}", label, path.display()));
    }
    let ext = firmware_extension(path);
    if !matches!(ext.as_str(), "bin" | "hex") {
        return Err(format!(
            "{} must be a .bin or .hex file (got .{})",
            label, ext
        ));
    }
    Ok(())
}

/// Write `files` in one go; each comes with its address when it is a raw
/// `.bin`, which carries none.
fn flash_recovery_with_stm32_programmer(
    cli: &Path,
    files: &[(PathBuf, Option<u32>)],
) -> Result<String, String> {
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
            "Recovery flash failed (port={}):\n{}",
            port, output
        ))
    }
}

impl Backend {
    /// Detect available external flash tools on the system.
    pub async fn get_firmware_flasher_info(&self) -> BackendResult<FirmwareFlasherInfo> {
        // The find_* helpers shell out (`where` on Windows) and stat many
        // directories, so they belong on a blocking worker too.
        Ok(blocking_flash_step(|| {
            Ok(FirmwareFlasherInfo {
                stm32_programmer_cli: find_stm32_programmer_cli().map(|p| p.display().to_string()),
                dfu_util: find_dfu_util().map(|p| p.display().to_string()),
                bootcommander: find_bootcommander().map(|p| p.display().to_string()),
                objcopy: find_objcopy().map(|p| p.display().to_string()),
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
            "hex" => {
                "rusefi.hex includes flash addresses — best for DFU recovery with STM32CubeProgrammer. \
                 For a normal in-car update, prefer rusefi.bin with the serial (OpenBLT) method."
                    .into()
            }
            "dfu" => {
                "Pre-packaged DFU image — use with DFU mode and STM32CubeProgrammer or dfu-util.".into()
            }
            _ => String::new(),
        };

        let companion_path = current_signature(self)
            .await
            .and_then(|current| find_bundled_ini(&path, &current))
            .map(|p| p.display().to_string());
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

    /// Free a blocked COM port after a failed firmware flash (e.g. stuck BootCommander).
    pub async fn release_serial_port_blockers(&self) -> BackendResult<()> {
        // Replacing `self.connection` is a transition like any other.
        let _transition = self.connection_transition.lock().await;
        kill_stale_bootcommander_processes();
        self.stop_metrics_task().await;
        {
            let mut task_guard = self.streaming_task.lock().await;
            if let Some(handle) = task_guard.take() {
                handle.abort();
            }
        }
        {
            let mut conn_guard = self.connection.lock().await;
            if let Some(conn) = conn_guard.as_mut() {
                conn.disconnect();
            }
            *conn_guard = None;
        }
        Ok(())
    }

    /// Analyze a firmware file and return safety guidance for the chosen update method.
    pub async fn get_firmware_update_guidance(
        &self,
        firmware_path: Option<String>,
        method: String,
    ) -> BackendResult<FirmwareUpdateGuidance> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("No INI definition loaded")?;
        let openblt_available = ini_has_command(def, "cmd_openblt");
        let dfu_available = ini_has_command(def, "cmd_dfu");
        drop(def_guard);

        let mut guidance = if let Some(path) = firmware_path.filter(|p| !p.is_empty()) {
            classify_firmware_file(Path::new(&path), &method)
        } else {
            FirmwareUpdateGuidance {
                // Serial (OpenBLT) updates are switched off (`update_ecu_firmware`
                // refuses them), so DFU is the one to recommend when there is one.
                recommended_method: if dfu_available || !openblt_available {
                    "dfu".into()
                } else {
                    "openblt".into()
                },
                file_kind: "none".into(),
                risk_level: "low".into(),
                warnings: Vec::new(),
                requires_risk_acknowledgement: false,
                suggested_file_hint: if dfu_available || !openblt_available {
                    "firmware/build/rusefi.hex".into()
                } else {
                    "firmware/build/rusefi.bin".into()
                },
                openblt_available,
                dfu_available,
            }
        };

        guidance.openblt_available = openblt_available;
        guidance.dfu_available = dfu_available;
        if dfu_available {
            guidance.recommended_method = "dfu".into();
        } else if openblt_available {
            guidance.recommended_method = "openblt".into();
        }

        if method != guidance.recommended_method && guidance.risk_level == "low" {
            guidance.warnings.push(format!(
                "This ECU supports {} — recommended for routine updates.",
                if guidance.recommended_method == "openblt" {
                    "serial update (OpenBLT) with rusefi.bin"
                } else {
                    "DFU with rusefi.hex"
                }
            ));
            guidance.risk_level = "medium".into();
        }

        Ok(guidance)
    }

    /// Full firmware update workflow: enter bootloader, flash, return tool output.
    pub async fn update_ecu_firmware(
        &self,
        firmware_path: String,
        method: String,
        bin_flash_address: Option<String>,
        acknowledge_risk: bool,
    ) -> BackendResult<FirmwareUpdateResult> {
        if method == "openblt" {
            return Err(
                "Serial (OpenBLT) firmware update is disabled in LibreTune — it can brick your ECU. \
                 Use rusEFI Console with firmware/build/rusefi.bin for routine updates."
                    .to_string()
            .into(),
            );
        }

        let path = PathBuf::from(&firmware_path);
        validate_firmware_file(&path, &method)?;

        let guidance = classify_firmware_file(&path, &method);
        if guidance.requires_risk_acknowledgement && !acknowledge_risk {
            return Err(
                "High-risk firmware update blocked. Read the warnings and confirm you understand the risks before proceeding.".to_string()
            .into(),
            );
        }

        let ext = firmware_extension(&path);
        let resolved_bin_address = if ext == "bin" {
            Some(resolve_bin_address(&path, bin_flash_address.as_deref())?)
        } else {
            None
        };

        let command_name = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("No INI definition loaded")?;
            resolve_bootloader_command(def, &method)?
        };

        // Everything that can refuse does so while the ECU still runs.
        if self.connection.lock().await.is_none() {
            return Err("Not connected to ECU".to_string().into());
        }
        let flasher = (method == "dfu").then(|| dfu_flasher(&ext)).transpose()?;
        self.check_firmware_board(&path).await?;
        self.check_engine_stopped_for_firmware().await?;

        let mut log = Vec::new();
        push_log(self, &mut log, "Preparing firmware update…");

        let bytes = resolve_controller_command(self, &command_name).await?;
        push_log(self, &mut log, format!("Sending {} to ECU…", command_name));
        send_controller_command_bytes(self, &bytes).await?;

        self.stop_metrics_task().await;
        // Abort the realtime stream before dropping the connection, the same way
        // `release_serial_port_blockers` and `disconnect_ecu` do. Left running, the
        // stream sees `None` every tick and emits a `realtime:error` to the webview
        // — ~20 per second at the 50 ms default, for the whole multi-minute flash.
        {
            let mut task_guard = self.streaming_task.lock().await;
            if let Some(handle) = task_guard.take() {
                handle.abort();
            }
        }
        {
            let _transition = self.connection_transition.lock().await;
            let mut conn_guard = self.connection.lock().await;
            *conn_guard = None;
        }
        push_log(
            self,
            &mut log,
            "Disconnected — waiting for bootloader USB device…",
        );
        sleep(BOOTLOADER_WAIT).await;

        let flash_output = match method.as_str() {
            "dfu" => match flasher {
                Some(DfuFlasher::Stm32Programmer(cli)) => {
                    if let Some(address) = resolved_bin_address {
                        push_log(
                            self,
                            &mut log,
                            format!("Flashing .bin at 0x{address:08X} with {}…", cli.display()),
                        );
                    } else {
                        push_log(self, &mut log, format!("Flashing with {}…", cli.display()));
                    }
                    let firmware = path.clone();
                    blocking_flash_step(move || {
                        flash_with_stm32_programmer(&cli, &firmware, resolved_bin_address)
                    })
                    .await?
                }
                Some(DfuFlasher::DfuUtil(tool)) => {
                    push_log(self, &mut log, format!("Flashing with {}…", tool.display()));
                    let firmware = path.clone();
                    blocking_flash_step(move || {
                        flash_with_dfu_util(&tool, &firmware, resolved_bin_address)
                    })
                    .await?
                }
                None => return Err("No DFU flasher found.".to_string().into()),
            },
            "openblt" => {
                let tool = find_bootcommander().ok_or(
                    "BootCommander not found. Install OpenBLT BootCommander and ensure it is on PATH.",
                )?;
                let (serial_port, baud_rate) = {
                    let project_guard = self.current_project.lock().await;
                    let project = project_guard
                        .as_ref()
                        .ok_or("No project loaded — cannot determine serial port")?;
                    let port = project
                        .config
                        .connection
                        .port
                        .clone()
                        .ok_or("Project has no serial port configured")?;
                    let baud = project.config.connection.baud_rate;
                    (port, baud)
                };

                let flash_path = if let Some(address) = resolved_bin_address {
                    push_log(
                        self,
                        &mut log,
                        format!(
                            "Converting rusefi.bin to .srec for BootCommander (load address 0x{:08X})…",
                            address
                        ),
                    );
                    let firmware = path.clone();
                    blocking_flash_step(move || convert_bin_to_srec(&firmware, address)).await?
                } else {
                    path.clone()
                };

                push_log(
                    self,
                    &mut log,
                    format!(
                        "Flashing with {} on {} @ {} baud…",
                        tool.display(),
                        serial_port,
                        baud_rate
                    ),
                );
                let port_for_flash = serial_port.clone();
                blocking_flash_step(move || {
                    flash_with_bootcommander(&tool, &flash_path, &port_for_flash, baud_rate)
                })
                .await?
            }
            other => return Err(format!("Unknown firmware update method: {}", other).into()),
        };

        for line in flash_output
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            push_log(self, &mut log, line);
        }

        let message = if method == "dfu" {
            "Firmware update complete. Power-cycle the ECU, then reconnect and verify the new firmware version."
        } else {
            "Firmware update complete. The ECU should reboot automatically — reconnect and verify the new firmware version."
        };

        push_log(self, &mut log, message);
        install_bundled_ini(self, &path, &mut log).await;
        Ok(FirmwareUpdateResult {
            success: true,
            log,
            message: message.to_string(),
            should_reconnect: method == "openblt",
        })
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
        let bootloader = PathBuf::from(&bootloader_path);
        let app_firmware = PathBuf::from(&app_firmware_path);
        validate_recovery_image(&app_firmware, "Application")?;
        let app_address = (firmware_extension(&app_firmware) == "bin")
            .then(|| resolve_bin_address(&app_firmware, app_flash_address.as_deref()))
            .transpose()?;

        let mut files = Vec::new();
        if app_address != Some(FLASH_START) {
            validate_recovery_image(&bootloader, "Bootloader")?;
            let address = (firmware_extension(&bootloader) == "bin")
                .then(|| resolve_bin_address(&bootloader, Some("0x08000000")))
                .transpose()?;
            files.push((bootloader, address));
        }
        files.push((app_firmware.clone(), app_address));

        let cli = find_stm32_programmer_cli()
            .ok_or("STM32CubeProgrammer (STM32_Programmer_CLI) is required for DFU recovery.")?;
        self.check_firmware_board(&app_firmware).await?;

        let mut log = Vec::new();
        push_log(
            self,
            &mut log,
            if files.len() == 1 {
                "Starting DFU recovery (the file holds the bootloader and the application)…"
            } else {
                "Starting DFU recovery (OpenBLT bootloader + application)…"
            },
        );
        for (path, address) in &files {
            let at = address.map_or(String::new(), |a| format!(" @ 0x{a:08X}"));
            push_log(self, &mut log, format!("Writing {}{at}", path.display()));
        }

        if full_erase {
            let erase_cli = cli.clone();
            let port = blocking_flash_step(move || Ok(stm32_programmer_port(&erase_cli))).await?;
            push_log(
                self,
                &mut log,
                "Performing full chip erase (required on STM32F7)…",
            );
            let erase_cli = cli.clone();
            let erase_port = port.clone();
            let erase_output =
                blocking_flash_step(move || stm32_full_chip_erase(&erase_cli, &erase_port)).await?;
            for line in erase_output
                .lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
            {
                push_log(self, &mut log, line);
            }
        }

        push_log(self, &mut log, format!("Flashing with {}…", cli.display()));
        let flash_output =
            blocking_flash_step(move || flash_recovery_with_stm32_programmer(&cli, &files)).await?;
        for line in flash_output
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
        {
            push_log(self, &mut log, line);
        }

        let message = "Recovery flash complete. Disconnect USB, power-cycle the ECU, then reconnect in normal mode.";
        push_log(self, &mut log, message);
        install_bundled_ini(self, &app_firmware, &mut log).await;
        Ok(FirmwareUpdateResult {
            success: true,
            log,
            message: message.to_string(),
            should_reconnect: false,
        })
    }
}

/// Why a normal update can't start yet, in words for the button's hint;
/// `None` when it can. `file` is the picked firmware file, `method` "dfu" or
/// "openblt", `address` a raw `.bin`'s flash address, read from it or typed.
pub fn update_blocker(
    connected: bool,
    file: Option<&str>,
    method: &str,
    guidance: Option<&FirmwareUpdateGuidance>,
    tools: Option<&FirmwareFlasherInfo>,
    acknowledged: bool,
    address: &str,
) -> Option<String> {
    let guidance = guidance?;
    if !guidance.dfu_available && !guidance.openblt_available {
        return Some("This ECU's definition has no firmware update command.".into());
    }
    if method == "openblt" {
        return Some(
            "Serial updates (OpenBLT) are switched off: they can brick the ECU. Use DFU, or \
             the firmware project's own tool."
                .into(),
        );
    }
    if !guidance.dfu_available {
        return Some("This ECU's definition has no DFU command.".into());
    }
    if !connected {
        return Some(
            "Connect to the ECU first: the update starts by asking it to restart \
                     into its bootloader."
                .into(),
        );
    }
    let Some(file) = file.filter(|f| !f.trim().is_empty()) else {
        return Some("Choose a firmware file.".into());
    };
    if tools.is_some_and(|t| t.stm32_programmer_cli.is_none() && t.dfu_util.is_none()) {
        return Some("Install STM32CubeProgrammer or dfu-util first.".into());
    }
    let ext = firmware_extension(Path::new(file));
    if tools.is_some_and(|t| t.stm32_programmer_cli.is_none()) && !dfu_util_takes(&ext) {
        return Some(NEEDS_STM32_PROGRAMMER.into());
    }
    if file.to_ascii_lowercase().ends_with(".bin") {
        if let Err(e) =
            parse_flash_address(Some(address)).and_then(|a| a.ok_or_else(|| NO_ADDRESS.to_string()))
        {
            return Some(e);
        }
    }
    if guidance.requires_risk_acknowledgement && !acknowledged {
        return Some("Tick that you understand the risk.".into());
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
    tools: Option<&FirmwareFlasherInfo>,
) -> Option<String> {
    let Some(app) = app.filter(|a| !a.trim().is_empty()) else {
        return Some("Choose the application firmware file.".into());
    };
    let mut holds_bootloader = false;
    if app.to_ascii_lowercase().ends_with(".bin") {
        match parse_flash_address(Some(address)) {
            Ok(Some(a)) => holds_bootloader = a == FLASH_START,
            Ok(None) => return Some(NO_ADDRESS.into()),
            Err(e) => return Some(e),
        }
    }
    if !holds_bootloader && bootloader.is_none_or(|b| b.trim().is_empty()) {
        return Some("Choose the OpenBLT bootloader file.".into());
    }
    if tools.is_some_and(|t| t.stm32_programmer_cli.is_none()) {
        return Some("Install STM32CubeProgrammer first: recovery needs it.".into());
    }
    None
}

#[cfg(test)]
mod tests {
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

    /// A definition file for the ECU `signature` names.
    fn definition(dir: &Path, name: &str, signature: &str) {
        let text = format!("[MegaTune]\nsignature = \"{signature}\"\n");
        fs::write(dir.join(name), text).unwrap();
    }

    fn bundled(firmware: &Path, current: &str) -> Option<String> {
        let found = find_bundled_ini(firmware, current)?;
        Some(found.file_name()?.to_str()?.to_string())
    }

    #[test]
    fn the_bundled_ini_is_one_for_this_ecu() {
        const PROTEUS: &str = "rusEFI (FOME) main.2026.12.20.proteus_f4.1";
        let dir = tempfile::tempdir().unwrap();
        let bin = write(dir.path(), "fome.bin");
        assert_eq!(bundled(&bin, PROTEUS), None);

        // A download folder, with what else was downloaded.
        write(dir.path(), "broken.ini");
        definition(dir.path(), "a_speeduino.ini", "speeduino 202501");
        definition(
            dir.path(),
            "fome.ini",
            "rusEFI (FOME) main.2026.12.20.mre_f4.2",
        );
        assert_eq!(bundled(&bin, PROTEUS), None);

        definition(
            dir.path(),
            "x_proteus.ini",
            "rusEFI (FOME) main.2027.01.03.proteus_f4.3",
        );
        assert_eq!(bundled(&bin, PROTEUS).as_deref(), Some("x_proteus.ini"));
        // Of two that fit, the one named like the firmware.
        let named = write(dir.path(), "y_proteus.bin");
        definition(dir.path(), "y_proteus.ini", PROTEUS);
        assert_eq!(bundled(&named, PROTEUS).as_deref(), Some("y_proteus.ini"));

        // Firmware of another project makes another ECU of the board, and
        // needs that project's definition.
        let rusefi = "rusEFI main.2026.12.20.proteus_f4.4";
        definition(dir.path(), "z_rusefi.ini", rusefi);
        let bin = dir.path().join("rusefi.bin");
        fs::write(&bin, format!("\0\0{rusefi}\0")).unwrap();
        assert_eq!(bundled(&bin, PROTEUS).as_deref(), Some("z_rusefi.ini"));
    }

    use crate::events::Event;
    use crate::test_fixtures::{session_with_project, INI_SYMBOLS};
    use crate::testing::RecordingHost;
    use std::sync::Arc;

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

    fn dfu_only_ini() -> String {
        FIRMWARE_INI.replace("cmd_openblt = \"Z\\x00\\xbc\\x00\\x00\"\n", "")
    }

    fn no_commands_ini() -> String {
        dfu_only_ini().replace("cmd_dfu = \"Z\\x00\\xba\\x00\\x00\"\n", "")
    }

    /// Points tool lookup at `dir` (and only there) until dropped. Hold
    /// [`INI_SYMBOLS`] while it lives: the setting is process-wide.
    struct FakeTools;

    impl FakeTools {
        fn in_dir(dir: &Path) -> Self {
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

    /// A session with `ini`'s project open, connected to a simulated ECU.
    /// Keep the simulator for the length of the test.
    async fn connected(
        ini: &str,
    ) -> (
        Arc<Backend>,
        Arc<RecordingHost>,
        tempfile::TempDir,
        libretune_core::simulator::EcuSimulator,
    ) {
        let (session, host, dir) = session_with_project(ini).await;
        let session = Arc::new(session);
        let simulator = crate::test_fixtures::connect_simulator(&session).await;
        (session, host, dir, simulator)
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
            ("openblt", "rusefi.bin", "raw_bin", "low", false, 0),
            ("openblt", "rusefi.hex", "hex", "medium", false, 1),
            (
                "openblt",
                "rusefi_update.srec",
                "update_srec",
                "low",
                false,
                0,
            ),
            ("openblt", "rusefi.s19", "srec", "low", false, 0),
            ("openblt", "rusefi.dfu", "dfu_package", "high", true, 1),
            ("openblt", "rusefi.elf", "unknown", "high", true, 1),
            ("dfu", "rusefi.hex", "hex", "low", false, 0),
            ("dfu", "rusefi.dfu", "dfu_package", "low", false, 0),
            ("dfu", "rusefi.bin", "raw_bin", "medium", false, 1),
            ("dfu", "rusefi.srec", "srec", "medium", false, 1),
            ("dfu", "rusefi.elf", "unknown", "low", false, 0),
        ];
        for (method, file, kind, risk, ack, warnings) in cases {
            let g = classify_firmware_file(Path::new(file), method);
            assert_eq!(
                (g.file_kind.as_str(), g.risk_level.as_str()),
                (kind, risk),
                "{method} {file}"
            );
            assert_eq!(g.requires_risk_acknowledgement, ack, "{method} {file}");
            assert_eq!(g.warnings.len(), warnings, "{method} {file}");
        }
        assert_eq!(
            classify_firmware_file(Path::new("a.bin"), "openblt").suggested_file_hint,
            "firmware/build/rusefi.bin"
        );
        assert!(classify_firmware_file(Path::new("a.bin"), "dfu")
            .suggested_file_hint
            .contains("rusefi.hex"));
    }

    #[test]
    fn firmware_and_recovery_files_are_checked_before_flashing() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("missing.bin");
        assert!(validate_firmware_file(&missing, "dfu")
            .unwrap_err()
            .starts_with("Firmware file not found"));
        let elf = write(dir.path(), "rusefi.elf");
        assert!(validate_firmware_file(&elf, "dfu")
            .unwrap_err()
            .starts_with("DFU update expects"));
        assert!(validate_firmware_file(&elf, "openblt")
            .unwrap_err()
            .starts_with("Serial update expects"));
        for name in ["a.dfu", "a.hex", "a.bin", "a.s19", "a.srec"] {
            let file = write(dir.path(), name);
            assert_eq!(validate_firmware_file(&file, "dfu"), Ok(()), "{name}");
        }
        assert_eq!(
            validate_recovery_image(&missing, "Bootloader"),
            Err(format!("Bootloader file not found: {}", missing.display()))
        );
        let srec = write(dir.path(), "app.srec");
        assert_eq!(
            validate_recovery_image(&srec, "Application"),
            Err("Application must be a .bin or .hex file (got .srec)".to_string())
        );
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
    #[tokio::test]
    async fn flasher_info_lists_the_tools_found() {
        let _lock = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        let tools = tempfile::tempdir().unwrap();
        let _fake = FakeTools::in_dir(tools.path());
        let info = session.get_firmware_flasher_info().await.unwrap();
        assert_eq!(
            (
                info.stm32_programmer_cli,
                info.dfu_util,
                info.bootcommander,
                info.objcopy
            ),
            (None, None, None, None)
        );

        for name in [
            "STM32_Programmer_CLI",
            "dfu-util",
            "BootCommander",
            "arm-none-eabi-objcopy",
        ] {
            write(tools.path(), name);
        }
        let info = session.get_firmware_flasher_info().await.unwrap();
        let shown = |name: &str| Some(tools.path().join(name).display().to_string());
        assert_eq!(info.stm32_programmer_cli, shown("STM32_Programmer_CLI"));
        assert_eq!(info.dfu_util, shown("dfu-util"));
        assert_eq!(info.bootcommander, shown("BootCommander"));
        assert_eq!(info.objcopy, shown("arm-none-eabi-objcopy"));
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
        definition(
            bundle.path(),
            "epicefi_board.ini",
            "epicEFI master.2026.09.02 a",
        );
        definition(
            bundle.path(),
            "rusefi_board.ini",
            "rusEFI master.2026.10.02 b",
        );
        let hint = session
            .suggest_firmware_companion(bin.display().to_string())
            .await
            .unwrap();
        assert_eq!(hint.companion_kind, "bin");
        // The loaded INI is rusEFI's, so epicEFI's isn't offered.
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
            ("rusefi.hex", "rusefi.hex includes flash addresses"),
            ("rusefi.dfu", "Pre-packaged DFU image"),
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

        // Both offered: DFU is recommended, as serial (OpenBLT) updates are
        // refused by `update_ecu_firmware`.
        let (session, _host, _dir) = session_with_project(FIRMWARE_INI).await;
        let g = session
            .get_firmware_update_guidance(Some(String::new()), "dfu".into())
            .await
            .unwrap();
        assert_eq!(g.file_kind, "none");
        assert_eq!(g.recommended_method, "dfu");
        assert_eq!(g.suggested_file_hint, "firmware/build/rusefi.hex");
        assert!(g.openblt_available && g.dfu_available);
        assert_eq!((g.risk_level.as_str(), g.warnings.len()), ("low", 0));

        // A .hex sent over serial is a medium risk, with a word on why.
        let g = session
            .get_firmware_update_guidance(Some("rusefi.hex".into()), "openblt".into())
            .await
            .unwrap();
        assert_eq!(g.file_kind, "hex");
        assert_eq!(g.risk_level, "medium");
        assert!(!g.warnings.is_empty());

        let (session, _host, _dir) = session_with_project(&dfu_only_ini()).await;
        let g = session
            .get_firmware_update_guidance(None, "dfu".into())
            .await
            .unwrap();
        assert_eq!(g.recommended_method, "dfu");
        assert_eq!(g.suggested_file_hint, "firmware/build/rusefi.hex");
        assert!(!g.openblt_available && g.dfu_available);
        let g = session
            .get_firmware_update_guidance(Some("rusefi.bin".into()), "openblt".into())
            .await
            .unwrap();
        assert_eq!(g.recommended_method, "dfu");
        assert_eq!(
            g.warnings,
            ["This ECU supports DFU with rusefi.hex — recommended for routine updates."]
        );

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
            .update_ecu_firmware(path.into(), method.into(), address.map(Into::into), false)
            .await
            .unwrap_err()
            .to_string()
    }

    #[tokio::test]
    async fn an_update_is_refused_before_anything_is_sent() {
        let _lock = INI_SYMBOLS.lock().await;
        let files = tempfile::tempdir().unwrap();
        let hex = write(files.path(), "rusefi.hex").display().to_string();
        let bin = write(files.path(), "rusefi.bin").display().to_string();
        let whole = image(files.path(), "fome.bin", 0x0800_0000)
            .display()
            .to_string();
        let session = Backend::for_test();
        assert!(refusal(&session, &bin, "openblt", None)
            .await
            .starts_with("Serial (OpenBLT) firmware update is disabled"));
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
            "Not connected to ECU"
        );
        assert!(log_events(&host).is_empty());
        assert!(log_events(&host2).is_empty());
    }

    #[tokio::test]
    async fn with_nothing_to_write_with_the_ecu_is_left_running() {
        let _lock = INI_SYMBOLS.lock().await;
        let tools = tempfile::tempdir().unwrap();
        let _fake = FakeTools::in_dir(tools.path());
        let (session, _host, _dir, _ecu) = connected(FIRMWARE_INI).await;
        let files = tempfile::tempdir().unwrap();
        let hex = write(files.path(), "rusefi.hex");
        let err = session
            .update_ecu_firmware(hex.display().to_string(), "dfu".into(), None, false)
            .await
            .unwrap_err();
        assert!(err.to_string().starts_with("No DFU flasher found."));
        assert!(session.connection.lock().await.is_some());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dfu_util_is_not_given_a_hex_file() {
        let _lock = INI_SYMBOLS.lock().await;
        let tools = tempfile::tempdir().unwrap();
        fake_tool(tools.path(), "dfu-util", 0);
        let _fake = FakeTools::in_dir(tools.path());
        let (session, _host, _dir, _ecu) = connected(FIRMWARE_INI).await;
        let files = tempfile::tempdir().unwrap();
        let hex = write(files.path(), "rusefi.hex");
        let err = session
            .update_ecu_firmware(hex.display().to_string(), "dfu".into(), None, false)
            .await
            .unwrap_err();
        assert!(err.to_string().starts_with("dfu-util can't read"), "{err}");
        assert!(calls(tools.path()).is_empty());
        assert!(session.connection.lock().await.is_some());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_dfu_update_flashes_with_stm32_programmer_and_installs_the_bundled_ini() {
        let _lock = INI_SYMBOLS.lock().await;
        let tools = tempfile::tempdir().unwrap();
        fake_tool(tools.path(), "STM32_Programmer_CLI", 0);
        fake_tool(tools.path(), "dfu-util", 0);
        let _fake = FakeTools::in_dir(tools.path());
        let (session, host, _dir, _ecu) = connected(FIRMWARE_INI).await;

        let bundle = tempfile::tempdir().unwrap();
        let bin = image(bundle.path(), "rusefi.bin", 0x0800_0000);
        let newer = FIRMWARE_INI.replace("2026.09.02", "2026.12.01");
        fs::write(bundle.path().join("rusefi.ini"), newer).unwrap();

        let result = session
            .update_ecu_firmware(bin.display().to_string(), "dfu".into(), None, false)
            .await
            .unwrap();

        // STM32CubeProgrammer is preferred over dfu-util, on the port it
        // lists, with a .bin written where it was built to start.
        assert_eq!(
            calls(tools.path()),
            [
                "-l".to_string(),
                format!("-c port=USB2 -w {} 0x08000000 -v -s", bin.display()),
            ]
        );
        assert!(result.success);
        assert!(!result.should_reconnect);
        assert!(result
            .message
            .starts_with("Firmware update complete. Power-cycle the ECU"));
        assert_eq!(
            result.log,
            [
                "Preparing firmware update…".to_string(),
                "Sending cmd_dfu to ECU…".to_string(),
                "Disconnected — waiting for bootloader USB device…".to_string(),
                format!(
                    "Flashing .bin at 0x08000000 with {}…",
                    tools.path().join("STM32_Programmer_CLI").display()
                ),
                "Download verified successfully".to_string(),
                result.message.clone(),
                "Copied rusefi.ini from the firmware folder into the project.".to_string(),
            ]
        );
        // Each line went to the frontend as it happened.
        assert_eq!(log_events(&host), result.log);
        assert!(session.connection.lock().await.is_none());
        assert_eq!(
            session.definition.lock().await.as_ref().unwrap().signature,
            "rusEFI master.2026.12.01 test"
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn dfu_util_flashes_when_stm32_programmer_is_missing() {
        let _lock = INI_SYMBOLS.lock().await;
        let tools = tempfile::tempdir().unwrap();
        fake_tool(tools.path(), "dfu-util", 0);
        let _fake = FakeTools::in_dir(tools.path());
        let (session, _host, _dir, _ecu) = connected(FIRMWARE_INI).await;
        let files = tempfile::tempdir().unwrap();
        let bin = write(files.path(), "rusefi.bin");

        let result = session
            .update_ecu_firmware(
                bin.display().to_string(),
                "dfu".into(),
                Some("0x08010000".into()),
                false,
            )
            .await
            .unwrap();
        assert_eq!(
            calls(tools.path()),
            [format!("-a 0 -s 0x8010000:leave -D {}", bin.display())]
        );
        assert_eq!(
            result.log[3],
            format!("Flashing with {}…", tools.path().join("dfu-util").display())
        );
    }

    #[cfg(unix)]
    #[test]
    fn the_flashers_are_given_each_file_kind_its_way() {
        let tools = tempfile::tempdir().unwrap();
        fake_tool(tools.path(), "cli", 0);
        fake_tool(tools.path(), "dfu", 1);
        let cli = tools.path().join("cli");
        let hex = write(tools.path(), "rusefi.hex");
        let bin = write(tools.path(), "rusefi.bin");

        flash_with_stm32_programmer(&cli, &hex, None).unwrap();
        assert!(flash_with_stm32_programmer(&cli, &bin, None)
            .unwrap_err()
            .starts_with("Binary (.bin) files require a flash start address"));
        let err = flash_with_dfu_util(&tools.path().join("dfu"), &hex, None).unwrap_err();
        assert_eq!(err, "dfu-util failed:\nDownload verified successfully\n");
        assert!(flash_with_dfu_util(&cli, &bin, None)
            .unwrap_err()
            .starts_with("Binary (.bin) files require a flash start address"));
        assert_eq!(
            calls(tools.path()),
            [
                "-l".to_string(),
                format!("-c port=USB2 -w {} -v -s", hex.display()),
                // The port is looked up before the missing address is noticed.
                "-l".to_string(),
                format!("-a 0 -s :leave -D {}", hex.display()),
            ]
        );

        let err = stm32_full_chip_erase(&tools.path().join("dfu"), "USB3").unwrap_err();
        assert_eq!(
            err,
            "Full chip erase failed (port=USB3):\nDownload verified successfully\n"
        );
        let err = flash_with_stm32_programmer(&tools.path().join("dfu"), &hex, None).unwrap_err();
        assert!(err.starts_with("STM32_Programmer_CLI failed (port=USB2):"));
        assert!(run_command_capture(&tools.path().join("absent"), &[])
            .unwrap_err()
            .starts_with("Failed to run"));
    }

    #[tokio::test]
    async fn a_recovery_checks_its_images_and_needs_stm32_programmer() {
        let _lock = INI_SYMBOLS.lock().await;
        let tools = tempfile::tempdir().unwrap();
        let _fake = FakeTools::in_dir(tools.path());
        let session = Backend::for_test();
        let files = tempfile::tempdir().unwrap();
        let boot = write(files.path(), "openblt.bin").display().to_string();
        let app = write(files.path(), "rusefi.hex").display().to_string();
        let srec = write(files.path(), "rusefi.srec").display().to_string();
        let bin = write(files.path(), "rusefi.bin").display().to_string();
        let app_bin = image(files.path(), "app.bin", 0x0800_8000)
            .display()
            .to_string();
        let recover = |boot: &str, app: &str, address: Option<&str>| {
            session.recover_ecu_firmware_dfu(
                boot.to_string(),
                app.to_string(),
                address.map(str::to_string),
                false,
            )
        };
        assert!(recover("/nonexistent/openblt.bin", &app, None)
            .await
            .unwrap_err()
            .to_string()
            .starts_with("Bootloader file not found"));
        assert_eq!(
            recover(&boot, &srec, None).await.unwrap_err().to_string(),
            "Application must be a .bin or .hex file (got .srec)"
        );
        assert_eq!(
            recover(&boot, &bin, Some("x"))
                .await
                .unwrap_err()
                .to_string(),
            "Invalid flash address: x"
        );
        // An application picked as the bootloader would leave none.
        assert!(recover(&app_bin, &app, None)
            .await
            .unwrap_err()
            .to_string()
            .starts_with("app.bin is built to start at 0x08008000, not 0x08000000."));
        assert_eq!(
            recover(&boot, &app, None).await.unwrap_err().to_string(),
            "STM32CubeProgrammer (STM32_Programmer_CLI) is required for DFU recovery."
        );
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_recovery_erases_then_writes_the_bootloader_and_the_application() {
        let _lock = INI_SYMBOLS.lock().await;
        let tools = tempfile::tempdir().unwrap();
        fake_tool(tools.path(), "STM32_Programmer_CLI", 0);
        let _fake = FakeTools::in_dir(tools.path());
        let host = RecordingHost::new();
        let session = Backend::new(host.clone());
        let files = tempfile::tempdir().unwrap();
        let boot_bin = write(files.path(), "openblt.bin");
        let app_bin = write(files.path(), "rusefi.bin");
        let boot_hex = write(files.path(), "openblt.hex");
        let app_hex = write(files.path(), "rusefi.hex");
        // No project is open, so there is none to copy the bundled INI into.
        const SIGNATURE: &str = "rusEFI master.2026.09.02 test";
        definition(files.path(), "rusefi.ini", SIGNATURE);

        let result = session
            .recover_ecu_firmware_dfu(
                boot_bin.display().to_string(),
                app_bin.display().to_string(),
                Some("08010000".into()),
                true,
            )
            .await
            .unwrap();
        assert_eq!(
            calls(tools.path()),
            [
                "-l".to_string(),
                "-c port=USB2 -e all".to_string(),
                "-l".to_string(),
                format!(
                    "-c port=USB2 -w {} 0x08000000 -w {} 0x08010000 -v -s",
                    boot_bin.display(),
                    app_bin.display()
                ),
            ]
        );
        assert!(result.success && !result.should_reconnect);
        assert_eq!(
            result.log[0],
            "Starting DFU recovery (OpenBLT bootloader + application)…"
        );
        assert_eq!(
            result.log[2],
            format!("Writing {} @ 0x08010000", app_bin.display())
        );
        assert_eq!(
            result.log[3],
            "Performing full chip erase (required on STM32F7)…"
        );
        assert_eq!(result.log.last(), Some(&result.message));
        assert!(session.definition.lock().await.is_none());
        assert_eq!(log_events(&host), result.log);

        // An INI that does not parse is reported and the recovery still
        // succeeds.
        *session.definition.lock().await = Some(crate::test_fixtures::parse(FIRMWARE_INI));
        let broken = format!("[MegaTune]\nsignature = \"{SIGNATURE}\"\n#include \"missing.inc\"\n");
        fs::write(files.path().join("rusefi.ini"), broken).unwrap();

        // Addresses are given only for raw images; a .hex carries its own. An
        // image with the bootloader in it is written alone.
        let app_built = image(files.path(), "app.bin", 0x0802_0000);
        let whole = image(files.path(), "fome.bin", 0x0800_0000);
        let pairs = [
            (&boot_bin, &app_hex, "{b} 0x08000000 -w {a} -v -s"),
            (&boot_hex, &app_built, "{b} -w {a} 0x08020000 -v -s"),
            (&boot_hex, &whole, "{a} 0x08000000 -v -s"),
            (&boot_hex, &app_hex, "{b} -w {a} -v -s"),
        ];
        for (boot, app, expected) in pairs {
            fs::remove_file(tools.path().join("calls.log")).unwrap();
            session
                .recover_ecu_firmware_dfu(
                    boot.display().to_string(),
                    app.display().to_string(),
                    None,
                    false,
                )
                .await
                .unwrap();
            assert!(log_events(&host)
                .last()
                .unwrap()
                .starts_with("Could not install bundled INI rusefi.ini: Failed to parse INI file"));
            let expected = expected
                .replace("{b}", &boot.display().to_string())
                .replace("{a}", &app.display().to_string());
            assert_eq!(
                calls(tools.path()),
                ["-l".to_string(), format!("-c port=USB2 -w {expected}")]
            );
        }

        fake_tool(tools.path(), "STM32_Programmer_CLI", 1);
        let err = session
            .recover_ecu_firmware_dfu(
                boot_hex.display().to_string(),
                app_hex.display().to_string(),
                None,
                false,
            )
            .await
            .unwrap_err();
        assert!(err
            .to_string()
            .starts_with("Recovery flash failed (port=USB2):"));
    }

    #[tokio::test]
    async fn releasing_the_serial_port_drops_the_connection() {
        let _lock = INI_SYMBOLS.lock().await;
        let (session, _host, _dir, _ecu) = connected(FIRMWARE_INI).await;
        session.release_serial_port_blockers().await.unwrap();
        assert!(session.connection.lock().await.is_none());
        assert!(session.streaming_task.lock().await.is_none());
    }

    #[test]
    fn an_update_says_what_it_still_needs() {
        use super::{update_blocker, FirmwareFlasherInfo, FirmwareUpdateGuidance};
        let guidance = FirmwareUpdateGuidance {
            recommended_method: "dfu".into(),
            file_kind: "hex".into(),
            risk_level: "low".into(),
            warnings: Vec::new(),
            requires_risk_acknowledgement: false,
            suggested_file_hint: String::new(),
            openblt_available: true,
            dfu_available: true,
        };
        let tools = FirmwareFlasherInfo {
            stm32_programmer_cli: None,
            dfu_util: Some("/usr/local/bin/dfu-util".into()),
            bootcommander: None,
            objcopy: None,
        };
        let check = |connected, file, method, ack, address| {
            update_blocker(
                connected,
                file,
                method,
                Some(&guidance),
                Some(&tools),
                ack,
                address,
            )
        };
        assert!(check(true, Some("a.dfu"), "openblt", false, "")
            .unwrap()
            .contains("switched off"));
        assert!(check(false, Some("a.dfu"), "dfu", false, "")
            .unwrap()
            .starts_with("Connect"));
        assert!(check(true, None, "dfu", false, "")
            .unwrap()
            .contains("Choose"));
        assert_eq!(check(true, Some("a.dfu"), "dfu", false, ""), None);
        for text in ["a.hex", "a.SREC"] {
            let why = check(true, Some(text), "dfu", false, "").unwrap();
            assert!(why.starts_with("dfu-util can't read"), "{text}: {why}");
        }
        assert!(check(true, Some("a.BIN"), "dfu", false, "")
            .unwrap()
            .contains("address"));
        assert!(check(true, Some("a.bin"), "dfu", false, "zz").is_some());
        assert_eq!(check(true, Some("a.bin"), "dfu", false, "0x08008000"), None);
        let risky = FirmwareUpdateGuidance {
            requires_risk_acknowledgement: true,
            ..guidance.clone()
        };
        let ask = |ack| {
            update_blocker(
                true,
                Some("a.dfu"),
                "dfu",
                Some(&risky),
                Some(&tools),
                ack,
                "",
            )
        };
        assert!(ask(false).unwrap().contains("risk"));
        assert_eq!(ask(true), None);
        let none = FirmwareFlasherInfo {
            dfu_util: None,
            ..tools.clone()
        };
        assert!(update_blocker(
            true,
            Some("a.dfu"),
            "dfu",
            Some(&guidance),
            Some(&none),
            false,
            ""
        )
        .unwrap()
        .contains("Install"));
        assert_eq!(
            update_blocker(true, Some("a.dfu"), "dfu", None, Some(&tools), false, ""),
            None,
            "nothing is said before the guidance has come"
        );
    }

    #[test]
    fn a_recovery_says_what_it_still_needs() {
        use super::{recovery_blocker, FirmwareFlasherInfo};
        let tools = FirmwareFlasherInfo {
            stm32_programmer_cli: Some("/opt/st/STM32_Programmer_CLI".into()),
            dfu_util: None,
            bootcommander: None,
            objcopy: None,
        };
        assert!(
            recovery_blocker(None, Some("a.bin"), "0x08008000", Some(&tools))
                .unwrap()
                .contains("bootloader")
        );
        assert!(
            recovery_blocker(Some("b.bin"), None, "0x08008000", Some(&tools))
                .unwrap()
                .contains("application")
        );
        assert!(recovery_blocker(Some("b.bin"), Some("a.bin"), "", Some(&tools)).is_some());
        assert_eq!(
            recovery_blocker(None, Some("fome.bin"), "0x08000000", Some(&tools)),
            None,
            "the file holds the bootloader"
        );
        assert_eq!(
            recovery_blocker(Some("b.bin"), Some("a.hex"), "", Some(&tools)),
            None,
            "a .hex needs no address"
        );
        assert_eq!(
            recovery_blocker(Some("b.bin"), Some("a.bin"), "0x08008000", Some(&tools)),
            None
        );
        let missing = FirmwareFlasherInfo {
            stm32_programmer_cli: None,
            ..tools
        };
        assert!(
            recovery_blocker(Some("b.bin"), Some("a.bin"), "0x08008000", Some(&missing))
                .unwrap()
                .contains("STM32CubeProgrammer")
        );
    }
}
