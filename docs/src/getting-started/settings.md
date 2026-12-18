# Settings & Preferences

Configure LibreTune behavior, connection settings, and display preferences.

## Opening Settings

**File → Settings** (or **Ctrl+Comma**)

The Settings dialog includes multiple tabs for different options.

### Finding a Setting (Search)

A **search box** in the top-right of the dialog title bar filters settings
**across all tabs** as you type — the same "narrow as you type" behavior as the
sidebar search. When you search:

- The tab bar hides and matching sections from *any* tab appear in a single list.
- Every label, dropdown option, and help note is searchable — no need to know
  which tab a setting lives on.
- A **"No settings found"** message appears if nothing matches.

Clear the box (or click the ✕) to return to the normal tabbed view.

---

## Language

The **General** tab's **Language** selector localizes the LibreTune interface.
Supported languages:

- **English** (default / fallback)
- **Português (Brasil)**
- **Magyar** (Hungarian)

Switching the language immediately translates the **application menus**
(File, Edit, View, Tools, Help) and the **toolbar tooltips**. The ECU tuning
menus (Fuel, Ignition, etc.) are **not** translated — those labels come from
your ECU's INI definition file and are shown verbatim, since they are ECU
content rather than application chrome.

> **Adding a language:** copy `crates/libretune-app/src/i18n/locales/en/` to a
> new `<code>/` folder, translate every value (keys must stay identical), and
> register it in `i18n/index.ts` plus the picker in the Settings dialog.

---

## Menu Bar Layout

### Menu grouping

The top menu bar is organized into three groups separated by visual dividers:

```
File  Edit  View  Tools   │   <ECU tuning menus>   │   Help
└─── application menus ──┘   └── from the INI ──┘   └── rightmost
```

- **Application menus** (File, Edit, View, Tools) are translated and keep
  stable positions regardless of which ECU you connect.
- **ECU tuning menus** (Fuel, Ignition, etc.) come from the INI and vary per
  ECU. They are grouped between the app menus and Help.
- **Help** stays at the far right, where users expect to find it.

Each menu also has an **access key** (the underlined letter): press `Alt` plus
that letter to open the menu (e.g. `Alt+F` for File, `Alt+T` for Tools).

### Show ECU menus in menu bar

**Appearance → Layout → "Show ECU menus in menu bar"** (default: on)

If you prefer a leaner menu bar, uncheck this to **hide the ECU tuning menus
from the top bar**. They remain fully available in the **sidebar** (the
permanent, collapsible navigation panel on the left). Toggle the sidebar via
**View → Toggle Sidebar**.

---

## Connection Settings

Configure how LibreTune communicates with your ECU.

### Serial Port

**Port Selection:**
- Dropdown list of available serial ports
- COM3, COM4 (Windows)
- /dev/ttyUSB0, /dev/ttyACM0 (Linux)
- /dev/ttyUSB0 (macOS)

**Baud Rate:**
- 9600 - Speeduino, older ECUs
- 115200 - Modern ECUs, rusEFI, FOME
- Custom rates available
- Default: Auto-detect from INI

**Auto-Connect:**
- Enable to connect on startup
- Requires project selection first
- Useful for dev/debugging

### Connection Behavior

**Timeout (seconds):**
- How long to wait for response
- Default: 5 seconds
- Longer on slower connections
- Shorter for responsiveness

**Reconnect on Error:**
- Automatic reconnection attempts
- Number of retries: 3-10
- Retry delay: 100-1000ms

**Keep Alive:**
- Periodic status checks
- Prevents connection dropout
- Default: Every 10 seconds

---

## Display Preferences

### Theme

**Dark Mode** (default)
- Professional dark UI
- Reduces eye strain
- Better for garage lighting

**Light Mode**
- Standard light UI
- Some users prefer for outdoor
- Less common for tuners

### Font Size

**Small**: 12px (more information density)
**Medium**: 14px (default, readable)
**Large**: 16px (accessibility option)

### Table Editor Grid

**Row Height:**
- Compact: 20px (fit more rows)
- Normal: 28px (default)
- Spacious: 36px (easier clicking)

**Column Width:**
- Auto: Fit content
- Fixed: 60px columns
- Custom: User-definable

**Highlight Active Cell:**
- Enable: Shows which cell selected
- Colors: Customize selection color
- Opacity: 50-100%

**Keyboard Navigation Sound:**
- Enable/disable click sound when moving cells
- Volume: Mute, quiet, normal, loud

### Status Bar

**Show Status Bar:**
- Display connection and channel info
- Bottom of window
- Can be toggled on/off

**Status Channels:**
- Selectable display channels
- Maximum 8 channels shown
- Drag to reorder

---

## ECU Definitions

The **ECU Definitions** tab lets you manage your library of INI definition files. These files describe how LibreTune communicates with your specific ECU firmware version.

### Viewing Imported Definitions

The tab displays a scrollable list of all INI files in your local repository. Each entry shows:
- **Name** — The INI file name (e.g., `speeduino202310.ini`)
- **Signature** — The ECU firmware signature string the INI matches

### Importing a New INI File

1. Click the **Import ECU Definition** button at the top of the list
2. Browse to the `.ini` file on your computer
3. The file is copied into LibreTune's definitions directory
4. It immediately appears in the list and becomes available for project creation

You can also import INI files:
- During the [Open Tune File](./first-project.md#opening-a-tune-file) flow when no matching INI is found
- Automatically when LibreTune downloads a matching INI from the online repository

### Deleting an INI File

To remove an INI definition you no longer need:

1. Click the **✕** button next to the INI entry
2. The button changes to **Confirm** — click again to permanently delete
3. The INI file is removed from your local repository

> **Note**: Deleting an INI does not affect existing projects that already use it. However, you won't be able to create new projects with that INI unless you re-import it.

### Definition Storage Location

INI files are stored in your application data directory:
- **Linux**: `~/.local/share/LibreTune/definitions/`
- **macOS**: `~/Library/Application Support/LibreTune/definitions/`
- **Windows**: `%APPDATA%\LibreTune\definitions\`

---

## Unit Preferences

### Temperature

- **Celsius** (default for most ECUs)
- **Fahrenheit** (US standard)
- **Kelvin** (physics/engineering)

All temperature displays convert automatically.

### Pressure

- **kPa** (SI unit, default)
- **PSI** (US/British)
- **bar** (metric atmosphere)
- **inHg** (inches mercury, aviation)

### Speed

- **km/h** (metric, default)
- **mph** (US/British)
- **m/s** (physics)
- **kt** (knots, aviation)

### Air-Fuel Ratio (AFR)

**Display Mode:**
- **AFR** (0.5 - 20.0, default)
- **Lambda** (0.03 - 1.35, physics)

**Fuel Type** (affects conversion):
- **Gasoline** (default AFR ~14.7)
- **E85** (default AFR ~9.6)
- **Methanol** (default AFR ~6.4)
- **Diesel** (default AFR ~14.5)
- **Custom**: User-defined ratio

Auto-conversion between AFR/Lambda based on selection.

---

## Version Control

Configure Git integration for tune versioning.

### Enable Version Control

**Auto-commit Settings:**
- **Never**: Manual commits only
- **Always**: Auto-commit after every save
- **Ask**: Dialog appears before saving

**Commit Message Template:**
```
{date} {time} - Tuned {table}
```

Available placeholders:
- `{date}` - YYYY-MM-DD
- `{time}` - HH:MM:SS
- `{table}` - Table name
- `{user}` - Username
- `{message}` - Custom message

### Branch Management

**Default Branch:**
- Usually `main` or `master`
- Can create new branches for experiments

**Auto-prune:**
- Remove old branches after X days
- Keep repository clean
- Default: 30 days

---

## AI Assistant

The **AI Assistant** is a bring-your-own-LLM co-pilot that can help you tune and
configure your ECU. See [AI Assistant](../features/ai-assistant.md) for full
usage details.

> ⚠️ **At your own risk.** The assistant only ever *proposes* changes; nothing
> is applied or burned automatically.

### Enabling

1. Scroll to the **AI Assistant (at your own risk)** section.
2. Read the risk warning and check the acknowledgement box.
3. Configure the provider (see below).
4. Check **Enable AI Assistant**.
5. Click **Apply** (save without closing) or **OK** (save and close).

### Provider

- **OpenAI** — hosted OpenAI, or any OpenAI-compatible endpoint (OpenRouter,
  Ollama, LM Studio, vLLM).
- **Anthropic** — Claude models.
- **Google** — Gemini models.

A **Preset** dropdown fills in the provider, base URL, and a suggested model
in one click — including local presets (Ollama, LM Studio) that keep your
tune data on this machine.

### Base URL

Leave empty for the provider default. For a local model, set this to the local
endpoint, e.g. `http://localhost:11434/v1` for Ollama.

### API Key

Your provider key. Optional for local/no-auth endpoints. Stored in your
operating system's keychain when one is available (Windows Credential Manager,
macOS Keychain, Linux Secret Service) — never in the settings file. If no
keychain backend exists, LibreTune falls back to the settings file so the
assistant keeps working.

### Model

A tool/function-calling-capable model (e.g. `gpt-4o`,
`claude-3-5-sonnet-20241022`, `gemini-1.5-pro`).

### Capability Tier

Tiers are cumulative — each includes the previous one:

- **Read — inspect and diagnose only** — explain and analyze; cannot propose
  changes.
- **Tune — read + propose table edits** — table-cell and bulk edits.
- **Config — tune + propose constant changes** — constants and feature
  toggles; pin-affecting changes are flagged **Dangerous**.

### MCP server (local)

Exposes LibreTune's read-only tune tools to external MCP clients (Claude
Code, Claude Desktop, …) on `127.0.0.1` only. Off by default, and it cannot
change anything — see [MCP Server](../features/mcp-server.md).

- **Expose tools over MCP** — starts/stops the server; the label shows the
  bound address while it runs.
- **Port** — minimum 1024, default 8765. **Apply port** restarts the server.
- **Access token** — the bearer token every client must send. **Show**
  reveals it; **Regenerate** invalidates the old one immediately.

These three apply the moment you use them, not on **OK**, because each one
binds or releases a real socket.

### Discord Rich Presence

Shows what LibreTune is doing on your Discord profile — see
[Discord Rich Presence](../features/discord-rich-presence.md). Off by default;
talks only to the Discord desktop app on this computer, and never includes file
paths or serial ports.

- **Show LibreTune on my Discord profile** — starts/stops it. The label says
  whether it is connected, or waiting for Discord to start.
- **Detail level** — *Modest* (project and RPM, the default) or *Rich* (RPM,
  MAP, AFR and coolant).

Both apply immediately, not on **OK**.

---

## AutoTune Settings

Default values for AutoTune parameters.

### Authority Limits

**Default Max Increase:** 10% (range: 1-50%)
**Default Max Decrease:** 10% (range: 1-50%)
**Default Absolute Max:** 25% (range: 5-100%)

These are starting values; adjustable per session.

### Filters

**Default RPM Range:**
- Min: 800 (idle)
- Max: 6500 (below redline)

**Default Temperature Filter:**
- Min CLT: 160°F / 70°C
- Min IAT: 40°F / 5°C

**Default Throttle:**
- Min TPS: 1% (above closed throttle)
- Max TPS Rate: 10%/sec

**Default Update Rate:** 100ms

---

## Dashboard Settings

### Default Dashboard

**On Startup:**
- Last used dashboard (default)
- Specific dashboard (named)
- None (empty)

**Designer Mode:**
- Show edit buttons by default
- Grid snap: 5px, 10px, 20px
- Show background grid
- Show bounding boxes

### Gauge Defaults

**Default Gauge Type:**
- Analog Gauge (classic dial)
- Digital Readout (numbers)
- Bar Gauge (progress bar)

**Font Size:**
- Small: 10px
- Medium: 14px (default)
- Large: 18px

**Value Precision:**
- Decimal places: 0-3 (default: 1)

---

## Logging Settings

### Data Logger

**Default Log Rate:** 10 Hz (10 samples/second)
- Range: 1 Hz to 100 Hz
- Higher rate = more detailed but larger files
- Lower rate = longer session duration

**Default Channels:**
- Select which channels log by default
- Can customize per log

**Log Location:**
- Save in project `/logs/` folder (default)
- Custom location available

**Auto-save:**
- Auto-save log when stopped (default: enabled)
- Filename format: `YYYY-MM-DD_HH-MM-SS.csv`

### File Retention

**Keep logs for:** 30 days (default)
- Auto-delete older files
- Can be disabled
- Affects storage usage

---

## Performance Calculator

### Vehicle Defaults

**Default Weight:** 3200 lbs
**Default Tire Diameter:** 25.5 inches
**Default Drag Coefficient:** 0.32

These appear as defaults when opening calculator.

### Engine Defaults

**Default AFR:** 14.7
**Default Boost:** 0 PSI
**Default Type:** Naturally Aspirated

---

## Advanced Settings

### Data Validation

**Warn on Out-of-Bounds:**
- Enable warnings when entering values outside normal range
- Prevents accidental bad data
- Can be overridden

**Warn on Large Changes:**
- Alert if cell change exceeds threshold
- Default: 20%
- Prevents typos

**Auto-normalize:**
- Clamp values to valid range automatically
- Keep data in safe range
- Can disable for power users

### Keyboard

**Key Repeat Rate:**
- Fast (short delay)
- Normal (medium delay, default)
- Slow (long delay)

**Selection Behavior:**
- Click once to select
- Double-click to edit
- Configurable

### Networking

**Check for Updates:**
- On startup (default)
- Manually
- Never (disable checking)

**Download Offline Docs:**
- Enable to keep manual available offline
- Required for some deployments

---

## Resetting to Defaults

**Reset All Settings:**
- Button at bottom of settings
- Restores all original values
- Warning: Cannot undo

**Reset Specific Section:**
- Reset only one category
- Other settings unchanged
- Use when something breaks

---

## Keyboard Shortcuts

Common settings-related shortcuts:
- `Ctrl+,` - Open Settings
- `Ctrl+Z` - Undo (in table editors)
- `Ctrl+Y` - Redo
- `Tab` - Next field
- `Shift+Tab` - Previous field

---

## Tips for Configuration

### First Time Setup

1. Set connection settings (port, baud rate)
2. Choose theme/font size preference
3. Set unit preferences (°C/°F, PSI/kPa)
4. Configure AutoTune defaults
5. Enable version control (recommended)

### Tuning Session Prep

1. Verify connection settings are correct
2. Set comfortable font/display size
3. Ensure units match vehicle specifications
4. Review AutoTune filter defaults
5. Check keyboard repeat rate

### Backup Settings

Settings are saved automatically in:
- Windows: `%APPDATA%\LibreTune\`
- macOS: `~/Library/Application Support/LibreTune/`
- Linux: `~/.local/share/LibreTune/`

Manual backup can be made by copying this folder.

---

## See Also

- [Getting Started](../getting-started/installation.md) - Initial setup
- [Connecting to Your ECU](../getting-started/connecting.md) - Connection guide
- [AutoTune Setup](./autotune/setup.md) - AutoTune configuration
- [Keyboard Shortcuts](../reference/shortcuts.md) - All hotkeys

