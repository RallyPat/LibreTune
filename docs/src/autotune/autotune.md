# AutoTune

AutoTune corrects the VE table. It compares the mixture the wideband measured with the mixture the AFR table asked for, cell by cell, and works out what the VE table should have said. **You look over every change before any is taken.**

## What it needs

- A **wideband** the ECU reads. A narrowband sensor won't do.
- An AFR target table you believe in. AutoTune hits the targets; it doesn't choose them.
- A warm engine, and [calibrated sensors](../tuning/calibration.md).
- No exhaust leaks, and no misfires. Both read as lean, and AutoTune would add fuel for them.

It corrects fuel only, never ignition. For the extra fuel a cold engine gets there is [Warm-Up AutoTune](./warm-up.md).

## In short

1. Open **AutoTune** from the title bar and pick the fuel table.
2. Press **Start**. A [checklist](./setup.md) shows what would get in the way and offers to fix it.
3. Drive. Cells fill in, each coloured by how far AutoTune would move it: blue for richer, orange for leaner.
4. Press **Stop** and [review the changes](./review.md).
5. Drive again. Two or three rounds usually settle a table.
6. [Burn](../tuning/burning.md).

You can also drive first with logging on and run AutoTune [on the log](./from-a-log.md) afterwards. That lets you keep your eyes on the road.

## How to drive for it

Smooth beats fast. AutoTune learns from cells the engine sits in for a while:

- Hold steady speeds in different gears, for ten seconds or more each.
- Make slow pulls through the rev range at a steady throttle.
- Leave full load for last, when the rest of the table is close.

Drive on a closed road or a dyno, and have somebody else watch the screen.

## While it watches

Under the heading is how many samples were used and how many left out. **Why samples were left out** gives the reasons. Some are normal: a moving throttle, a cold engine, fuel cut on the overrun, a wideband at the end of its range.

Click a cell to see its samples, what it holds now and what is proposed. Hatched cells have too few samples to go by. **Lock** keeps AutoTune out of a cell, in this session and later ones.

You can close the tab; the session goes on.

## If it uses no samples

Read the most common reason under **Why samples were left out**. It is usually the coolant filter, an RPM range that doesn't cover where you drive, or a wideband that isn't warmed up or isn't [calibrated](../tuning/calibration.md#wideband).
