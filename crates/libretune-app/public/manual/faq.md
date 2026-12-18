# Frequently Asked Questions

## General

### What ECUs does LibreTune support?

LibreTune works with any ECU that uses the standard INI definition format:
- Speeduino (all versions)
- rusEFI (all boards)
- epicEFI (all versions)
- MegaSquirt MS2/MS3 (compatibility mode)

### Is LibreTune free?

Yes! LibreTune is open-source software licensed under GPL-3.0-or-later. You can use it for free, modify it, and distribute your modifications.

### Can I use my existing TunerStudio projects?

Yes. Use **File → Import TS Project** to import your TunerStudio project folder including tunes, restore points, and settings.

### Will LibreTune work with my existing INI files?

Yes. LibreTune uses the same INI format as TunerStudio. Your existing INI files should work without modification.

### Can the AI Assistant tune my car for me?

No — and that's deliberate. The AI Assistant is a **co-pilot**: it can read your
tables, analyze your datalogs, and *propose* changes, but it never applies
anything without your explicit approval. Every proposal flows to a review
queue where you accept or reject each change; accepted changes go to the
working tune (with a restore point created first, so you can roll back), and
burning to the ECU is always a separate manual step. See
[AI Assistant](./features/ai-assistant.md) for the full safety model.

### Do I need an OpenAI account to use the AI Assistant?

No. The assistant is **bring-your-own-LLM**. You can use OpenAI, Anthropic,
Google, or run a local model (e.g. via Ollama) so your data never leaves your
machine. See [Providers](./features/ai-assistant.md#providers).

### Does Discord Rich Presence send my tune or engine data to Discord?

No. Rich Presence talks only to the Discord **desktop app on your own
computer** over a local pipe — there is no bot, no token, and no internet
API involved. What it shows is deliberately narrow and opt-in: the project
name and RPM by default, or MAP/AFR/coolant if you pick the Rich detail
level. It never includes file paths, serial ports, or tune contents, and
anyone who can already see your Discord profile is the only audience. See
[Discord Rich Presence](./features/discord-rich-presence.md).

## Connection Issues

### My ECU doesn't appear in the port list

1. Check USB cable is connected
2. Verify ECU has power (LEDs on)
3. Install USB drivers (CH340 or FTDI)
4. Click **Refresh** in the connection dialog
5. Try a different USB port

### Connection times out

1. Verify the baud rate matches your ECU (usually 115200)
2. Check ECU is responsive (status LEDs blinking)
3. Try power cycling the ECU
4. Check for loose connections

### "Signature mismatch" error

Your INI file doesn't match your ECU firmware:
1. Download the correct INI for your firmware version
2. Or use LibreTune's online search to find a matching INI
3. Update your ECU firmware to match your INI

### Permission denied on Linux

Add your user to the dialout group:
```bash
sudo usermod -a -G dialout $USER
```
Then log out and back in.

## Table Editing

### How do I undo a change?

Press `Ctrl+Z` to undo. LibreTune maintains a full history of changes.

### What does "Set Equal" do?

Set Equal (`=` key) replaces all selected cells with their average value. Useful for flattening a region.

### What does "Smooth" do?

Smooth (`S` key) applies a Gaussian blur to selected cells, reducing abrupt transitions between neighboring values.

### How do I change the axis values?

Use the **Re-bin** feature:
1. Select the table
2. Click **Re-bin** in the toolbar
3. Enter new axis values
4. Z values are automatically interpolated

## AutoTune

### AutoTune isn't updating any cells

Check these filters:
- Engine temperature above minimum (usually 160°F)
- RPM within range
- TPS above minimum
- No rapid throttle changes

### Recommendations seem too aggressive

Lower the authority limits:
- Start with 5-10% max change
- Increase gradually as base tune improves

### Some cells never get data

Drive to cover those operating conditions:
- Steady state in each cell for several seconds
- Include cruise, light acceleration, and partial throttle

## Data Logging

### Where are log files saved?

Logs are saved in your project folder under `logs/`.

### What format are log files?

LibreTune uses CSV format compatible with MegaLogViewer and other analysis tools.

### How do I play back a log?

1. Go to **Tools → Data Log Viewer**
2. Click **Open Log**
3. Select a CSV file
4. Use playback controls to step through data

## Projects

### Where are projects stored?

By default: `~/Documents/LibreTuneProjects/`

You can change this in Settings.

### How do I back up my project?

Projects are standard folders. You can:
1. Use the built-in **Restore Points** feature
2. Enable **Git version control** for full history
3. Simply copy the project folder

### What's the difference between Save and Burn?

- **Save**: Writes tune to your project file on disk
- **Burn**: Writes tune to ECU's flash memory (permanent)

Always save before burning!

## Performance

### LibreTune is slow on my computer

Try these settings:
1. Disable 3D table visualization
2. Reduce gauge update rate
3. Disable gauge antialiasing
4. Close unused tabs

### Gauges aren't updating smoothly

1. Check ECU connection is stable
2. Reduce polling rate in Settings
3. Close other applications using serial ports

## Trigger Patterns

### My trigger pattern isn't in the list

Trigger patterns (like "60-2", "36-1", "Nissan QG18") are defined in the **ECU firmware**, not in LibreTune. LibreTune only displays what's available in your INI file.

If your trigger pattern is missing:
1. Check if your ECU firmware supports it
2. Request support from your ECU manufacturer (Speeduino, rusEFI, etc.)
3. Update to newer firmware if support was added recently
4. Import the matching INI file to LibreTune

See [NISSAN_QG18_TRIGGER_SETUP.md](../../NISSAN_QG18_TRIGGER_SETUP.md) for a detailed example.

### Can LibreTune add support for my trigger pattern?

No. Trigger pattern decoding happens in the **ECU firmware** in real-time (microsecond precision). LibreTune is a tuning interface that runs on your computer - it cannot process trigger patterns.

To add a new trigger pattern:
1. Request it from your ECU firmware project (Speeduino, rusEFI)
2. Wait for firmware implementation
3. Update your ECU firmware
4. Import the new INI file
5. The pattern will automatically appear in LibreTune

### What if I need a trigger pattern now?

Temporary options:
- Use "custom toothed wheel" with manual configuration
- Use a similar existing pattern if timing is close
- Use a trigger converter/adapter board
- Consider switching to an ECU with your pattern supported
