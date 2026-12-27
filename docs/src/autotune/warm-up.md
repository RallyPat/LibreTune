# Warm-Up AutoTune

**Tools › Warm-Up AutoTune** corrects the warm-up enrichment curve: how much extra fuel the engine gets at each coolant temperature until it is warm. It compares the mixture the wideband measured with the target, as [AutoTune](./autotune.md) does for the VE table. **You look over the changes before any is taken.**

It is in the menu when the ECU's definition says which curve that is. Speeduino's, rusEFI's, FOME's and epicEFI's do.

## Before you start

- **Tune the VE table with the engine warm first.** An error there is in every reading taken cold too, and would end up in the warm-up curve. LibreTune warns you if the mixture is still off once the engine is warm.
- The engine must be cold: left overnight is best.
- A wideband that is heated and [calibrated](../tuning/calibration.md#wideband).

## From a log

1. Turn logging on, start the engine cold, and let it warm up. Idling is enough; driving gently covers more.
2. Open **Warm-Up AutoTune**, press **From a Log…** and pick the recording.
3. Look over the points and press **Take N Changes**.

The tune should be the one the log was recorded with.

## Watching the engine

Press **Watch the Engine** before or right after a cold start. The coolant temperature moves along the curve and the readings fill in beside it. Once the engine is warm, press **Stop and Review**. Closing the tab ends it.

## Looking over the changes

The graph has the curve in the tune, the suggested one, and dots for what the engine wanted. Under it, each point the engine was near:

- its value now and the suggested one, with the change in percent;
- the mixture measured near it, and the target;
- how long the engine ran steadily near it. A point needs 8 seconds; with less, it stays as it is.

Untick a point to leave it alone. The points for temperatures the engine wasn't at stay as they are, so repeat this on a colder day for the colder ones.

Taking the changes writes them to the ECU, or to the tune when it isn't connected, as one step you can undo. Nothing is [burned](../tuning/burning.md) until you do it. Check the curve at the next cold start.

## Settings

- **Warm from** — the curve isn't changed from this temperature up.
- **Skip after a start** — the first seconds are left out, as the ECU adds fuel of its own then.
- **Largest change** — how far a point may move at once. A point held to it is marked; repeat with the new curve to go further.
- **Aim richer when cold** — for ECUs with a curve for it: the target is made richer by that much while cold. Off, the target table is used as it is.

## If it uses little or nothing

The list beside the graph says how much time was left out and why. A moving throttle, fuel cut and a wideband at the end of its range are normal. If the engine was warm all along, start again from cold.
