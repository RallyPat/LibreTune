# Dashboards

The Dashboard shows live values as cards that reflow with the window. LibreTune comes with a few; press the dashboard's name to switch between them.

![The Telemetry Live dashboard.](../screenshots/dashboard.png)

## Changing one

**⋯ › Edit Layout** turns on editing. The cards stay live.

- **Add Card** finds a gauge or channel. Gauges from your ECU's definition come with their ranges and limits.
- **Drag** a card to move it.
- Click a card to change its channel, kind, size, title, range and warning limits. It can be a dial, a bar, a number, a graph or a trend.
- **Add Light** adds an indicator that is on or off.
- **Save** keeps the changes, **Cancel** drops them.

**Show when** on a card takes a condition, such as `rpm > 0`. Left empty, the card always shows.

## The ⋯ menu

- **New Dashboard…**, **Duplicate…**, **Rename…** and **Delete Dashboard…**
- **Import Dashboards…** takes LibreTune's own files and registered TS `.dash` files. An imported one keeps its channels, ranges and order; the look is LibreTune's.
- **Ranges from INI** sets the gauges to what the definition says.
- **Reset Peak** clears the highest values held.
- **Gauge Demo** moves the gauges without an ECU.
- **Reset Dashboards to Defaults…** deletes every dashboard, yours too, and makes the built-in ones again.

## On a second display

Press the ↗ on the Dashboard's tab to give it a window of its own.

**Settings › Dashboards** sets how often the gauges take new values. To hear it when one passes its limit, turn on [sound alerts](./sound-alerts.md).
