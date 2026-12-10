# AutoTune Algorithm

AutoTune is LibreTune's adaptive fuel table correction system. It analyzes real-world driving data (RPM, MAP, AFR) and generates recommendations to bring the actual AFR closer to the target AFR by adjusting VE table values.

## Overview

The AutoTune algorithm addresses three fundamental challenges in ECU tuning:

1. **Lambda Delay** - AFR sensors report the combustion result 50-500ms after the fuel was injected
2. **Transient Filtering** - Throttle changes cause enrichment that shouldn't be tuned out
3. **Data Quality** - Not all data points are equally valuable for tuning

## Core Algorithm

### 1. Data Point Collection

Each realtime data sample becomes a `VEDataPoint`:

```rust
pub struct VEDataPoint {
    pub rpm: f64,              // Engine speed (RPM)
    pub map: f64,              // Manifold pressure (kPa)
    pub afr: f64,              // Measured air-fuel ratio
    pub target_afr: f64,       // Target AFR from tune
    pub tps: f64,              // Throttle position (0-100%)
    pub tps_rate: f64,         // TPS change rate (%/sec)
    pub accel_enrich_active: Option<bool>,  // ECU acceleration enrichment flag
    pub fuel_cut_active: Option<bool>,      // Overrun fuel-cut flag (DFCOOn/dfco channels)
    pub timestamp_ms: u64,     // Timestamp for correlation
}
```

**Data Collection Rate**: follows the realtime stream (10 Hz nominal, but
111–200 ms is common on real hardware where single-shot reads contend with
the realtime poll for the connection lock).

### 2. Lambda Delay Compensation

The AFR sensor reading at time T corresponds to fuel injected at time T-Δ, where Δ is the lambda delay.

**Delay resolution order** (first match wins):

1. **Fixed measured delay** — `lambda_delay_ms > 0` in settings. This is
   where a value from the [AFR Delay Test](../features/tools.md) belongs:
   real exhausts commonly measure 400–1000 ms, far beyond the RPM curve.
2. **Per-cell delay table** — `reference_tables.lambda_delay_table`
   (`[row][col]` matching the VE table layout), when present.
3. **RPM-based fallback curve** (default when nothing is configured):

```
delay_ms = 200 - (150 * (rpm - 800) / (6000 - 800))
```

| RPM | Delay |
|-----|-------|
| 800 (idle) | 200ms |
| 3400 (cruise) | 125ms |
| 6000 (redline) | 50ms |

**Implementation**:
```rust
fn get_lambda_delay_ms(rpm: f64) -> u64 {
    let rpm_clamped = rpm.clamp(800.0, 6000.0);
    let delay = 200.0 - (150.0 * (rpm_clamped - 800.0) / (6000.0 - 800.0));
    delay as u64
}
```

**Flow-scaled delay option**: when `lambda_delay_flow_scaled` is set,
`lambda_delay_ms` anchors the low-flow (idle/cruise) end of a generated
per-cell table that scales delay down toward `lambda_delay_floor_ms`
(high-flow asymptote, default 120 ms) as exhaust flow — approximated by
rpm·load·VE — rises. Transport delay ≈ exhaust-plumbing volume / flow, so
this models the physics directly instead of using one flat number.

**Correlation buffer sizing** follows whichever delay is in use: the buffer
holds at least `configured delay + 500 ms` margin, never shrinking below the
historical 500 ms, so a long measured delay is never starved of history.

**Data Point Correlation**:
1. Current AFR reading is buffered
2. Historical data point is found: `timestamp_now - delay_ms`
3. The match window is **0.6× the stream's measured mean sample gap**
   (floored at the historical 50 ms) — with samples every T ms the nearest
   one to any target is at most T/2 away, so a fixed 50 ms window used to
   reject a third to a half of all samples on real hardware
4. Historical RPM/MAP determines which VE cell to update
5. Current AFR is used for correction calculation

**Samples that carry no mixture information are rejected outright** (each
with a named reason in the diagnostic log):
- **Overrun fuel cut** (`fuel_cut_active == true`): injectors off, wideband
  pinned lean — each such sample would otherwise demand maximum enrichment
  in exactly the low-load cells every lift passes through.
- **Railed wideband** (`afr < 10.0 || afr > 19.5`): no running engine
  sustains those readings — it's the sensor at a stop, an unpowered heater,
  or a cut still washing out. Also covers fuel cut on ECUs that expose no
  DFCO channel.

### 3. Transient Filtering

Data points are rejected during throttle transients to avoid tuning out acceleration enrichment:

**Filter Conditions** (all must pass):
- `tps_rate < max_tps_rate` (default: 10%/sec)
- `accel_enrich_active == false` (if ECU provides this signal)
- RPM and MAP within table bounds

**TPS Rate Calculation**:
```rust
tps_rate = (tps_current - tps_previous) / time_delta_sec
```

**Why This Matters**: During rapid throttle opening, the ECU adds extra fuel (acceleration enrichment) to compensate for wall wetting. This is intentional and should not be "tuned out" by reducing VE values.

### 4. Cell Hit Weighting

Not all data points are equal. LibreTune uses weighted averaging based on:

**Weighting Factors**:
1. **RPM Stability** - More weight for stable RPM
   ```
   w_rpm = 1.0 / (1.0 + abs(rpm_current - rpm_previous))
   ```

2. **MAP Stability** - More weight for stable MAP
   ```
   w_map = 1.0 / (1.0 + abs(map_current - map_previous))
   ```

3. **AFR Error** - More weight for small errors (reduces oscillation)
   ```
   error_ratio = abs(afr - target_afr) / target_afr
   w_error = exp(-error_ratio * 2.0)
   ```

4. **Combined Weight**:
   ```
   weight = w_rpm * w_map * w_error
   ```

### 5. Recommendation Calculation

For each VE table cell (RPM, MAP):

**Accumulation**:
```rust
pub struct CellRecommendation {
    pub sum_corrections: f64,  // Σ(weight * correction)
    pub sum_weights: f64,      // Σ(weight)
    pub hit_count: u32,        // Number of data points
}
```

**AFR Correction Factor**:
```
correction = target_afr / measured_afr
```

- If AFR = 14.7 and Target = 13.5: correction = 0.918 (need more fuel, increase VE)
- If AFR = 12.8 and Target = 13.5: correction = 1.055 (too rich, decrease VE)

**Weighted Recommendation**:
```
recommendation = (sum_corrections / sum_weights)
```

**Apply to VE Table**:
```
new_ve = old_ve * recommendation
```

### 6. Authority Limits

Recommendations are clamped to prevent dangerous changes:

**Absolute Limit** (default: ±20%):
```
change = new_ve - old_ve
if abs(change) > max_absolute_change:
    new_ve = old_ve + sign(change) * max_absolute_change
```

**Percentage Limit** (default: ±20%):
```
ratio = new_ve / old_ve
if ratio > (1.0 + max_percent / 100.0):
    new_ve = old_ve * (1.0 + max_percent / 100.0)
elif ratio < (1.0 - max_percent / 100.0):
    new_ve = old_ve * (1.0 - max_percent / 100.0)
```

**Why Both Limits?**:
- Absolute prevents large swings in low VE areas (idle)
- Percentage prevents small absolute changes in high VE areas (WOT)

### Per-Cylinder Fuel Trims

A per-cylinder fuel trim table (Speeduino's `fuelTrimTable1…8`,
MegaSquirt 3's `inj_trim{a…h}`) is tuned by the same pipeline — collection,
lambda delay, steadiness, hit weighting — but the recommendation itself is
computed differently, because a trim is a *signed percentage* rather than an
efficiency.

**Which sensor.** The correction is taken from the trim's **own cylinder's**
wideband (`afr3` for cylinder 3), not the engine average. That is the point
of a per-cylinder trim: the engine can read on target while one cylinder
runs lean. A trim whose cylinder has no sensor of its own is refused rather
than tuned against a shared bank sensor.

**Correction (additive)**:
```
delta_percent = (measured_afr / target_afr - 1.0) * 100.0
new_trim      = current_trim + delta_percent
```
A reading 10% lean adds about `+10` to the cell.

**Why the VE rules would break a trim.** The VE path multiplies
(`new = old * measured/target`) and ignores cells near zero, and its
percentage limit is relative to the current value. All three fail on a trim
table:

- Multiplying a trim of `0` by any factor leaves `0` — the common case
  could never be corrected.
- A cell at `0` is a perfectly ordinary trim, not an unusable one.
- A percentage of a small trim is a smaller limit still, so a cell at `+1`
  could barely move while a cell at `+40` could swing widely.

Hence: add, treat every value as usable, and limit by range.

**Limits (range-based).** The recommendation is clamped to the range the INI
declares for the table's value constant — −50…+50 on Speeduino, −12.7…+12.7
on MS3. The range is taken from the INI, never assumed, and only when it
**straddles zero** (a trim must be able to go both richer and leaner); a
table whose declared range does not, or that declares none, is not tuned as a
trim at all.

**Anchoring.** As with VE, the correction is anchored to the cell's own
current value rather than to an interpolated reading. Unlike VE there is no
fallback: a trim session with no readable table skips the sample rather than
correcting from an invented value.

### 7. Cell Locking

Users can lock specific cells to prevent AutoTune from modifying them:

**Use Cases**:
- Cells with known-good values from dyno tuning
- Edge regions with insufficient data
- Cells requiring manual tuning (boost control zones)

**Implementation**: Locked cells are skipped during recommendation application.

## Data Structures

### AutoTuneState
```rust
pub struct AutoTuneState {
    pub running: bool,
    pub table_name: String,
    pub x_bins: Vec<f64>,          // RPM axis
    pub y_bins: Vec<f64>,          // MAP axis
    pub recommendations: HashMap<(usize, usize), CellRecommendation>,
    pub locked_cells: HashSet<(usize, usize)>,
    pub data_buffer: VecDeque<VEDataPoint>,
    pub buffer_max_age_ms: u64,    // Prune data older than this
    pub filters: AutoTuneFilters,
    pub authority: AutoTuneAuthority,
}
```

### AutoTuneFilters
```rust
pub struct AutoTuneFilters {
    pub min_rpm: f64,              // Minimum RPM (default: 800)
    pub max_rpm: f64,              // Maximum RPM (default: 6000)
    pub min_map: f64,              // Minimum MAP (default: 20 kPa)
    pub max_map: f64,              // Maximum MAP (default: 150 kPa)
    pub max_tps_rate: f64,         // Max TPS %/sec (default: 10)
    pub exclude_accel_enrich: bool, // Reject accel enrichment (default: true)
}
```

### AutoTuneAuthority
```rust
pub struct AutoTuneAuthority {
    pub max_absolute_change: f64,  // Max ± absolute change (default: 20.0)
    pub max_percent_change: f64,   // Max ± percentage change (default: 20.0)
}
```

## Performance Characteristics

- **Memory**: O(n*m + k) where n×m = table dimensions, k = buffer size
- **CPU per sample**: O(log k) for buffer insertion + O(1) for cell lookup
- **Buffer pruning**: O(k) every 1 second (removes data older than 500ms)

Typical memory usage: ~10 KB for 16×16 table with 100-point buffer

## Convergence Behavior

AutoTune typically converges to within 5% of optimal VE values after:

- **Light load (cruise)**: 5-10 minutes of driving
- **Medium load (acceleration)**: 10-20 minutes
- **Full load (WOT)**: Requires multiple WOT pulls (3-5 runs)

**Factors affecting convergence**:
1. Data coverage (drive through all RPM/MAP regions)
2. AFR sensor accuracy (narrowband vs wideband)
3. Authority limits (lower limits = slower but safer)
4. Engine stability (misfires cause AFR noise)

## Limitations

1. **Sensor Accuracy**: Garbage in, garbage out. Bad O2 sensor = bad tune
2. **Single-Fuel Assumption**: Algorithm assumes consistent fuel octane/quality
3. **Steady-State Bias**: Works best at stable RPM/MAP, less effective for transients
4. **No Knock Detection**: Cannot detect detonation (requires separate knock sensor analysis)
5. **VE-Only Tuning**: Does not adjust ignition timing, boost control, or other parameters

## Comparison to Other Algorithms

| Algorithm | Lambda Delay | Transient Filter | Hit Weighting | Authority Limits |
|-----------|--------------|------------------|---------------|------------------|
| LibreTune AutoTune | ✅ RPM-based | ✅ TPS rate + accel flag | ✅ Stability-weighted | ✅ Absolute + percentage |
| MegaLogViewer VE Analyze | ❌ Manual offset | ✅ TPS filter | ❌ Equal weight | ⚠️ Percentage only |
| TunerStudio AutoTune | ✅ Fixed delay | ✅ TPS + RPM filters | ✅ Hit count weighted | ✅ Configurable |
| MLV Pro | ✅ Configurable | ✅ Multi-condition | ✅ Advanced weighting | ✅ Multi-level |

## Source Code Reference

- Implementation: `crates/libretune-core/src/autotune/`
- Backend: `crates/libretune-backend/src/start_autotune.rs`, `crates/libretune-backend/src/autotune_misc.rs`, and `feed_autotune_data` in `crates/libretune-backend/src/realtime_stream.rs`
- UI component: `crates/libretune-app/src/components/tuner-ui/AutoTune.tsx`
- Tests: `crates/libretune-core/tests/autotune_heatmap.rs`

## See Also

- [AutoTune Usage Guide](../features/autotune/usage-guide.md) - Step-by-step tuning workflow
- [Filters and Authority](../features/autotune/filters.md) - Configuring AutoTune settings
- [Understanding Recommendations](../features/autotune/recommendations.md) - Interpreting heatmaps
