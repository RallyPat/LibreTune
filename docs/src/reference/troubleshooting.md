# Troubleshooting

## The ECU isn't found

Try **Find My ECU…** in **ECU › Connect…** first. It says what is wrong with each port.

- **No port at all**: another cable (many only charge), another USB socket, then the driver. See [Installation](../getting-started/installation.md#usb-drivers).
- **No answer**: turn the ignition on, wait a few seconds, and look again.
- **Another program has the port**: close other tuning software and serial monitors.
- **On Linux, "permission denied"**: your user may not use serial ports yet. The message names the group to join and the command for it. Log out and in again afterwards. See [Installation](../getting-started/installation.md#linux).

## It connects, then drops

Usually electrical noise. Use a short, shielded cable, keep it away from the ignition coils, and check the ECU's ground. A laptop on its charger can add noise as well; try it on the battery.

## Gauges are slow or stop

Look at **Tools › Data Link**. If many reads fail, it is the link: the cable, noise or Bluetooth. If not, try another **Runtime packet mode** in **Settings › Connection** and connect again. For Speeduino and MegaSquirt that is Burst.

## Values look wrong

- **Everything is wrong**: the definition doesn't match the firmware. Connect again and read what LibreTune says about it.
- **Only temperatures**: check **Temperatures in the definition** in **Settings › Units**, then the sensor's [calibration](../tuning/calibration.md).
- **Only one sensor**: its calibration, then its wiring.

## My change is gone

- **After turning the ignition off**: it wasn't [burned](../tuning/burning.md). The project still has it; connect and use the project's tune.
- **After opening the project**: look in **File › Tune History…**. Every change is there.

## The project says its tune can't be read

The project's tune file, `CurrentTune.msq`, is damaged: cut off by a full disk, say, or by a sync program. LibreTune doesn't open the project then, so nothing is saved over the file. The message names the newest restore point that is still good. Copy it from the project's `restorePoints` folder over `CurrentTune.msq`, or put a copy of your own there, and open the project again.

## The tune couldn't be saved

LibreTune saves the project as you go, and once more before you quit, close it or open another. If that last save fails (the disk is full, the drive is gone, the file is read-only) it says why and asks. **Cancel** keeps the project open: put it right, or save the tune somewhere else with **File › Export Tune…**. Going on without saving loses what changed since the last save.

## The project is already open in another copy

A project opens in one copy of LibreTune at a time, because two would save over each other's changes. Close the project or quit LibreTune in the other window, then open it again. If LibreTune crashed there is nothing to clear up.

This works between copies on the same computer. If you keep projects on a shared drive, don't open one on two computers at once.

## A cell won't change

It may be locked: right-click it. Or the value is at the limit the definition gives; the line under the grid says so.

## A setting is greyed out

It depends on another one. Find it with ⌘K (Ctrl+K) to see what it needs.

## AutoTune does nothing

See [If it uses no samples](../autotune/autotune.md#if-it-uses-no-samples).

## The window doesn't open, or stays blank (Linux)

LibreTune draws with the graphics card, through Vulkan or OpenGL.

- Install the graphics driver: `mesa-vulkan-drivers` on Debian and Ubuntu, or your card's own.
- In a virtual machine, turn on 3D acceleration. Without it, use Ubuntu 24.04 or newer: older software drivers can leave the window blank.
- Start it from a terminal with `LIBRETUNE_LOG=info libretune` to see which graphics card it found. Include that in a report.

## LibreTune crashed

It shows a report the next time it starts. **Copy for Bug Report** copies it, for an [issue on GitHub](https://github.com/RallyPat/LibreTune/issues). Your changes up to the crash are kept.
