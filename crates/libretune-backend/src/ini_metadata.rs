//! INI and protocol metadata.

use crate::{Backend, BackendResult};
use libretune_core::ini::{IniCapabilities, VeAnalyzeConfig};
use serde::Serialize;

#[derive(Serialize, Clone, Debug)]
pub struct ProtocolDefaults {
    pub default_baud_rate: u32,
    pub inter_write_delay: u32,
    pub delay_after_port_open: u32,
    pub message_envelope_format: Option<String>,
    pub page_activation_delay: u32,
    /// Suggested read timeout for UI (ms)
    pub timeout_ms: u32,
}

#[derive(Serialize)]
pub struct ProtocolCapabilities {
    pub supports_och: bool,
}

impl Backend {
    /// Get protocol timing defaults from the loaded INI definition.
    pub async fn get_protocol_defaults(&self) -> BackendResult<ProtocolDefaults> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let proto = def.protocol.clone();
        Ok(ProtocolDefaults {
            default_baud_rate: proto.default_baud_rate,
            inter_write_delay: proto.inter_write_delay,
            delay_after_port_open: proto.delay_after_port_open,
            message_envelope_format: proto.message_envelope_format.clone(),
            page_activation_delay: proto.page_activation_delay,
            timeout_ms: proto.block_read_timeout,
        })
    }

    /// Return derived protocol capabilities from the loaded INI definition.
    pub async fn get_protocol_capabilities(&self) -> BackendResult<ProtocolCapabilities> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        let proto = &def.protocol;
        Ok(ProtocolCapabilities {
            supports_och: proto.och_get_command.is_some() && proto.och_block_size > 0,
        })
    }

    /// Return the parsed [VeAnalyze] configuration if present.
    pub async fn get_ve_analyze_config(&self) -> BackendResult<Option<VeAnalyzeConfig>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        Ok(def.ve_analyze.clone())
    }

    /// Return INI-derived feature capabilities for UI gating.
    pub async fn get_ini_capabilities(&self) -> BackendResult<IniCapabilities> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        Ok(def.capabilities())
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{parse, DIALOG_INI, INI_SYMBOLS, TEST_INI};
    use crate::Backend;

    #[tokio::test]
    async fn the_ini_s_protocol_and_capabilities_are_reported() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = Backend::for_test();
        *session.definition.lock().await = Some(parse(DIALOG_INI));

        let defaults = session.get_protocol_defaults().await.unwrap();
        assert_eq!(defaults.page_activation_delay, 25);
        assert_eq!(defaults.timeout_ms, 300);
        assert_eq!(defaults.inter_write_delay, 3);
        assert_eq!(defaults.message_envelope_format, None);
        assert!(
            session
                .get_protocol_capabilities()
                .await
                .unwrap()
                .supports_och
        );
        let caps = session.get_ini_capabilities().await.unwrap();
        assert!(caps.has_dialogs && caps.has_help_topics && caps.has_frontpage);
        assert!(!caps.has_tables);
        assert!(session.get_ve_analyze_config().await.unwrap().is_none());

        // No block read command, no block reads.
        *session.definition.lock().await = Some(parse(TEST_INI));
        assert!(
            !session
                .get_protocol_capabilities()
                .await
                .unwrap()
                .supports_och
        );
    }

    #[tokio::test]
    async fn every_query_needs_a_definition() {
        let session = Backend::for_test();
        let errors = [
            session.get_protocol_defaults().await.err().unwrap(),
            session.get_protocol_capabilities().await.err().unwrap(),
            session.get_ve_analyze_config().await.err().unwrap(),
            session.get_ini_capabilities().await.err().unwrap(),
        ];
        for err in errors {
            assert_eq!(err.to_string(), "Definition not loaded");
        }
    }
}
