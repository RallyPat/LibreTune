# Diagnostic Loggers

LibreTune includes specialized logging tools for advanced ECU diagnostics and engine analysis.

## Tooth Logger

The Tooth Logger captures individual engine crank teeth timing for ignition and trigger analysis.

### Overview

Tooth logging records:
- Tooth angle timing
- Tooth-to-tooth interval
- Crank sensor signal quality
- RPM calculation accuracy
- Trigger signal integrity

### When to Use

- **Trigger setup**: Verify correct crank/cam sensor configuration
- **Ignition diagnostics**: Check for timing errors or drift
- **Signal quality**: Detect noisy or intermittent sensor signals
- **RPM accuracy**: Verify ECU RPM calculations against actual
- **Misfire diagnosis**: Identify timing issues related to misfires

### How to Use

1. **Open Tooth Logger**
   ```
   Tuning → Tooth Logger
   ```

2. **Configure Capture**
   - Select trigger type (360°, 720°, or custom)
   - Set capture duration (1-10 seconds)
   - Choose teeth to log (all or specific range)

3. **Start Capture**
   - Click **Start**
   - Engine should be running at steady RPM
   - Wait for data collection to complete

4. **Analyze Results**
   - View tooth timing graph
   - Check for regular intervals
   - Look for signal noise or dropouts
   - Verify RPM calculation

### Interpreting Results

#### Good Data
```
✓ Teeth evenly spaced
✓ Consistent tooth-to-tooth intervals
✓ No signal dropouts
✓ Clean rising/falling edges
✓ Calculated RPM matches actual
```

#### Bad Data
```
✗ Irregular tooth spacing
✗ Variable intervals
✗ Teeth missing or noise
✗ Noisy signal edges
✗ RPM jumps or fluctuates
```

### Common Issues

**Problem**: Teeth not detected
- Check crank sensor wiring
- Verify sensor air gap (usually 0.5-1.5mm)
- Test sensor resistance/voltage
- Check ECU trigger settings in INI

**Problem**: Noisy tooth signal
- Rotate crank sensor wires away from ignition wires
- Check for shielding breaks or cracks
- Test sensor power supply voltage
- Verify ECU signal input settings

**Problem**: Missing teeth
- Physical damage to crank tone ring
- ECU might be filtering noise
- Wiring connection loose or corroded
- Sensor air gap too large

---

## Composite Logger

The Composite Logger captures multiple engine signals simultaneously for complete engine behavior analysis.

### Overview

Composite logging records:
- Primary and secondary trigger signals
- Synchronization status
- Voltage levels
- Signal timing relationships
- Duty cycle information

### When to Use

- **Sync diagnosis**: Verify primary/secondary signal relationship
- **Cam timing**: Check cam sensor vs crank alignment
- **Multi-channel**: Analyze multiple trigger sources together
- **Dual-inject**: Verify alternating injector timing
- **Turbo control**: Monitor boost and wastegate signals

### How to Use

1. **Open Composite Logger**
   ```
   Tools → Composite Logger
   ```

2. **Choose the logger**
   If the INI declares more than one composite logger, pick which one to
   capture from the selector at the top of the view. Speeduino, for example,
   declares three: the crank plus the first cam, the crank plus the second
   cam, and the crank plus both cams. An INI with a single composite logger
   shows no selector. (Earlier versions always captured the first one the
   INI listed, so the 2nd-cam and both-cams captures could not be reached.)

3. **Select Channels**
   - Primary trigger
   - Secondary trigger (cam)
   - Voltage input (optional)
   - Duty cycle signal (optional)

3. **Configure Recording**
   - Duration (5-30 seconds recommended)
   - Sample rate (500 Hz - 10 kHz)
   - Trigger on: Start of data, specific event

4. **Capture Data**
   - Click **Start**
   - Let data record
   - Vary engine conditions if desired
   - Stop recording

5. **Analyze**
   - View waveforms overlaid
   - Check signal synchronization
   - Measure timing relationships
   - Export for further analysis

### Understanding Signals

#### Trigger Signals
- **Primary (Crank)**: Base timing reference, fires for every tooth
- **Secondary (Cam)**: Synchronization signal, fires once per engine cycle
- **Relationship**: Secondary should occur at specific crank angle

#### Voltage Signals
- **0V baseline**: Logical low (ground)
- **5V nominal**: Logical high (signal present)
- **Intermediate**: Analog voltage (pressure sensors, AFR, etc.)

#### Duty Cycle
- **0%**: Always off
- **50%**: Half on, half off (injector pulse width example)
- **100%**: Always on

### Interpreting Results

#### Good Synchronization
```
✓ Primary signal regular teeth
✓ Secondary signal at expected location
✓ Voltage stable at logic levels
✓ Duty cycle proportional to engine load
```

#### Sync Issues
```
✗ Secondary not synchronized
✗ Cam signal leads/lags crank too much
✗ No secondary signal detected
✗ Intermittent loss of sync
```

### Common Problems

**No sync (red icon)**
- Cam sensor not installed
- Cam sensor wiring loose
- Cam sensor failed
- ECU settings don't match setup
- Cam timing physically wrong

**Sync drifts**
- Cam belt/chain worn (timing slip)
- Cam sensor signal weak
- EMI interference on wiring
- ECU sync window too narrow

**Noisy signal**
- Check shielding on cables
- Verify sensor power supply
- Test sensor air gap
- Check ground connections

---

## Trigger Oscilloscope

The Trigger Oscilloscope plots the raw trigger waveforms an ECU records as a
CSV-style log — rusEFI and FOME's `triggerScope`, and similar loggers on
other ECUs.

### Overview

Where the Tooth and Composite Loggers decode individual teeth and sync
events, the oscilloscope shows the captured signal itself, as the ECU saw
it:

- The rising and falling edges of each channel, against time
- The shape of the waveform, not just its edges — a ringing or slow-rising
  sensor edge is visible here and invisible in a decoded view
- All of the channels the logger records, overlaid

### When to Use

- **VR conditioner problems**: A weak or noisy variable-reluctance sensor
  shows up as an uneven waveform
- **Hall sensor edges**: Chattering or slow edges on a hall sensor
- **Trigger offset checks**: Compare the relationship between crank and cam
  edges at high resolution
- **Firmware trigger debugging**: See exactly what the ECU's own trigger
  code was given

### How to Use

1. **Open the Trigger Oscilloscope**
   ```
   Tools → Trigger Oscilloscope
   ```
   The item appears when the loaded INI declares a logger the view can plot.
2. **Choose the logger** if the INI declares more than one plottable
   `csv`-style logger
3. **Click Start** with the engine **cranking or running** — a stopped
   engine produces no teeth to record, and the capture comes back empty
4. **Read the plot**: each recorded channel is a trace, time runs left to
   right, and the axes follow the logger's units. **Export** saves the raw
   capture as CSV

### Which Fields Are Plotted

`csv`-style loggers are used for several different things, so the fields to
plot are chosen per logger from what the INI declares, rather than assumed:

- A field whose unit is **Flag** is a single status bit, not a signal, and is
  never drawn
- Fields that cover the **same bit range** as one already plotted are
  skipped: they are the same bits read two ways (on MS2, `sampleRpm` is bits
  0–13 and `toothno` is bits 0–12), so a trace is not drawn twice under two
  names
- Everything else becomes a trace

### Interpreting Results

**Clean trigger**
```
✓ Sharp, consistent edges on every tooth
✓ Cam edge at the same crank angle each cycle
✓ No edges where no tooth passes
```

**Problem trigger**
```
✗ Uneven edge spacing → sensor gap or missing tooth
✗ Extra edges between teeth → noise or a chattering sensor
✗ Slumped edges → weak VR signal or a failing sensor
✗ Cam edge walking between cycles → belt/chain slack
```

---

## Data Logger

While primarily accessed from **View → Data Logger**, you can also access diagnostic logs here.

See [Data Logging](./datalog.md) for full documentation.

---

## Exporting Logger Data

All logger data can be exported for external analysis:

**Formats supported:**
- CSV (Excel/LibreOffice compatible)
- TXT (raw text)
- PNG (chart screenshots)

**Steps:**
1. Complete capture
2. Click **Export**
3. Choose format and location
4. File saved with timestamp

---

## Advanced Logging Tips

### Best Practices

1. **Warm up engine**: Let ECU reach operating temperature
2. **Steady state**: Keep RPM constant during capture
3. **Multiple captures**: Do several runs to verify consistency
4. **Document baseline**: Save good data before changes
5. **Compare**: Use before/after captures to verify tuning

### Troubleshooting Workflow

1. **Start simple**: Log just primary trigger
2. **Add complexity**: Enable secondary signal
3. **Vary conditions**: Capture at idle, 3000 RPM, 5000 RPM
4. **Document problems**: Note any anomalies seen
5. **Test fixes**: Re-capture after making changes

### Integration with Other Tools

- **Tooth Logger** + **AutoTune**: Verify timing stability during tuning
- **Composite Logger** + **Dashboard**: Monitor signals while watching gauges
- **Data Logger** + **Performance**: Correlate sensor signals with calculated performance

---

## See Also

- [Data Logging](./datalog.md) - General data capture and analysis
- [Troubleshooting](../reference/troubleshooting.md) - Common sensor issues
- [Supporting ECUs](../reference/supported-ecus.md) - ECU-specific logging capabilities

