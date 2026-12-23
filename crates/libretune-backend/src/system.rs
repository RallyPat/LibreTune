//! Serial port enumeration and the sandboxed Lua runtime.

use crate::{Backend, BackendResult};
use libretune_core::lua::{execute_script, LuaExecutionResult};
use libretune_core::protocol::serial::{list_ports, list_ports_unprobed, PortInfo, PortKind};
use serde::Serialize;

/// One serial port with its transport, for the connection picker.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SerialPortEntry {
    pub name: String,
    /// How the OS reports the port is attached: "usb", "bluetooth", "pci" or
    /// "unknown". Bluetooth needs pairing first and has less steady latency
    /// than USB, so the picker labels those ports.
    pub kind: PortKind,
    pub manufacturer: Option<String>,
    pub product: Option<String>,
}

impl From<PortInfo> for SerialPortEntry {
    fn from(p: PortInfo) -> Self {
        Self {
            name: p.name,
            kind: p.kind,
            manufacturer: p.manufacturer,
            product: p.product,
        }
    }
}

/// `probe` (default true) open-checks Windows ghost COMs for the picker;
/// auto-connect passes false so a new port is seen immediately.
fn ports(probe: Option<bool>) -> Vec<PortInfo> {
    if probe.unwrap_or(true) {
        list_ports()
    } else {
        list_ports_unprobed()
    }
}

impl Backend {
    /// Lists serial port names; see [`ports`] for `probe`.
    pub async fn get_serial_ports(&self, probe: Option<bool>) -> BackendResult<Vec<String>> {
        Ok(ports(probe).into_iter().map(|p| p.name).collect())
    }

    /// Lists serial ports with their transport. `probe` behaves as in
    /// [`Backend::get_serial_ports`].
    ///
    /// A separate command rather than a change to `get_serial_ports`: several
    /// callers (auto-connect, reconnect, the wizards) only want port names,
    /// and their `Vec<String>` contract should not break.
    pub async fn get_serial_ports_detailed(
        &self,
        probe: Option<bool>,
    ) -> BackendResult<Vec<SerialPortEntry>> {
        Ok(ports(probe)
            .into_iter()
            .map(SerialPortEntry::from)
            .collect())
    }

    /// Execute a Lua script in the sandboxed runtime.
    pub async fn run_lua_script(&self, script: String) -> BackendResult<LuaExecutionResult> {
        Ok(execute_script(&script)?)
    }
}

#[cfg(test)]
mod tests {
    use crate::Backend;

    #[tokio::test]
    async fn both_port_lists_name_the_same_ports() {
        let session = Backend::for_test();
        // Whatever this machine has plugged in, the unprobed lists agree.
        let names = session.get_serial_ports(Some(false)).await.unwrap();
        let detailed = session
            .get_serial_ports_detailed(Some(false))
            .await
            .unwrap();
        assert_eq!(
            names,
            detailed.into_iter().map(|p| p.name).collect::<Vec<_>>()
        );
        // The probed lists (the default) leave out ghosts, never add ports.
        let probed = session.get_serial_ports(None).await.unwrap();
        assert!(probed.iter().all(|p| names.contains(p)));
        let probed = session.get_serial_ports_detailed(None).await.unwrap();
        assert!(probed.iter().all(|p| names.contains(&p.name)));
    }

    #[tokio::test]
    async fn a_lua_script_runs_in_the_sandbox() {
        let session = Backend::for_test();
        let result = session.run_lua_script("print(6 * 7)".into()).await.unwrap();
        assert_eq!(result.stdout.trim(), "42");
        assert_eq!(result.error, None);
        // The sandbox has no `os` library, so the script fails and says why.
        let refused = session
            .run_lua_script("os.execute('true')".into())
            .await
            .unwrap();
        assert!(refused.error.is_some(), "{refused:?}");
    }
}
