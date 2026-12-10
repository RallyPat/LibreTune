//! Offline log analysis: distributions, X-Y scatters and expression filters
//! over a recorded log.
//!
//! Separate from `analyse_log`, which replays a log against a VE table. This
//! is the exploratory side: "how long was I above 90 kPa?", "is AFR lean at
//! high load?", "show only the samples where throttle was open".
//!
//! The work happens here, over every sample of the file, and not in the
//! webview: the datalog viewer is handed a log thinned to `UI_SAMPLE_CAP`
//! points, and a distribution taken from those is not the distribution of the
//! drive.

use crate::{Session, SessionResult};
use libretune_core::datalog::analysis::{AnalysisResult, AnalysisSpec};
use serde::Serialize;

use crate::file_io::resolve_user_path;

/// What to analyse, as the UI asks for it. Mirrors
/// [`AnalysisSpec`] field for field; kept as a separate wire type so the core
/// type does not have to derive `Deserialize` and grow a wire format.
#[derive(Debug, Clone, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct LogAnalysisRequest {
    /// Channels to build a histogram for.
    pub histograms: Vec<String>,
    /// `(x channel, y channel)` pairs to plot against each other.
    pub scatters: Vec<(String, String)>,
    /// Histogram bin count. Defaults to the core's default when 0 or absent.
    pub bins: usize,
    /// Keep only samples where this is true. Same expression language as
    /// math channels: `rpm > 2000 && tps > 30`.
    pub filter: Option<String>,
}

impl From<LogAnalysisRequest> for AnalysisSpec {
    fn from(req: LogAnalysisRequest) -> Self {
        // 0 is what an absent `bins` deserialises to; treat it as "default"
        // rather than clamping it up to the 1-bin minimum.
        let bins = if req.bins == 0 {
            libretune_core::datalog::analysis::DEFAULT_BINS
        } else {
            req.bins
        };
        AnalysisSpec {
            histograms: req.histograms,
            scatters: req.scatters,
            bins,
            filter: req.filter,
        }
    }
}
/// The analysis plus what it was run on, so the UI can say "12,345 of
/// 80,000 samples" and show the channel list for its pickers.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LogAnalysis {
    #[serde(flatten)]
    pub result: AnalysisResult,
    /// Every channel in the log, in file order.
    pub channels: Vec<String>,
    /// Duration of the log in seconds (last timestamp minus first).
    pub duration_secs: f64,
}

/// The body of [`analyse_datalog`], on an already-resolved path. Separate so
/// it can be unit-tested against a file in a temp directory without a Tauri
/// app or the path fence.
pub fn analyse_datalog_at(
    path: &std::path::Path,
    request: LogAnalysisRequest,
) -> Result<LogAnalysis, String> {
    let spec: AnalysisSpec = request.into();

    // Channel names come from the file itself, so the list the UI offers is
    // whatever the log really contains, including MLG/CSV exports.
    let is_ltlog = libretune_core::datalog::LogFormat::from_extension(path)
        == Some(libretune_core::datalog::LogFormat::Ltlog);

    // Get the names WITHOUT walking the samples: `.ltlog` from its header,
    // the rest by loading the file (they have no streaming reader).
    let (channels, entries) = if is_ltlog {
        let schema = libretune_core::datalog::ltlog::read_ltlog_schema(path)
            .map_err(|e| format!("Failed to read log: {e}"))?;
        (schema.channel_names(), None)
    } else {
        let (names, entries) = libretune_core::datalog::format::read_log(path)
            .map_err(|e| format!("Failed to read log: {e}"))?;
        (names, Some(entries))
    };

    // Validate against the real channel list before any sample is read, so a
    // filter naming a channel the log lacks fails here, with that name.
    let prepared = spec.prepare(&channels).map_err(|e| e.to_string())?;
    let mut acc = prepared.accumulator();

    /// Feed one sample and widen the time span. A plain fn rather than a
    /// closure: it takes exactly what it touches, so nothing is left borrowed.
    fn take(
        acc: &mut libretune_core::datalog::analysis::AnalysisAccumulator<'_>,
        entry: &libretune_core::datalog::LogEntry,
        first_ts: &mut Option<std::time::Duration>,
        last_ts: &mut Option<std::time::Duration>,
    ) {
        let t = entry.timestamp;
        if first_ts.is_none_or(|f| t < f) {
            *first_ts = Some(t);
        }
        if last_ts.is_none_or(|l| t > l) {
            *last_ts = Some(t);
        }
        acc.push((t, &entry.values));
    }

    let mut first_ts: Option<std::time::Duration> = None;
    let mut last_ts: Option<std::time::Duration> = None;

    match entries {
        // Streamed a block at a time: the whole log is never held in memory.
        None => {
            libretune_core::datalog::ltlog::visit_ltlog(path, |entry| {
                take(&mut acc, entry, &mut first_ts, &mut last_ts);
                Ok(())
            })
            .map_err(|e| format!("Failed to read log: {e}"))?;
        }
        Some(entries) => {
            for entry in &entries {
                take(&mut acc, entry, &mut first_ts, &mut last_ts);
            }
        }
    }

    let duration_secs = match (first_ts, last_ts) {
        (Some(f), Some(l)) => (l.as_secs_f64() - f.as_secs_f64()).max(0.0),
        _ => 0.0,
    };

    Ok(LogAnalysis {
        result: acc.finish(),
        channels,
        duration_secs,
    })
}

impl Session {
    /// Analyse a saved log file.
    ///
    /// `path` goes through the same fence as every other webview-supplied path:
    /// it must be absolute, contain no `..`, and sit under the user's projects,
    /// Documents, Downloads, Desktop or app-data folder.
    ///
    /// The request is validated against the log's channel list BEFORE the file is
    /// read, so a filter that names a channel the log does not have fails at once
    /// with that name, instead of reading a large file first or, worse,
    /// silently selecting nothing.
    pub async fn analyse_datalog(
        &self,
        path: String,
        request: LogAnalysisRequest,
    ) -> SessionResult<LogAnalysis> {
        let path = resolve_user_path(&path)?;
        Ok(analyse_datalog_at(&path, request)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The command adds the path fence to `analyse_datalog_at`, which the
    /// tests below cover in depth. Paths outside the user's folders, or not
    /// absolute, never reach the file.
    #[tokio::test]
    async fn the_command_reads_only_from_the_users_folders() {
        let session = crate::Session::for_test();
        let err = session
            .analyse_datalog("drive.ltlog".into(), LogAnalysisRequest::default())
            .await
            .unwrap_err();
        assert_eq!(err.to_string(), "Path must be absolute: drive.ltlog");

        let err = session
            .analyse_datalog(
                // Absolute on every platform, and outside the user's folders.
                if cfg!(windows) {
                    r"C:\libretune-no-such-folder\drive.csv"
                } else {
                    "/usr/libretune-no-such-folder/drive.csv"
                }
                .into(),
                LogAnalysisRequest::default(),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().starts_with("Refusing to touch"), "{err}");

        // Test builds also allow the temporary folder, standing in for the
        // user's Documents.
        let dir = tempfile::tempdir().unwrap();
        let log = dir.path().join("drive.csv");
        std::fs::write(&log, "Time,rpm\n0,800\n0.5,900\n").unwrap();
        let analysis = session
            .analyse_datalog(
                log.to_string_lossy().into_owned(),
                LogAnalysisRequest {
                    histograms: vec!["rpm".into()],
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(analysis.channels, ["rpm"]);
        assert_eq!(analysis.duration_secs, 0.5);
        assert_eq!(analysis.result.total_samples, 2);
    }

    fn write_log(name: &str, contents: &str) -> std::path::PathBuf {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::write(&path, contents).unwrap();
        // Keep the temp dir alive for the test by leaking it: these are
        // short-lived test processes.
        std::mem::forget(dir);
        path
    }

    const CSV: &str = "Time,rpm,map,afr,tps\n\
                       0.0,1000,30,14.0,5\n\
                       0.1,1000,30,14.0,5\n\
                       0.2,1000,30,14.0,5\n\
                       0.3,3000,80,12.5,60\n";

    #[test]
    fn a_histogram_is_computed_over_the_whole_file() {
        let path = write_log("drive.csv", CSV);
        let req = LogAnalysisRequest {
            histograms: vec!["rpm".into()],
            ..Default::default()
        };
        let out = analyse_datalog_at(&path, req).unwrap();
        assert_eq!(out.channels, vec!["rpm", "map", "afr", "tps"]);
        assert_eq!(out.result.total_samples, 4);
        assert_eq!(out.result.histograms[0].total, 4);
        assert!((out.duration_secs - 0.3).abs() < 1e-9);
    }

    #[test]
    fn an_absent_bin_count_uses_the_default_not_one_bin() {
        let path = write_log("drive.csv", CSV);
        let req = LogAnalysisRequest {
            histograms: vec!["rpm".into()],
            bins: 0, // what a missing `bins` deserialises to
            ..Default::default()
        };
        let out = analyse_datalog_at(&path, req).unwrap();
        assert_eq!(
            out.result.histograms[0].counts.len(),
            libretune_core::datalog::analysis::DEFAULT_BINS
        );
    }

    #[test]
    fn a_filter_is_applied_and_its_size_reported() {
        let path = write_log("drive.csv", CSV);
        let req = LogAnalysisRequest {
            scatters: vec![("rpm".into(), "map".into())],
            filter: Some("tps > 10".into()),
            ..Default::default()
        };
        let out = analyse_datalog_at(&path, req).unwrap();
        assert_eq!(out.result.total_samples, 4);
        assert_eq!(out.result.selected_samples, 1);
        assert_eq!(out.result.scatters[0].sample_count, 1);
    }

    /// The reason validation happens before the file is walked: an unknown
    /// name would otherwise evaluate to 0 and the filter would silently pass
    /// nothing (or, for `x == 0`, everything).
    #[test]
    fn a_filter_naming_an_unknown_channel_names_it_in_the_error() {
        let path = write_log("drive.csv", CSV);
        let req = LogAnalysisRequest {
            histograms: vec!["rpm".into()],
            filter: Some("afr1 > 13".into()),
            ..Default::default()
        };
        let err = analyse_datalog_at(&path, req).unwrap_err();
        assert!(
            err.contains("'afr1'"),
            "error should name the channel: {err}"
        );
    }

    #[test]
    fn a_histogram_channel_the_log_lacks_is_rejected() {
        let path = write_log("drive.csv", CSV);
        let req = LogAnalysisRequest {
            histograms: vec!["boost".into()],
            ..Default::default()
        };
        let err = analyse_datalog_at(&path, req).unwrap_err();
        assert!(
            err.contains("'boost'"),
            "error should name the channel: {err}"
        );
    }

    #[test]
    fn an_empty_request_still_reports_the_log() {
        let path = write_log("drive.csv", CSV);
        let out = analyse_datalog_at(&path, LogAnalysisRequest::default()).unwrap();
        assert!(out.result.histograms.is_empty());
        assert!(out.result.scatters.is_empty());
        // The channel list and size still come back, which is how the UI
        // populates its pickers.
        assert_eq!(out.channels.len(), 4);
        assert_eq!(out.result.total_samples, 4);
    }

    // ---- the streamed `.ltlog` path ----
    //
    // A different code path from CSV/MLG: names come from the header and the
    // samples arrive through a streaming visitor. It is also the format the
    // recorder writes, so it is the one real logs use.

    use libretune_core::datalog::ltlog::{write_ltlog, LtlogChannel, LtlogSchema};
    use libretune_core::datalog::LogEntry;
    use std::time::Duration;

    fn ltlog_schema(names: &[&str]) -> LtlogSchema {
        LtlogSchema {
            created_utc: "2026-11-30T00:00:00Z".into(),
            ini_signature: None,
            sample_rate_hz: 50.0,
            channels: names
                .iter()
                .map(|n| LtlogChannel {
                    name: (*n).into(),
                    unit: String::new(),
                    ini_type: "float".into(),
                })
                .collect(),
        }
    }

    /// Write an `.ltlog`. Each row must have one value per name: the writer
    /// refuses a sample whose width differs from the schema.
    fn write_ltlog_file(path: &std::path::Path, names: &[&str], rows: &[&[f64]]) {
        let entries: Vec<LogEntry> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| LogEntry::new(Duration::from_millis(i as u64 * 20), r.to_vec()))
            .collect();
        write_ltlog(path, &ltlog_schema(names), &entries).unwrap();
    }

    #[test]
    fn a_streamed_ltlog_is_analysed_like_any_other_log() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run.ltlog");
        write_ltlog_file(
            &path,
            &["rpm", "map", "afr", "tps"],
            &[
                &[1000.0, 30.0, 14.0, 5.0],
                &[1000.0, 30.0, 14.0, 5.0],
                &[1000.0, 30.0, 14.0, 5.0],
                &[3000.0, 80.0, 12.5, 60.0],
            ],
        );
        let req = LogAnalysisRequest {
            histograms: vec!["rpm".into()],
            scatters: vec![("rpm".into(), "map".into())],
            filter: Some("tps > 10".into()),
            ..Default::default()
        };
        let out = analyse_datalog_at(&path, req).unwrap();

        // Channels come from the header.
        assert_eq!(out.channels, vec!["rpm", "map", "afr", "tps"]);
        // Every streamed sample was seen, and the filter kept one.
        assert_eq!(out.result.total_samples, 4);
        assert_eq!(out.result.selected_samples, 1);
        assert_eq!(out.result.histograms[0].total, 1);
        assert_eq!(out.result.scatters[0].sample_count, 1);
        // `.ltlog` stores values lossily, so compare with a tolerance.
        let q = &out.result.quantiles[0];
        assert!((q.p50 - 3000.0).abs() < 5.0, "rpm was {}", q.p50);
        let s = &out.result.scatters[0];
        assert!((s.points[0] - 3000.0).abs() < 5.0 && (s.points[1] - 80.0).abs() < 0.5);
        assert!((out.duration_secs - 0.06).abs() < 1e-9);
    }

    /// An `.ltlog` with a header and no samples (a recording started and
    /// stopped at once) must produce an empty analysis, not an error or a panic.
    #[test]
    fn a_header_only_ltlog_gives_an_empty_analysis() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("empty.ltlog");
        write_ltlog(&path, &ltlog_schema(&["rpm", "tps"]), &[]).unwrap();

        let req = LogAnalysisRequest {
            histograms: vec!["rpm".into()],
            filter: Some("tps > 10".into()),
            ..Default::default()
        };
        let out = analyse_datalog_at(&path, req).unwrap();
        assert_eq!(out.channels, vec!["rpm", "tps"]);
        assert_eq!(out.result.total_samples, 0);
        assert!(out.result.histograms.is_empty());
        assert_eq!(out.duration_secs, 0.0);
    }

    /// A bad filter on a streamed log is refused from the header alone. The
    /// promise is that validation precedes reading samples; a corrupt body
    /// proves it, because reaching the body would fail with a read error
    /// instead of the filter's own message.
    #[test]
    fn a_bad_filter_on_an_ltlog_is_refused_before_its_samples_are_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("run.ltlog");
        // Two channels, so two values per row (the schema and rows must agree).
        let rows: Vec<&[f64]> = vec![&[1000.0, 5.0]; 64];
        write_ltlog_file(&path, &["rpm", "tps"], &rows);

        // Where does the header end? Ask the format rather than guessing at
        // bytes: a file written with the same schema and no samples is
        // exactly a header. (That file is flushed and finished, so any
        // trailing footer it has is at most a few bytes.)
        let header_only = dir.path().join("header.ltlog");
        write_ltlog(&header_only, &ltlog_schema(&["rpm", "tps"]), &[]).unwrap();
        let header_len = std::fs::metadata(&header_only).unwrap().len() as usize;

        let full = std::fs::read(&path).unwrap();
        assert!(
            header_len + 32 < full.len(),
            "test needs real sample data after the header (header {header_len}, file {})",
            full.len()
        );
        // Keep the header, drop the samples, and leave a partial block so a
        // reader that went past the header would hit corrupt data.
        std::fs::write(&path, &full[..header_len + 8]).unwrap();

        let req = LogAnalysisRequest {
            histograms: vec!["rpm".into()],
            filter: Some("afr1 > 13".into()),
            ..Default::default()
        };
        let err = analyse_datalog_at(&path, req).unwrap_err();
        assert!(
            err.contains("'afr1'"),
            "expected the filter error, not a read error; got: {err}"
        );
    }

    #[test]
    fn a_log_that_is_not_a_log_format_is_rejected_by_name() {
        let path = write_log("notes.txt", "hello");
        let err = analyse_datalog_at(&path, LogAnalysisRequest::default()).unwrap_err();
        assert!(err.contains("not a log format"), "got: {err}");
    }
}
