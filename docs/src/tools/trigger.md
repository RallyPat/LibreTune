# Trigger Loggers

These record what the ECU sees from the crank and cam sensors. Use them when the engine won't start, loses sync or misfires at one speed. Which ones you have depends on the firmware.

- **Tools › Tooth Logger**: the time of each tooth. Shows missing teeth, and teeth that are out of place.
- **Tools › Composite Logger**: the crank and cam signals and sync, edge by edge.
- **Tools › Trigger Scope**: the voltage at the inputs.

They share one tab.

## Taking a capture

1. Set how many seconds to record.
2. Press **Capture**, and crank the engine or let it idle. Nothing is recorded while the crank stands still.
3. Read the panel at the side.

On some connections the capture is refused above a certain engine speed, because reading the logger would disturb the spark. The page says so.

## What to look for

- **A gap at the right place.** On a 36-1 wheel there is one long tooth every 35. Set **Teeth per rev** to the wheel you have fitted.
- **Every revolution has the same number of teeth.** One too many is usually noise; one too few is a weak signal or too large an air gap.
- **Sync never lost** in the composite logger. If it is lost at the same spot each time, look at the trigger angle or the cam's position.

Captures are saved in the project's logs, under diagnostics. **Export…** saves a copy elsewhere.
