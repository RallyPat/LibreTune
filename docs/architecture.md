# LibreTune Architecture

This document describes module boundaries and the high-level shape of the
LibreTune codebase (last reviewed December 2026).

## Workspace layout

LibreTune is a Cargo workspace of three crates, each depending only on those
above it:

```
crates/
  libretune-core/       # ECU work: INI, protocols, tunes, AutoTune maths
  libretune-backend/    # App state and operations (no UI toolkit)
  libretune-gpui/       # The desktop app, drawn with GPUI
docs/
  src/                  # The user manual, also embedded in the app
  technical/            # Pages for developers
  gpui/                 # How the app was moved off Tauri, and its CSS reference
packaging/              # What the installers are made of
reference/              # Pinned firmware sources to check against (not in git)
scripts/                # Setup, checks, packaging
```

## Crate boundaries

### `libretune-core`

Pure domain logic, no UI, no async runtime in the public API. Public modules:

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
- `updates` — what the release feed says: is there a newer version, and which
  file is for this copy.
- `unit_conversion` — Unit conversions used by both UI and analysis.

The `prelude` module re-exports the most commonly used types so callers
can `use libretune_core::prelude::*;`.

### `libretune-backend`

Everything an app adds on top of `libretune-core`: the open project, the
loaded INI and tune, the ECU connection and realtime stream, AutoTune,
logging, dashboards, settings and background tasks. It does not depend on a UI
toolkit, so all of it can be tested without one; CI enforces that with
`scripts/check-backend-deps.sh`.

- **`Backend`** (`state.rs`) holds the state of one running app. Every
  operation is a `Backend` method returning `BackendResult<T>`.
- **`Host`** (`host.rs`) is the only way the backend reaches the shell it
  runs in: the app data, projects and INI folders, the demo INI, opening a
  URL, and `Host::emit(Event)`.
- **`Event`** (`events.rs`) is every event the backend sends to the UI.
- One module per topic: `connection.rs`, `sync_ecu_data.rs`,
  `realtime_stream.rs`, `table_ops.rs`, `start_autotune.rs`, `data_logging.rs`,
  `dash_files.rs`, `settings.rs`, `firmware_update.rs`, `update_install.rs`, … A
  few topics with their own state and background task are directories instead:
  `mcp/` (the local read-only MCP server) and `discord/` (opt-in Rich Presence
  over Discord's local IPC).
- Tests live next to the code and run without a UI: `Backend::for_test()`,
  or `Backend::new(RecordingHost::new())` to check the events sent, and the
  fixtures in `test_fixtures.rs` (temporary projects, a connection to
  core's ECU simulator). `cargo test -p libretune-backend`.

### `libretune-gpui`

The desktop app: drawing and input, no logic of its own. It is built with
[GPUI](https://gpui.rs) through `gpui-kit`, which adds text fields, menus,
dialogs and the like.

- `main.rs` starts a Tokio runtime for the backend, builds the `Backend` and
  opens the window.
- `bridge.rs` joins the two: `GpuiHost` is the backend's `Host`, and
  `BackendHandle::run` runs an operation on the runtime and gives a future to
  await on the main thread. Events become UI updates, at most once a frame.
- `workspace.rs` is the window: title bar, sidebar, panes of tabs, status bar,
  and every app-wide command. `workspace/` holds tabs in their own windows
  (`popouts.rs`), the tour and "Show me where" (`hints.rs`), which view a tab
  opens (`views.rs`) and hooks for screenshots (`debug.rs`).
- One module per view: `table_view.rs`, `dialog_view.rs`, `log_view.rs`,
  `autotune_view.rs`, `dash/`, …
- `ui/` holds the components pages are built from, listed in `ui/mod.rs`;
  `theme/` the palettes and text sizes; `docs/gpui/lt.css` is the reference for
  both, and tests hold the palettes to it.
- `layout.rs` and `view_state.rs` keep how everything was left, so the app
  reopens the same way.
- `locales/` has the translations (`i18n.rs`), `assets/` the fonts and icons.
  Both are built into the program, as are the manual and the demo's INI, so the
  installed app is one file.

Adding an operation means writing the `Backend` method with its tests in
`crates/libretune-backend/src/<topic>.rs`, then calling it from a view with
`BackendHandle::run`.

## Where state lives

- **The project, tune, connection and settings** live in
  `libretune_backend::Backend`.
- **What a view shows** lives in the view (a GPUI entity), filled from the
  backend. A tab, a pane's layout and a view's own state are saved a moment after
  they change, and on quit.
- **App-wide choices** (theme, units, custom keys, the last update check) are GPUI
  globals.
- Dashboards are `.dash` files in both crates and on disk; there is no separate
  model of our own.

## Installers and updating

`scripts/package.sh` builds the program and has `cargo-packager` make the
installers from `packaging/Packager.toml.in`; the release and nightly workflows
run the same script. Each also carries `latest.json` (`scripts/update-feed.sh`):
which file updates which kind of install, each signed. The app reads it at start
(`update_check.rs`; a nightly reads both, a release only the releases') and
offers a newer version in a bar (`about.rs`). *Update and restart* downloads the
right file, checks the signature and replaces this copy (`update_install.rs`).
With *Install updates automatically* on, that happens in the background and on
quitting. A copy from a `.deb` can't be replaced and gets a link to the
download.

## Build and test

```sh
cargo run -p libretune-gpui
cargo test --workspace
cargo clippy --workspace -- -D warnings
scripts/check-backend-deps.sh   # the backend must not depend on a UI toolkit
```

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
  [the plugin system](technical/plugin-system.md). Java SPI is not a goal and
  will not be re-introduced.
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
