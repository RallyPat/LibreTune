# Base Map

**Tools › Generate Base Map…** makes a starting tune from a few things about the engine. It is meant to get an engine started, not to be driven on hard.

## What it asks

Cylinders, displacement and injector size; the fuel; natural, turbo or supercharged; how it injects and fires; idle speed and redline; and the boost, if there is any. The mixture at full throttle is optional.

## What it writes

The VE, ignition and AFR target tables, over the bins they have now, and the required fuel. It is one entry in [the history](../tune/history.md), so one Undo takes it all back.

With an ECU connected they go to it as well, like any change. Burn to keep them.

## Afterwards

1. Check that the ignition timing the ECU says is the timing at the crank, with a timing light.
2. Start the engine and let it warm up. Correct the idle by hand if it is very rich or lean.
3. Drive gently and use [AutoTune](../autotune/autotune.md) to correct the VE table.

The ignition table is cautious but it is still a guess. AutoTune never touches it: timing needs a dyno, or at least somebody listening for knock.
