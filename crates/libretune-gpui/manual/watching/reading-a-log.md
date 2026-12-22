# Reading a Log

![A log on the timeline: lanes of channels, the cursor and its values.](../screenshots/log.png)

A log has four views, with one filter across all of them.

## Timeline

Channels are drawn in lanes over time.

- Click to put the cursor somewhere; the side panel shows every value there. **Space** plays from the cursor.
- Drag across the lanes to sum up a stretch: lowest, average and highest. **Zoom to Selection** looks closer.
- The **+** beside a channel puts it in a new lane; a lane's number puts it in that lane.
- The strip along the bottom is the whole log.
- Full-throttle pulls, knock, fuel cut and your markers are listed as events. Step through them with the arrows.

## Table

The log binned on the axes of a table from your tune. Each cell shows one value over all the time the engine spent there; to begin with, how far the mixture was from its target. Hatched cells have too few samples. Pick a cell to see its samples and to find its visits on the timeline.

## Scatter

One channel against another, coloured by a third. RPM against load, coloured by AFR, shows at a glance where the engine ran lean.

## Stats

The lowest, highest, mean and median of every channel, over what passes the filter.

## The filter

Buttons for **Steady throttle**, **Warm** and **No fuel cut** cover the usual cases. Or type a condition:

```
rpm > 2000 && tps > 30
```

It takes the same formulas as [math channels](./math-channels.md).

## Comparing two logs

**Compare…** draws another log faintly under this one, lined up at the start or at the first pull. Use it for the same road before and after a change.

## With your tables

While a log is open, a table can show where the log's cursor is, as it shows the engine when you are connected. Right-click a cell and choose **Find This Cell in the Log** to go the other way.
