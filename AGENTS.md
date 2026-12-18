# LibreTune - Implementation Guide for AI Agents

## Project Overview
LibreTune is a modern, open-source ECU tuning software for Speeduino, epicEFI, and compatible aftermarket ECUs.
It's built with Rust core + Tauri desktop app + React frontend.

## Supported ECU Platforms
LibreTune supports multiple ECU platforms, each treated as a distinct project:

| Platform | Description | INI Pattern | Test Coverage |
|----------|-------------|-------------|---------------|
| **Speeduino** | Open-source Arduino-based ECU | `speeduino*.ini` | Full platform test |
| **rusEFI** | Open-source STM32-based ECU | `rusEFI*.ini` (not FOME/epicEFI) | Full platform test |
| **FOME** | Fork of rusEFI with enhanced features | `*FOME*.ini` | All files tested |
| **epicEFI** | rusEFI variant for epicECU boards | `*epicECU*.ini` | Sampled testing (10 files) |
| **MegaSquirt** | MS2/MS3 ECU systems | `MS2*.ini`, `MS3*.ini` | Basic parsing |

**Note**: FOME, epicEFI, and rusEFI are separate projects and should not be conflated in code or documentation.

## Architecture
```
crates/
├── libretune-core/      # Rust library (ECU communication, INI parsing, AutoTune)
├── libretune-backend/   # App state and operations, no UI toolkit (Backend, Host, Event)
└── libretune-app/       # Tauri desktop app
    ├── src/              # React frontend
    ├── src-tauri/        # Tauri shell: thin commands over libretune-backend
```

### Where code goes
The Tauri UI is being replaced by GPUI, so logic must not live in Tauri or
React code. It also keeps rebuilds fast: an edit rebuilds only its own crate
and the crates above it, and the app crate is the slowest of them.

- **`libretune-core`**: ECU work with no notion of an app: INI parsing,
  protocols, tune files, AutoTune maths.
- **`libretune-backend`**: everything an app adds on top: the open project,
  connection and tune, settings, background tasks, and events for the UI. An
  operation is a `Backend` method returning `BackendResult<T>`. It reaches the
  UI only through the `Host` trait (app data folder, `Host::emit(Event)`), so
  it never depends on Tauri or GPUI; CI checks that
  (`scripts/check-backend-deps.sh`).
- **`src-tauri`**: one-line `#[tauri::command]` wrappers that call the backend
  (`Ok(state.some_operation(..).await?)`), plus `TauriHost`. Add no logic here.
  Commands not yet moved still hold logic; move it into the backend rather
  than extend it.
- **React**: rendering and input only. New calculations belong in Rust.
- Test logic in its own crate (`cargo test -p libretune-backend`); use
  `Backend::for_test()`, or `Backend::new(RecordingHost::new())` to check the
  events sent.
- Split a crate only when its build is measurably slow (e.g. the backend crate
  past about 5 s). The GPUI app will be its own crate on top of the backend.

### The app reopens as it was left
Everything in the app is kept like a snapshot, by default: quit (or crash)
and reopen, and it comes back exactly, or almost exactly, as it was. That
covers windows, panes and tabs, and what is inside each view: an open log's
lanes, channels, zoom and position; side panels' width, tab and whether they
show; scroll positions; a table's view mode and selection.
- Save as it changes, a moment after the last change (so a drag isn't saved
  60 times a second), and once more on quit; never only on quit.
- Per project state goes in `<app data>/<kind>/<project>.json`
  (`layout::project_file`); app-wide state beside `layout.json`.
- Restore what still exists and quietly drop what doesn't (a deleted log, a
  channel a log lacks, a table the INI no longer has).
- New state in a view is saved unless there is a reason not to (a cursor
  that would mislead, a half-typed search); write the reason next to it and
  in `docs/gpui/PLAN.md` ("The app reopens as it was left").

### Buttons and actions carry a leading icon
A button that does something (Start, Stop, Capture, Burn, Export, Clear,
Connect…) shows a leading icon before its label, as the title bar's and the
toolbars' buttons do: `.icon(Icon::empty().path(icon::PLAY))` on a
`ui::button` / `ui::primary_button`, or `ui::tool_button` for toolbars. Pick
the icon that says the action (`PLAY` start, `STOP` stop, `RECORD` capture,
`DOWNLOAD` export, `DELETE` clear); add a Lucide SVG to `assets/icons` and
`assets.rs` when none fits. Icon-only buttons have a tooltip. A dialog's
Cancel / OK and the like stay text only.

### Side panels resize and hide
A page with a panel beside its main content (AutoTune, Trigger, CAN bus)
builds it from `ui::side` (`SideColumn`, `side_edge`, `side_toggle`), as the
Log tab's own panel behaves: its left edge drags to resize (double-click puts the width
back) and a toggle in the page's toolbar or heading hides it for a full-width
view. Both are saved with the tab.

## Tuning Goals
The project aims to provide professional ECU tuning workflow and functionality while:
- Using modern UI patterns (glass-card styling, smooth animations)
- Being open-source and legally distinct
- Improving UX (better keyboard navigation, tooltips, responsive design)

## Key Features Implemented

### 1. Table Editing (2D/3D)
- Location: `crates/libretune-app/src/components/tables/`
- Files:
  - `TableEditor2D.tsx` - Main 2D table editor with toolbar
  - `TableEditor3D.tsx` - 3D visualization (canvas-based)
- Backend: `crates/libretune-core/src/table_ops.rs`
- Features: Set Equal, Increase/Decrease, Scale, Interpolate, Smooth, Re-bin, Copy/Paste, History Trail, Follow Mode, per-table `.table` file import/export (TunerStudio-compatible; core reader/writer in `crates/libretune-core/src/table_file.rs`, operations in `crates/libretune-backend/src/table_file_io.rs`)

### 2. AutoTune
- Location: `crates/libretune-app/src/components/tuner-ui/AutoTune.tsx`
- Backend: `crates/libretune-core/src/autotune/` (mod.rs, anomaly.rs, predictor.rs, health.rs, delay_measure.rs)
- Features: Auto-tuning with recommendations, heat maps, cell locking, filters, authority limits, lambda-delay compensation (fixed / flow-scaled / per-cell), fuel-cut and railed-sensor exclusion, AFR Delay Test (Tools menu; `delay_measure.rs` + `crates/libretune-backend/src/afr_delay_test.rs`)
- **Documentation** (Feb 3, 2026):
  - Created comprehensive usage guide: `docs/src/features/autotune/usage-guide.md`
  - Added step-by-step workflow (Setup → Driving → Review → Apply)
  - Included real-world scenarios (NA, turbo, E85 engines)
  - Troubleshooting section with common issues and solutions
  - Keyboard shortcuts and best practices
  - Multi-location documentation: docs/src and public/manual (kept in sync)

### 3. Dashboard System (TunerStudio-Compatible)
- **NEW**: `crates/libretune-app/src/components/dashboards/TsDashboard.tsx` - Main dashboard component
- **NEW**: `crates/libretune-app/src/components/dashboards/dashTypes.ts` - TypeScript types for TunerStudio format
- **NEW**: `crates/libretune-app/src/components/dashboards/GaugeContextMenu.tsx` - Right-click context menu
- **NEW**: `crates/libretune-app/src/components/gauges/TsGauge.tsx` - Canvas-based gauge renderer
- **NEW**: `crates/libretune-app/src/components/gauges/TsIndicator.tsx` - Boolean indicator renderer
- Backend: `crates/libretune-core/src/dash/{mod.rs,types.rs,parser.rs,writer.rs}`
- Features: Native .ltdash.xml format, TunerStudio .dash import, right-click context menu, designer mode, gauge demo, dashboard selector
- Dashboard Storage: `<app_data>/dashboards/` with auto-generated defaults (Basic, Tuning, Racing)

### 4. Gauge Rendering (TunerStudio-Compatible)
- Location: `crates/libretune-app/src/components/gauges/TsGauge.tsx`
- **Enhanced in Jan 2026**: All gauge types now feature metallic bezels, shadows, gradients, and 3D effects
- Gauge Types Implemented (13 of 13 - ALL COMPLETE):
  - BasicReadout - LCD-style digital numeric display with metallic frame and inset shadows
  - HorizontalBarGauge - Horizontal progress bar with rounded corners and gradient fills
  - VerticalBarGauge - Vertical progress bar with tick marks and 3D gradient effects
  - AnalogGauge - Classic circular dial with metallic bezel, minor ticks, gradient needle, center cap
  - AsymmetricSweepGauge - Curved sweep gauge with glowing tip, warning zones, gradient fills
  - HorizontalLineGauge - Horizontal line indicator with position dot and glow effect
  - VerticalDashedBar - Segmented vertical bar with per-segment zone coloring
  - Histogram - Bar chart distribution visualization centered on current value
  - LineGraph - Time-series line chart with filled gradient area and current value dot
  - RoundGauge - Circular gauge with 270° arc and tick marks
  - RoundDashedGauge - Circular gauge with segmented arc
  - FuelMeter - Specialized fuel level gauge
  - Tachometer - RPM-specific gauge with redline zone

### 5. Professional Default Dashboards
- Location: `crates/libretune-core/src/dash/templates.rs` (create_*_dashboard functions); written to disk by `crates/libretune-backend/src/dash_layout.rs`
- Three professionally designed dashboards:
  - **Basic**: Large analog RPM + digital AFR + vertical CLT/IAT bars + horizontal MAP bar + battery/advance/VE/PW readouts
  - **Racing**: Giant center RPM analog + oil pressure/water temp vertical bars + speed/AFR/boost/fuel digital readouts
  - **Tuning**: Mixed layout with sweep gauge, analog gauge, vertical bars, horizontal bars, lambda line graph, EGT/duty dashed bars, correction factor readouts
- All dashboards use consistent dark color scheme with accent colors matching gauge purposes

### 6. Dialog System
- Location: `crates/libretune-app/src/components/dialogs/`
- Files:
  - `SaveLoadBurnDialogs.tsx` - Save/Load/Burn tunes
  - `PerformanceFieldsDialog.tsx` - Vehicle specs for HP/Torque calculations
  - `NewProjectDialog.tsx` - Project creation wizard
  - `BrowseProjectsDialog.tsx` - Project selection
  - `RebinDialog.tsx` - Table re-binning with interpolation
  - `CellEditDialog.tsx` - Cell value editing dialog

### 7. Menu & Navigation
- Top menu bar: `crates/libretune-app/src/menus/buildMenuItems.ts` (builds the
  hierarchical menu tree from both static app menus and INI `[Menu]` sections),
  rendered by `crates/libretune-app/src/components/tuner-ui/MenuBar.tsx`.
- Toolbar: `crates/libretune-app/src/menus/buildToolbarItems.tsx`.
- Global keyboard shortcuts: `HotkeyManager.ts` (see it for the complete list).
- **Menu-bar layout (Jul 2026)** — three zones separated by vertical dividers:
  `File Edit View Tools │ <ECU/INI menus> │ Help`. The top-level menubar render
  loop branches on `item.separator`; ArrowRight/Left compute next/prev over a
  focusable-filtered list so keyboard focus hops over dividers. A user setting
  `show_ecu_menus_in_menubar` (Appearance → Layout, default on) hides the INI
  tuning menus from the bar (they remain in the sidebar).
- **Internationalization (i18n)** — `crates/libretune-app/src/i18n/` (init in
  `index.ts`, language list in `languages.ts`, locale JSON under `locales/`).
  Namespaces: `common`, `menu`, `dialog`, `errors`. English is the source/fallback.
  All app-menu labels and toolbar tooltips go through `t()`; the `&` access-key
  mnemonic and `\tCtrl+X` shortcut are embedded in the locale *values* because
  `MenuBar.tsx` parses them from the label string. INI-derived menu items and
  channel names are passed through verbatim (they are ECU content, not chrome).

### 8. Action Management
- Location: `crates/libretune-app/src/components/ActionManagement.tsx`
- Features: Action list, queue system, recording/playback

### 9. Pop-out Windows (Multi-Monitor)
- Location: `crates/libretune-app/src/PopOutWindow.tsx` - Standalone pop-out window renderer
- Location: `crates/libretune-app/src/PopOutWindow.css` - Pop-out window styles
- Features:
  - Pop any tab to its own window (External Link button in tab bar)
  - Dock-back button to return tab to main window
  - Bidirectional sync for realtime data and table edits
  - Window state persistence via `tauri-plugin-window-state`
- Implementation:
  - Hash-based routing: `#/popout?tabId=...&type=...&title=...`
  - localStorage for initial data transfer (`popout-{tabId}` key)
  - Tauri events for sync: `tab:dock`, `table:updated`, `realtime:update`
  - WebviewWindow API for creating new windows

### 10. Git-Based Tune Versioning
- Location: `crates/libretune-core/src/project/version_control.rs`
- Features:
  - Initialize Git repo for project (`git_init_project`)
  - Manual and auto-commit on save (user preference: "always"/"never"/"ask")
  - View commit history with timeline (`git_history`)
  - Diff between commits showing changed files (`git_diff`)
  - Checkout specific commits to restore tune state (`git_checkout`)
  - Branch management (create, switch, list branches)
  - Commit message format with placeholders: `{date}`, `{time}`, `{table}`
- Frontend: `TuneHistoryPanel.tsx` - Timeline view with diff modal, branch selector
- Settings: Version Control section in SettingsDialog

### 11. Project Templates
- Location: `crates/libretune-core/src/project/templates.rs`
- Built-in templates:
  - **Speeduino 4-cyl NA**: Basic naturally aspirated 4-cylinder gasoline engine
  - **rusEFI Proteus F4**: Advanced tuning for Proteus F4 board
  - **epicEFI Standard**: Standard configuration for epicEFI boards
- Template structure: name, description, ECU type, INI pattern, default connection settings
- Frontend: Template picker in NewProjectDialog with 3-mode flow (select template → configure or scratch)

### 12. AI Assistant (Bring-Your-Own-LLM)
- Core: `crates/libretune-core/src/agent/` (orchestrator, tools, context, summarize, safety, tiers, apply)
- LLM providers: `crates/libretune-core/src/llm/` (Provider trait + native OpenAI/Anthropic/Google impls over reqwest)
- Backend: `crates/libretune-backend/src/agent.rs` (Backend methods: agent_status, agent_send_message, agent_apply_proposals, chats) and `chatgpt.rs` (Sign in with ChatGPT); the Tauri commands in `src-tauri/src/commands/{agent,chatgpt}.rs` only forward
- Frontend: `crates/libretune-app/src/components/agent/` (AgentSidePanel, ChatPanel, ProposalQueue)
- Features: docked side panel (resizable, pop-out-able), multi-turn read loop (ReadToolExecutor), per-item review queue with safety-tier badges, authority clamping, INI validation
- Read tools (8): list_tables, read_table, read_constant, list_features, summarize_tune_context, tune_health_check, get_realtime_snapshot, query_datalog — all live-wired in `LiveReadExecutor` (agent.rs)
- Apply path (Aug 2026): `agent_apply_proposals` VALIDATES then APPLIES — table edits coalesced per table through `update_table_z_values_internal`, constants through `update_constant_internal`; pure grid math in core `agent::apply` (`apply_table_actions_to_grid`). Never burns; ECU RAM write only (same as manual edits).
- Capability tiers: `ai_capability_tier` read ⊂ tune ⊂ config — filters the tool catalogue AND hard-rejects out-of-tier calls in `map_tool_call` (`CapabilityTier` in core tools.rs)
- Trust & traceability: pre-apply restore point; git commit per `auto_commit_on_save` ("always" saves+commits, "ask" returns a prepared message); API key in the OS keychain (backend `keychain.rs`, graceful plaintext fallback; built for tests the crate uses an in-memory keychain so tests never touch the real one)
- Proposals: pin-conflict warnings (post-processed in the command layer), batch drift warnings (>10% mean shift per table), unit-aware read results (per-request `unit_prefs`)
- UX: `agent:progress` events (TurnObserver in core) drive live "reading X…" activity; "Ask AI" toolbar button on table editors (`agent:ask` event opens the panel with context + prefilled input); per-chat token counter; provider presets incl. local Ollama/LM Studio
- Safety: the model only ever PROPOSES; nothing burns automatically. Gated by an "at your own risk" enablement (RiskAcknowledgement shared primitive). Settings reset risk-ack on provider/key change. `SendCommand`/`ExecuteLuaScript` remain unreachable by the model.
- Gap closures motivated by this feature: extended validate_action_set (min/max, cell bounds, DataType range, bits enum); TableRole enum + infer_table_roles(); summarize_tune_context(); constant safety tiering.

### 13. MCP Server (local, read-only)
- Backend: `crates/libretune-backend/src/mcp/` — `handler.rs` (rmcp `ServerHandler`), `server.rs` (axum loopback + bearer auth + start/stop/reconcile), `token.rs` (per-install token file), `control.rs` (Backend methods the Settings dialog drives; the server's state is `Backend::mcp_server`), `tests.rs`. The Tauri commands in `src-tauri/src/mcp.rs` only forward
- Frontend: `crates/libretune-app/src/components/tuner-ui/dialogs/McpServerSection.tsx` (Settings → AI Assistant → MCP server)
- Ported from OpenTune's `ai_mcp.rs` / `ai_mcp_server.rs`, retargeted onto LibreTune's `agent::tools` catalogue
- Exposes ONLY the 8 read tools, dispatched through the same `LiveReadExecutor` the in-app assistant uses (so the two surfaces cannot drift). `propose_*` are withheld from `tools/list` AND refused by name — a proposal is meaningless without the in-app review queue
- Handler takes an `ExecutorFactory` (`Arc<dyn Fn() -> Arc<dyn ReadToolExecutor>>`), so the server is testable with a stub executor; `control.rs` builds the real one from the backend
- Security: binds 127.0.0.1 only; constant-time bearer compare (`tokens_match`); rmcp Host AND Origin allow-lists pinned to loopback (rmcp's Origin default is an empty list = validation OFF); token file is 0600 on unix and never in `settings.json`
- Settings: `mcp_enabled` / `mcp_port` (default 8765), off by default. NOT routed through `update_setting` — the toggle reconciles a real socket, which the batch settings path cannot await; the `mcp_*` commands are called directly
- Docs: `docs/src/features/mcp-server.md` (synced to `public/manual`)
- Deferred: propose-over-MCP needs a backend proposal store + Tauri event, since `ProposalQueue` state is per-chat frontend state today

### 14. Discord Rich Presence (opt-in)
- Backend: `crates/libretune-backend/src/discord/` — `ipc.rs` (Discord's local RPC wire format: `u32` opcode + `u32` length + JSON; named-pipe / Unix-socket path resolution; a blocking client for handshake → `READY`, `SET_ACTIVITY`, reply drain, close), `presence.rs` (pure: channel map + project + detail level → the two status lines, 128-byte cap), `task.rs` (the background task: a pure `Throttle` at ≥ 4 s and only on a text change, reconnect backoff, activity clear on shutdown; `DISCORD_APPLICATION_ID` lives here), `control.rs` (the `Backend` methods the Settings dialog drives). The Tauri commands in `src-tauri/src/discord.rs` only forward
- Frontend: `crates/libretune-app/src/components/tuner-ui/dialogs/DiscordPresenceSection.tsx` (Settings → General, after the MCP section)
- **No new dependency.** The IPC client is hand-rolled from Discord's published protocol docs (`docs.discord.com/developers/topics/rpc`), using only crates already in the tree (`serde_json`, `tokio`, `tracing`, `uuid`). Nothing is copied from any open-source Discord library
- Rich Presence is local IPC to the running Discord desktop client — no bot, token, or internet API. The Application ID (`1583334665295761590`) is an identifier, not a secret, and is committed in source
- **Privacy:** the status is visible to anyone who can see the user's profile, so it is deliberately narrow and **opt-in** (default off). `DetailLevel::Modest` (default) shows the project and RPM only; `Rich` adds MAP, AFR, coolant. **Never** file paths or serial port names. Demo mode closes the open project by design, so the headline reads `Demo mode` rather than `No project`
- The task re-reads the project / connection / `demo_mode` from live state on every poll through a `Refresh` closure; only the channel values come from the realtime tick (`discord_feed_channels`, a no-op while the feature is off). This was a fix: the project used to be captured once at enable time and never refreshed without a tick
- Settings: `discord_rich_presence` (default false) / `discord_presence_detail` (default "modest"). Like the MCP keys, NOT routed through `update_setting` — the toggle reconciles a real task
- Rate limit: Discord allows 15 activity updates a minute; the task polls every 500 ms and sends at most every 4 s
- Docs: `docs/src/features/discord-rich-presence.md` (synced to `public/manual`)

## Development Commands

### Backend (Rust)
```bash
# from the repository root
cargo build -p libretune-core
cargo test -p libretune-core
cargo clippy -p libretune-core
cargo test -p libretune-backend         # app logic, against the ECU simulator
scripts/check-backend-deps.sh           # the backend must not depend on a UI toolkit
scripts/coverage.sh                    # line coverage, test code excluded (needs cargo-llvm-cov)
```

### Frontend (React/Tauri)
```bash
cd crates/libretune-app
npm install
npm run dev        # Development mode (Vite only)
npm run tauri dev  # Full Tauri app
npm run build       # Production build
npm run test:run    # Vitest (frontend tests)
npm run typecheck  # TypeScript checking
```

## Firmware References & Evidence
Changes to how ECU data is parsed, decoded or shown (INI, MSQ, datalogs,
output channels, protocol) must be checked against the real firmware. Follow
`.github/skills/firmware-reference/SKILL.md`:
- `scripts/fetch-references.sh` fetches pinned Speeduino, rusEFI and FOME
  (https://github.com/FOME-Tech/fome-fw) checkouts into the gitignored `reference/`.
- `scripts/ini-corpus-diff.sh` shows what a parser change does to every real INI
  (constants, output channels, gauges, tables, curves) against `origin/main`.
- **Licensing:** LibreTune is GPL-3.0-or-later (relicensed from GPL-2.0-only in
  Dec 2026 so Apache-2.0-only dependencies such as GPUI can be used). Reference
  firmware remains reference-only regardless: rusEFI and FOME are GPL-3.0, and
  Speeduino is GPL-2.0, so never copy their code into this repo.
- A legally installed free/registered copy of TS may be used **black-box only**,
  within its licence (UI, debug log, plain-text files, its bundled MegaSquirt INIs
  in place). Never decompile or decode it, and never copy its files into the repo.
- A PR description states its corpus per ECU family, exactly as measured.

## INI File Format
LibreTune uses standard ECU INI definition files. Structure:
- `[MegaTune]` - Version info, signature, query command
- `[Menu]` - Menu structure with sub-menus
- `[TableEditor]` - Table definitions
- Dialog sections - Define settings dialogs

## Backend Command Pattern
The work is a `Backend` method; the Tauri command only forwards to it
(`BackendError` converts to the `String` error the frontend expects):
```rust
#[tauri::command]
pub async fn command_name(
    state: tauri::State<'_, AppState>,
    param: Type,
) -> Result<ReturnType, String> {
    Ok(state.command_name(param).await?)
}
```

## Component State Management
- Use React hooks (useState, useEffect, useMemo)
- Realtime data via event-based streaming: backend emits `realtime:update` events → `useRealtimeStream` → Zustand store (`stores/realtimeStore.ts`); components subscribe per-channel (`useChannelValue` / `useChannels`)
- Table data fetched on-demand via `get_table_data()`

## Tuning Best Practices (for AI agents)
1. **Backend First**: Always implement Rust backend commands before UI
2. **Type Safety**: All TypeScript interfaces should match Rust structs
3. **Error Handling**: All commands return Result<T, String>
4. **Performance**: Use useMemo for expensive computations, debounce user input
5. **Keyboard Navigation**: Follow standard ECU tuning hotkey patterns
6. **Legal Distinction**: All code must be original, never copied from proprietary software
7. **Git Workflow**: Commit changes but **NEVER push to remote** unless explicitly instructed by the user

## ECU Tuning Software Reference Analysis
Based on analysis of common ECU tuning software patterns:

### Menu Structure
- Main menu: Basic/Load, Fuel, Ignition, Tools, Diagnostics
- Sub-menus can be conditional based on ECU settings
- Special item: `std_realtime` opens dashboard

### Table Editor (2D)
- Toolbar: Set Equal (=), Increase (>), Decrease (<), Scale (*), Interpolate (/), Smooth (s)
- Right-click: Set Equal, Scale, Interpolate, Smooth, Lock/Unlock cells
- Re-binning: Change X/Y bins with automatic Z interpolation

### AutoTune
- Primary controls: Update Controller (checkbox), Send button, Burn button, Start/Stop
- Recommended table: Color coding (blue=richer, red=leaner)
- Tooltips: Beginning Value, Hit Count, Hit Weighting, Target AFR, Hit %
- Heat maps: Cell Weighting (data coverage), Cell Change (magnitude)
- Advanced: Authority limits, Filters, Reference tables

### Dashboard
- Gauge types: Analog dial, Digital readout, Bar gauge, Sweep gauge, LED
- Gauge properties: Channel, Min/Max, Units, Colors, Show history, Positioning
- Full-screen mode: Double-click gauge or background

### Dialogs
- Multi-panel layout: North, Center, East panels
- Field types: scalar (number), bits (dropdown/checkbox), array (table reference)

## Remaining Tasks for Future Agents
[x] Fix smooth_table bug (weight array indexing issue in table_ops.rs) - FIXED, all 10 tests pass
[x] Add more AutoTune algorithms (lambda compensation, transient filtering) - COMPLETED Jan 11, 2026
[x] Implement 3D table with react-three-fiber for better visualization - Enhanced with live cursor, trail line, cell grid overlay
[x] Add data logging/playback features - Implemented DataLogView with CSV import, playback controls
[x] All gauge types implemented (13/13) - RoundGauge, RoundDashedGauge, FuelMeter, Tachometer added
[x] Implement action scripting engine - COMPLETED Sprint 3 (Feb 4, 2026)
[x] Add plugin system for extensibility - COMPLETED Sprint 3 (WASM plugins with wasmtime)
[ ] **DEPRECATED**: Java/JVM plugin system (disabled Feb 4, 2026, see DEPRECATION_NOTICE.md)
[x] Add user manual/help system - COMPLETED: mdBook user manual, UserManualViewer component
[x] Implement project templates - COMPLETED Jan 12, 2026 (3 built-in templates: Speeduino, rusEFI, epicEFI)
[x] Add tune comparison/diff view - Implemented compare_tables command
[x] Implement Git integration for tune versioning - COMPLETED Jan 12, 2026 (local git, auto-commit settings, history panel)
[x] Add unit conversion layer (°C↔°F, kPa↔PSI, AFR↔Lambda) with user preferences - UnitPreferencesProvider implemented
[x] Add user-configurable status bar channel selection - COMPLETED Jan 11, 2026
[x] Create comprehensive test suite (CI + 46 unit tests added)
[x] Fix table map_name lookup (veTable1Map → veTable1Tbl)
[x] Remove hardcoded ECU channel names from status bar
[x] Remove hardcoded gauge configurations from dashboard
[x] Handle lastOffset keyword in constant parsing (afrTable, lambdaTable, etc.)
[x] Fix std_separator duplicate key warning in MenuBar
[x] Implement TunerStudio dashboard format (.dash/.gauge XML files)
[x] INI signature mismatch detection with user notification dialog
[x] Online INI repository search and download from GitHub (Speeduino, rusEFI)
[x] Resilient ECU sync with partial failure handling and status bar indicator
[x] TunerStudio project import (project.properties, restore points, pcVariables)
[x] Java properties file parser for TunerStudio compatibility
[x] PC variables persistence (pcVariableValues.msq)
[x] Restore points system (create, list, load, delete, prune)
[x] INI version tracking in tune files - COMPLETED Jan 11, 2026
[x] User-driven tune migration between INI versions - COMPLETED Jan 11, 2026
[x] Fix table operations integration (scale, smooth, interpolate, set equal, rebin) - All Tauri commands now wired to core library
[x] Frontend dialogs for restore points and project import
[x] Pop-out windows for multi-monitor support (dock-back, bidirectional sync)
[x] CSV export/import for tune data - Implemented with file dialogs
[x] Reset tune to defaults - Implemented reset_tune_to_defaults command
[x] Tooth logger (Speeduino/rusEFI/MS2) - Backend + ToothLoggerView.tsx
[x] Composite logger (Speeduino/rusEFI/MS2) - Backend + CompositeLoggerView.tsx
[x] Action Engine Enforcement (validation against INI) - COMPLETED Feb 8, 2026
[x] Math Channels / Expression Engine - Backend COMPLETED Feb 8, 2026
[x] rusEFI console support (text-based command interface) - COMPLETED Feb 1-2, 2026
  - [x] ECU type detection (Speeduino, RusEFI, FOME, epicEFI, MS2, MS3)
  - [x] Console command pass-through protocol (Step 3 - connection.rs)
  - [x] FOME fast comms with intelligent fallback (Step 5 - settings)
  - [x] Console UI component (Step 6 - EcuConsole.tsx + CSS)
  - [x] Tauri commands: send_console_command, get_ecu_type (Step 4 - lib.rs)
  - [x] App integration and menu items (Step 7 - App.tsx)

## Recent Changes

Detailed session-by-session history has moved to [CHANGELOG.md](CHANGELOG.md).
What follows is a high-level pointer to the most recent cleanup pass.

### Discord Rich Presence (Dec 2026)

- **Opt-in Rich Presence over Discord's local IPC** — see feature 14 above
  and the `2026-12-17` CHANGELOG block. Hand-rolled client, no new
  dependency, privacy-narrow by design, with a pure `Throttle` and a
  `Refresh` closure that re-reads live state every poll. Two follow-up
  fixes came out of manual testing: the project name is no longer stale
  when no tick is flowing, and demo mode is named instead of reading as
  "No project".

### AutoTune second-table picker & table trace line (Aug 2026)

- **Numbered-sibling role inference** — `EcuDefinition::infer_table_roles`
  extends Ve/AfrTarget roles to digit-siblings of the `[VeAnalyze]`-labelled
  table (`veTable1Tbl` → `veTable2Tbl`), so dual-fuel Speeduino tunes can pick
  the second VE table in AutoTune again. The fuel-tune guard
  (`fuel_tune_refusal`) is unchanged and stays authoritative for both the
  picker list and `start_autotune`. See `is_digit_sibling` in
  `crates/libretune-core/src/ini/mod.rs` (issue #132 follow-up).
- **Trace line in the tab-view table editor** — `tuner-ui/TableEditor.tsx` now
  draws the SVG trail overlay (measured grid geometry, `yAxisBottom`-aware,
  layered under sticky headers) that the dialog-embedded `TableGrid` always
  had; the dialog trail was bumped to 3 px stroke / 4 px dots with a
  current-position halo.
- **AutoTune current-cell highlight wired** — derived live from the table's
  axis channels via `useChannels` (was dead state); tab-view tables fall back
  to `rpm`/`map` when the INI declares no axis channels; the secondary-table
  selector shows a "No other fuel tables" placeholder instead of echoing the
  primary.
- See the `2026-08-28` CHANGELOG block for details.

### AI Assistant enhancement pass (Aug 2026)

Four phases; see the `2026-08-26` "AI Assistant" CHANGELOG block for the
full list. Headline: the apply path was a silent no-op (validate + flag
modified, never write) and now really applies through the internal write
paths; the two analysis read tools are live; the capability tier is
enforced in core; proposals get pin-conflict + batch-drift warnings,
applies get a pre-apply restore point and git traceability; the API key
moved to the OS keychain; plus realtime/datalog read tools, live progress
events, an "Ask AI" table button, token counter, and provider presets.

### Dialog fidelity, `.table` IO, pin gating & AutoTune sampling (Aug 2026)

- **Per-table `.table` import/export** — TunerStudio-compatible
  single-table save/load (`table_file.rs` + `commands/table_file_io.rs`,
  toolbar buttons in both table editors). Import requires exact dimension
  match (no silent resampling).
- **Auto online INI search on signature mismatch** — the mismatch dialog
  searches online sources (Speeduino/rusEFI/FOME) automatically; downloads
  remain explicit.
- **AutoTune sample integrity** — match window follows stream cadence
  (was dropping ⅓–½ of samples on real hardware); overrun fuel-cut and
  railed wideband readings excluded with named rejection reasons.
- **AFR delay test measures half-excursion (median) delay** — plus
  settle-window sampling, an in-progress guard, and recovery traces drawn.
- **Pin lint gating** — switched-off features don't claim pins, 'Board
  Default' is not a pin, loading a tune isn't blocked by pin lint
  (`commands/pin_conflicts.rs`).
- **Dialog rendering fidelity** — enable-condition fields disabled not
  hidden; command-button / indicatorPanel labels and dynamic units
  evaluated; indicatorPanel without `columns` renders; xAxis layout hint
  respected.
- **CI modernized** — lean gated flow with reusable composite actions.
- See the `2026-08-20` CHANGELOG block for details.

### std_* panel synthesis & offline constant reads (Aug 2026)

- **`std_injection` panel now synthesized (Issue #152)** — built-in
  `std_*` panels referenced via `panel = std_*` are no longer stubbed with a
  placeholder; `EcuDefinition::std_panel_definition` rebuilds them from the
  constants present in the loaded INI (`std_injection` → injection constants
  incl. `reqFuel`; `std_ms3Rtc` → `rtc_trim`). Validated against a 687-file
  ECU corpus.
- **Offline constant reads now fall back to the cache** — `get_constant_value`
  returned `0` for `<pageData>`-format MSQs; now falls back to the
  `TuneCache` (decoded page bytes) like the canonical helper does.
- See the `2026-08-13` CHANGELOG block for details.

### UI / menu pass (Jul 2026)

- **Menu i18n (Issue #72)** — all File/Edit/View/Tools menu items and toolbar
  tooltips now route through `t()` (previously hardcoded English); mnemonics and
  shortcuts baked into locale values.
- **Menu-bar grouping** — three zones with dividers
  (`File Edit View Tools │ ECU │ Help`); Tools pulled left.
- **Settings search** — title-bar search filters settings across all tabs.
- See the `2026-07-31 — Menu i18n fix, menu-bar grouping, settings search`
  CHANGELOG block for details.

### Phase 1–8 cleanup pass (Apr 2026)

The codebase has just completed an eight-phase cleanup pass focused on
removing vestigial code, deduplicating architecture, and unifying the UI
language. See `CHANGELOG.md` for full per-phase details.

- **Phase 1–3**: Dead-code deletions, layout-duplication removal, full Java
  plugin removal (WASM is now the only plugin system).
- **Phase 4**: UI consistency pass — shared `Dialog` / `Button` /
  `FormField` / `EmptyState` primitives in `components/common/`; 20+
  dialogs migrated; CSS hex sweep tokenized; lucide-react adopted; pop-out
  window theme parity.
- **Phase 5**: `lib.rs` reduced from 14,475 → 419 lines; 72 command modules
  under `crates/libretune-app/src-tauri/src/commands/` (the count has since
  grown to ~80; since Dec 2026 their logic lives in `crates/libretune-backend/`
  and the commands only forward to it).
- **Phase 6**: Folder reorg (`src/contexts/` for cross-cutting providers);
  `DialogRenderer.tsx` split into `dialogs/types.ts` and `dialogs/fields/`.
- **Phase 7**: `dashboard.rs` centralized under `dash/layout.rs`; default
  dashboards become Rust source of truth; deleted vestigial
  `LibreTuneDefaultDashboard.ts` and `AutoTuneLive.tsx`; `realtime/evaluator.rs`
  documented; `smooth_table` confirmed fixed (13/13 tests, 0 ignored).
- **Phase 8**: Documentation hygiene — `CHANGELOG.md` created in Keep a
  Changelog format; this section trimmed; `docs/architecture.md` added.

## Notes
- The project is a git repository — commit incrementally on a feature branch.
- **Cross-platform directories** (resolved at runtime):
  - Projects: `~/Documents/LibreTuneProjects/` (or platform equivalent)
  - App Data: `~/.local/share/LibreTune/` (Linux), `~/Library/Application Support/LibreTune/` (macOS), `%APPDATA%\LibreTune\` (Windows)
  - Definitions: `<app_data_dir>/definitions/`
- Reference firmware checkouts live in the gitignored `reference/` (see "Firmware References & Evidence")
- **IMPORTANT**: Always use "AutoTune" not "VE Analyze", and avoid TunerStudio trademark terminology
