//! STM32 chips in DFU mode on this computer's USB, opened without another
//! program.

use libretune_core::dfu::{DfuPort, FlashLayout, UsbError};
use nusb::transfer::{ControlIn, ControlOut, ControlType, Recipient, TransferError};
use nusb::{DeviceInfo, MaybeFuture as _};
use std::time::Duration;

/// The USB ids of the loader in every STM32's ROM.
const ST_DFU: (u16, u16) = (0x0483, 0xDF11);

/// A DFU interface in its loader (USB class, subclass and protocol).
const DFU_MODE: (u8, u8, u8) = (0xFE, 1, 2);

/// The descriptor that says how much one request may carry, and how much
/// that is when it is missing.
const DFU_FUNCTIONAL: u8 = 0x21;
const TRANSFER_SIZE: usize = 1024;

const ANSWER: Duration = Duration::from_secs(3);

/// Where to look for boards in DFU mode; tests put a simulated one here.
pub(crate) trait DfuPorts: Send + Sync + 'static {
    /// How many are plugged in.
    fn count(&self) -> Result<usize, String>;
    /// Open the only one. The error says what the user can do.
    fn open(&self) -> Result<Box<dyn DfuPort>, String>;
}

pub(crate) struct SystemDfu;

fn boards() -> Result<Vec<DeviceInfo>, String> {
    if cfg!(test) {
        // The tests' boards are simulated; one on this computer is left alone.
        return Ok(Vec::new());
    }
    let all = nusb::list_devices()
        .wait()
        .map_err(|e| format!("LibreTune couldn't look at the USB devices: {e}."))?;
    Ok(all
        .filter(|d| (d.vendor_id(), d.product_id()) == ST_DFU)
        .collect())
}

impl DfuPorts for SystemDfu {
    fn count(&self) -> Result<usize, String> {
        boards().map(|b| b.len())
    }

    fn open(&self) -> Result<Box<dyn DfuPort>, String> {
        let boards = boards()?;
        let [board] = boards.as_slice() else {
            return Err("The board isn't there any more.".into());
        };
        let device = board.open().wait().map_err(|e| no_access(&e))?;
        let other =
            |e: String| format!("LibreTune couldn't read the board's USB description: {e}.");
        let config = device
            .active_configuration()
            .map_err(|e| other(e.to_string()))?;
        let mut size = None;
        let mut flash = None;
        for alt in config.interface_alt_settings() {
            if (alt.class(), alt.subclass(), alt.protocol()) != DFU_MODE {
                continue;
            }
            // Listed once, after the last of the interface's settings.
            size = size.or_else(|| {
                let of_dfu = alt
                    .descriptors()
                    .find(|d| d.descriptor_type() == DFU_FUNCTIONAL)?;
                let bytes = of_dfu.as_bytes().get(5..7)?;
                Some(usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
            });
            let Some(index) = alt.string_index().filter(|_| flash.is_none()) else {
                continue;
            };
            let language = device
                .get_string_descriptor_supported_languages(ANSWER)
                .wait()
                .ok()
                .and_then(|mut l| l.next())
                .unwrap_or(0x0409);
            let name = device
                .get_string_descriptor(index, language, ANSWER)
                .wait()
                .map_err(|e| other(e.to_string()))?;
            if FlashLayout::read(&name).is_some() {
                flash = Some((alt.interface_number(), alt.alternate_setting(), name));
            }
        }
        let (number, setting, name) =
            flash.ok_or_else(|| other("it names no flash that can be written".into()))?;
        let interface = device
            .detach_and_claim_interface(number)
            .wait()
            .map_err(|e| no_access(&e))?;
        interface
            .set_alt_setting(setting)
            .wait()
            .map_err(|e| no_access(&e))?;
        Ok(Box::new(UsbDfu {
            interface,
            name,
            transfer_size: size.unwrap_or(TRANSFER_SIZE),
        }))
    }
}

/// Why the board can't be opened, with what helps on this system.
fn no_access(e: &nusb::Error) -> String {
    use nusb::ErrorKind;
    match e.kind() {
        ErrorKind::Busy => "Another program is using the board. Close it, then write again.".into(),
        ErrorKind::PermissionDenied if cfg!(target_os = "linux") => {
            "Linux doesn't let you use a board in DFU mode yet. The manual's Firmware page has \
             the rule to add, once."
                .into()
        }
        _ if cfg!(windows) => format!(
            "Windows couldn't open the board: {e}. If you haven't yet, install \
             STM32CubeProgrammer, which brings a driver for DFU mode, then write again."
        ),
        _ => format!("LibreTune couldn't open the board: {e}."),
    }
}

struct UsbDfu {
    interface: nusb::Interface,
    name: String,
    transfer_size: usize,
}

fn usb_error(e: TransferError) -> UsbError {
    match e {
        TransferError::Stall => UsbError::Stall,
        TransferError::Disconnected => UsbError::Gone,
        e => UsbError::Other(e.to_string()),
    }
}

impl DfuPort for UsbDfu {
    fn name(&self) -> &str {
        &self.name
    }

    fn transfer_size(&self) -> usize {
        self.transfer_size
    }

    fn send(
        &mut self,
        request: u8,
        value: u16,
        data: &[u8],
        timeout: Duration,
    ) -> Result<(), UsbError> {
        let request = ControlOut {
            control_type: ControlType::Class,
            recipient: Recipient::Interface,
            request,
            value,
            index: self.interface.interface_number().into(),
            data,
        };
        let sent = self.interface.control_out(request, timeout).wait();
        sent.map_err(usb_error)
    }

    fn receive(
        &mut self,
        request: u8,
        value: u16,
        len: usize,
        timeout: Duration,
    ) -> Result<Vec<u8>, UsbError> {
        let request = ControlIn {
            control_type: ControlType::Class,
            recipient: Recipient::Interface,
            request,
            value,
            index: self.interface.interface_number().into(),
            length: len as u16,
        };
        let got = self.interface.control_in(request, timeout).wait();
        got.map_err(usb_error)
    }
}
