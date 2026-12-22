# Your First Project

A project belongs to one engine. It holds the ECU's definition, the tune and its history, your logs, and how you left the window.

## With the ECU plugged in

1. Press **File › New Project…** (⌘N, or Ctrl+N).
2. Pick the port, or choose WiFi and type the address. Press **Detect ECU**.
3. LibreTune asks the ECU what firmware it runs and looks for the matching definition: first on this computer, then with the firmware's publisher. If it finds none, download one from the list or choose a `.ini` file.
4. Name the project and press **Create and Connect**.

## Without an ECU

Press **Start Without an ECU** in the same dialog. Pick a definition, name the project, and choose what it starts from: a tune file, or nothing until the ECU is read.

## Definition files

The definition is an `.ini` file published with each firmware version. It tells LibreTune which settings the ECU has and where they are. **It has to match the firmware.** With the wrong one, settings show wrong values.

- **File › Search for INI Online…** lists what the firmware projects publish.
- **Settings › ECU definitions** shows the ones on this computer and imports others.

## The temperature question

Some definitions can be read in Celsius or Fahrenheit. LibreTune then asks once per project which one your ECU's tune uses. It is not about how temperatures are shown; that is under **Settings › Units**.

## Opening it again

LibreTune opens the last project when it starts, as you left it. **File › Open Project…** opens another. The welcome screen lists recent ones and can delete them, files and all.
