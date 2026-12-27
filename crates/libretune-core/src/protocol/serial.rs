//! Serial port handling
//!
//! Provides low-level serial port access for ECU communication.

use serialport::{SerialPort, SerialPortInfo, SerialPortType};
use std::collections::HashMap;
#[cfg(target_os = "linux")]
use std::fs;
use std::time::Duration;

use super::{ProtocolError, DEFAULT_BAUD_RATE};

/// How a serial port is attached, as the OS reports it.
///
/// Bluetooth SPP adapters (HC-05/HC-06 on a Speeduino, and similar) enumerate
/// as ordinary serial ports and work through the existing serial path. They
/// are distinguished only so the connection UI can label them: they need
/// pairing first, and their latency is higher and less steady than USB's.
///
/// This is whatever the platform's port enumerator says. An adapter whose
/// driver reports itself as a plain COM port is not detected as Bluetooth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PortKind {
    /// USB-serial adapter (FTDI, CH340, CP210x, STM32 virtual COM port, …).
    Usb,
    /// Bluetooth serial port.
    Bluetooth,
    /// PCI or on-board UART.
    Pci,
    /// The OS did not say.
    Unknown,
}

impl From<&SerialPortType> for PortKind {
    fn from(port_type: &SerialPortType) -> Self {
        match port_type {
            SerialPortType::UsbPort(_) => PortKind::Usb,
            SerialPortType::BluetoothPort => PortKind::Bluetooth,
            SerialPortType::PciPort => PortKind::Pci,
            SerialPortType::Unknown => PortKind::Unknown,
        }
    }
}

/// Information about an available serial port
#[derive(Debug, Clone)]
pub struct PortInfo {
    /// Port name (e.g., "/dev/ttyUSB0" or "COM3")
    pub name: String,

    /// How the port is attached.
    pub kind: PortKind,

    /// USB vendor ID (if USB device)
    pub vid: Option<u16>,

    /// USB product ID (if USB device)
    pub pid: Option<u16>,

    /// Manufacturer name (if available)
    pub manufacturer: Option<String>,

    /// Product name (if available)
    pub product: Option<String>,

    /// Serial number (if available)
    pub serial_number: Option<String>,
}

impl From<SerialPortInfo> for PortInfo {
    fn from(info: SerialPortInfo) -> Self {
        let kind = PortKind::from(&info.port_type);
        let (vid, pid, manufacturer, product, serial_number) = match info.port_type {
            SerialPortType::UsbPort(usb_info) => (
                Some(usb_info.vid),
                Some(usb_info.pid),
                usb_info.manufacturer,
                usb_info.product,
                usb_info.serial_number,
            ),
            _ => (None, None, None, None, None),
        };

        Self {
            name: info.port_name,
            kind,
            vid,
            pid,
            manufacturer,
            product,
            serial_number,
        }
    }
}

/// Helper used to sort port names so that:
///  - ttyACM* ports come first (sorted numerically by suffix)
///  - then ttyUSB* ports (sorted numerically)
///  - then other ports (sorted by name)
fn port_sort_key(name: &str) -> (u8, usize, String) {
    let basename = name.rsplit('/').next().unwrap_or(name);
    if let Some(rest) = basename.strip_prefix("ttyACM") {
        let num = rest.parse::<usize>().unwrap_or(usize::MAX);
        return (0, num, basename.to_string());
    }
    if let Some(rest) = basename.strip_prefix("ttyUSB") {
        let num = rest.parse::<usize>().unwrap_or(usize::MAX);
        return (1, num, basename.to_string());
    }
    (2, 0, basename.to_string())
}

/// Windows leaves a stale entry in `HKLM\HARDWARE\DEVICEMAP\SERIALCOMM` for
/// some USB-serial devices whose driver doesn't clean it up on unplug — most
/// notably the ST-Link/STM32 Virtual COM Port that rusEFI boards use. Device
/// Manager correctly shows the device as not present, but `serialport`'s
/// Windows enumeration reads that registry map and lists the "ghost" port
/// anyway. A quick open-then-close probe filters these out: a genuinely
/// disconnected port fails fast (the OS has nothing to open), while a real,
/// unused port opens fine in a few milliseconds.
#[cfg(target_os = "windows")]
fn is_port_actually_present(name: &str) -> bool {
    serialport::new(name, DEFAULT_BAUD_RATE)
        .timeout(Duration::from_millis(50))
        .open()
        .is_ok()
}

/// List serial ports, filtering Windows ghost COM entries with an open-probe.
pub fn list_ports() -> Vec<PortInfo> {
    collect_ports(true)
}

/// Registry/device-node names only — no open-probe. Used by auto-connect so a
/// just-appeared ECU is visible immediately and is not DTR-reset by a probe.
pub fn list_ports_unprobed() -> Vec<PortInfo> {
    collect_ports(false)
}

fn collect_ports(probe_windows: bool) -> Vec<PortInfo> {
    let mut map: HashMap<String, PortInfo> = HashMap::new();
    for info in serialport::available_ports()
        .unwrap_or_default()
        .into_iter()
    {
        let p = PortInfo::from(info);
        map.entry(p.name.clone()).or_insert(p);
    }

    #[cfg(target_os = "windows")]
    if probe_windows {
        map.retain(|name, _| is_port_actually_present(name));
    }
    #[cfg(not(target_os = "windows"))]
    let _ = probe_windows;

    // Linux-only: Add /dev/ttyACM* and /dev/ttyUSB* entries if present but not found by API
    #[cfg(target_os = "linux")]
    if let Ok(entries) = fs::read_dir("/dev") {
        for entry in entries.flatten() {
            if let Some(fname) = entry.file_name().to_str() {
                if fname.starts_with("ttyACM") || fname.starts_with("ttyUSB") {
                    let full = format!("/dev/{}", fname);
                    map.entry(full.clone()).or_insert_with(|| PortInfo {
                        name: full,
                        // Found by scanning device nodes, so nothing is
                        // known about how it is attached.
                        kind: PortKind::Unknown,
                        vid: None,
                        pid: None,
                        manufacturer: None,
                        product: None,
                        serial_number: None,
                    });
                }
            }
        }
    }

    // Collect and sort deterministically
    let mut v: Vec<PortInfo> = map.into_values().collect();
    v.sort_by_key(|p| port_sort_key(&p.name));
    v
}

/// Open a serial port with default settings
pub fn open_port(name: &str, baud_rate: Option<u32>) -> Result<Box<dyn SerialPort>, ProtocolError> {
    let baud = baud_rate.unwrap_or(DEFAULT_BAUD_RATE);

    // Use short timeout (100ms) for responsive non-blocking reads
    // This matches the behavior that works in standalone test
    let open = || {
        serialport::new(name, baud)
            .timeout(Duration::from_millis(100))
            .open()
    };
    let mut port = open();
    if cfg!(target_os = "linux") && port.as_ref().is_err_and(is_refused) {
        // A port that was just plugged in belongs to root until udev has
        // handed it to its group.
        std::thread::sleep(UDEV_WAIT);
        port = open();
        if port.as_ref().is_err_and(is_refused) {
            return Err(ProtocolError::PortNotAllowed {
                port: name.to_string(),
                help: not_allowed_help(port_group(name)),
            });
        }
    }
    port.map_err(|e| ProtocolError::SerialError(e.to_string()))
}

/// How long udev gets to set a new port's permissions.
const UDEV_WAIT: Duration = Duration::from_millis(300);

fn is_refused(e: &serialport::Error) -> bool {
    e.kind() == serialport::ErrorKind::Io(std::io::ErrorKind::PermissionDenied)
}

/// The group that may use a port, and whether the user is listed in it.
#[derive(Debug, PartialEq)]
struct PortGroup {
    name: String,
    joined: bool,
}

/// The group that may read and write `port`; `None` when there is none to
/// join.
fn port_group(port: &str) -> Option<PortGroup> {
    let (gid, mode) = group_and_mode(port)?;
    let user = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .unwrap_or_default();
    let groups = std::fs::read_to_string("/etc/group").ok()?;
    find_group(&groups, gid, mode, &user)
}

#[cfg(unix)]
fn group_and_mode(port: &str) -> Option<(u32, u32)> {
    use std::os::unix::fs::MetadataExt;
    let port = std::fs::metadata(port).ok()?;
    Some((port.gid(), port.mode()))
}

#[cfg(not(unix))]
fn group_and_mode(_: &str) -> Option<(u32, u32)> {
    None
}

/// Look `gid` up in the text of `/etc/group` (`name:password:gid:users`).
/// Nobody is told to join root's group, or one that may not use the port.
fn find_group(groups: &str, gid: u32, mode: u32, user: &str) -> Option<PortGroup> {
    if gid == 0 || mode & 0o060 != 0o060 {
        return None;
    }
    groups.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next().filter(|n| !n.is_empty())?;
        if fields.nth(1)?.parse() != Ok(gid) {
            return None;
        }
        let users = fields.next().unwrap_or_default();
        Some(PortGroup {
            name: name.to_string(),
            joined: !user.is_empty() && users.split(',').any(|u| u.trim() == user),
        })
    })
}

/// What to do about a port the user may not open.
fn not_allowed_help(group: Option<PortGroup>) -> String {
    match group {
        Some(PortGroup { name, joined: true }) => format!(
            "You are in the \"{name}\" group, which may use it, but that only counts from your \
             next login. Log out and in again. If that doesn't help, restart the computer."
        ),
        Some(PortGroup { name, .. }) => format!(
            "Only the \"{name}\" group may. Add yourself to it in a terminal:\n\n\
             sudo usermod -aG {name} $USER\n\n\
             Then log out and in again."
        ),
        None => "Add yourself to the group that may use serial ports (\"dialout\" on most \
                 systems, \"uucp\" on Arch), then log out and in again."
            .into(),
    }
}

/// Configure a serial port for ECU communication
pub fn configure_port(port: &mut dyn SerialPort) -> Result<(), ProtocolError> {
    // Standard 8N1 configuration
    port.set_data_bits(serialport::DataBits::Eight)
        .map_err(|e| ProtocolError::SerialError(e.to_string()))?;
    port.set_parity(serialport::Parity::None)
        .map_err(|e| ProtocolError::SerialError(e.to_string()))?;
    port.set_stop_bits(serialport::StopBits::One)
        .map_err(|e| ProtocolError::SerialError(e.to_string()))?;
    port.set_flow_control(serialport::FlowControl::None)
        .map_err(|e| ProtocolError::SerialError(e.to_string()))?;

    // Set DTR high to maintain connection and prevent Arduino-based ECU reset
    // Opening a serial port typically toggles DTR which triggers bootloader reset
    // Keeping DTR asserted prevents this and maintains stable connection
    if let Err(e) = port.write_data_terminal_ready(true) {
        tracing::debug!("configure_port: failed to set DTR high: {} (continuing)", e);
    } else {
        tracing::debug!("configure_port: DTR set high");
    }

    // Set RTS high for proper flow control signaling
    if let Err(e) = port.write_request_to_send(true) {
        tracing::debug!("configure_port: failed to set RTS high: {} (continuing)", e);
    } else {
        tracing::debug!("configure_port: RTS set high");
    }

    Ok(())
}

/// Clear the serial port buffers
pub fn clear_buffers(port: &mut dyn SerialPort) -> Result<(), ProtocolError> {
    port.clear(serialport::ClearBuffer::All)
        .map_err(|e| ProtocolError::SerialError(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_list_ports() {
        let _ = list_ports();
        let _ = list_ports_unprobed();
    }

    #[test]
    fn only_a_refusal_counts_as_one() {
        let error = |kind| serialport::Error::new(kind, "");
        use serialport::ErrorKind;
        use std::io::ErrorKind as Io;
        assert!(is_refused(&error(ErrorKind::Io(Io::PermissionDenied))));
        assert!(!is_refused(&error(ErrorKind::Io(Io::NotFound))));
        assert!(!is_refused(&error(ErrorKind::NoDevice)));
    }

    #[test]
    fn the_ports_group_is_the_one_to_join() {
        let groups = "root:x:0:\ntty:x:5:\ndialout:x:20:ann,bob\nuucp:x:986:\n";
        let found = |gid, mode, user| find_group(groups, gid, mode, user);
        let group = |name: &str, joined| {
            Some(PortGroup {
                name: name.into(),
                joined,
            })
        };
        assert_eq!(found(20, 0o20660, "cat"), group("dialout", false));
        assert_eq!(found(20, 0o20660, "bob"), group("dialout", true));
        assert_eq!(found(986, 0o20660, ""), group("uucp", false));
        // Not listed, root's, and one that may not use the port.
        assert_eq!(found(77, 0o20660, "bob"), None);
        assert_eq!(found(0, 0o20660, "bob"), None);
        assert_eq!(found(20, 0o20600, "bob"), None);
    }

    #[test]
    fn a_refused_port_says_what_to_do() {
        let help = |name: &str, joined| {
            not_allowed_help(Some(PortGroup {
                name: name.into(),
                joined,
            }))
        };
        assert!(help("uucp", false).contains("sudo usermod -aG uucp $USER"));
        // Joined already: the command would change nothing.
        let joined = help("dialout", true);
        assert!(joined.contains("Log out and in again") && !joined.contains("sudo"));
        assert!(not_allowed_help(None).contains("dialout"));
    }

    #[test]
    #[cfg(target_os = "windows")]
    fn test_is_port_actually_present_rejects_bogus_name() {
        assert!(!is_port_actually_present("COM_DOES_NOT_EXIST_9999"));
    }

    fn info(name: &str, port_type: SerialPortType) -> SerialPortInfo {
        SerialPortInfo {
            port_name: name.to_string(),
            port_type,
        }
    }

    /// A Bluetooth SPP adapter is reported by the OS as a Bluetooth port with
    /// no USB metadata. It must be labelled Bluetooth, not left Unknown, and
    /// must not inherit stale USB fields.
    #[test]
    fn bluetooth_port_is_labelled_and_has_no_usb_metadata() {
        let p = PortInfo::from(info("COM7", SerialPortType::BluetoothPort));
        assert_eq!(p.kind, PortKind::Bluetooth);
        assert_eq!(p.name, "COM7");
        assert!(p.vid.is_none() && p.pid.is_none() && p.product.is_none());
    }

    #[test]
    fn usb_port_keeps_its_metadata_and_is_labelled_usb() {
        let p = PortInfo::from(info(
            "COM3",
            SerialPortType::UsbPort(serialport::UsbPortInfo {
                vid: 0x1a86,
                pid: 0x7523,
                serial_number: Some("A1".into()),
                manufacturer: Some("QinHeng".into()),
                product: Some("CH340".into()),
            }),
        ));
        assert_eq!(p.kind, PortKind::Usb);
        assert_eq!(p.vid, Some(0x1a86));
        assert_eq!(p.pid, Some(0x7523));
        assert_eq!(p.product.as_deref(), Some("CH340"));
    }

    #[test]
    fn pci_and_undetermined_ports_map_to_their_own_kinds() {
        assert_eq!(
            PortInfo::from(info("ttyS0", SerialPortType::PciPort)).kind,
            PortKind::Pci
        );
        assert_eq!(
            PortInfo::from(info("COM9", SerialPortType::Unknown)).kind,
            PortKind::Unknown
        );
    }

    /// The wire format the connection UI reads.
    #[test]
    fn port_kind_serialises_as_snake_case() {
        assert_eq!(
            serde_json::to_string(&PortKind::Bluetooth).unwrap(),
            "\"bluetooth\""
        );
        assert_eq!(serde_json::to_string(&PortKind::Usb).unwrap(), "\"usb\"");
    }

    #[test]
    fn test_port_sorting() {
        let names = vec![
            "/dev/ttyUSB1",
            "/dev/ttyACM1",
            "/dev/ttyUSB0",
            "/dev/ttyACM0",
            "/dev/someport",
            "/dev/ttyACM10",
        ];
        let mut ports: Vec<PortInfo> = names
            .into_iter()
            .map(|n| PortInfo {
                name: n.to_string(),
                kind: PortKind::Unknown,
                vid: None,
                pid: None,
                manufacturer: None,
                product: None,
                serial_number: None,
            })
            .collect();

        ports.sort_by_key(|p| port_sort_key(&p.name));
        let ordered: Vec<String> = ports.into_iter().map(|p| p.name).collect();

        assert_eq!(
            ordered,
            vec![
                "/dev/ttyACM0",
                "/dev/ttyACM1",
                "/dev/ttyACM10",
                "/dev/ttyUSB0",
                "/dev/ttyUSB1",
                "/dev/someport",
            ]
        );
    }
}
