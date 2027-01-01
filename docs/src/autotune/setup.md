# Set-up and Filters

**Start** on the AutoTune tab opens the set-up, checked against your tune. It is kept for each table, so you do this once.

## The checklist

- **Won't work yet** means no sample could be used, or no cell could move. **Fix It and Start** puts it right.
- **Worth checking** means AutoTune would work, but perhaps not well. You can start anyway.

## What AutoTune will do

| Setting | What it is |
|---------|------------|
| Aim for | The AFR target table, or one target everywhere. One target is only for a quick test: full load needs a richer mixture than cruising. |
| Coolant above | Leaves out samples from a cold engine, which carry extra fuel. |
| RPM between | Leaves out starting and the range you don't want touched. |
| Throttle changing under | Leaves out samples while the throttle moves, for the same reason. |
| Weighting | How much a sample counts for a cell when the engine wasn't at its centre. |
| At most | How far a cell may move in one session. Small steps and more rounds are safer. |
| Delay | How long the exhaust takes to reach the wideband. See below. |

If the definition brings its own filters, they are listed as switches.

Coolant, RPM and load are checked as they were when the mixture burned, one sensor delay before the reading. So for a moment after the engine is warm, samples are still left out as cold. A moving throttle or a fuel cut leaves out samples at both ends of the delay.

## Fuels other than petrol

AutoTune compares lambda with lambda, so it works on E85 and other fuels too. On rusEFI, FOME and epicEFI the ECU's AFR gauge follows the fuel (about 9 at lambda 1 on E85), while the AFR target table is always on petrol's scale, where 14.7 is lambda 1. AutoTune shows its readings and targets on that same scale. Speeduino's AFR and its AFR table are used as they are.

## The delay

The wideband sees a mixture after it has burned and travelled down the exhaust, so each reading belongs to where the engine was a moment ago. With the wrong delay, corrections land in the wrong cells.

The built-in curve goes by RPM and is a fair start. The [AFR Delay Test](./delay-test.md) measures yours.
