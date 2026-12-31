# Connecting to Your ECU

## The easy way: Find My ECU

If you don't know the port or the speed, let LibreTune look. Press **Find My ECU…** in **ECU › Connect…**, or the connect step in **Help › Start Here**.

![Find My ECU: the ports, and the one that answered.](../screenshots/find-ecu.png)

1. **Plug it in.** Use a USB cable that carries data. Some boards need the ignition on.
2. **Find the ECU.** Every USB port is asked who is there. Other ports, such as Bluetooth, are asked when you press them.
3. **Match its definition.** If the firmware isn't the one the project was made for, you are told before anything is read.
4. **Read the tune.** The live readings start.

Nothing is written to the ECU until you change something.

## Connecting yourself

**ECU › Connect…** (⇧⌘C, or Ctrl+Shift+C):

- **USB / Serial** needs the port and the baud rate, 115200 for most ECUs. A Bluetooth adapter is a serial port too: pair it in the system's settings first.
- **WiFi / TCP** needs the address and the TCP port.
- **Timeout** is how long to wait for an answer. Raise it for slow links.
- **Runtime data** is how live values are read. Leave it on Auto unless the values stall; see [Troubleshooting](../reference/troubleshooting.md).

## Connecting by itself

A project remembers its connection. LibreTune connects when the port appears, and again when the cable was out and comes back. After **ECU › Disconnect** it waits until you connect, or until you pull the cable and plug it in again.

## When the ECU's tune is different

After connecting, LibreTune compares the ECU's tune with the project's. If they differ, it lists the settings with both values and asks:

- **Use the ECU's**: the project takes the ECU's tune.
- **Use the Project's**: LibreTune writes the project's tune to the ECU and burns it.
- **Decide Later**: the app shows the project's tune while the ECU runs its own.

If you aren't sure, use the ECU's: it is what the engine has been running on.

## After a firmware update

Your tune was made for the firmware the ECU had before. LibreTune saves it in the project's `restorePoints` folder, then asks what to do with it when the ECU is connected again.

![Bringing a tune over to newer firmware.](../screenshots/tune-carry-over.png)

- **A newer version of the same firmware**: press **Bring My Tune Over**. Your settings move by name.
- **Other firmware**, such as from rusEFI to FOME: press **Use the ECU's** and set the engine up from there. The two use some of the same names for settings that don't work the same way. You can still bring your tune over, after a warning.

**Not Brought Over** lists the settings that can't move. Those marked **Changed** have another type, size or list of choices now, and the ECU keeps its own value. Set them again. Those marked **Doesn't exist** aren't in the new firmware.

A tune that was brought over runs on the ECU but isn't burned. Look it over, above all the pins, sensors, injectors and ignition, then press **Burn**. To go back, turn the ECU off and on without burning.

## When the firmware is different

If the ECU's firmware isn't the one the definition describes, a dialog shows both and lists definitions that fit. Pick one, or search online. **Back Up the ECU's Tune** saves what is in the ECU before you change anything. **Continue Anyway** is for when you know the two are compatible: read with the wrong definition, settings show wrong values, and writing them can damage the tune.
