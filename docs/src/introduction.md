# LibreTune

LibreTune tunes engine control units (ECUs) that describe themselves with an INI definition file: Speeduino, rusEFI, FOME, epicEFI and MegaSquirt. It reads the tune from the ECU, shows what the engine is doing, records it, and writes your changes back. It is open source.

![The dashboard with the demo ECU running.](./screenshots/dashboard.png)

## Where to begin

- **New to this?** Open **Help › Start Here**. It goes along with you from an empty window to a tuned engine, one step at a time. [Start Here](./getting-started/start-here.md) says what each step is for.
- **No ECU at hand?** Press **Demo ECU** on the welcome screen. It is a simulated engine; you can change, burn and log anything without hardware.
- **Coming from other tuning software?** [Import your project](./tune/importing.md), then read [Finding Your Way](./getting-started/finding-your-way.md).

## Three things worth knowing first

1. **Changes are kept as you make them.** There is no Save. The project keeps every change, and [the history](./tune/history.md) takes you back to any of them.
2. **The ECU gets your changes at once, but forgets them.** They go to its working memory. **Burn** writes them to its permanent memory, so they are still there after the ignition goes off. See [Burning](./tuning/burning.md).
3. **The menus in the sidebar are your ECU's own.** They come from its definition file, so they differ between firmwares. This manual explains LibreTune; for what a setting does in the engine, read your firmware's documentation.

## Safety

A wrong fuel or ignition value can destroy an engine in seconds. Change a little at a time, watch the mixture and listen for knock. Tune on a dyno or a closed road, with somebody else driving or somebody else at the computer.
