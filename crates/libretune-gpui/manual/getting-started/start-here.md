# Start Here

**Help › Start Here** opens a tab with the steps from an empty window to a tuned engine. Steps tick themselves when they are done, and the status bar names the next one. You can skip a step and take it up again later.

![The Start Here tab: the steps on the left, the next one open beside them.](../screenshots/start-here.png)

## The steps

1. **Make a project.** One per engine. It keeps the definition, the tune, the logs and the dashboards together. See [Your First Project](./first-project.md).
2. **Connect to the ECU.** LibreTune finds the port, checks the firmware and reads the tune. See [Connecting](./connecting.md).
3. **Check the sensors.** With the ignition on and the engine off, each reading shows beside what it should be. See below.
4. **Record a first log.** Drive with logging on. See [Logging](../watching/logging.md).
5. **Let AutoTune fix the VE table.** From the log, or live while you drive. See [AutoTune](../autotune/autotune.md).
6. **Burn and name a checkpoint.** So the ECU keeps the tune, and you can come back to it. See [Burning](../tuning/burning.md).

**Show me where** on a step dims the window and points at the control you need. **Help › Tour of the Window** walks round the whole window.

## Checking the sensors

Do this before the engine runs for the first time. A coolant sensor set to the wrong type can read 40 °C on a cold engine, and the ECU then fuels for the wrong temperature.

Turn the ignition on and leave the engine off, best with a cold engine:

- **Coolant and intake air** should both read about the outside temperature.
- **Manifold pressure** should read the air pressure outside, about 100 kPa near sea level.
- **Throttle** should read 0 % closed and 100 % pressed to the floor.
- **Battery** should read what a multimeter does.

A reading that is wrong leads to the setting that fixes it, often one of the [calibrations](../tuning/calibration.md).
