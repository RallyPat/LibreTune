# Changelog

All notable changes to LibreTune will be documented in this file.

## [Unreleased]

### Added
- **Throttle sensor calibration** (Tools → Calibrate Throttle Sensor) — captures the closed- and full-throttle readings from the live sensor and writes the two calibration constants, with names resolved from the INI. Checks the span and the INI's allowed range before writing. Safe with the engine off.
- **Per-cylinder fuel trim AutoTune** — trim tables (Speeduino `fuelTrimTable1…8`, MS3 `inj_trim{a…h}`) can be tuned on their own, corrected from that cylinder's own wideband rather than the engine average. The correction is added to the cell (a trim is a signed percentage) and limited to the table's declared range. A trim with no sensor for its cylinder is refused, and a trim is never the secondary table.
- **Data Log Viewer: Explore tab** — a histogram with percentiles, an X-Y scatter plot, and a channel filter over a recorded log, computed from every sample in the file rather than the thinned copy the plots draw.
- **Trigger Oscilloscope** (Tools) — plots `csv`-style trigger captures such as rusEFI/FOME's `triggerScope`. The fields to plot are chosen per INI: status flags are never drawn, and fields that decode the same bits as an already-plotted field are skipped.
- **Composite logger picker** — when an INI declares several composite loggers (Speeduino declares three), choose which one to capture; previously the view always used the first.
- **Multi-select in the curve editor** — click, Ctrl-click, Shift-click, and Ctrl+A select points on a 1D curve; the set-equal, nudge, scale, interpolate, and smooth operations apply to the selection.
- **Math channel editor** — flags channel names the INI doesn't declare (they silently read 0 at runtime), shows a live value from the connected ECU, autocompletes channel names, and imports/exports channel sets as JSON.
- **Port labels in the connection picker** — Bluetooth serial ports and USB adapters are labelled, with a pairing note for Bluetooth. Bluetooth SPP adapters connect through the ordinary serial path once paired with the computer.
- **3D view on every table** — The 3D view toggle is now available on all table
  editors, including tables embedded in dialogs. Click the 3D button to switch
  between the 2D grid and an interactive 3D surface.
- **Click-and-drag curve editing** — Edit 1D curves by clicking anywhere on the
  chart to grab the nearest point and dragging it up or down. The drag keeps
  tracking even if the cursor leaves the chart and commits when you release.
- **Base Map Generator** — Create safe, driveable starting tunes from engine specifications (cylinder count, displacement, injector size, fuel type, aspiration, etc.). Generates VE, ignition, AFR tables plus enrichment curves. Accessible from Welcome View and Tools menu.
- **File-centric workflow** — Projects are now created automatically when you open a tune file. The Welcome View shows three main actions: Open Tune File, Connect to ECU, and Import TS Project.
- **Open Tune File dialog** — Browse for .msq/.xml files with automatic INI signature matching, preview panel, and one-click project creation.
- **ECU Definitions management** — New Settings tab for viewing, importing, and deleting INI definition files.
- **Project deletion** — Delete projects directly from the Welcome View's recent projects list (click-to-confirm safety).
- **ECU Console** — Text-based command interface for rusEFI, FOME, and epicEFI ECUs. Accessible from Tools → ECU Console when connected to a supported ECU. Includes command history navigation, color-coded output, and FOME fast comms optimization.
- **Pop-out Windows** — Pop any tab out to its own standalone window for multi-monitor setups. Bidirectional sync keeps realtime data, table edits, and connection status synchronized across all windows.
- **Tune Migration** — Automatic INI version tracking and migration report when opening tunes saved with a different firmware version. Shows severity-coded change categories (type changes, scale changes, added/removed constants).
- **Drag-and-drop gauge creation** — Drag channels from the sidebar onto the dashboard in Designer Mode to create gauges with auto-populated INI metadata (units, min/max, warnings).
- **Smart Recording** — Automatic data log recording triggered by configurable conditions (RPM threshold, TPS activation, etc.).
- **Data Statistics** — Statistical analysis of logged data with min/max/average/standard deviation per channel.
- **Alert Rules** — Configurable alert conditions that trigger notifications or actions when channel values exceed thresholds.
- **Lua Scripting** — Embedded Lua scripting engine for custom calculations, automated testing sequences, and advanced data processing.
- **Math Channels** — Expression engine for creating calculated channels from ECU data (e.g., AFR error, VE efficiency, boost delta).
- **Performance Calculator** — Physics-based horsepower and torque estimation from vehicle specs and acceleration data.
- **Diagnostic Loggers** — Tooth logger for crank/cam trigger pattern analysis and composite logger for multi-channel waveform visualization with sync status detection.
- **Hardware Configuration** — Visual port/pin editor for assigning digital outputs, injectors, and ignition coils with conflict detection.
- **Action Scripting** — Record, replay, and share tuning action sequences as JSON scripts. Supports conditional execution and baseline templates.
- **Change Annotations** — Annotate individual tune changes with notes explaining the purpose of each modification.
- **WASM Plugin System** — Secure, sandboxed plugin architecture using WebAssembly. Plugins declare permissions and run without external dependencies.
- **Dashboard Validation** — Automated validation of dashboard configurations against INI channel definitions.
- **AI Assistant** — Bring-your-own-LLM co-pilot that helps tune and configure your ECU. Supports OpenAI, Anthropic, and Google providers (plus any OpenAI-compatible local endpoint like Ollama). The assistant only ever *proposes* changes — every proposal is validated against the INI, clamped to authority limits, and staged in a review queue for explicit user approval. Nothing burns automatically. Lives in a docked side panel (resizable, pop-out-able). Gated behind an "at your own risk" enablement.
- **AI Assistant (enhanced)** — The assistant now *applies* approved proposals to the working tune (restore point first, still never burns); enforces the capability tier (read / tune / config, cumulative) on both the offered tools and incoming calls; reads live sensor snapshots and datalogs (summary stats or recent rows); flags pin conflicts and large batch shifts on proposals; shows live "reading X…" progress, a per-chat token counter, and an **Ask AI** button on every table editor; stores the API key in the OS keychain; and offers provider presets including local Ollama / LM Studio. Read results follow your display-unit preferences.
- Git-based tune versioning with commit history, branches, and auto-commit settings
- Comprehensive documentation system (API docs + user manual)
- TuneHistoryPanel for viewing and managing tune history
- Version Control settings in Settings dialog
- Auto-sync & reconnect after controller commands (Settings option)
- Dynamic window title showing current project name
- Project name displayed in sidebar header
- Build number display in About dialog (YYYY.MM.DD+g<sha> format)
- FOME fast comms with intelligent fallback for optimized console communication
- Dashboard tab protection (cannot be accidentally closed; recoverable via View → Dashboard)
- Configurable status bar channels (Settings → Status Bar Channels, max 8)
- INI signature mismatch dialog with local and online INI search (the online search now runs automatically when a mismatch is reported; downloading still requires an explicit click)
- Online INI repository search from official sources: Speeduino (GitHub + Releases), rusEFI and epicEFI (official bundle servers), FOME (generated per-board INIs)
- Per-table `.table` file import/export (TunerStudio-compatible "Save/Load Table to File" from the table toolbar)
- AFR Delay Test (Tools → AFR Delay Test…) — automated exhaust transport-delay measurement that steps fuel and reports the delay to enter as AutoTune's lambda delay
- Resilient ECU sync with partial failure handling and status bar indicator
- CSV export/import for tune data
- Reset tune to defaults
- Runtime Packet Mode setting (Auto / Force Burst / Force OCH / Disabled)
- Backend logging now controlled via `RUST_LOG` using `tracing` (`info` default); ECU protocol debug output can be re-enabled with `RUST_LOG=libretune_core::protocol=debug`

### Changed
- Replaced template-based "New Project" flow with file-centric "Open Tune File" workflow
- Welcome screen redesigned with three primary actions and recent projects list
- File menu: "New Project" renamed to "Open Tune File" (Ctrl+N); "Open Project" removed
- INI file import moved from File menu to Settings → ECU Definitions tab
- Improved AutoTune with transient filtering, lambda delay compensation, and authority limits enforcement
- Enhanced gauge rendering with metallic bezels, 3D effects, and gradient fills across all 13 gauge types
- Table editor uses flat CSS grid for pixel-perfect axis alignment
- Realtime data streaming switched from polling to event-based architecture (50ms intervals)
- Connection lock diagnostics with lock-holder tracking for debugging

### Removed
- Built-in project templates (Speeduino, rusEFI, epicEFI) — replaced by Base Map Generator
- "New Project" and "Open Project" dialogs — replaced by Open Tune File and Welcome View
- Java/JVM plugin system UI (deprecated; see DEPRECATION_NOTICE.md)

### Fixed
- AutoTune no longer drops a third to a half of its samples on real hardware (delayed-sample match window now follows the stream's cadence), and excludes overrun fuel-cut and railed wideband readings
- AFR delay test reports the median (half-excursion) transport delay instead of the noisy leading edge, refuses to run twice concurrently, and draws the settle/recovery window
- Pin conflict scan ignores pins held only by switched-off features, treats "Board Default" as unassigned, and no longer blocks loading a tune
- Dialog rendering fidelity: fields with an enable condition are disabled (not hidden), command-button / indicator-panel labels and dynamic units are evaluated instead of showing raw expressions, indicator panels without an explicit column count render correctly
- Sidebar highlights the currently open item in the project tree
- Table editor: Interpolate shortcut no longer steals focus to the search box; Y-axis labels visible on tables with more than 12 rows
- Dashboard drag-and-drop works inside the Tauri webview
- Settings dialog HotkeyEditor infinite re-render loop
- Table operations (scale, smooth, interpolate, set equal, rebin) now properly connected to backend
- AutoTune table lookup for rusEFI/epicEFI INIs (veTable1Map → veTable1Tbl resolution)
- Realtime stream lock contention from get_all_constant_values blocking serial connection
- Dashboard tab can no longer be accidentally closed by middle-click or pop-out
- Table axis label alignment in embedded table editor (flat grid approach)
- lastOffset keyword handling in INI constant parsing
- std_separator showing as menu item instead of divider
- PcVariables not available to dialogs (now parsed as full Constants)
- Smooth table weight array indexing bug

## [0.1.0] - 2026-01-01

### Added
- Initial release
- ECU connection via serial port
- INI definition file parsing
- Table editing (2D/3D)
- Real-time dashboard with customizable gauges
- AutoTune with AFR-based VE correction
- Data logging and playback
- TunerStudio project import
- Restore points system
- Online INI repository search
- Multi-monitor pop-out windows
- Unit conversion (temperature, pressure, AFR/Lambda)

### Supported ECUs
- Speeduino
- rusEFI
- epicEFI
- MegaSquirt MS2/MS3 (compatibility mode)
