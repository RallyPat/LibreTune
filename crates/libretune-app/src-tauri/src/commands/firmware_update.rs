//! ECU firmware update via DFU or OpenBLT bootloaders.
//!
//! The work is in `libretune_session::firmware_update`.

use crate::state::AppState;
use libretune_session::firmware_update::{
    FirmwareCompanionSuggestion, FirmwareFlasherInfo, FirmwareUpdateGuidance, FirmwareUpdateResult,
};

/// Detect available external flash tools on the system.
#[tauri::command]
pub async fn get_firmware_flasher_info(
    state: tauri::State<'_, AppState>,
) -> Result<FirmwareFlasherInfo, String> {
    Ok(state.get_firmware_flasher_info().await?)
}

/// Optional hint when the user picks a firmware file.
#[tauri::command]
pub async fn suggest_firmware_companion(
    state: tauri::State<'_, AppState>,
    firmware_path: String,
) -> Result<FirmwareCompanionSuggestion, String> {
    Ok(state.suggest_firmware_companion(firmware_path).await?)
}

/// Free a blocked COM port after a failed firmware flash (e.g. stuck BootCommander).
#[tauri::command]
pub async fn release_serial_port_blockers(state: tauri::State<'_, AppState>) -> Result<(), String> {
    Ok(state.release_serial_port_blockers().await?)
}

/// Analyze a firmware file and return safety guidance for the chosen update method.
#[tauri::command]
pub async fn get_firmware_update_guidance(
    state: tauri::State<'_, AppState>,
    firmware_path: Option<String>,
    method: String,
) -> Result<FirmwareUpdateGuidance, String> {
    Ok(state
        .get_firmware_update_guidance(firmware_path, method)
        .await?)
}

/// Full firmware update workflow: enter bootloader, flash, return tool output.
#[tauri::command]
pub async fn update_ecu_firmware(
    state: tauri::State<'_, AppState>,
    firmware_path: String,
    method: String,
    bin_flash_address: Option<String>,
    acknowledge_risk: bool,
) -> Result<FirmwareUpdateResult, String> {
    Ok(state
        .update_ecu_firmware(firmware_path, method, bin_flash_address, acknowledge_risk)
        .await?)
}

/// DFU recovery for ECUs that no longer boot after an app-only flash.
/// Does not require an ECU connection — put the board in DFU manually first.
#[tauri::command]
pub async fn recover_ecu_firmware_dfu(
    state: tauri::State<'_, AppState>,
    bootloader_path: String,
    app_firmware_path: String,
    app_flash_address: Option<String>,
    full_erase: bool,
) -> Result<FirmwareUpdateResult, String> {
    Ok(state
        .recover_ecu_firmware_dfu(
            bootloader_path,
            app_firmware_path,
            app_flash_address,
            full_erase,
        )
        .await?)
}
