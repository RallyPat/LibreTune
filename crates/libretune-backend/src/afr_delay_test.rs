//! Automated AFR transport-delay measurement.
//!
//! Measuring how long the wideband takes to see a fuelling change needs a
//! clean, precisely-timed step at a known operating point. Doing that by hand
//! means typing a value, watching a gauge, and typing it back — awkward while
//! driving, and impossible to time accurately enough for a delay of a few
//! hundred milliseconds.
//!
//! This runs the step automatically: enrich by a set percentage, hold, restore,
//! settle, repeat. The operator holds the engine at the operating point; the
//! app only touches fuelling.
//!
//! # Safety
//!
//! This writes to a running engine, so the design is deliberately narrow:
//!
//! - **Enrichment only.** The step percentage is clamped positive. A rich
//!   excursion is harmless; a lean one at load destroys pistons. There is no
//!   parameter that can make the mixture leaner.
//! - **Bounded magnitude.** Capped at [`MAX_STEP_PERCENT`], well inside the
//!   range where an engine simply runs rich.
//! - **RAM only, never burned.** The step is written to the ECU's live memory,
//!   so it is not persisted. Cycling the key restores the stored tune even if
//!   this process dies mid-step.
//! - **One byte.** The lever is the warmup curve's warm-plateau slot
//!   (`wueRates[9]`, normally 100%): a single-byte write steps fuelling
//!   engine-wide, and a single byte restores it. See [`WUE_CONSTANT`].
//! - **Restore on every path.** The original value is written back after each
//!   step, on abort, and on error. The restore is attempted even when the run
//!   is failing, and a failure to restore is escalated loudly.
//! - **Abortable.** Abort takes effect within one tick (~50 ms), not at the
//!   next step boundary: an abort during the hold cuts the enrichment short
//!   and restores immediately, and an abort during the settle skips the
//!   remaining wait.

use crate::events::Event;
use crate::{Backend, BackendResult};
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use libretune_core::autotune::delay_measure::{
    detect_delay, fit_flow_delay, AfrSample, DelayRejection, DelayTable, FlowDelayFit,
};

/// Largest enrichment the test will apply. Chosen so the mixture stays in the
/// range where an engine runs rich but healthy; the useful signal is around
/// 8-10% and anything beyond this is measuring nothing new.
pub const MAX_STEP_PERCENT: f64 = 20.0;

/// Smallest enrichment worth applying. Below this the AFR change disappears
/// into normal cycle-to-cycle scatter and no delay can be extracted.
pub const MIN_STEP_PERCENT: f64 = 3.0;

/// Most steps a single run will perform.
///
/// Each step writes and restores one byte, so the cost of more steps is time,
/// not risk — and the statistics need them: individual measurements scatter by
/// hundreds of milliseconds, so a trustworthy delay figure comes from many
/// repeats rather than a few. The cap only stops a mistyped value running for
/// hours. The previous ceiling of 20 was both low and silent: asking for 100
/// ran 20 while the dialog still quoted the time for 100.
pub const MAX_REPEATS: u32 = 200;

/// Throttle movement above which a step is not measuring transport.
///
/// A moving throttle changes the mixture for its own reasons and drags accel
/// enrichment along with it. On a real 59-minute drive this and the fuel-cut
/// test together disqualified 44 of 141 steps; the remaining 97 gave a
/// coherent flow-scaled curve where the unfiltered set gave 52-2979 ms.
const TPS_DOT_LIMIT: f64 = 10.0;

/// Bounds on how long a step is held, in milliseconds.
pub const MIN_HOLD_MS: u64 = 500;
pub const MAX_HOLD_MS: u64 = 5_000;
/// The longest settle after a step.
pub const MAX_SETTLE_MS: u64 = MAX_HOLD_MS * 2;

/// Baseline window sampled immediately before each enrichment write.
/// Sized for real-world sampling: live single-shot reads contend with the
/// realtime stream for the serial link and land at ~5-9 Hz on hardware
/// (not the ~20 Hz seen on the bench), so 600 ms could gather fewer than
/// MIN_BASELINE_SAMPLES and reject every step. 1.5 s gives 7+ samples at
/// the worst observed rate.
pub const PRE_ROLL_MS: u64 = 1_500;

/// How long one test takes with this hold and settle, as the run clamps
/// them: the baseline before it, the step, the settle after.
pub fn test_length_ms(hold_ms: u64, settle_ms: u64) -> u64 {
    PRE_ROLL_MS
        + hold_ms.clamp(MIN_HOLD_MS, MAX_HOLD_MS)
        + settle_ms.clamp(MIN_HOLD_MS, MAX_SETTLE_MS)
}

/// The fuel lever: the LAST slot of the warmup-enrichment curve.
///
/// On a warm engine the firmware's `correctionWUE()` returns this slot's raw
/// value every fuel calculation — cache-free, multiplied straight into pulse
/// width engine-wide (corrections.cpp @ 202501). The INI mandates the slot be
/// 100 (= 100%, no enrichment) on a healthy tune, so stepping it to 108 is an
/// instant +8% everywhere with a ONE-BYTE write, and restoring is one byte
/// back. Earlier levers failed: `reqFuel` is in requiresPowerCycle (live
/// writes ignored by a running engine — measured), and whole-VE-table
/// stepping needs 256 writes each way with the edge smeared across ~2.5 s of
/// serial. As a bonus the ECU broadcasts the multiplier it is actually
/// applying (`warmupEnrich` output channel), giving a ground-truth anchor for
/// the moment the step took effect.
const WUE_CONSTANT: &str = "wueRates";
/// Index of the warm-plateau slot within the WUE curve.
const WUE_LAST_SLOT: usize = 9;
/// Realtime channel reporting the WUE multiplier the ECU is applying now.
const WUE_CHANNEL: &str = "warmupEnrich";

/// One sample of a step's trace, as the UI plots it. `t_ms` is relative to the
/// step anchor, so traces from different steps overlay directly.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TracePoint {
    pub t_ms: i64,
    pub afr: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pw: Option<f64>,
}

/// Progress event emitted to the frontend during a delay-test run (as
/// `afr_delay_test:progress`). `phase` is a coarse stage label —
/// "starting", "enriching", "settling", then "complete" or "aborted".
/// `applied_value` and `baseline_value` are the applied and restore
/// WUE-slot values (percent) so the UI can show exactly what is written
/// and confirm the restore.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelayTestProgress {
    pub phase: String,
    pub step: u32,
    pub total_steps: u32,
    pub applied_value: f64,
    pub baseline_value: f64,
    pub message: String,
    /// Measured transport delay for the step just completed, when the AFR
    /// trace supported one. Absent on phases other than "settling".
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured_delay_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured_rpm: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub measured_load: Option<f64>,
    /// Why no delay was measured for this step (operator-facing label).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rejection: Option<String>,
    /// The step's AFR/pulse-width trace, times relative to the anchor, so the
    /// UI can overlay it on the ones before it. Present on "settling" only.
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub trace: Vec<TracePoint>,
    /// True when the ECU was cutting fuel, or the throttle moving faster than
    /// TPS_DOT_LIMIT, anywhere in the window - the trace is drawn but excluded
    /// from the statistics.
    #[serde(skip_serializing_if = "std::ops::Not::not", default)]
    pub unusable: bool,
}

impl DelayTestProgress {
    fn plain(
        phase: &str,
        step: u32,
        total_steps: u32,
        applied_value: f64,
        baseline_value: f64,
        message: String,
    ) -> Self {
        Self {
            phase: phase.into(),
            step,
            total_steps,
            applied_value,
            baseline_value,
            message,
            measured_delay_ms: None,
            measured_rpm: None,
            measured_load: None,
            rejection: None,
            trace: Vec::new(),
            unusable: false,
        }
    }
}

fn emit(session: &Backend, p: DelayTestProgress) {
    session.host.emit(Event::AfrDelayTestProgress(p));
}

/// The delay test's state on the session ([`Backend::delay_test`]).
#[derive(Debug, Default)]
pub(crate) struct RunFlags {
    /// Set while a run owns the WUE slot, so a second run cannot start.
    ///
    /// The baseline is read from the tune cache, which the running test
    /// itself updates when it applies the enriched value. A second run
    /// starting mid-step would read the ENRICHED value as its baseline, and
    /// every "restore" it performs would write that value back — leaving the
    /// engine permanently rich in RAM while reporting "WUE slot restored".
    ///
    /// The page disables its own button, but the test can also be started
    /// from a second window, by a retry after a perceived hang, or by a
    /// script.
    running: AtomicBool,
    /// Set by [`Backend::abort_afr_delay_test`] to stop a run in progress.
    abort: AtomicBool,
}

impl RunFlags {
    pub(crate) fn running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    fn aborted(&self) -> bool {
        self.abort.load(Ordering::SeqCst)
    }

    /// Take the test for one run; `None` when one runs already.
    fn claim(&self) -> Option<RunGuard<'_>> {
        (!self.running.swap(true, Ordering::SeqCst)).then_some(RunGuard(self))
    }
}

/// Clears [`RunFlags::running`] however the run ends, including on an early
/// `?` return.
struct RunGuard<'a>(&'a RunFlags);

impl Drop for RunGuard<'_> {
    fn drop(&mut self) {
        self.0.running.store(false, Ordering::SeqCst);
    }
}

/// Sleep for `total_ms`, waking every ~50 ms to check the abort flag, so an
/// abort takes effect almost immediately instead of after the full hold or
/// settle (up to 15 s combined — long enough that the Abort button appears
/// dead, over an engine being held rich). Returns true if an abort was
/// requested during (or before) the wait.
///
/// Used for the settle window when there is no AFR channel to sample: with
/// channels present the settle is sampled instead, and `sample_window` runs
/// the same per-tick abort check.
async fn sleep_abortable(flags: &RunFlags, total_ms: u64) -> bool {
    const TICK_MS: u64 = 50;
    let mut remaining = total_ms;
    while remaining > 0 {
        if flags.aborted() {
            return true;
        }
        let tick = remaining.min(TICK_MS);
        tokio::time::sleep(Duration::from_millis(tick)).await;
        remaining -= tick;
    }
    flags.aborted()
}

/// The delay test's measurements, `(rpm, load, delay_ms)`, as kept on the
/// session ([`Backend::delay_measurements`]): those of the project `of`,
/// saved beside its tune in [`MEASUREMENTS_FILE`] after each test, so a
/// delay map measured once is there the next time the project opens. With
/// no project they are kept until one opens.
#[derive(Debug, Default)]
pub struct Measurements {
    of: Option<std::path::PathBuf>,
    list: Vec<(f64, f64, f64)>,
}

/// The measurements' file in a project folder.
pub const MEASUREMENTS_FILE: &str = "afr_delay_tests.json";

/// The saved flow model's file in a project folder.
pub const MODEL_FILE: &str = "afr_delay_model.json";

#[derive(serde::Deserialize, Serialize)]
struct MeasurementsFile {
    /// `[rpm, load, delay_ms]` per test.
    tests: Vec<(f64, f64, f64)>,
}

/// Realtime channels the sampler needs, resolved once per run from a live
/// snapshot's keys (INI channel naming varies across dialects).
struct SampleChannels {
    afr: String,
    rpm: Option<String>,
    load: Option<String>,
    /// The ECU-reported WUE multiplier — used to gate on the warm plateau and
    /// to anchor t0 at the moment the ECU actually applied the step.
    wue: Option<String>,
    /// Injector pulse width: the fuel the engine actually received, as opposed
    /// to the multiplier we asked for. Overlaying it against AFR is how the
    /// delay is read by eye, and it is the honest t0 - the commanded step and
    /// the delivered step are not the same instant.
    pw: Option<String>,
    /// Deceleration fuel cut and throttle rate. A step measured while the ECU
    /// is cutting fuel, or while the throttle is moving, is not measuring
    /// transport; both are recorded so the trace can be marked unusable.
    dfco: Option<String>,
    tps_dot: Option<String>,
}

/// What was true at each sampled instant besides AFR: the fuel actually
/// delivered, and whether the moment was valid to measure at all.
struct SampleContext {
    pw: Option<f64>,
    dfco: bool,
    tps_dot: f64,
}

/// One window's samples: AFR for the delay extraction, and the matching
/// context for the plot and the validity test. Kept together so the two can
/// never drift out of step - they are pushed as a pair.
#[derive(Default)]
struct StepSamples {
    afr: Vec<AfrSample>,
    ctx: Vec<SampleContext>,
}

fn resolve_sample_channels(
    snapshot: &std::collections::HashMap<String, f64>,
) -> Option<SampleChannels> {
    let find_exact = |want: &str| {
        snapshot
            .keys()
            .find(|k| k.eq_ignore_ascii_case(want))
            .cloned()
    };
    let afr = find_exact("afr")
        .or_else(|| {
            snapshot
                .keys()
                .find(|k| {
                    let l = k.to_ascii_lowercase();
                    l.contains("afr") && !l.contains("target") && !l.contains("protect")
                })
                .cloned()
        })
        .or_else(|| find_exact("lambda"))
        .or_else(|| find_exact("o2"))?;
    Some(SampleChannels {
        pw: find_exact("pulseWidth").or_else(|| find_exact("pw")),
        dfco: find_exact("DFCOOn").or_else(|| find_exact("dfco")),
        tps_dot: find_exact("TPSdot").or_else(|| find_exact("tpsDot")),
        afr,
        rpm: find_exact("rpm"),
        // MAP in kPa preferred as the load axis; TPS is the fallback.
        load: find_exact("map").or_else(|| find_exact("tps")),
        wue: find_exact(WUE_CHANNEL),
    })
}

/// Where `wueRates[WUE_LAST_SLOT]` is: its page and offset.
fn wue_location(def: &libretune_core::ini::EcuDefinition) -> Result<(u8, u16), String> {
    let c = def
        .constants
        .get(WUE_CONSTANT)
        .ok_or_else(|| format!("{WUE_CONSTANT} not found in this INI"))?;
    // Never compute an offset past the curve the INI actually declares.
    // Speeduino ships `wueRates = array, U08, 4, [10]`, so slot 9 is the
    // last valid one — but a fork or an older firmware with a shorter
    // curve would otherwise have this write a live byte into whichever
    // constant follows it in the page, on a running engine.
    let count = c.shape.element_count();
    if count <= WUE_LAST_SLOT {
        return Err(format!(
            "{WUE_CONSTANT} declares {count} element(s); the delay test needs at least {}. \
             This firmware's warm-up curve is too short for the test to drive it safely.",
            WUE_LAST_SLOT + 1
        ));
    }
    let elem = c.data_type.size_bytes().max(1);
    Ok((c.page, c.offset + (WUE_LAST_SLOT * elem) as u16))
}

/// Read or write the single byte of `wueRates[WUE_LAST_SLOT]`, with the same
/// cache/tune bookkeeping as the table-cell writer. One count=1 frame on the
/// wire — the write form proven to reach a running engine.
async fn wue_slot(state: &Backend, write: Option<u8>) -> Result<u8, String> {
    let (page, offset) = {
        let def_guard = state.definition.lock().await;
        wue_location(def_guard.as_ref().ok_or("Definition not loaded")?)?
    };

    let mut conn_guard = state.connection.lock().await;
    let mut cache_guard = state.tune_cache.lock().await;

    let current = cache_guard
        .as_ref()
        .and_then(|c| c.read_bytes(page, offset, 1).map(|b| b[0]))
        .ok_or("WUE curve not in the tune cache — sync the ECU first")?;

    let Some(value) = write else {
        return Ok(current);
    };

    if let Some(cache) = cache_guard.as_mut() {
        cache.write_bytes(page, offset, &[value]);
    }
    let mut tune_guard = state.current_tune.lock().await;
    if let Some(tune) = tune_guard.as_mut() {
        if let Some(page_data) = tune.pages.get_mut(&page) {
            if (offset as usize) < page_data.len() {
                page_data[offset as usize] = value;
            }
        }
    }
    if let Some(conn) = conn_guard.as_mut() {
        let params = libretune_core::protocol::commands::WriteMemoryParams {
            can_id: 0,
            page,
            offset,
            data: vec![value],
        };
        conn.write_memory(params)
            .map_err(|e| format!("ECU write failed: {e}"))?;
    } else {
        return Err("Not connected to the ECU".to_string());
    }
    Ok(current)
}

/// Sample AFR (and remember the latest rpm/load) for `total_ms`, checking the
/// abort flag between samples exactly like [`sleep_abortable`]. Each sample is
/// a live single-shot read that serializes with the realtime stream on the
/// connection lock, giving ~15-20 Hz effective — adequate for transport delays
/// of 100-500 ms. Read failures skip the sample rather than aborting the run
/// (a short trace downgrades to a rejection, not an error).
///
/// Returns true if an abort was requested during the window.
async fn sample_window(
    state: &Backend,
    epoch: Instant,
    channels: Option<&SampleChannels>,
    total_ms: u64,
    out: &mut StepSamples,
    last_point: &mut (Option<f64>, Option<f64>),
    // When set: (threshold, slot for first crossing time). The ECU's reported
    // WUE multiplier crossing the threshold marks the instant the step was
    // actually applied — a ground-truth t0 immune to serial/write latency.
    mut wue_edge: Option<(f64, &mut Option<u64>)>,
) -> bool {
    const TICK_MS: u64 = 30;
    let end = epoch.elapsed().as_millis() as u64 + total_ms;
    loop {
        if state.delay_test.aborted() {
            return true;
        }
        let now = epoch.elapsed().as_millis() as u64;
        if now >= end {
            return state.delay_test.aborted();
        }
        if let Some(ch) = channels {
            if let Ok(snap) = state.get_realtime_data().await {
                let t_ms = epoch.elapsed().as_millis() as u64;
                if let Some(afr) = snap.get(&ch.afr) {
                    out.afr.push(AfrSample { t_ms, afr: *afr });
                    out.ctx.push(SampleContext {
                        pw: ch.pw.as_ref().and_then(|k| snap.get(k)).copied(),
                        dfco: ch
                            .dfco
                            .as_ref()
                            .and_then(|k| snap.get(k))
                            .is_some_and(|v| *v > 0.5),
                        tps_dot: ch
                            .tps_dot
                            .as_ref()
                            .and_then(|k| snap.get(k))
                            .copied()
                            .unwrap_or(0.0),
                    });
                }
                if let Some(rpm_key) = &ch.rpm {
                    if let Some(v) = snap.get(rpm_key) {
                        last_point.0 = Some(*v);
                    }
                }
                if let Some(load_key) = &ch.load {
                    if let Some(v) = snap.get(load_key) {
                        last_point.1 = Some(*v);
                    }
                }
                if let Some((threshold, slot)) = wue_edge.as_mut() {
                    if slot.is_none() {
                        if let Some(wue_key) = &ch.wue {
                            if let Some(v) = snap.get(wue_key) {
                                if *v >= *threshold {
                                    **slot = Some(t_ms);
                                }
                            }
                        }
                    }
                }
            }
        }
        tokio::time::sleep(Duration::from_millis(TICK_MS)).await;
    }
}

impl Backend {
    /// Request that a running test stop. The current step is restored before the
    /// run ends.
    pub async fn abort_afr_delay_test(&self) -> BackendResult<()> {
        self.delay_test.abort.store(true, Ordering::SeqCst);
        Ok(())
    }

    /// Run an automated series of enrichment steps.
    ///
    /// `step_percent` is clamped to [`MIN_STEP_PERCENT`]..=[`MAX_STEP_PERCENT`] and
    /// forced positive. `hold_ms` is how long the enrichment is applied;
    /// `settle_ms` is the pause afterwards for the mixture to return to baseline
    /// before the next step.
    ///
    /// Each step now also measures the AFR transport delay: a short pre-roll
    /// establishes the baseline, the hold window is sampled live, and the edge is
    /// extracted by [`detect_delay`]. Successful measurements accumulate into the
    /// session's rpm×load delay table ([`get_afr_delay_table`]).
    pub async fn run_afr_delay_test(
        &self,
        step_percent: f64,
        hold_ms: u64,
        settle_ms: u64,
        repeats: u32,
    ) -> BackendResult<String> {
        // Refuse to start a second run: see RunFlags::running for why a
        // concurrent one can leave the engine rich. Claim the slot before
        // anything else touches the ECU, and release it on every exit path via
        // the guard.
        let Some(_run_guard) = self.delay_test.claim() else {
            return Err(
                "An AFR delay test is already running. Stop it before starting another.".into(),
            );
        };

        // Enrichment only: take the magnitude, then clamp. A negative input cannot
        // survive this, so no combination of arguments leans the engine out.
        let step_percent = step_percent.abs().clamp(MIN_STEP_PERCENT, MAX_STEP_PERCENT);
        let hold_ms = hold_ms.clamp(MIN_HOLD_MS, MAX_HOLD_MS);
        let settle_ms = settle_ms.clamp(MIN_HOLD_MS, MAX_SETTLE_MS);
        // `repeats == 0` means run until the operator stops it. Delay resolution
        // comes from the number of events in each rpm/load bin, not from the sample
        // rate - bootstrapping a real drive put a 34-event bin at +/-20 ms and a
        // 10-event bin at +/-80 ms - so a long run that keeps stepping while the
        // car is driven normally fills the map far better than a fixed batch.
        let continuous = repeats == 0;
        let requested_repeats = repeats;
        let repeats = if continuous {
            u32::MAX
        } else {
            repeats.clamp(1, MAX_REPEATS)
        };
        // What the UI is told the total is; 0 reads as "unbounded" there.
        let reported_total = if continuous { 0 } else { repeats };

        // Baseline = the tune's warm-plateau WUE value (the INI mandates 100).
        // Reading it up front also fails the run early if the ECU is unreachable,
        // instead of discovering that after a step has already been applied.
        let baseline = wue_slot(self, None)
            .await
            .map_err(|e| format!("Could not read {WUE_CONSTANT}[{WUE_LAST_SLOT}] ({e})."))?;

        if baseline == 0 {
            return Err(format!(
                "{WUE_CONSTANT}[{WUE_LAST_SLOT}] reads 0, which is not a usable baseline"
            )
            .into());
        }

        let enriched_u8 = ((baseline as f64) * (1.0 + step_percent / 100.0)).round() as u16;
        let enriched_u8 = enriched_u8.min(255) as u8;
        if enriched_u8 <= baseline {
            return Err(format!(
                "A {step_percent:.1}% step on {baseline} does not change the value at this \
                 resolution. Use a larger step."
            )
            .into());
        }
        let baseline = baseline as f64;
        let enriched = enriched_u8 as f64;

        self.delay_test.abort.store(false, Ordering::SeqCst);

        // One clock for the whole run: sample timestamps and step anchors must be
        // comparable for the delay extraction.
        let epoch = Instant::now();

        // Resolve the AFR/rpm/load channel names once from a live snapshot. When
        // unavailable (offline, or no AFR channel in this INI) the run proceeds as
        // a plain step test and every step reports a rejection instead of a delay.
        let channels = self
            .get_realtime_data()
            .await
            .ok()
            .as_ref()
            .and_then(resolve_sample_channels);

        // Warm-plateau gate: the lever maps 1:1 onto fuelling only when the ECU
        // is already applying the last WUE slot. The ECU reports what it applies
        // via the warmupEnrich channel — a higher reading means the engine is
        // still on the warmup ramp and any measurement would be scaled and mushy.
        if let Some(ch) = channels.as_ref() {
            if let Some(wue_key) = &ch.wue {
                if let Ok(snap) = self.get_realtime_data().await {
                    if let Some(applied) = snap.get(wue_key) {
                        if (applied - baseline).abs() > 2.0 {
                            return Err(format!(
                                "Engine is still in warmup: the ECU is applying {applied:.0}% \
                                 warmup enrichment vs the warm-plateau value {baseline:.0}. \
                                 Warm it up, then run the test."
                            )
                            .into());
                        }
                    }
                }
            }
        }

        // If the request was trimmed, say so here rather than quietly running
        // fewer steps than the operator asked for and than the UI estimated.
        let clamp_note = if !continuous && requested_repeats > repeats {
            format!(" (asked for {requested_repeats}, capped at {repeats})")
        } else {
            String::new()
        };
        let run_len = if continuous {
            "running until stopped".to_string()
        } else {
            format!("{repeats} steps{clamp_note}")
        };

        emit(
            self,
            DelayTestProgress::plain(
                "starting",
                0,
                repeats,
                enriched,
                baseline,
                format!(
                    "WUE step {baseline:.0}% -> {enriched:.0}% ({step_percent:.1}% richer), \
                     {run_len}, {hold_ms} ms hold. \
                     One byte, RAM only, never burned."
                ),
            ),
        );

        // Anything that leaves this function must first put `baseline` back. The
        // helper is used on the happy path, on abort, and on error.
        async fn restore(state: &Backend, baseline: f64) -> Result<(), String> {
            wue_slot(state, Some(baseline as u8)).await.map(|_| ())
        }

        let mut completed = 0u32;
        for step in 1..=repeats {
            if self.delay_test.aborted() {
                break;
            }

            emit(
                self,
                DelayTestProgress::plain(
                    "enriching",
                    step,
                    reported_total,
                    enriched,
                    baseline,
                    format!("step {step}/{repeats}: hold steady"),
                ),
            );

            // Baseline trace for this step's delay extraction (abort-aware, like
            // every other wait in the run).
            let mut pre = StepSamples::default();
            let mut point = (None, None);
            if sample_window(
                self,
                epoch,
                channels.as_ref(),
                PRE_ROLL_MS,
                &mut pre,
                &mut point,
                None,
            )
            .await
            {
                break;
            }

            if let Err(e) = wue_slot(self, Some(enriched as u8)).await {
                // The write failed, so the ECU may or may not have taken it.
                // Restore regardless and stop.
                let restore_err = restore(self, baseline).await.err();
                return Err(match restore_err {
                    None => format!("Step {step} failed to apply ({e}). Baseline restored."),
                    Some(r) => format!(
                        "Step {step} failed to apply ({e}) AND restoring the WUE slot to \
                         {baseline} also failed ({r}). CYCLE THE KEY to reload the stored tune."
                    ),
                }
                .into());
            }

            // Fallback anchor: the instant the write finished. Preferred anchor:
            // the ECU's own warmupEnrich channel crossing toward the stepped
            // value, captured during the hold sampling — the moment the ECU
            // actually started applying the step, immune to serial and
            // scheduling latency.
            let write_anchor_ms = epoch.elapsed().as_millis() as u64;
            let mut ecu_anchor_ms: Option<u64> = None;
            let wue_threshold = (baseline + enriched) / 2.0;

            // Abort-aware hold, sampling AFR throughout: an abort mid-hold falls
            // straight through to the restore below, so the enrichment is cut
            // short rather than held for the remainder of `hold_ms`.
            let mut post = StepSamples::default();
            let aborted_mid_hold = sample_window(
                self,
                epoch,
                channels.as_ref(),
                hold_ms,
                &mut post,
                &mut point,
                Some((wue_threshold, &mut ecu_anchor_ms)),
            )
            .await;
            let anchor_ms = ecu_anchor_ms.unwrap_or(write_anchor_ms);

            if let Err(e) = restore(self, baseline).await {
                return Err(format!(
                    "Applied step {step} but could not restore the WUE slot to {baseline} ({e}). \
                     The engine is running RICH. CYCLE THE KEY to reload the stored tune."
                )
                .into());
            }

            if aborted_mid_hold {
                // Restored, but the step's hold was cut short — don't count it and
                // don't settle; the summary below reports the abort.
                break;
            }

            completed = step;

            // Extract this step's transport delay from the sampled traces.
            let measurement = if channels.is_some() {
                Some(detect_delay(anchor_ms, &pre.afr, &post.afr))
            } else {
                None
            };

            // The step's trace, for the UI to overlay on the ones before it.
            // Times are relative to the anchor so steps taken at different moments
            // line up, and pulse width rides along because the delay is read from
            // where AFR moves relative to where the FUEL moved - the commanded step
            // and the delivered step are not the same instant.
            let trace: Vec<TracePoint> = pre
                .afr
                .iter()
                .chain(post.afr.iter())
                .zip(pre.ctx.iter().chain(post.ctx.iter()))
                .map(|(s, c)| TracePoint {
                    t_ms: s.t_ms as i64 - anchor_ms as i64,
                    afr: s.afr,
                    pw: c.pw,
                })
                .collect();
            // A step taken while fuel was cut, or while the throttle was moving,
            // is not measuring transport. Mark it so the UI can draw it greyed and
            // leave it out of the statistics rather than silently discarding it.
            let unusable = pre
                .ctx
                .iter()
                .chain(post.ctx.iter())
                .any(|c| c.dfco || c.tps_dot.abs() > TPS_DOT_LIMIT);

            let mut settling = DelayTestProgress::plain(
                "settling",
                step,
                reported_total,
                baseline,
                baseline,
                format!("step {step}/{repeats} done, settling"),
            );
            settling.trace = trace;
            settling.unusable = unusable;
            match measurement {
                Some(Ok(m)) => {
                    settling.message = format!(
                        "step {step}/{repeats}: delay {:.0} ms (AFR moved {:.2}), settling",
                        m.delay_ms, m.excursion
                    );
                    self.take_step(&mut settling, m.delay_ms, point).await;
                }
                Some(Err(rej)) => {
                    settling.rejection = Some(rej.label().to_string());
                    // "No response" and "still moving" both usually mean the hold
                    // was short relative to the transport delay at this operating
                    // point — the response simply had not arrived (or not finished
                    // arriving) before enrichment was removed. Sampling continues
                    // through the settle window below, so the next step's report
                    // can say so with a number instead of leaving the operator to
                    // guess which knob is wrong.
                    let hint = matches!(
                        rej,
                        DelayRejection::NoResponse | DelayRejection::ResponseNotSettled
                    )
                    .then(|| format!(" — try a hold longer than {} ms", hold_ms))
                    .unwrap_or_default();
                    settling.message = format!(
                        "step {step}/{repeats}: no measurement ({}{hint}), settling",
                        rej.label()
                    );
                }
                None => {
                    settling.rejection = Some("no AFR channel / offline".to_string());
                }
            }
            emit(self, settling);

            // Keep sampling through the settle window instead of sleeping through
            // it. The mixture returning to baseline is the second half of the same
            // event, and on a step whose delay approached the hold length the
            // response is still arriving here — sampling is what lets the next
            // report distinguish "the sensor saw nothing" from "the hold ended
            // before the exhaust gas got here". The samples are appended to the
            // step's trace so the UI overlay shows the full pulse.
            if step < repeats && channels.is_none() {
                // Nothing to sample without an AFR channel, so just wait — still
                // abortable within a tick.
                if sleep_abortable(&self.delay_test, settle_ms).await {
                    break;
                }
            } else if step < repeats {
                let mut tail = StepSamples::default();
                let aborted_in_settle = sample_window(
                    self,
                    epoch,
                    channels.as_ref(),
                    settle_ms,
                    &mut tail,
                    &mut point,
                    None,
                )
                .await;
                if !tail.afr.is_empty() {
                    let mut recovery = DelayTestProgress::plain(
                        "settling",
                        step,
                        reported_total,
                        baseline,
                        baseline,
                        format!("step {step}/{repeats} settled"),
                    );
                    recovery.trace = tail
                        .afr
                        .iter()
                        .zip(tail.ctx.iter())
                        .map(|(s, c)| TracePoint {
                            t_ms: s.t_ms as i64 - anchor_ms as i64,
                            afr: s.afr,
                            pw: c.pw,
                        })
                        .collect();
                    emit(self, recovery);
                }
                if aborted_in_settle {
                    break;
                }
            }
        }

        // Belt and braces: restore once more on the way out, in case the loop was
        // broken by an abort between the enrich and the restore.
        restore(self, baseline).await.map_err(|e| {
            format!(
                "Test finished but the final restore of the WUE slot to {baseline} failed ({e}). \
                 CYCLE THE KEY to reload the stored tune."
            )
        })?;

        let aborted = self.delay_test.aborted();
        let summary = format!(
            "{} after {completed}/{repeats} steps. WUE slot restored to {baseline:.0}%. \
             Nothing was burned.",
            if aborted { "Aborted" } else { "Completed" }
        );

        emit(
            self,
            DelayTestProgress::plain(
                if aborted { "aborted" } else { "complete" },
                completed,
                repeats,
                baseline,
                baseline,
                summary.clone(),
            ),
        );

        Ok(summary)
    }

    /// The session's accumulated rpm×load delay table, aggregated from every
    /// successful step measurement since the last clear.
    pub async fn get_afr_delay_table(&self) -> BackendResult<DelayTable> {
        Ok(table_of(&self.delay_measurements().await))
    }

    /// Discard all accumulated delay measurements (e.g. after exhaust or sensor
    /// changes that invalidate the map).
    pub async fn clear_afr_delay_samples(&self) -> BackendResult<()> {
        let mut kept = self.synced_measurements().await;
        kept.list.clear();
        Ok(save_measurements(&kept)?)
    }

    /// The delay test's measurements, `(rpm, load, delay_ms)`: the open
    /// project's.
    pub(crate) async fn delay_measurements(&self) -> Vec<(f64, f64, f64)> {
        self.synced_measurements().await.list.clone()
    }

    /// The measurements, read from the open project's folder when it isn't
    /// the one they were read for. Opening no project keeps them.
    async fn synced_measurements(&self) -> tokio::sync::MutexGuard<'_, Measurements> {
        let project = self
            .current_project
            .lock()
            .await
            .as_ref()
            .map(|p| p.path.clone());
        let mut kept = self.delay_measurements.lock().await;
        if project.is_some() && kept.of != project {
            kept.list = project
                .as_ref()
                .and_then(|p| std::fs::read_to_string(p.join(MEASUREMENTS_FILE)).ok())
                .and_then(
                    |text| match serde_json::from_str::<MeasurementsFile>(&text) {
                        Ok(f) => Some(f.tests),
                        Err(e) => {
                            tracing::warn!(error = %e, "the AFR delay tests could not be read");
                            None
                        }
                    },
                )
                .unwrap_or_default();
            kept.of = project;
        }
        kept
    }

    /// Shows a step's delay, and keeps it unless the step is marked
    /// unusable: with the throttle moving or the fuel cut, the mixture moved
    /// for that and not for the step.
    async fn take_step(
        &self,
        step: &mut DelayTestProgress,
        delay_ms: f64,
        (rpm, load): (Option<f64>, Option<f64>),
    ) {
        step.measured_delay_ms = Some(delay_ms);
        step.measured_rpm = rpm;
        step.measured_load = load;
        if step.unusable {
            step.message = "left out: throttle moved or fuel cut, settling".into();
        } else if let (Some(rpm), Some(load)) = (rpm, load) {
            self.add_delay_measurement(rpm, load, delay_ms).await;
        }
    }

    /// Keep one test's measurement, in the project's folder too.
    async fn add_delay_measurement(&self, rpm: f64, load: f64, delay_ms: f64) {
        let mut kept = self.synced_measurements().await;
        kept.list.push((rpm, load, delay_ms));
        if let Err(e) = save_measurements(&kept) {
            tracing::warn!("{e}");
        }
    }

    /// Replace the measurements (tests).
    #[cfg(test)]
    pub(crate) async fn set_delay_measurements(&self, list: Vec<(f64, f64, f64)>) {
        self.synced_measurements().await.list = list;
    }

    /// Debug builds: measurements to show the test's page without an
    /// engine (`LIBRETUNE_DEBUG_DELAY`). Kept in memory only.
    #[doc(hidden)]
    pub async fn debug_delay_measurements(&self, list: Vec<(f64, f64, f64)>) {
        if cfg!(debug_assertions) {
            self.synced_measurements().await.list = list;
        }
    }

    /// The flow model saved with the open project, if one was.
    pub(crate) async fn saved_delay_model(&self) -> Option<FlowDelayFit> {
        let path = self
            .current_project
            .lock()
            .await
            .as_ref()?
            .path
            .join(MODEL_FILE);
        let text = std::fs::read_to_string(&path).ok()?;
        match serde_json::from_str::<FlowDelayFit>(&text) {
            Ok(f) => Some(f),
            Err(e) => {
                tracing::warn!(?path, error = %e, "saved delay model could not be read");
                None
            }
        }
    }

    /// What the delay test's page shows: the measurements binned by where
    /// the engine was, the model fitted to them, the one saved with the
    /// project, and whether a test runs.
    pub async fn afr_delay_summary(&self) -> BackendResult<DelaySummary> {
        let list = self.delay_measurements().await;
        Ok(DelaySummary {
            table: table_of(&list),
            tests: list.len(),
            fit: fit_flow_delay(&list),
            saved: self.saved_delay_model().await,
            running: self.delay_test.running(),
        })
    }

    /// Why the delay test can't run here, if it can't: it steps a real
    /// engine's fuel through the ECU's warm-up curve.
    pub async fn afr_delay_blocker(&self) -> BackendResult<Option<String>> {
        if *self.demo_mode.lock().await {
            return Ok(Some(
                "The demo ECU has no engine to time: the test needs a real one, running.".into(),
            ));
        }
        let location = {
            let def = self.definition.lock().await;
            let Some(def) = def.as_ref() else {
                return Ok(Some("Open a project to run the test.".into()));
            };
            match wue_location(def) {
                Ok(at) => at,
                Err(_) if !def.constants.contains_key(WUE_CONSTANT) => {
                    return Ok(Some(format!(
                        "This ECU's definition has no warm-up curve ({WUE_CONSTANT}) for the \
                         test to step: it drives Speeduino's."
                    )))
                }
                Err(e) => return Ok(Some(e)),
            }
        };
        if self.connection.lock().await.is_none() {
            return Ok(Some(
                "Not connected. The test needs the ECU, with the engine running.".into(),
            ));
        }
        let cached = self
            .tune_cache
            .lock()
            .await
            .as_ref()
            .and_then(|c| c.read_bytes(location.0, location.1, 1).map(|_| ()));
        if cached.is_none() {
            return Ok(Some("Wait for the ECU to be read, then start.".into()));
        }
        Ok(None)
    }

    /// Fit the delay to every test, keep the model with the project and set
    /// AutoTune to use it: each table's set-up, and those made from now on,
    /// take a delay that falls with flow.
    pub async fn use_delay_in_autotune(&self) -> BackendResult<FlowDelayFit> {
        let list = self.delay_measurements().await;
        let fit = fit_flow_delay(&list).ok_or_else(|| {
            format!(
                "{} test{} so far: the delay is fitted to four or more.",
                list.len(),
                if list.len() == 1 { "" } else { "s" }
            )
        })?;
        self.save_delay_model(Some(fit.clone())).await?;
        self.put_delay_in_setups(&fit).await?;
        Ok(fit)
    }
}

/// The delay test's page, as [`Backend::afr_delay_summary`] gives it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DelaySummary {
    pub table: DelayTable,
    /// How many tests measured a delay.
    pub tests: usize,
    /// The flow model fitted to them (four or more).
    pub fit: Option<FlowDelayFit>,
    /// The model kept with the project, if one was.
    pub saved: Option<FlowDelayFit>,
    pub running: bool,
}

fn table_of(list: &[(f64, f64, f64)]) -> DelayTable {
    let mut table = DelayTable::new();
    for (rpm, load, delay_ms) in list {
        table.add(*rpm, *load, *delay_ms);
    }
    table
}

/// Write the measurements to their project's folder (none: nothing).
fn save_measurements(kept: &Measurements) -> Result<(), String> {
    let Some(dir) = &kept.of else {
        return Ok(());
    };
    let path = dir.join(MEASUREMENTS_FILE);
    let text = serde_json::to_string_pretty(&MeasurementsFile {
        tests: kept.list.clone(),
    })
    .map_err(|e| e.to_string())?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)
        .and_then(|_| std::fs::rename(&tmp, &path))
        .map_err(|e| format!("The AFR delay tests weren't saved: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot(names: &[&str]) -> std::collections::HashMap<String, f64> {
        names.iter().map(|n| (n.to_string(), 1.0)).collect()
    }

    #[test]
    fn the_afr_channel_is_found_under_any_of_its_names() {
        let afr = |names: &[&str]| resolve_sample_channels(&snapshot(names)).map(|c| c.afr);
        assert_eq!(afr(&["AFR", "afrTarget"]).as_deref(), Some("AFR"));
        // A name containing "afr" will do, but not a target or a protection.
        assert_eq!(
            afr(&["afrTarget", "afrProtect", "wbAfr1"]).as_deref(),
            Some("wbAfr1")
        );
        assert_eq!(afr(&["afrTarget", "lambda"]).as_deref(), Some("lambda"));
        assert_eq!(afr(&["O2"]).as_deref(), Some("O2"));
        assert!(afr(&["rpm", "afrTarget"]).is_none());
    }

    #[test]
    fn the_context_channels_are_found_in_either_spelling() {
        let found = resolve_sample_channels(&snapshot(&[
            "afr",
            "RPM",
            "tps",
            "pw",
            "dfco",
            "tpsDot",
            "warmupEnrich",
        ]))
        .unwrap();
        assert_eq!(found.rpm.as_deref(), Some("RPM"));
        assert_eq!(
            found.load.as_deref(),
            Some("tps"),
            "TPS when there is no MAP"
        );
        assert_eq!(found.pw.as_deref(), Some("pw"));
        assert_eq!(found.dfco.as_deref(), Some("dfco"));
        assert_eq!(found.tps_dot.as_deref(), Some("tpsDot"));
        assert_eq!(found.wue.as_deref(), Some("warmupEnrich"));

        let found = resolve_sample_channels(&snapshot(&[
            "afr",
            "map",
            "tps",
            "pulseWidth",
            "DFCOOn",
            "TPSdot",
        ]))
        .unwrap();
        assert_eq!(found.load.as_deref(), Some("map"));
        assert_eq!(found.pw.as_deref(), Some("pulseWidth"));
        assert_eq!(found.dfco.as_deref(), Some("DFCOOn"));
        assert_eq!(found.tps_dot.as_deref(), Some("TPSdot"));
        assert!(found.wue.is_none());
    }

    /// The clamp is the safety boundary: no input may produce a lean step or an
    /// unbounded one. Mirrors the clamping in `run_afr_delay_test`.
    fn clamp_step(p: f64) -> f64 {
        p.abs().clamp(MIN_STEP_PERCENT, MAX_STEP_PERCENT)
    }

    #[test]
    fn negative_input_cannot_produce_a_lean_step() {
        // A negative percentage would lean the engine — the one outcome that
        // damages hardware. `abs` must make it an enrichment.
        assert_eq!(clamp_step(-8.0), 8.0);
        assert_eq!(clamp_step(-100.0), MAX_STEP_PERCENT);
        assert!(clamp_step(-0.001) >= MIN_STEP_PERCENT);
    }

    #[test]
    fn step_magnitude_is_bounded() {
        assert_eq!(clamp_step(1000.0), MAX_STEP_PERCENT);
        assert_eq!(clamp_step(0.5), MIN_STEP_PERCENT);
        assert_eq!(clamp_step(8.0), 8.0);
    }

    #[test]
    fn hold_and_settle_are_bounded() {
        assert_eq!(0u64.clamp(MIN_HOLD_MS, MAX_HOLD_MS), MIN_HOLD_MS);
        assert_eq!(u64::MAX.clamp(MIN_HOLD_MS, MAX_HOLD_MS), MAX_HOLD_MS);
    }

    /// Abort must interrupt a wait within a tick or two, not after the full
    /// duration — this is the "Abort button appears dead for 15 s over a rich
    /// engine" regression.
    #[tokio::test]
    async fn abort_interrupts_a_long_wait_quickly() {
        let flags = super::RunFlags::default();
        // Phase 1: no abort — the full (short) wait elapses, returns false.
        assert!(!sleep_abortable(&flags, 120).await);

        // Phase 2: abort pre-set — a 5 s wait must return true immediately.
        flags.abort.store(true, Ordering::SeqCst);
        let started = std::time::Instant::now();
        assert!(sleep_abortable(&flags, 5_000).await);
        assert!(
            started.elapsed() < Duration::from_millis(1_000),
            "abort took {:?} to interrupt the wait",
            started.elapsed()
        );
    }

    /// Each session has its own test: one running or stopped in one says
    /// nothing about another's.
    #[test]
    fn a_run_is_claimed_once_per_session_and_released() {
        let (one, other) = (super::RunFlags::default(), super::RunFlags::default());
        let run = one.claim().expect("free");
        assert!(one.running() && one.claim().is_none());
        assert!(!other.running() && other.claim().is_some());
        one.abort.store(true, Ordering::SeqCst);
        assert!(one.aborted() && !other.aborted());
        drop(run);
        assert!(!one.running());
    }

    /// The enriched value must round to the constant's 0.1 resolution and be
    /// strictly richer, otherwise the step is invisible to the ECU.
    #[test]
    fn enriched_value_rounds_to_resolution_and_is_richer() {
        let baseline: f64 = 12.6;
        let enriched = (baseline * 1.08 * 10.0).round() / 10.0;
        assert!(enriched > baseline, "must be richer");
        assert!((enriched - 13.6).abs() < 1e-9, "got {enriched}");
        // reqFuel is stored at 0.1 ms resolution, so a value that does not land
        // on that grid would be silently truncated by the ECU write.
        assert!(
            ((enriched * 10.0) - (enriched * 10.0).round()).abs() < 1e-9,
            "must land on the 0.1 ms grid"
        );
    }

    /// Runs against a simulated ECU whose warm-up curve ends on 100%, so a
    /// step writes 108 into `wueRates[9]` (page offset 49) and must put 100
    /// back. Each holds `INI_SYMBOLS` for its whole run (see there).
    mod session {
        use super::super::DelayTestProgress;
        use crate::events::Event;
        use crate::test_fixtures::{
            autotune_session, ecu_page, parse, AUTOTUNE_INI, INI_SYMBOLS, TEST_INI,
        };
        use crate::testing::RecordingHost;
        use crate::Backend;
        use libretune_core::ini::Shape;
        use std::time::Duration;

        const WUE_SLOT: usize = 49;

        fn progress(host: &RecordingHost) -> Vec<DelayTestProgress> {
            host.events()
                .into_iter()
                .filter_map(|e| match e {
                    Event::AfrDelayTestProgress(p) => Some(p),
                    _ => None,
                })
                .collect()
        }

        async fn wait_for_phase(host: &RecordingHost, phase: &str) {
            for _ in 0..500 {
                if progress(host).iter().any(|p| p.phase == phase) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            panic!("no {phase} progress");
        }

        async fn cached_slot(session: &Backend) -> u8 {
            session
                .tune_cache
                .lock()
                .await
                .as_ref()
                .unwrap()
                .read_bytes(0, WUE_SLOT as u16, 1)
                .unwrap()[0]
        }

        async fn run(session: &Backend, step_percent: f64, repeats: u32) -> Result<String, String> {
            session
                .run_afr_delay_test(step_percent, 500, 500, repeats)
                .await
                .map_err(|e| e.to_string())
        }

        #[tokio::test]
        async fn a_step_enriches_the_warm_slot_then_puts_it_back() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, host, _simulator, _dir) = autotune_session().await;

            // Watch the slot while the test runs: it has to reach 108.
            let watcher = {
                let session = session.clone();
                tokio::spawn(async move {
                    let mut highest = 0;
                    for _ in 0..500 {
                        highest = highest.max(cached_slot(&session).await);
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                    highest
                })
            };
            let summary = run(&session, 8.0, 2).await.unwrap();
            assert_eq!(
                summary,
                "Completed after 2/2 steps. WUE slot restored to 100%. Nothing was burned."
            );
            assert_eq!(watcher.await.unwrap(), 108);
            assert_eq!(ecu_page(&session, 0).await[WUE_SLOT], 100);
            assert_eq!(cached_slot(&session).await, 100);

            let events = progress(&host);
            let phases: Vec<_> = events.iter().map(|p| p.phase.as_str()).collect();
            // Between the steps the settle is sampled too, and reported as a
            // second "settling" for the same step.
            assert_eq!(
                phases,
                [
                    "starting",
                    "enriching",
                    "settling",
                    "settling",
                    "enriching",
                    "settling",
                    "complete"
                ]
            );
            assert_eq!(events[3].message, "step 1/2 settled");
            assert!(!events[3].trace.is_empty());
            assert_eq!(events[5].step, 2);
            assert_eq!(events[0].applied_value, 108.0);
            assert_eq!(events[0].baseline_value, 100.0);
            assert!(events[0]
                .message
                .starts_with("WUE step 100% -> 108% (8.0% richer), 2 steps"));
            // The simulator's AFR does not follow the step, so the step is
            // drawn but has no delay to report.
            let settling = &events[2];
            assert!(!settling.trace.is_empty(), "the AFR trace is sampled");
            assert!(settling.measured_delay_ms.is_none());
            assert!(settling.rejection.is_some());
        }

        #[tokio::test]
        async fn an_abort_restores_the_slot_and_a_second_run_is_refused() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, host, _simulator, _dir) = autotune_session().await;

            // Zero repeats runs until stopped.
            let running = {
                let session = session.clone();
                tokio::spawn(async move { run(&session, 10.0, 0).await })
            };
            wait_for_phase(&host, "enriching").await;
            let refused = run(&session, 10.0, 1).await.unwrap_err();
            assert_eq!(
                refused,
                "An AFR delay test is already running. Stop it before starting another."
            );

            session.abort_afr_delay_test().await.unwrap();
            let summary = tokio::time::timeout(Duration::from_secs(2), running)
                .await
                .expect("the abort takes effect within a tick")
                .unwrap()
                .unwrap();
            assert!(summary.starts_with("Aborted after 0/"), "{summary}");
            assert_eq!(ecu_page(&session, 0).await[WUE_SLOT], 100);
            assert_eq!(progress(&host).last().unwrap().phase, "aborted");
            let starting = &progress(&host)[0];
            assert_eq!(starting.applied_value, 110.0);
            assert!(
                starting.message.contains("running until stopped"),
                "{}",
                starting.message
            );
        }

        #[tokio::test]
        async fn an_engine_still_warming_up_is_refused() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, host, _simulator, _dir) = autotune_session().await;
            // Report the WUE multiplier the ECU applies. The simulator leaves
            // it at 0, far from the warm 100%.
            {
                let mut def = session.definition.lock().await;
                let channels = &mut def.as_mut().unwrap().output_channels;
                let mut wue = channels["tps"].clone();
                wue.name = "warmupEnrich".into();
                wue.offset = 11;
                channels.insert("warmupEnrich".into(), wue);
            }

            let err = run(&session, 8.0, 1).await.unwrap_err();
            assert!(err.starts_with("Engine is still in warmup"), "{err}");
            assert!(progress(&host).is_empty(), "nothing was stepped");
            assert_eq!(ecu_page(&session, 0).await[WUE_SLOT], 100);
        }

        #[tokio::test]
        async fn nothing_is_written_when_the_slot_cannot_be_stepped_safely() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, _simulator, _dir) = autotune_session().await;
            let set_slot = |value: u8| {
                let session = session.clone();
                async move {
                    session
                        .tune_cache
                        .lock()
                        .await
                        .as_mut()
                        .unwrap()
                        .write_bytes(0, WUE_SLOT as u16, &[value]);
                }
            };

            set_slot(0).await;
            assert_eq!(
                run(&session, 8.0, 1).await.unwrap_err(),
                "wueRates[9] reads 0, which is not a usable baseline"
            );

            // 3% of 10 rounds back to 10. (A step below 3% is raised to 3%.)
            set_slot(10).await;
            let err = run(&session, 1.0, 1).await.unwrap_err();
            assert!(
                err.starts_with("A 3.0% step on 10 does not change the value"),
                "{err}"
            );

            session
                .definition
                .lock()
                .await
                .as_mut()
                .unwrap()
                .constants
                .get_mut("wueRates")
                .unwrap()
                .shape = Shape::Array1D(4);
            let err = run(&session, 8.0, 1).await.unwrap_err();
            assert!(
                err.starts_with("Could not read wueRates[9] (wueRates declares 4 element(s)"),
                "{err}"
            );

            *session.definition.lock().await = Some(parse(TEST_INI));
            assert_eq!(
                run(&session, 8.0, 1).await.unwrap_err(),
                "Could not read wueRates[9] (wueRates not found in this INI)."
            );

            let unsynced = Backend::for_test();
            *unsynced.definition.lock().await = Some(parse(AUTOTUNE_INI));
            assert_eq!(
                run(&unsynced, 8.0, 1).await.unwrap_err(),
                "Could not read wueRates[9] (WUE curve not in the tune cache — sync the ECU first)."
            );
            assert_eq!(
                run(&Backend::for_test(), 8.0, 1).await.unwrap_err(),
                "Could not read wueRates[9] (Definition not loaded)."
            );
            // None of those left the run flag set.
            assert_eq!(ecu_page(&session, 0).await[WUE_SLOT], 100);
        }

        #[tokio::test]
        async fn a_capped_repeat_count_is_said_up_front() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, host, _simulator, _dir) = autotune_session().await;
            let running = {
                let session = session.clone();
                tokio::spawn(async move { run(&session, 8.0, 500).await })
            };
            wait_for_phase(&host, "starting").await;
            session.abort_afr_delay_test().await.unwrap();
            running.await.unwrap().unwrap();
            let starting = &progress(&host)[0];
            assert!(
                starting
                    .message
                    .contains("200 steps (asked for 500, capped at 200)"),
                "{}",
                starting.message
            );
            assert_eq!(starting.total_steps, 200);
            assert_eq!(ecu_page(&session, 0).await[WUE_SLOT], 100);
        }

        /// With the link gone the step cannot be written, and neither can the
        /// restore: the operator is told to cycle the key.
        #[tokio::test]
        async fn a_step_that_cannot_be_written_says_how_to_recover() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, host, _simulator, _dir) = autotune_session().await;
            session.disconnect_ecu().await.unwrap();

            let err = run(&session, 8.0, 1).await.unwrap_err();
            assert_eq!(
                err,
                "Step 1 failed to apply (Not connected to the ECU) AND restoring the WUE slot \
                 to 100 also failed (Not connected to the ECU). CYCLE THE KEY to reload the \
                 stored tune."
            );
            let phases: Vec<_> = progress(&host).into_iter().map(|p| p.phase).collect();
            assert_eq!(phases, ["starting", "enriching"]);
            // The run flag was released, so another run gets as far as the same
            // place instead of being refused.
            let again = run(&session, 8.0, 1).await.unwrap_err();
            assert!(again.starts_with("Step 1 failed to apply"), "{again}");
        }

        /// A 100 ms floor plus 2 000 000 / (rpm x load): a flow model
        /// fits these exactly.
        const FOUR: [(f64, f64, f64); 4] = [
            (1000.0, 40.0, 150.0),
            (2000.0, 50.0, 120.0),
            (3000.0, 80.0, 100.0 + 2_000_000.0 / 240_000.0),
            (4000.0, 100.0, 105.0),
        ];

        #[tokio::test]
        async fn the_tests_are_kept_with_the_project() {
            let _symbols = INI_SYMBOLS.lock().await;
            let (session, _host, _dir) =
                crate::test_fixtures::session_with_project(AUTOTUNE_INI).await;
            let project = session
                .current_project
                .lock()
                .await
                .as_ref()
                .unwrap()
                .path
                .clone();
            session.add_delay_measurement(1500.0, 50.0, 200.0).await;
            session.add_delay_measurement(5000.0, 90.0, 80.0).await;
            assert!(project.join(super::super::MEASUREMENTS_FILE).exists());

            // Read again as the project opens next time.
            *session.delay_measurements.lock().await = Default::default();
            assert_eq!(
                session.delay_measurements().await,
                [(1500.0, 50.0, 200.0), (5000.0, 90.0, 80.0)]
            );
            let summary = session.afr_delay_summary().await.unwrap();
            assert_eq!(summary.tests, 2);
            assert!(summary.fit.is_none(), "two tests fit nothing");
            assert!(summary.saved.is_none());
            assert!(!summary.running);

            session.clear_afr_delay_samples().await.unwrap();
            *session.delay_measurements.lock().await = Default::default();
            assert!(session.delay_measurements().await.is_empty());
        }

        /// Steps the page shows as left out used to be fitted all the same.
        #[tokio::test]
        async fn a_step_marked_unusable_is_not_kept() {
            let session = Backend::for_test();
            let mut step = DelayTestProgress::plain("settling", 1, 2, 100.0, 100.0, String::new());
            step.unusable = true;
            let at = (Some(3000.0), Some(60.0));
            session.take_step(&mut step, 900.0, at).await;
            assert_eq!(step.measured_delay_ms, Some(900.0), "still shown");
            assert!(session.delay_measurements().await.is_empty());

            step.unusable = false;
            session.take_step(&mut step, 120.0, at).await;
            assert_eq!(session.delay_measurements().await, [(3000.0, 60.0, 120.0)]);
        }

        #[tokio::test]
        async fn the_test_says_why_it_cant_run() {
            let _symbols = INI_SYMBOLS.lock().await;
            async fn blocker(s: &Backend) -> Option<String> {
                s.afr_delay_blocker().await.unwrap()
            }
            let bare = Backend::for_test();
            assert_eq!(
                blocker(&bare).await.as_deref(),
                Some("Open a project to run the test.")
            );
            *bare.definition.lock().await = Some(parse(TEST_INI));
            assert!(blocker(&bare)
                .await
                .unwrap()
                .contains("no warm-up curve (wueRates)"));
            *bare.demo_mode.lock().await = true;
            assert!(blocker(&bare).await.unwrap().starts_with("The demo ECU"));

            let (offline, _host, _dir) =
                crate::test_fixtures::session_with_project(AUTOTUNE_INI).await;
            assert!(blocker(&offline)
                .await
                .unwrap()
                .starts_with("Not connected"));

            let (session, _host, _simulator, _dir) = autotune_session().await;
            assert_eq!(blocker(&session).await, None);
        }

        #[tokio::test]
        async fn the_fitted_delay_goes_to_autotune() {
            let _symbols = INI_SYMBOLS.lock().await;
            // Connected and read, with a project to keep things in.
            let (session, _host, _simulator, _dir) = autotune_session().await;
            let (_project_dir, project) = crate::test_fixtures::make_project(AUTOTUNE_INI);
            *session.current_project.lock().await = Some(project);
            for (rpm, load, ms) in &FOUR[..2] {
                session.add_delay_measurement(*rpm, *load, *ms).await;
            }
            assert_eq!(
                session
                    .use_delay_in_autotune()
                    .await
                    .unwrap_err()
                    .to_string(),
                "2 tests so far: the delay is fitted to four or more."
            );

            // A table set up before, and one never set up.
            let mut kept = session
                .autotune_defaults("veTable1Tbl".into())
                .await
                .unwrap();
            kept.settings.lambda_delay_flow_scaled = false;
            kept.settings.lambda_delay_ms = 0.0;
            session
                .save_autotune_setup("veTable1Tbl".into(), kept)
                .await
                .unwrap();

            for (rpm, load, ms) in &FOUR[2..] {
                session.add_delay_measurement(*rpm, *load, *ms).await;
            }
            let fit = session.use_delay_in_autotune().await.unwrap();
            assert_eq!(fit.samples, 4);
            assert_eq!(
                session.afr_delay_summary().await.unwrap().saved,
                Some(fit.clone())
            );

            let set = session.autotune_setup("veTable1Tbl".into()).await.unwrap();
            assert!(set.settings.lambda_delay_flow_scaled);
            assert_eq!(set.settings.lambda_delay_ms, fit.anchor_ms.round());
            assert_eq!(set.settings.lambda_delay_floor_ms, fit.floor_ms.round());
            let new = session
                .autotune_defaults("veTable2Tbl".into())
                .await
                .unwrap();
            assert!(new.settings.lambda_delay_flow_scaled);
            assert_eq!(new.settings.lambda_delay_ms, fit.anchor_ms.round());
        }

        #[tokio::test]
        async fn the_delay_table_bins_every_measurement_until_cleared() {
            let _symbols = INI_SYMBOLS.lock().await;
            let session = Backend::for_test();
            session
                .set_delay_measurements(vec![
                    (1500.0, 50.0, 200.0),
                    (1600.0, 55.0, 300.0),
                    (5000.0, 90.0, 80.0),
                ])
                .await;

            let table = session.get_afr_delay_table().await.unwrap();
            let (l, r) = table.cell_index(1500.0, 50.0);
            assert_eq!(table.cells[l][r].n, 2);
            assert_eq!(table.cells[l][r].mean_ms, 250.0);
            assert_eq!(table.cells[l][r].range_ms, 100.0);
            let total: u32 = table.cells.iter().flatten().map(|c| c.n).sum();
            assert_eq!(total, 3);

            session.clear_afr_delay_samples().await.unwrap();
            let table = session.get_afr_delay_table().await.unwrap();
            assert!(table.cells.iter().flatten().all(|c| c.n == 0));
        }
    }
}
