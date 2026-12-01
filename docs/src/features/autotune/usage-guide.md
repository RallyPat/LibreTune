# AutoTune Usage Guide

Step-by-step instructions for using AutoTune to tune your VE table in real-world conditions.

## Quick Start (5 Minutes)

1. **Connect** to your ECU
2. **Go to** Tools → AutoTune
3. **Select** your VE table
4. **Click** Start (with default settings)
5. **Drive** normally for 5-10 minutes
6. **Review** the heat map for coverage
7. **Click** Send to ECU to apply changes

## Before You Start

### Prerequisites Checklist
- [ ] Wideband O2 sensor installed and powered on
- [ ] AFR signal wire connected to ECU
- [ ] Engine at operating temperature (180°F+ coolant)
- [ ] Current tune runs without throwing errors
- [ ] No check engine lights for major faults
- [ ] Clear day/controlled conditions if possible

### Safety Considerations
- **Never tune alone** - Have a spotter
- **Test drive familiar roads** - Nothing new or complicated
- **Stay off highways** - Use quiet streets or closed course
- **Keep phone available** - In case of emergency
- **Be ready to disable** - Pull a fuse or kill ignition if needed

## Session Workflow

### Phase 1: Initial Setup (5 minutes)

**Step 1: Open AutoTune**
```
Tools → AutoTune
```

**Step 2: Select Table**
- Default: VE Table 1 (most common)
- Only fuel (VE) tables are offered: AutoTune scales fuel quantity, so ignition, AFR-target and other table types are deliberately not selectable
- On dual-fuel setups (e.g. Speeduino's second fuel algorithm), **VE Table 2** is listed alongside VE Table 1
- Secondary: Tick the checkbox to tune a second VE table simultaneously; if the tune has only one fuel table, the selector shows "No other fuel tables"

**Step 3: Configure Basic Settings**
```
Target AFR: 14.7 (gasoline stoich)
          14.0 (E85)
          13.0 (high boost, rich)
Algorithm: Simple (recommended for beginners)
```

**Load Source (MAP vs MAF vs TPS)**
- **MAP (Speed Density)**: Default for VE tables
- **MAF**: Use for mass-airflow based tables
- **TPS (Alpha-N / ITB)**: Use when the VE table's load axis is throttle position — individual-throttle-body (ITB) / Alpha-N setups
- If the table load axis reports a throttle channel, AutoTune auto-switches to **TPS**; if it reports MAF, to **MAF**
- On Speeduino the load-axis channel is named `fuelLoad` regardless of fuel algorithm, so AutoTune also reads the **Control Algorithm** constant (Engine Constants → Injection Setup): `TPS` selects the throttle load source automatically. Setting that constant to `MAP`/`TPS` also re-scales the load axis immediately (0–100 % in Alpha-N mode)
- If no MAF channel is detected, AutoTune falls back to **MAP** and shows a hint
- Selecting a load source never changes the axis values you see — bins always come from your tune. It only controls which live channel is used to attribute data to cells

**Step 4: Set Authority Limits**
For your FIRST session ever with this tune:
```
Max Increase:   5%
Max Decrease:   5%
Absolute Max:  15%
```

These are conservative. You can increase them later.

**Step 5: Verify Filters**
Default filters work for most cases. Only adjust if:
- Your car idles rough: Raise Min RPM to 1200
- You're tuning a diesel: Adjust temp filters significantly
- You do a track day: Lower Min TPS to 0 for coast-down testing
- ITB / Alpha-N setup: The default Max TPS Rate (50 %/s) already accounts for fast individual throttles; genuine accel transients are still excluded separately

**While running — the sample indicator**

While the session runs, a small indicator under the title row shows how many samples passed the filters and, when data is being rejected, which filter is eating it (most frequent reason first; hover for the full tally). **If AutoTune looks like nothing is happening, check this first** — `0 samples accepted` with rejections counting up means the filters (usually Min CLT while warming up, or Max TPS Rate) are discarding everything.

**Step 6: Click Start**
- AutoTune begins listening to wideband sensor
- Status changes to "Running"
- UI shows "Waiting for data..."

---

### Phase 2: Driving & Data Collection (10-30 minutes)

**Where to Drive**
- Local roads you know well
- Light traffic, predictable conditions
- Mix of steady-state cruise and smooth acceleration
- Don't drive aggressively or make sudden changes

**Driving Pattern 1: Cruise Tuning (Best for city)**
```
1. Drive at 30 mph, constant throttle for 30 seconds
2. Accelerate gently to 40 mph, hold for 30 seconds
3. Cruise at 50 mph for 1 minute
4. Repeat with different throttle positions
5. Vary RPM: 2000, 2500, 3000, 3500 RPM
```

**Driving Pattern 2: Highway Tuning (Best for long highways)**
```
1. Cruise at 60 mph, light throttle, for 2 minutes
2. Slight acceleration to 65 mph, cruise 1 minute
3. Return to 60 mph
4. Repeat with different engine loads
```

**Driving Pattern 3: Combined (Most realistic)**
- Drive like you normally would
- Include both city and highway sections
- Vary speed and load naturally
- Drive for at least 20 minutes

**What to Avoid**
- ❌ Hard acceleration (triggers accel enrichment filter)
- ❌ Coasting with fuel cut (triggers decel filter)
- ❌ Rapid throttle blips (triggers rate filter)
- ❌ Cold engine (min CLT filter rejects it)
- ❌ Idle tuning (min TPS filter ignores it)

**Monitoring While Driving**
- Watch heat map on secondary display if available
- Look for coverage in your normal operating range
- Don't stare at screen - safety first!

**Following the Trace Line**

The grid draws a **trace line** over the cells — the same path indicator
the fuel-table editors have: a line through the recently visited cells, dots
that fade with age, and a halo on the cell the engine is in *right now*.

- It appears whenever live data flows (no session needs to be running)
- Toggle it with the **MapPin** button in the grid toolbar
- Color and fade time follow the Settings → cursor/trail preferences

**Y-Axis Order**

The **↑↓ button** next to the heatmap selector flips the Y axis between
zero-at-top and zero-at-bottom — the same global setting the table editors
use. The flip is display-only; cell data, locks, and recommendations are
unaffected.

---

### Phase 3: Reviewing Data (5 minutes)

**Check Heat Map Coverage**
```
Heat Map View: Cell Weighting (shows data coverage)
```

- 🟢 Bright cells: Good coverage, high confidence
- 🟡 Medium cells: Decent coverage, usable
- 🔴 Dark cells: Little to no data

**Areas to Cover**
- **Idle**: 800-1000 RPM, 0-5% TPS
- **Cruise**: 2000-3500 RPM, 10-30% TPS
- **Highway**: 3000-4000 RPM, 20-40% TPS
- **Acceleration**: 2000-5000 RPM, 50-100% TPS (if possible)

**Quality Check**
```
Switch to: Cell Change (shows correction magnitude)
```

- Uniform color = good, consistent corrections
- Wildly varying colors = inconsistent data or sensor issues
- All blue = running lean
- All red = running rich
- Mixed = good blend of conditions

---

### Phase 4: Applying Changes (3 minutes)

**Review Recommendations**
```
1. Switch back to Primary table view
2. Look at recommended values (light blue/red overlay)
3. Scan for any extreme values that look wrong
4. Check locked cells (if any)
```

**Send to ECU**
```
Button: Send to ECU (applies without saving)
```

This sends changes to ECU RAM. They take effect immediately.

**Drive Test (5 minutes)**
- Take a short drive (just around the block)
- Feel throttle response - is it improved?
- Listen for any pinging or hesitation
- Watch wideband if you can - should be closer to target

**If Good: Save the Tune**
```
File → Save Tune (Ctrl+S)
```

**If Not Ready: Continue Tuning**
```
Click: Start again (with same or adjusted authority limits)
```

---

### Phase 5: Iterative Refinement

**First Session Results**
- Usually rough (5-10% AFR deviation)
- Gives you a foundation to build on
- Don't expect perfection yet

**Second Session (Next day)**
```
1. Increase authority limits slightly:
   Max Increase:  10%
   Max Decrease:  10%
   Absolute Max:  30%

2. Tune same areas again (30 minutes)
3. Send to ECU, verify improvement
4. Save tune
```

**Progressive Strategy**
| Session | Authority | Goal | Comments |
|---------|-----------|------|----------|
| 1 | Conservative (5%) | Get basic coverage | Slow, safe adjustments |
| 2 | Moderate (10%) | Fill gaps, refine | Verify stability |
| 3 | Aggressive (15%) | Final polish | Most cells converged |
| 4+ | Fine-tuning (5-10%) | Optimize specific regions | Minor corrections |

---

## Advanced Techniques

### Multi-Table Tuning

On dual-fuel setups, tune both VE tables in one session:

```
1. Tick "Secondary:"
2. Primary: VE Table 1
3. Secondary: VE Table 2

Drive normally - both tables collect hits and recommendations independently
```

The AFR target table is **not** tuned here — it is the reference AutoTune
measures against, chosen during the preflight check. Ignition timing is a
separate, manual workflow: scaling degrees of advance by AFR error would add
timing in exactly the lean, high-load cells where detonation lives, so
AutoTune refuses ignition tables entirely.

**Switching Tables Mid-Session**

The Primary, Secondary, and Load Source selectors stay live while a session
runs — no need to stop and restart:

```
1. Change Primary or Secondary (or tick/untick the secondary box)
2. The session re-configures in place, keeping the accumulated
   recommendations of any table whose table and bins did not change
3. A table leaving the session with unsent recommendations asks first:
   Send & Switch / Discard & Switch / Cancel
```

An explicit **Stop → Start** cycle still clears both tables' accumulated
recommendations, exactly as before.

### Per-Cylinder Fuel Trims

Engines with a wideband per cylinder (or per bank) often carry a small
per-cylinder fuel trim table — Speeduino's `fuelTrimTable1…8`, MegaSquirt 3's
`inj_trim{a…h}` — to even out cylinder-to-cylinder differences the main VE
table cannot see. AutoTune can tune these on their own:

````
1. Primary: pick the trim (it is labelled "per-cylinder trim")
2. Start, and drive in the cells you want to correct
3. Review and Send, exactly as for a VE table
````

How it differs from tuning a VE table:

- **The correction comes from that cylinder's own sensor**, not the engine
  average. That is the whole point: the engine can read on target while one
  cylinder runs lean.
- **The change is added, not multiplied.** A trim is a signed percentage, so
  a reading 10% lean adds about +10 to the cell.
- **The limits are the table's own.** Speeduino's trims run −50…+50, MS3's
  −12.7…+12.7; the session clamps to what the INI declares.
- **A trim is always the primary.** It is tuned on its own, so it is not
  offered as the secondary table.

A trim whose cylinder has no sensor of its own is refused, with a message
naming the cylinder and the channel it looked for — Speeduino declares eight
trims but typically only `afr` and `afr2`. Tuning it against a shared bank
sensor would apply one cylinder's correction to all four.

Tune the main VE table first. A trim is a small correction on top of it, and
a trim asked to fix a VE table's errors will rail at its limits.

### Cell Locking

Lock cells you want to protect:

**Before Tuning**
```
1. Right-click cell in grid
2. Select "Lock Selected Cells"
3. Locked cells show 🔒 icon
4. AutoTune will skip them
```

**Use Cases**
- Lock idle cells if they're dialed in
- Lock high-boost cells to prevent over-correction
- Lock cells with marginal data quality

### Zoom & Navigation

Work with specific regions:

```
1. Zoom in on low-RPM/low-load region
2. Tune that section intensely for 10 minutes
3. Zoom to different region
4. Repeat for each section
```

### CSV Export

Save recommendations for analysis:

```
File → Export AutoTune Data
Opens save dialog
Examine in spreadsheet software
Compare before/after values
```

---

## Troubleshooting

### "No Data" / Gray Heat Map

**Possible Causes**
- Engine not running (obvious!)
- Wideband sensor not working
- AFR signal not connected to ECU
- Filters too restrictive

**Solution**
```
1. Verify wideband powers on
2. Check sensor LED - should blink
3. Test AFR input in ECU diagnostics screen
4. Loosen filters: Lower Min RPM, Min TPS
5. Verify ECU is receiving AFR channel
```

**Check the sample indicator first.** While running, the indicator under the
title row (e.g. `132 samples accepted · 400× clt below min_clt · …`, hover for
the full tally) says exactly which filter is discarding your data:

| Rejection reason | Meaning | Fix |
|---|---|---|
| `clt below min_clt` | Engine still warming up | Wait for full operating temp, or lower Min CLT |
| `tps_rate above max_tps_rate` | Throttle moving too fast | Raise Max TPS Rate (ITBs need 50+ %/s) |
| `rpm out of range` | Outside Min/Max RPM window | Adjust the RPM filter bounds |
| `afr at sensor rail` | Wideband railed (< 10.0 or > 19.5) | Fix the sensor / its wiring; a cut or dead sensor reads full lean |
| `overrun fuel cut` | Deceleration fuel cut active | Normal — keep out of the table on purpose |
| `accel enrichment active` | Acceleration enrichment engaged | Normal — transient data is not VE data |

If the indicator shows samples accepted but the heat map stays empty, the
engine has not crossed those cells yet — keep driving.

### All Cells Show Blue (Very Lean)

**This Is Bad** - Do not ignore!

**Causes**
- Fuel pressure too low
- Fuel pump failing
- Injector problem
- Sensor calibrated wrong

**Solution**
```
1. STOP AutoTune immediately
2. Check fuel pressure gauge (should be 43-45 PSI)
3. Verify fuel pump operation
4. Check injector connections
5. Do NOT drive aggressively until resolved
```

### All Cells Show Red (Very Rich)

**Less critical than lean**, but still wrong.

**Causes**
- Fuel pressure too high
- Regulator stuck open
- Sensor calibrated high
- Global fuel scaling off

**Solution**
```
1. Check fuel pressure (might be 50+ PSI)
2. Verify sensor zero point
3. Reduce global fuel trim if available
4. Continue tuning - it will converge
```

### Heat Map Has Gaps

**This is normal** - you can't cover every cell.

**Solution**
```
1. Identify which cells are missing
2. Plan driving pattern to hit those cells
3. Next session, focus on those areas
4. You can leave some cells untouched
```

### Wideband Reading Bounces Around

**Normal behavior** - sensors are noisy.

**Why AutoTune Works**
- Weighted averaging filters noise
- Accumulates many samples
- Natural filtering built-in

**If Bouncing Excessively**
- Check sensor wiring (loose connections?)
- Check for EMI (spark plug wires near sensor wire?)
- Sensor might be failing

### Corrections Don't Match Actual AFR

**Cause**: Lambda delay compensation or sensor lag

**Explanation**
- Exhaust takes 50-200ms to reach sensor
- AutoTune correlates AFR to the VE cell from that time ago
- Slight mismatch normal

**Solution**
- Trust the algorithm - it's designed for this
- More data samples improve correlation
- Second tuning session often improves results

---

## Real-World Examples

### Scenario 1: NA Gasoline Engine

**Goal**: Dial in VE table for smooth cruise

```
Target AFR:     14.7
Session 1:      5% authority, 20 minutes cruise
Result:         Heat map shows green cruising range
Send Changes:   Yes
Session 2:      10% authority, add acceleration data
Result:         Better coverage through RPM range
Send Changes:   Yes
Session 3:      10% authority, fine-tune rough spots
Result:         Smooth AFR across table
Final:          Save and burn to flash
```

**Outcomes**
- Good idle quality ✓
- Smooth throttle response ✓
- Consistent AFR ✓
- Better fuel economy ✓

### Scenario 2: Turbocharged Engine

**Goal**: Tune for safety and drivability on pump gas

```
Target AFR:     13.5 (rich, boost safety)
Authority:      Conservative (5-8%)
Zones to Cover: 
  - Idle/cruise (below 1.0 bar)
  - Mid-boost (1.0-1.3 bar)
  - High-boost (1.3+ bar) - only if safe
Session Time:   30 minutes, mixed driving
Lock High-Boost: Yes (until proven safe)
Send Changes:   Yes with verification drive
```

**Caution**
- Don't boost hard until tune verified
- Watch IAT (intake air temperature)
- Watch knock detection
- Conservative is better than aggressive

### Scenario 3: E85 Ethanol Blend

**Goal**: Tune for high-octane, cold-start friendly

```
Target AFR:     12.0 (E85 stoich is lower)
Expect:         Richer than gasoline
Session Time:   45 minutes (more data needed)
Special Notes:  
  - E85 needs more fuel than gasoline
  - Cold-start might need separate table
  - Winter/summer E85 blends differ
Verify:         Fuel consumption should be higher
```

---

## Tips & Tricks

### Get the Best Results
1. **More data = better results** - Longer sessions always win
2. **Consistent conditions** - Cold day vs hot day affects things
3. **Known road** - Predictable speeds help data quality
4. **Second and third sessions** - First session is foundation only
5. **Backup your tune** - Save before AutoTune, save after

### Keyboard Shortcuts

AutoTune's own controls are all buttons — it has no dedicated keys. These
global shortcuts are the useful ones during a session:

```
Ctrl+S            Save tune
Ctrl+Tab          Next tab (to switch between AutoTune and a table)
Ctrl+Shift+Tab    Previous tab
```


### When to Stop Tuning
- Heat map looks good in your normal driving range
- AFR stays within ±1.0 of target
- No more significant changes happening
- You feel confident in the tune
- Multiple drives show consistent results

### When to Continue Tuning
- Major gaps in heat map coverage
- AFR swinging ±2.0 or more
- Specific regions show inconsistent data
- You just started (first session always rough)
- You changed major engine components

---

## Common Mistakes

### ❌ Pushing Authority Too High Early
**Wrong**: 50% max change on first session
**Why**: Huge, uncontrolled changes = danger
**Right**: Start 5%, increase gradually

### ❌ Tuning Only One Condition
**Wrong**: Only highway cruising for 10 minutes
**Why**: Poor coverage, unbalanced tune
**Right**: Mix of conditions for 30+ minutes

### ❌ Ignoring Bad Data
**Wrong**: Heat map all blue, keep tuning
**Why**: Sign of sensor/mechanical problem
**Right**: Diagnose and fix before continuing

### ❌ Not Verifying After Sending Changes
**Wrong**: Send to ECU, immediately save
**Why**: What if results are wrong?
**Right**: Drive 5 minutes, check AFR target, then save

### ❌ One-and-Done Tuning
**Wrong**: One 15-minute session, call it done
**Why**: Tune isn't stable until validated
**Right**: Multiple short sessions for confidence

---

## See Also

- [Setting Up AutoTune](./setup.md) - Hardware and ECU configuration
- [Understanding Filters](./filters.md) - Data quality control
- [Understanding Recommendations](./recommendations.md) - How corrections are calculated
- [AutoTune Overview](../autotune.md) - Feature overview

