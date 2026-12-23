//! Tooth logging driven by the INI, and for as long as the user wants.
//!
//! The previous implementation invented its own protocol. For the tooth logger
//! it sent `H` and read the reply as data — but `H` is the INI's *startCommand*,
//! so the reply is empty and the log never begins. For the composite logger it
//! sent `O`, which is not a read command at all: it is the START command of a
//! different logger, `compositeLogger2`. It then decoded whatever came back
//! against a "2-byte count, then 2-byte tooth number, then time in 0.5 µs"
//! layout that appears nowhere in any INI.
//!
//! What the INI actually declares:
//!
//! ```text
//! loggerDef = tooth, "Tooth Logger", tooth
//!    startCommand    = "H"
//!    stopCommand     = "h"
//!    dataReadCommand = "T\$tsCanId\x01\xFC\x00\x01\xFC"
//!    continuousRead  = true
//!    dataReadyCondition = { toothLog1Ready == 1 }
//!    recordDef   = 0, 0, 4
//!    recordField = toothTime, "ToothTime", 0, 32, 1.0, "uS"
//! ```
//!
//! `continuousRead` is the reason TunerStudio logs for minutes and this logged
//! for half a second: 127 is the size of the ECU's buffer, not the length of a
//! log. The firmware refills it and raises `toothLog1Ready` again, so a caller
//! that reads once mistakes one bufferful for the hardware's limit.
//!
//! # This perturbs a running engine
//!
//! Tested on a Speeduino 202501 / ATmega2560: starting the tooth logger makes a
//! running engine misfire. The cost is in the firmware, not the host - `H` puts
//! it into logging mode and it then writes a record inside the trigger ISR on
//! every tooth, which delays the ignition and injection scheduling that shares
//! that path. Pacing the host reads was tried and does not help, because the
//! work happens whether anything reads or not.
//!
//! So this is a stationary diagnostic. It is genuinely useful for checking
//! trigger patterns, decoder setup and missing-tooth alignment while cranking
//! or at a steady idle, and it should not be used to chase a fault that only
//! appears under load - it will add a misfire to whatever is being hunted.
//! `start_tooth_capture` refuses above a conservative rpm for that reason.

use crate::events::Event;
use crate::{Backend, BackendResult};
use libretune_core::ini::diagnostic_logger::DiagnosticLogger;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

/// Above this the logger is refused ON A LEGACY CONNECTION ONLY.
///
/// The misfire this guarded against was never the per-tooth ISR work - a bench
/// sweep held sync to 6,061 rpm with zero losses. It was the legacy transmit:
/// an unframed `T` reaches `sendToothLog_legacy`, which the firmware itself
/// marks `/* Blocking */` and which stalls the main loop for a measured 45 ms
/// per read - and ignition is scheduled from that loop. The CRC protocol's
/// framed path yields to the main loop every four bytes
/// (`SERIAL_TRANSMIT_TOOTH_INPROGRESS`), so it has no such stall and gets no
/// RPM limit, same as the reference tuning software.
const MAX_SAFE_RPM_LEGACY: f64 = 1500.0;

/// Set while a capture is running; cleared to ask it to stop.
static RUNNING: AtomicBool = AtomicBool::new(false);

/// One decoded record, with its fields under the names the INI gives them.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoggerRecord {
    /// Sequence number across the whole capture, not just this buffer.
    pub index: u64,
    /// Field name from the INI (`toothTime`, `refTime`, `priLevel`, …) to value,
    /// already scaled.
    pub fields: std::collections::HashMap<String, f64>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureStatus {
    pub logger: String,
    pub records: u64,
    pub reads: u64,
    pub empty_reads: u64,
    pub running: bool,
    pub note: Option<String>,
}

/// Send the logger's start or stop command. A framed (CRC) link answers
/// every command, these too: read that answer and let it go. Left unread,
/// it is taken as the reply to whatever is sent next, so each buffer read
/// got the one before's answer, and the stop command's answer broke the
/// realtime stream's first read after a capture.
fn send_command(
    conn: &mut libretune_core::protocol::Connection,
    command: &[u8],
) -> Result<(), libretune_core::protocol::ProtocolError> {
    if command.is_empty() {
        return Ok(());
    }
    if conn.is_modern_protocol() {
        conn.send_raw_bytes_with_response(command, std::time::Duration::from_millis(500))
            .map(|_| ())
    } else {
        conn.send_raw_bytes(command)
    }
}

/// Pick a logger by name, or the first tooth-type one.
fn choose<'a>(loggers: &'a [DiagnosticLogger], want: Option<&str>) -> Option<&'a DiagnosticLogger> {
    match want {
        Some(n) => loggers.iter().find(|l| l.name == n),
        None => loggers
            .iter()
            .find(|l| l.kind == "tooth")
            .or_else(|| loggers.first()),
    }
}

impl Backend {
    /// Start a capture and keep reading until `stop_tooth_capture` is called.
    ///
    /// Records are emitted in batches as [`Event::ToothLogRecords`] as they
    /// arrive, so a long capture does not have to be held in memory here or
    /// waited on by the caller.
    pub async fn start_tooth_capture(
        &self,
        logger_name: Option<String>,
        max_seconds: Option<u64>,
    ) -> BackendResult<CaptureStatus> {
        if RUNNING.swap(true, Ordering::SeqCst) {
            return Err("A capture is already running".into());
        }
        let result = self.run_capture(logger_name, max_seconds).await;
        RUNNING.store(false, Ordering::SeqCst);
        Ok(result?)
    }

    /// Ask a running capture to finish. It stops after the read in flight.
    /// True when a capture was running.
    pub fn stop_tooth_capture(&self) -> bool {
        RUNNING.swap(false, Ordering::SeqCst)
    }

    async fn run_capture(
        &self,
        logger_name: Option<String>,
        max_seconds: Option<u64>,
    ) -> Result<CaptureStatus, String> {
        let (logger, start_cmd, read_cmd, stop_cmd) = {
            let def_guard = self.definition.lock().await;
            let def = def_guard.as_ref().ok_or("Definition not loaded")?;
            let logger = choose(&def.diagnostic_loggers, logger_name.as_deref())
                .ok_or("This INI declares no diagnostic loggers")?
                .clone();
            if logger.data_read_command.is_empty() {
                return Err(format!(
                    "'{}' declares no dataReadCommand; there is nothing to read with",
                    logger.name
                ));
            }
            let vals = std::collections::HashMap::new();
            let start = crate::tune_io::parse_command_string(def, &logger.start_command, &vals)?;
            let read = crate::tune_io::parse_command_string(def, &logger.data_read_command, &vals)?;
            let stop = crate::tune_io::parse_command_string(def, &logger.stop_command, &vals)?;
            (logger, start, read, stop)
        };

        // Refuse on a spinning engine over the legacy protocol: see
        // [`Self::capture_refused_at`].
        if let Some(rpm) = self.capture_refused_at().await {
            return Err(format!(
                "Refusing to start the tooth logger at {rpm:.0} rpm on the legacy \
                 protocol: its blocking transmit stalls the ECU main loop ~45 ms \
                 per read, and ignition is scheduled from that loop - a measured \
                 misfire mechanism. Reconnect with the CRC protocol to log at any \
                 RPM, or stay below {MAX_SAFE_RPM_LEGACY:.0} rpm on legacy."
            ));
        }

        let mut conn_guard = self.connection.lock().await;
        let conn = conn_guard.as_mut().ok_or("Not connected to ECU")?;

        tracing::info!(
            logger = %logger.name,
            continuous = logger.continuous_read,
            record_len = logger.record_len,
            "tooth capture starting"
        );
        send_command(conn, &start_cmd)
            .map_err(|e| format!("Failed to start '{}': {e}", logger.name))?;

        let timeout = std::time::Duration::from_millis(logger.data_read_timeout_ms.max(500));
        // PACE THE READS. Without this the loop re-reads as fast as the serial
        // round-trip allows, which on a 16 MHz ATmega2560 starves the main loop
        // that schedules ignition and injection - observed as misfiring on a
        // running engine, which is not an acceptable cost for a diagnostic.
        //
        // The buffer holds `record_len`-sized records and fills at the tooth rate;
        // at idle that is about two seconds. Reading several times a second gains
        // nothing and costs the ECU real time, so wait between reads and let the
        // buffer do its job.
        let min_interval = std::time::Duration::from_millis(250);
        let mut last_read = std::time::Instant::now() - min_interval;
        let deadline =
            max_seconds.map(|s| std::time::Instant::now() + std::time::Duration::from_secs(s));
        let (mut records, mut reads, mut empty) = (0u64, 0u64, 0u64);
        let mut batch: Vec<LoggerRecord> = Vec::new();
        let mut note = None;
        let mut last_payload: Option<Vec<u8>> = None;

        loop {
            if !RUNNING.load(Ordering::SeqCst) {
                break;
            }
            if deadline.is_some_and(|d| std::time::Instant::now() >= d) {
                note = Some(format!(
                    "stopped at the {}s limit",
                    max_seconds.unwrap_or(0)
                ));
                break;
            }

            let since = last_read.elapsed();
            if since < min_interval {
                tokio::time::sleep(min_interval - since).await;
            }
            last_read = std::time::Instant::now();

            let payload = match conn.send_raw_bytes_with_response(&read_cmd, timeout) {
                Ok(p) => p,
                Err(e) => {
                    note = Some(format!("read failed after {reads} reads: {e}"));
                    break;
                }
            };
            reads += 1;

            let n = logger.record_count(payload.len());
            if n == 0 {
                empty += 1;
                // The ECU refills between reads; an empty buffer means "not ready
                // yet", not "finished". Give it a moment rather than spinning.
                if empty > 200 {
                    note = Some("no data after 200 empty reads - is the engine running?".into());
                    break;
                }
                continue;
            }
            // The ECU serves whatever its buffer holds; if we poll again before it
            // refills (or after it stops filling), the same bytes come back and
            // decoding them again duplicates every record. Same-bytes is "not
            // ready", exactly like an empty read.
            if last_payload.as_deref() == Some(payload.as_slice()) {
                empty += 1;
                if empty > 200 {
                    note = Some("buffer stopped refilling - same data on every read".into());
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                continue;
            }
            last_payload = Some(payload.clone());
            empty = 0;

            let mut real = 0usize;
            for i in 0..n {
                let off = logger.header_len + i * logger.record_len;
                let rec = &payload[off..off + logger.record_len];
                // A zero-filled record is the firmware saying "nothing logged",
                // not a tooth that took no time. Keeping them reports thousands of
                // captured teeth from a stationary engine.
                if logger.is_empty_record(rec) {
                    continue;
                }
                batch.push(LoggerRecord {
                    index: records,
                    fields: logger.decode(rec).into_iter().collect(),
                });
                records += 1;
                real += 1;
            }
            if real == 0 {
                // A full buffer of zeros counts as not-ready, same as a short read.
                empty += 1;
                if empty > 200 {
                    note = Some(
                        "buffer keeps coming back empty - the crank must be turning \
                         for the logger to record anything"
                            .into(),
                    );
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                continue;
            }
            if batch.len() >= 256 {
                self.host
                    .emit(Event::ToothLogRecords(std::mem::take(&mut batch)));
            }

            // A logger that does not refill has given everything it has.
            if !logger.continuous_read {
                note = Some("logger does not declare continuousRead; one buffer only".into());
                break;
            }
        }

        if !batch.is_empty() {
            self.host.emit(Event::ToothLogRecords(batch));
        }
        if !stop_cmd.is_empty() {
            let _ = send_command(conn, &stop_cmd);
        }
        tracing::info!(records, reads, "tooth capture finished");

        Ok(CaptureStatus {
            logger: logger.name,
            records,
            reads,
            empty_reads: empty,
            running: false,
            note,
        })
    }

    /// The engine speed a capture would be refused at, now: above
    /// [`MAX_SAFE_RPM_LEGACY`] on a connection without the CRC protocol,
    /// whose blocking transmit stalls the loop that times the spark.
    /// `None` when a capture may start.
    pub async fn capture_refused_at(&self) -> Option<f64> {
        let rt = self.get_realtime_data().await.unwrap_or_default();
        let rpm = rt.get("rpm").copied().unwrap_or(0.0);
        let modern = {
            let conn_guard = self.connection.lock().await;
            conn_guard.as_ref().is_some_and(|c| c.is_modern_protocol())
        };
        (!modern && rpm > MAX_SAFE_RPM_LEGACY).then_some(rpm)
    }

    /// The highest speed a capture may start at on this connection, if it
    /// is limited (no CRC protocol).
    pub async fn capture_rpm_limit(&self) -> Option<f64> {
        let conn_guard = self.connection.lock().await;
        conn_guard
            .as_ref()
            .is_some_and(|c| !c.is_modern_protocol())
            .then_some(MAX_SAFE_RPM_LEGACY)
    }

    /// The crank wheel as the tune sets it: its tooth positions and how
    /// many are missing (Speeduino's `triggerTeeth` / `triggerMissingTeeth`,
    /// rusEFI-family custom wheels' `trigger_customTotalToothCount` /
    /// `trigger_customSkippedToothCount`). `None` when the tune has neither.
    pub async fn crank_wheel(&self) -> Option<(u32, u32)> {
        for (teeth, missing) in [
            ("triggerTeeth", "triggerMissingTeeth"),
            (
                "trigger_customTotalToothCount",
                "trigger_customSkippedToothCount",
            ),
        ] {
            let Ok(t) = self.get_constant_value(teeth.into()).await else {
                continue;
            };
            let m = self.get_constant_value(missing.into()).await.unwrap_or(0.0);
            if t >= 1.0 && m >= 0.0 && m < t {
                return Some((t as u32, m as u32));
            }
        }
        None
    }

    /// Write a finished capture as CSV under the logs folder's
    /// `diagnostics/`, named for its logger and the time. Its path.
    pub async fn save_diagnostic_capture(
        &self,
        logger_name: String,
        records: Vec<LoggerRecord>,
    ) -> BackendResult<std::path::PathBuf> {
        let logger = self.logger_named(&logger_name).await?;
        let records: Vec<_> = records.into_iter().map(|r| r.fields).collect();
        let text = libretune_core::diagnostics::capture::to_csv(&logger, &records);
        let dir = self.log_folder().await.join("diagnostics");
        let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S");
        let path = dir.join(format!("{} {stamp}.csv", logger.label));
        tokio::task::spawn_blocking({
            let path = path.clone();
            move || {
                std::fs::create_dir_all(&dir)?;
                std::fs::write(&path, text)
            }
        })
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| format!("Couldn't save the capture: {e}"))?;
        Ok(path)
    }

    /// A capture saved by [`Self::save_diagnostic_capture`], read back.
    pub async fn read_diagnostic_capture(
        &self,
        logger_name: String,
        path: std::path::PathBuf,
    ) -> BackendResult<Vec<LoggerRecord>> {
        let logger = self.logger_named(&logger_name).await?;
        let text = tokio::fs::read_to_string(&path)
            .await
            .map_err(|e| format!("Couldn't read {}: {e}", path.display()))?;
        let records = libretune_core::diagnostics::capture::from_csv(&logger, &text)?;
        Ok(records
            .into_iter()
            .enumerate()
            .map(|(i, fields)| LoggerRecord {
                index: i as u64,
                fields,
            })
            .collect())
    }

    async fn logger_named(&self, name: &str) -> BackendResult<DiagnosticLogger> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        Ok(def
            .diagnostic_loggers
            .iter()
            .find(|l| l.name == name)
            .ok_or_else(|| format!("This INI declares no logger '{name}'"))?
            .clone())
    }

    /// What this INI offers, so a UI can present the choice rather than guess.
    pub async fn list_diagnostic_loggers(&self) -> BackendResult<Vec<DiagnosticLogger>> {
        let def_guard = self.definition.lock().await;
        let def = def_guard.as_ref().ok_or("Definition not loaded")?;
        Ok(def.diagnostic_loggers.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::{CaptureStatus, LoggerRecord};
    use crate::events::Event;
    use crate::test_fixtures::{connected_session, parse, INI_SYMBOLS, TEST_INI, TOOTH_INI};
    use crate::testing::RecordingHost;
    use crate::Backend;
    use libretune_core::simulator::EngineMode;
    use std::sync::Arc;
    use std::time::Duration;

    /// One buffer of 4-byte tooth times, big-endian as the ECU sends them.
    fn buffer(tooth_times: impl IntoIterator<Item = u32>) -> Vec<u8> {
        tooth_times.into_iter().flat_map(u32::to_be_bytes).collect()
    }

    fn batches(host: &RecordingHost) -> Vec<Vec<LoggerRecord>> {
        host.events()
            .into_iter()
            .filter_map(|e| match e {
                Event::ToothLogRecords(records) => Some(records),
                _ => None,
            })
            .collect()
    }

    fn capture(
        session: &Arc<Backend>,
        max_seconds: Option<u64>,
    ) -> tokio::task::JoinHandle<Result<CaptureStatus, String>> {
        let session = session.clone();
        tokio::spawn(async move {
            session
                .start_tooth_capture(None, max_seconds)
                .await
                .map_err(|e| e.to_string())
        })
    }

    #[tokio::test]
    async fn a_capture_decodes_each_new_buffer_until_it_is_stopped() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, simulator, _dir) = connected_session(TOOTH_INI).await;
        let full = buffer(1000..1256);
        simulator.script_tooth_logger(vec![
            full.clone(),
            // The ECU has not refilled: the same bytes again are not new teeth.
            full,
            // A buffer of zeros is "nothing logged", not 0 us teeth.
            vec![0; 8],
            buffer([2000, 0, 2100]),
        ]);

        let running = capture(&session, None);
        while simulator.tooth_logger_state().1 < 5 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        assert_eq!(
            session
                .start_tooth_capture(None, None)
                .await
                .unwrap_err()
                .to_string(),
            "A capture is already running"
        );
        assert!(session.stop_tooth_capture(), "a capture was running");
        let status = running.await.unwrap().unwrap();

        assert_eq!(status.logger, "tooth");
        assert_eq!(status.records, 258);
        assert!(status.reads >= 5);
        assert!(!status.running);
        assert_eq!(status.note, None, "stopped by the user");
        assert!(
            !simulator.tooth_logger_state().0,
            "the stop command was sent"
        );
        assert!(!session.stop_tooth_capture(), "nothing left to stop");

        // A full batch goes out as soon as it is decoded; the rest at the end.
        let batches = batches(&host);
        assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [256, 2]);
        assert_eq!(batches[0][0].index, 0);
        assert_eq!(batches[0][0].fields["toothTime"], 1000.0);
        assert_eq!(batches[0][255].fields["toothTime"], 1255.0);
        let last: Vec<_> = batches[1]
            .iter()
            .map(|r| (r.index, r.fields["toothTime"]))
            .collect();
        assert_eq!(last, [(256, 2000.0), (257, 2100.0)]);
    }

    #[tokio::test]
    async fn a_capture_ends_at_its_time_limit_or_after_one_buffer_if_not_continuous() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, host, simulator, _dir) = connected_session(TOOTH_INI).await;
        simulator.script_tooth_logger(vec![buffer([500])]);
        let status = capture(&session, Some(1)).await.unwrap().unwrap();
        assert_eq!(status.note.as_deref(), Some("stopped at the 1s limit"));
        assert_eq!(status.records, 1);
        assert_eq!(batches(&host).concat().len(), 1);

        session
            .definition
            .lock()
            .await
            .as_mut()
            .unwrap()
            .diagnostic_loggers[0]
            .continuous_read = false;
        simulator.script_tooth_logger(vec![vec![0; 4], buffer([700, 710])]);
        let status = capture(&session, None).await.unwrap().unwrap();
        assert_eq!(
            status.note.as_deref(),
            Some("logger does not declare continuousRead; one buffer only")
        );
        assert_eq!(status.records, 2);
        assert_eq!(status.empty_reads, 0);
    }

    #[tokio::test]
    async fn after_a_capture_the_next_command_gets_its_own_answer() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, simulator, _dir) = connected_session(TOOTH_INI).await;
        simulator.script_tooth_logger(vec![buffer([500, 510])]);
        let status = capture(&session, Some(1)).await.unwrap().unwrap();
        assert_eq!(status.records, 2);
        // The stop command's answer was read: the next command's is its own.
        let mut guard = session.connection.lock().await;
        let conn = guard.as_mut().unwrap();
        let reply = conn
            .send_raw_bytes_with_response(b"Q", Duration::from_secs(1))
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&reply), "tooth test 1");
    }

    #[tokio::test]
    async fn a_capture_needs_a_logger_a_read_command_and_a_link() {
        // The capture flag is process-wide, so even this holds the lock.
        let _symbols = INI_SYMBOLS.lock().await;
        assert_eq!(
            Backend::for_test()
                .start_tooth_capture(None, None)
                .await
                .unwrap_err()
                .to_string(),
            "Definition not loaded"
        );

        let (session, _host, simulator, _dir) = connected_session(TOOTH_INI).await;
        let start = |name: Option<&str>| {
            let session = session.clone();
            let name = name.map(str::to_string);
            async move {
                session
                    .start_tooth_capture(name, Some(1))
                    .await
                    .unwrap_err()
                    .to_string()
            }
        };

        assert_eq!(
            start(Some("composite")).await,
            "This INI declares no diagnostic loggers"
        );

        simulator.set_link_dropped(true);
        let err = start(None).await;
        assert!(err.starts_with("Failed to start 'tooth'"), "{err}");
        simulator.set_link_dropped(false);

        session.disconnect_ecu().await.unwrap();
        assert_eq!(start(None).await, "Not connected to ECU");

        session
            .definition
            .lock()
            .await
            .as_mut()
            .unwrap()
            .diagnostic_loggers[0]
            .data_read_command
            .clear();
        assert_eq!(
            start(None).await,
            "'tooth' declares no dataReadCommand; there is nothing to read with"
        );

        *session.definition.lock().await = Some(parse(TEST_INI));
        assert_eq!(start(None).await, "This INI declares no diagnostic loggers");
        // None of those left the capture flag set.
        assert!(!session.stop_tooth_capture());
    }

    /// On the legacy protocol the firmware's blocking transmit stalls the
    /// loop that schedules ignition, so a spinning engine is refused.
    #[tokio::test]
    async fn the_legacy_protocol_refuses_a_running_engine() {
        let _symbols = INI_SYMBOLS.lock().await;
        let legacy = TOOTH_INI.replace("messageEnvelopeFormat = msEnvelope_1.0\n", "");
        let (session, _host, simulator, _dir) = connected_session(&legacy).await;
        simulator.set_mode(EngineMode::HighRpm);
        for _ in 0..120 {
            simulator.tick_engine(Duration::from_millis(500));
        }
        let rpm = session.get_realtime_data().await.unwrap()["rpm"];
        assert!(rpm > 1500.0, "{rpm}");

        let err = session
            .start_tooth_capture(None, Some(1))
            .await
            .unwrap_err()
            .to_string();
        assert!(
            err.starts_with(&format!(
                "Refusing to start the tooth logger at {rpm:.0} rpm on the legacy protocol: \
                 its blocking transmit"
            )),
            "{err}"
        );
        assert!(err.ends_with("or stay below 1500 rpm on legacy."), "{err}");
        assert_eq!(session.capture_refused_at().await, Some(rpm));
        assert_eq!(session.capture_rpm_limit().await, Some(1500.0));
    }

    #[tokio::test]
    async fn a_capture_is_saved_beside_the_logs_and_read_back() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = connected_session(TOOTH_INI).await;
        let records: Vec<LoggerRecord> = [1172.0, 1180.0, 2350.0]
            .into_iter()
            .enumerate()
            .map(|(i, t)| LoggerRecord {
                index: i as u64,
                fields: [("toothTime".to_string(), t)].into(),
            })
            .collect();
        let path = session
            .save_diagnostic_capture("tooth".into(), records.clone())
            .await
            .unwrap();
        assert_eq!(
            path.parent(),
            Some(session.log_folder().await.join("diagnostics").as_path())
        );
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        assert!(
            name.starts_with("Tooth Logger ") && name.ends_with(".csv"),
            "{name}"
        );
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "ToothTime (uS)\n1172\n1180\n2350\n"
        );
        assert_eq!(
            session
                .read_diagnostic_capture("tooth".into(), path)
                .await
                .unwrap(),
            records
        );
        assert_eq!(
            session
                .save_diagnostic_capture("nope".into(), vec![])
                .await
                .unwrap_err()
                .to_string(),
            "This INI declares no logger 'nope'"
        );
        // Not legacy, not running: nothing refuses a capture.
        assert_eq!(session.capture_refused_at().await, None);
        assert_eq!(session.capture_rpm_limit().await, None);
    }

    #[tokio::test]
    async fn the_ini_s_loggers_are_listed() {
        let _symbols = INI_SYMBOLS.lock().await;
        let (session, _host, _simulator, _dir) = connected_session(TOOTH_INI).await;
        let loggers = session.list_diagnostic_loggers().await.unwrap();
        assert_eq!(loggers.len(), 1);
        assert_eq!(loggers[0].name, "tooth");
        assert_eq!(loggers[0].label, "Tooth Logger");
        assert!(loggers[0].continuous_read);

        let err = Backend::for_test()
            .list_diagnostic_loggers()
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Definition not loaded");
    }
}
