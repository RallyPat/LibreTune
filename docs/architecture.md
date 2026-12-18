# LibreTune Architecture

This document describes module boundaries and the high-level shape of the
LibreTune codebase. It was originally written at the Phase 1–8 cleanup pass
(April 2026) and is updated as the codebase evolves (last reviewed December
2026).

## Workspace layout

LibreTune is a Cargo + npm hybrid laid out as a Cargo workspace plus a
front-end Tauri app:

```
crates/
  libretune-core/       # Pure-Rust domain library (no Tauri, no Tokio runtime)
  libretune-backend/    # App state and operations (no UI toolkit); depends on core
  libretune-app/        # React/Vite frontend
    src/                # TypeScript/TSX
    src-tauri/          # Tauri shell (Rust); forwards every command to the backend
docs/                   # mdBook documentation
reference/              # External reference material (TunerStudio INIs, ECU
                        # software for format study) — not shipped
scripts/                # Dev / release / packaging helpers
```

## Crate boundaries

### `libretune-core`

Pure domain logic, no UI, no Tauri, no async runtime in the public API.
Public modules (post-Phase 7):

- `action_scripting` — Lua-driven controller-command scripts.
- `agent`, `llm` — AI-assistant orchestrator (tools, capability tiers,
  context, safety tiers, pure apply) and the LLM `Provider` trait with
  native OpenAI/Anthropic/Google implementations over reqwest.
- `autotune` — VE / AFR / dwell adaptation algorithms; recommendations and
  authority limits live in `autotune/anomaly.rs`, the AFR transport-delay
  step test in `autotune/delay_measure.rs`.
- `basemap` — Built-in base-map generation logic.
- `dash` — TunerStudio-compatible `.dash` / `.gauge` XML format and the
  single canonical dashboard runtime model (`DashFile`, `GaugeCluster`,
  `DashComponent`, `GaugeConfig`, `IndicatorConfig`, `Bibliography`,
  validation, built-in templates).
- `datalog` — Streaming log writer.
- `demo` — Synthetic ECU for offline / demo mode.
- `dynamic_table` — TunerStudio-style dynamically sized (resizable) tables:
  resolves the active row/col counts from tune scalars, enforces the INI's
  min/max and cell budget (`maximumElements`), and packs values row-major
  with stride = current columns inside the fixed allocation.
- `ecu` — `EcuMemory`, `Value`, page model.
- `ini` — INI parser + `EcuDefinition` (`Constant`, `OutputChannel`,
  `TableDefinition`, etc.).
- `lua` — Sandboxed Lua scripting runtime (used by `action_scripting` and
  the Lua console/scripting features).
- `pin_conflict` — Pin conflict scan and gating rules (a switched-off
  feature does not claim its pin; 'Board Default' is not a pin).
- `plugin_api`, `plugin_system` — WASM plugin host + plugin-facing API.
  (The legacy Java plugin host has been removed; see Phase 3 in the
  changelog.)
- `project` — Project model, repository, online-INI repository.
- `protocol` — `Connection`, `ConnectionState`, transport abstractions
  (Serial, TCP, in-process simulator).
- `realtime` — `Evaluator` derived-channel transform (raw output channels +
  `EcuDefinition` → computed channels). Pure transform; not part of the
  streaming/transport stack.
- `table_file` — TunerStudio `.table` single-table XML reader/writer
  (per-table import/export).
- `table_ops` — Table re-binning, smoothing, interpolation, scaling,
  cell-equalize. Pure value-in / value-out helpers.
- `tune` — `TuneFile`, `TuneCache`, `PageState`, migration.
- `tune_view` — `.tuneView` format support for TunerStudio project import.
- `unit_conversion` — Unit conversions used by both UI and analysis.

The `prelude` module re-exports the most commonly used types so callers
can `use libretune_core::prelude::*;`.

### `libretune-backend`

Everything an app adds on top of `libretune-core`: the open project, the
loaded INI and tune, the ECU connection and realtime stream, AutoTune,
logging, dashboards, settings and background tasks. It does not depend on
Tauri or any other UI toolkit, so the planned native (GPUI) UI can sit on the
same crate; CI enforces that with `scripts/check-backend-deps.sh`.

- **`Backend`** (`state.rs`) holds the state of one running app. Every
  operation is a `Backend` method returning `BackendResult<T>`; `BackendError`
  converts to the `String` error the frontend expects.
- **`Host`** (`host.rs`) is the only way the backend reaches the shell it
  runs in: the app data, projects and INI folders, the demo INI, opening a
  URL, and `Host::emit(Event)`.
- **`Event`** (`events.rs`) is every event the backend sends to the UI. Its
  wire names and payloads are pinned by a contract test, so the frontend sees
  exactly what it did when the logic lived in Tauri.
- One module per topic, named like the Tauri command module that forwards
  to it: `connection.rs`, `sync_ecu_data.rs`, `realtime_stream.rs`,
  `table_ops.rs`, `table_file_io.rs`, `start_autotune.rs`,
  `afr_delay_test.rs`, `data_logging.rs`, `dash_files.rs`, `settings.rs`,
  `git.rs`, `firmware_update.rs`, … A few topics with their own state and
  background task are directories instead: `mcp/` (the local read-only MCP
  server) and `discord/` (opt-in Rich Presence over Discord's local IPC —
  `ipc.rs` for the wire, `presence.rs` for the status text, `task.rs` for
  the throttled task, `control.rs` for the `Backend` methods).
- Tests live next to the code and run without a UI: `Backend::for_test()`,
  or `Backend::new(RecordingHost::new())` to check the events sent, and the
  fixtures in `test_fixtures.rs` (temporary projects, a connection to
  core's ECU simulator). `cargo test -p libretune-backend`.

### `libretune-app/src-tauri`

The Tauri shell, with no logic of its own:

- `lib.rs` builds the `Backend` (with `TauriHost`) at startup and keeps it
  as Tauri state (`AppState = Arc<Backend>`), and lists every command in
  `tauri::generate_handler![…]`.
- `host.rs` is `TauriHost`: the paths Tauri resolves and `emit` to the
  webview.
- `src-tauri/src/commands/` (~80 files) holds one-line forwarders:

  ```rust
  #[tauri::command]
  pub async fn command_name(
      state: tauri::State<'_, AppState>,
      param: Type,
  ) -> Result<ReturnType, String> {
      Ok(state.command_name(param).await?)
  }
  ```

Adding a command means: write the `Backend` method (and its tests) in
`crates/libretune-backend/src/<topic>.rs`, add the forwarder to
`commands/<topic>.rs`, and register it in `lib.rs`. Commands that still
hold logic (the AI assistant and the MCP server, being moved) should be
moved into the backend, not extended.

### `libretune-app/src` (frontend)

React + Vite + TypeScript. The current shape:

```
src/
  App.tsx               # Top-level orchestrator (~1.4k lines, heavily
                        # decomposed: most logic lives in hooks/ + components/)
  main.tsx              # Provider tree (Theme, Loading, Toast, UnitPrefs)

  contexts/             # Cross-cutting React providers
    LoadingContext.tsx
    ToastContext.tsx
    useUnitPreferences.tsx

  hooks/                # Custom hooks (most "side-effect" code lives here)
    useBackendEventListeners.ts
    useEcuEventListeners.ts
    useGlobalShortcuts.ts
    useIniDefaultsLoader.ts
    useRealtimeStream.ts
    useTabPopout.ts
    useTableCurveRefresh.ts

  menus/                # Menu + toolbar definitions (data with callbacks)
    buildMenuItems.ts
    buildToolbarItems.tsx

  stores/               # Zustand stores
    realtimeStore.ts    # Per-channel realtime subscriptions

  services/             # Singletons / non-React glue
    hotkeyService.ts
    openTarget.ts
    …

  components/
    common/             # Shared primitives (Dialog, Button, FormField,
                        # EmptyState, ErrorBoundary)
    dialogs/
      DialogRenderer.tsx        # Generic INI-driven dialog renderer
      types.ts                  # DialogComponent / DialogDefinition / etc.
      fields/                   # Per-component-kind renderers
        Indicator.tsx
        IndicatorPanelRenderer.tsx
        CommandButton.tsx
      <DialogName>.tsx          # Concrete dialogs (BaseMap, Connection, …)
    dashboards/                 # TsDashboard + gauge editor + import
    tables/                     # 2D / 3D table editors
    curves/                     # Curve editor
    tuner-ui/                   # The active layout chrome
                                # (TunerLayout, MenuBar, Toolbar, StatusBar,
                                #  Sidebar, AutoTune, Console, …)
    hardware/                   # Port editor
    SettingsView.tsx            # Inline project settings surface
    DialogOverlays.tsx          # Mounts every modal overlay
    TabContentRouter.tsx        # Maps active-tab id → component
    PluginPanel.tsx             # WASM plugin host UI

  themes/                       # Theme provider + CSS variables
  styles/                       # Global stylesheets
  types/                        # App-wide TS types (mirroring Rust shapes)
  utils/                        # Pure helpers (formatError, buildSidebarItems, …)
  i18n/                         # Translation strings
```

### Frontend ↔ backend contract

- The frontend never talks to hardware directly. Every effect that touches
  the ECU, the filesystem, or settings goes through a Tauri command in
  `src-tauri/src/commands/`, which forwards to a `Backend` method.
- Realtime data flows via Tauri events: the backend emits `realtime:update`
  packets, and `useRealtimeStream` hydrates the Zustand store; components
  subscribe per-channel using `useChannelValue` / `useChannels` to avoid
  re-rendering parents at the realtime cadence.
- Default dashboards (Basic / Tuning / Racing) are seeded by Rust at first
  launch via `create_default_dashboard_files`; the frontend treats these
  like any other dashboard via `list_available_dashes` / `get_dash_file`.
- The TunerStudio `.dash` / `.gauge` XML format is the canonical dashboard
  representation in both Rust core (`libretune_core::dash`) and the
  frontend; there is no separate "native" intermediate model.

## State management

- **Server / domain state** lives in Rust, in `libretune_backend::Backend`
  (mutexes around `EcuDefinition`, `TuneCache`, `Connection`, project,
  settings).
- **Realtime channel data** lives in the Zustand store
  (`stores/realtimeStore.ts`) and is subscribed to per-channel.
- **UI state** lives in React (`useState` / `useReducer`).
- **Cross-cutting UI services** (loading overlay, toast queue, unit
  preferences) live in dedicated providers under `src/contexts/`.

## Build / test entrypoints

```sh
# Workspace builds + tests
cargo build --workspace
cargo test  --workspace
scripts/check-backend-deps.sh   # the backend must not depend on a UI toolkit

# Frontend
cd crates/libretune-app
npm install
npm run dev          # Vite only
./scripts/tauri-dev.sh  # Full Tauri dev (preferred)
npm run typecheck    # Typecheck
npm run test:run     # Vitest
npm run build        # Production bundle
```

See `scripts/` for the release / packaging helpers.

## TunerStudioMS spec compliance

LibreTune tracks the reverse-engineered TunerStudioMS specification
(`SPECIFICATION.md`, kept outside the repo). The protocol, INI grammar,
`.dash`/`.gauge`/`.msq`/`.tuneView` file formats, and ECU discovery
behavior are all targeted for parity. See the `Spec compliance` block in
[CHANGELOG.md](../CHANGELOG.md) for per-phase status.

### Deliberately out of scope

LibreTune **does not** and **will not** implement these TunerStudio
subsystems:

- **EFI Analytics cloud SOAP services** (`EcuDefinitionServices`,
  registration/license endpoints, telemetry uploads). LibreTune ships a
  GitHub-based INI repository (`OnlineIniRepository`) that fills the
  same role without a proprietary backend.
- **Java plugin SPI** (TS plugin classpath, `*.tsplugin` jars). LibreTune
  uses a WASM plugin host (`wasmtime`) by design — see
  [DEPRECATION_NOTICE.md](../DEPRECATION_NOTICE.md). Java SPI is not a
  goal and will not be re-introduced.
- **Proprietary VE Analyze / WUE Analyze algorithms**. LibreTune ships
  its own AutoTune implementation (see `crates/libretune-core/src/autotune/`).
  We accept feature requests but will not lift TS's algorithm verbatim.
- **License / activation gating**. LibreTune is GPL — there is nothing
  to gate.

### Compatibility posture

- **Strict CRC by default** with permissive multi-scope CRC behind the
  `ConnectionConfig.permissive_crc` opt-in for known-quirky firmwares.
- **Auto-burn on by default** per spec §6.2 to prevent flash corruption
  on page transitions and dialog close.
- **`.dash` round-trip is lossless** for every attribute LibreTune
  models; un-modeled attributes survive parse→write via element
  `extra_attrs` catch-all maps (planned, see Sprint 1 D-1).
- **Read both INI vendor flavors**: stock TS sections plus
  Speeduino/rusEFI/FOME/epicEFI extensions; the parser logs (once)
  any genuinely unknown section name.
