//! Output channel info and status-bar defaults.

use crate::state::StreamStats;
use crate::{Backend, BackendResult};
use serde::Serialize;

/// Output channel info returned to frontend
#[derive(Serialize, Clone)]
pub struct ChannelInfo {
    /// Channel name/identifier
    pub name: String,
    /// Human-readable label (if available)
    pub label: Option<String>,
    /// Unit of measurement
    pub units: String,
    /// Scale factor for display
    pub scale: f64,
    /// Translate offset for display  
    pub translate: f64,
}

/// Full output channel communication status for the diagnostics view.
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct OutputChannelStatusInfo {
    /// Total output channels defined in the INI
    pub total_channels: usize,
    /// Channels that read bytes from the OCH block (non-expression, valid offset)
    pub channels_consumed: usize,
    /// Channels that are computed via expressions
    pub channels_computed: usize,
    /// User-defined math channels
    pub channels_math: usize,
    /// ochBlockSize from INI protocol settings (bytes)
    pub och_block_size: u32,
    /// Max unused runtime range from INI (0 = disabled)
    pub max_unused_runtime_range: u32,
    /// Number of OCH blocks needed per read (always 1 for burst, may differ for OCH)
    pub och_blocks_needed: u32,
    /// Current transfer mode (Burst / OCH / Demo)
    pub transfer_mode: String,
    /// Human-readable reason the transfer mode was chosen
    pub transfer_reason: String,
    /// Stream stats
    pub stream: StreamStats,
    /// Estimated records per second (ticks_success / elapsed_seconds)
    pub records_per_second: f64,
}

impl Backend {
    /// Get all available output channels from the INI definition
    pub async fn get_available_channels(&self) -> BackendResult<Vec<ChannelInfo>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let mut channels: Vec<ChannelInfo> = def
            .output_channels
            .values()
            .map(|ch| ChannelInfo {
                name: ch.name.clone(),
                label: ch.label.clone(),
                units: ch.units.clone(),
                scale: ch.scale,
                translate: ch.translate,
            })
            .collect();

        // Append user math channels
        let math_channels_guard = self.math_channels.lock().await;
        for ch in math_channels_guard.iter() {
            channels.push(ChannelInfo {
                name: ch.name.clone(),
                label: Some(ch.name.clone()),
                units: ch.units.clone(),
                scale: 1.0,
                translate: 0.0,
            });
        }

        // Sort by name for consistent ordering
        channels.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(channels)
    }

    /// Get comprehensive output channel communication status.
    ///
    /// Returns structural data (INI-derived) plus live stream statistics.
    pub async fn get_output_channel_status(&self) -> BackendResult<OutputChannelStatusInfo> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        let total_channels = def.output_channels.len();
        let och_block_size = def.protocol.och_block_size;
        let max_unused_runtime_range = def.protocol.max_unused_runtime_range;

        // Count channels that consume bytes from the OCH block vs computed channels
        let mut channels_consumed: usize = 0;
        let mut channels_computed: usize = 0;
        for ch in def.output_channels.values() {
            if ch.is_computed() {
                channels_computed += 1;
            } else {
                // Non-expression channel; check if offset fits within och_block_size
                let end = ch.offset as u32 + ch.size_bytes() as u32;
                if och_block_size == 0 || end <= och_block_size {
                    channels_consumed += 1;
                }
            }
        }

        drop(def_guard);

        // Math channel count
        let math_guard = self.math_channels.lock().await;
        let channels_math = math_guard.len();
        drop(math_guard);

        // Stream stats
        let stats = self.stream_stats.lock().await;
        let stream = stats.clone();
        drop(stats);

        // Calculate records/second
        let records_per_second = if stream.started_at_ms > 0 {
            let elapsed_ms = chrono::Utc::now().timestamp_millis() - stream.started_at_ms;
            if elapsed_ms > 0 {
                (stream.ticks_success as f64) / (elapsed_ms as f64 / 1000.0)
            } else {
                0.0
            }
        } else {
            0.0
        };

        // OCH blocks needed (always 1 for current implementation)
        let och_blocks_needed = if och_block_size > 0 { 1 } else { 0 };

        Ok(OutputChannelStatusInfo {
            total_channels,
            channels_consumed,
            channels_computed,
            channels_math,
            och_block_size,
            max_unused_runtime_range,
            och_blocks_needed,
            transfer_mode: stream.transfer_mode.clone(),
            transfer_reason: stream.transfer_reason.clone(),
            stream,
            records_per_second,
        })
    }

    /// Get suggested status bar channels based on user settings, FrontPage, or common defaults
    pub async fn get_status_bar_defaults(&self) -> BackendResult<Vec<String>> {
        // First check if user has saved custom status bar channels
        let settings = self.load_settings();
        if !settings.status_bar_channels.is_empty() {
            return Ok(settings.status_bar_channels);
        }

        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;

        // Try to get channels from FrontPage gauges first
        if let Some(fp) = &def.frontpage {
            if !fp.gauges.is_empty() {
                // Get the channel names for the first few gauges
                let mut channels = Vec::new();
                for gauge_name in fp.gauges.iter().take(4) {
                    if let Some(gauge) = def.gauges.get(gauge_name) {
                        channels.push(gauge.channel.clone());
                    }
                }
                if !channels.is_empty() {
                    return Ok(channels);
                }
            }
        }

        // Fall back to common channel names if they exist
        let common_channels = [
            "RPM", "rpm", "AFR", "afr", "lambda", "MAP", "map", "TPS", "tps", "coolant", "CLT",
            "IAT",
        ];
        let mut defaults = Vec::new();
        for name in common_channels.iter() {
            if def.output_channels.contains_key(*name) && !defaults.contains(&name.to_string()) {
                defaults.push(name.to_string());
                if defaults.len() >= 4 {
                    break;
                }
            }
        }

        // If still empty, just take first 4 channels
        if defaults.is_empty() {
            defaults = def.output_channels.keys().take(4).cloned().collect();
        }

        Ok(defaults)
    }
}

#[cfg(test)]
mod tests {
    use crate::test_fixtures::{parse, DIALOG_INI, INI_SYMBOLS, TEST_INI};
    use crate::Backend;
    use libretune_core::project::UserMathChannel;

    async fn with_definition(ini: &str) -> Backend {
        let session = Backend::for_test();
        *session.definition.lock().await = Some(parse(ini));
        session
    }

    #[tokio::test]
    async fn the_ini_s_channels_and_the_user_s_math_channels_are_listed_by_name() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = with_definition(DIALOG_INI).await;
        session
            .math_channels
            .lock()
            .await
            .push(UserMathChannel::new(
                "boostPsi".into(),
                "psi".into(),
                "map / 6.895".into(),
            ));

        let channels = session.get_available_channels().await.unwrap();
        let names: Vec<_> = channels.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "afr",
                "beyond",
                "boostPsi",
                "coolant",
                "map",
                "rpm",
                "rpmDoubled"
            ]
        );
        let afr = &channels[0];
        assert_eq!((afr.units.as_str(), afr.scale), ("AFR", 0.1));
        let coolant = &channels[3];
        assert_eq!(coolant.translate, -40.0);
        let math = &channels[2];
        assert_eq!(math.label.as_deref(), Some("boostPsi"));
        assert_eq!((math.units.as_str(), math.scale), ("psi", 1.0));

        assert_eq!(
            Backend::for_test()
                .get_available_channels()
                .await
                .err()
                .unwrap()
                .to_string(),
            "Definition not loaded"
        );
    }

    #[tokio::test]
    async fn the_channel_status_counts_what_the_block_read_carries() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = with_definition(DIALOG_INI).await;
        session
            .math_channels
            .lock()
            .await
            .push(UserMathChannel::new(
                "half".into(),
                "rpm".into(),
                "rpm / 2".into(),
            ));

        let status = session.get_output_channel_status().await.unwrap();
        assert_eq!(status.total_channels, 6);
        // `beyond` sits past the 8-byte block, so the read does not carry it.
        assert_eq!(status.channels_consumed, 4);
        assert_eq!(status.channels_computed, 1);
        assert_eq!(status.channels_math, 1);
        assert_eq!(status.och_block_size, 8);
        assert_eq!(status.och_blocks_needed, 1);
        assert_eq!(status.records_per_second, 0.0, "no stream yet");

        {
            let mut stats = session.stream_stats.lock().await;
            stats.started_at_ms = chrono::Utc::now().timestamp_millis() - 2_000;
            stats.ticks_success = 40;
            stats.transfer_mode = "och".into();
            stats.transfer_reason = "block read".into();
        }
        let status = session.get_output_channel_status().await.unwrap();
        assert!(
            (15.0..=20.5).contains(&status.records_per_second),
            "{}",
            status.records_per_second
        );
        assert_eq!(status.transfer_mode, "och");
        assert_eq!(status.transfer_reason, "block read");
        assert_eq!(status.stream.ticks_success, 40);

        // Without a block size every non-computed channel counts.
        let session = with_definition(TEST_INI).await;
        let status = session.get_output_channel_status().await.unwrap();
        assert_eq!(status.och_blocks_needed, 0);
        assert_eq!(status.channels_consumed, status.total_channels);

        assert_eq!(
            Backend::for_test()
                .get_output_channel_status()
                .await
                .err()
                .unwrap()
                .to_string(),
            "Definition not loaded"
        );
    }

    #[tokio::test]
    async fn the_status_bar_shows_the_user_s_choice_then_the_front_page_then_common_channels() {
        let _symbols = INI_SYMBOLS.lock().await;
        let session = with_definition(DIALOG_INI).await;

        // The front page's gauges, skipping one the INI does not define.
        assert_eq!(
            session.get_status_bar_defaults().await.unwrap(),
            ["rpm", "coolant"]
        );

        session.with_settings(|s| s.status_bar_channels = vec!["afr".into(), "map".into()]);
        assert_eq!(
            session.get_status_bar_defaults().await.unwrap(),
            ["afr", "map"]
        );
        session.with_settings(|s| s.status_bar_channels.clear());

        // No front page: the first four common channels the INI has.
        session.definition.lock().await.as_mut().unwrap().frontpage = None;
        assert_eq!(
            session.get_status_bar_defaults().await.unwrap(),
            ["rpm", "afr", "map", "coolant"]
        );

        // No common channels at all: any four.
        let mut def = parse(DIALOG_INI);
        def.frontpage = None;
        def.output_channels
            .retain(|name, _| name == "beyond" || name == "rpmDoubled");
        *session.definition.lock().await = Some(def);
        let mut fallback = session.get_status_bar_defaults().await.unwrap();
        fallback.sort();
        assert_eq!(fallback, ["beyond", "rpmDoubled"]);

        assert_eq!(
            Backend::for_test()
                .get_status_bar_defaults()
                .await
                .err()
                .unwrap()
                .to_string(),
            "Definition not loaded"
        );
    }
}
