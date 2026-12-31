# Logging

Open **Log** in the title bar. While you are connected, **Start logging** records what the ECU sends. ⌘L (Ctrl+L) starts and stops it from anywhere, and recording goes on when you close the tab.

Each recording is a log of its own, kept in the project.

## How a recording starts

Choose this on the Log page:

- **When I press Start.** You start and stop it.
- **When the engine runs.** It starts when the engine turns over and stops a moment after it stops. You set the RPM and the wait. Good for finding a fault that comes and goes.
- **The whole time I'm connected.** One log for each time you connect.

## Markers

Press **Space**, or **ECU › Add Marker**, while recording to mark a moment: a stumble, a new road, a noise. They show on the timeline.

## Sample rate and channels

20 samples a second is a good rate for tuning. Higher rates catch quicker changes and make bigger files.

**Settings › Data logging** chooses which channels are recorded, saves a CSV beside each log if you want one, and can ask for a name when a log stops.

## Opening logs from elsewhere

**Open a log file…** reads LibreTune's own `.ltlog`, and `.csv`, `.mlg`, `.msl` and `.log` files from other programs.

### STAG-300 recordings (experimental)

For an overview without entering a sample interval, choose
**File › Digitronic DGI…** and then **Open UST or OSC…**.
The OSC overview shows sample count, signal ranges
and mean injection times per injector. Each mean excludes zero pulses and
shows its own count. The two embedded 256-point curves are labelled A and B
in file order. Verify their fuel assignment in DGI. **Maps CSV…** saves the
curves and B minus A by index. These curves have no time axis.

Select **Save CSV and open timeline…** after entering the sample interval.
You can also convert directly from the Log page.

Choose a Digitronic DGI 3D Power `.osc` file with **Open a log file…**.
Enter the interval between samples in whole milliseconds, then choose
**Save CSV and open…** and give the copy a new name. The original stays
unchanged. If you don't know the interval, check the recording in DGI first.
The CSV assumes evenly spaced samples. Its time axis depends on the interval
you enter.

This importer targets StagOscV2 revisions 4 through 14. It reads engine
speed, pressure, voltage, temperatures, load and eight injection times
per fuel. The `stag_` names include the units. Compare the readings with
DGI before relying on them. The timeline omits the curves and
revision-specific fields. The [backup editor](../tune/importing.md#digitronic-dgi-backups-experimental)
works offline. There is no live DGI connection.
