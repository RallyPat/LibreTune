# LibreTune - Implementation Guide for AI Agents

## Project Overview
LibreTune is a modern, open-source ECU tuning software for Speeduino, epicEFI, and compatible aftermarket ECUs.
It's all Rust: a core library, a backend crate with the app's logic, and a desktop
app drawn with GPUI (through gpui-kit). The Tauri + React app it replaced was
removed in Dec 2026; git history has it.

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
└── libretune-gpui/      # The desktop app: views, menus, windows. No logic
```

### Where code goes
Logic must not live in the app crate. It also keeps rebuilds fast: an edit
rebuilds only its own crate and the crates above it, and the app crate is the
slowest of them.

- **`libretune-core`**: ECU work with no notion of an app: INI parsing,
  protocols, tune files, AutoTune maths.
- **`libretune-backend`**: everything an app adds on top: the open project,
  connection and tune, settings, background tasks, and events for the UI. An
  operation is a `Backend` method returning `BackendResult<T>`. It reaches the
  UI only through the `Host` trait (app data folder, `Host::emit(Event)`), so
  it never depends on GPUI; CI checks that
  (`scripts/check-backend-deps.sh`).
- **`libretune-gpui`**: drawing and input. A view calls the backend through
  `BackendHandle::run` and hears its events through `bridge.rs`. New
  calculations belong in the backend or core.
- Test logic in its own crate (`cargo test -p libretune-backend`); use
  `Backend::for_test()`, or `Backend::new(RecordingHost::new())` to check the
  events sent.
- Split a crate only when its build is measurably slow (e.g. the backend crate
  past about 5 s).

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
- A calm, flat, readable UI (`docs/gpui/lt.css` is its reference), with motion only through `ui/motion.rs`
- Being open-source and legally distinct
- Improving UX (better keyboard navigation, tooltips, responsive design)

## Where things are

App modules are in `crates/libretune-gpui/src/`, backend ones in
`crates/libretune-backend/src/`, core ones in `crates/libretune-core/src/`.

| Feature | App | Backend | Core |
|---|---|---|---|
| Window, tabs, menus | `workspace.rs`, `panes.rs`, `app_menus.rs`, `keys.rs`, `workspace/popouts.rs` | `hotkeys.rs` | |
| Components, themes | `ui/` (table in `ui/mod.rs`), `theme/`, `look.rs` | | |
| Find anything (⌘K) | `palette.rs` | `search_index.rs` | |
| INI dialogs | `dialog_view.rs` | `dialog_page.rs`, `ini_dialogs.rs` | `ini/` |
| Tables, curves | `table_view.rs`, `table_slice_view.rs`, `curve_view.rs` | `table_ops.rs`, `table_file_io.rs` | `table_ops.rs`, `table_file.rs` |
| Dashboard | `dash/` | `dash_layout.rs`, `dash_files.rs` | `dash/` |
| Connecting | `connect.rs`, `connect_wizard.rs` | `connection.rs` | `protocol/` |
| Change history | `history_view.rs` | `history.rs`, `git.rs` | `project/` |
| Logs | `log_view.rs`, `log_timeline/` | `data_logging.rs` | `datalog/` |
| Trigger, CAN bus | `trigger_view.rs`, `can_view.rs` | `tooth_logger.rs`, `slcan.rs` | |
| AutoTune, AFR delay test | `autotune_view.rs`, `afr_delay_view.rs` | `start_autotune.rs`, `afr_delay_test.rs` | `autotune/` |
| Start Here, sensor check | `guide_view.rs`, `workspace/hints.rs` | `guide.rs` | `sensor_check` |
| AI assistant | `assistant.rs`, `settings_ai.rs` | `agent.rs`, `chatgpt.rs` | `agent/`, `llm/` |
| MCP server, Discord | `settings_view.rs` | `mcp/`, `discord/` | |
| Console, Lua | `console_view.rs`, `lua_view.rs` | `console.rs`, `lua.rs` | `lua/` |
| Firmware update | `firmware_view.rs` | `firmware_update.rs` | |
| Updating the app | `about.rs` | `update_check.rs`, `update_install.rs` | `updates.rs` |
| User manual | `manual_view.rs` (embeds `docs/src/`) | | |

### Table roles, AutoTune
- `EcuDefinition::infer_table_roles` finds the VE and target tables, and their
  numbered siblings (`veTable1Tbl` → `veTable2Tbl`). `fuel_tune_refusal` decides
  which tables AutoTune may touch, for the picker and for starting.

### AI assistant
- The model only ever PROPOSES. `agent_apply_proposals` validates, then applies
  through the same writes as manual edits; it never burns. `SendCommand` and
  `ExecuteLuaScript` can't be reached by the model.
- `ai_capability_tier` (read ⊂ tune ⊂ config) filters the tools offered AND
  rejects calls above the tier in `map_tool_call`.
- Read tools go through `LiveReadExecutor` (`agent.rs`). The API key is in the
  OS keychain (`keychain.rs`); tests use one in memory.

### MCP server
- Local, and it changes nothing: it exposes the assistant's read tools, the Lua
  ones too, through the same `LiveReadExecutor`. `propose_*` are withheld from the
  list AND refused by name, but for `propose_lua_script` at the config tier: the
  script waits (`lua_agent.rs`) for the Lua tab, where the user accepts it.
- Binds 127.0.0.1 only, with a bearer token in a 0600 file (never in
  `settings.json`) and Host and Origin allow-lists. rmcp's default Origin list is
  empty, which means no check at all.

### Discord Rich Presence
- Local IPC to the Discord desktop client: no bot, token or internet. Opt-in, and
  it NEVER shows file paths or serial port names. `presence.rs` says what it shows.

### Translations
- `libretune-gpui/locales/<lang>/{common,menu,dialog,errors}.json`, English as
  the fallback, through `i18n.rs`. INI labels and channel names are never
  translated: they are the ECU's.

### The user manual
- `docs/src/` is the manual, both on the web and in the app, which embeds it at
  build time. Tests check every link, heading, picture, and that the menu items
  and settings it names exist. Pages for developers are in `docs/technical/`.

### The website
- `website/` is the homepage; `python3 website/build.py` builds it into
  `target/site` with the manual from `docs/src/` under `/manual/`
  (`--serve` shows it on this computer; needs mdBook).
- Keep it up to date: when a change makes something on the homepage wrong or
  out of date (features, supported ECUs, downloads, the common questions,
  screenshots, measured numbers), update `website/` in the same pull request.
  A new feature goes there only if it helps someone choose LibreTune.
- Numbers are measured, never estimated. Screenshots come in pairs, day and
  night, in the default theme.

## Development Commands

```bash
cargo run -p libretune-gpui             # the app (debug); --release as users get it
cargo test --workspace
cargo clippy --workspace -- -D warnings # what CI runs
cargo test -p libretune-core
cargo test -p libretune-backend         # app logic, against the ECU simulator
scripts/check-backend-deps.sh           # the backend must not depend on a UI toolkit
scripts/coverage.sh                    # line coverage, test code excluded (needs cargo-llvm-cov)
```

`scripts/README.md` lists the other scripts; `scripts/package.sh` makes the
installers.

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

## Backend Pattern
An operation is a `Backend` method in the module of its topic, with its tests
beside it:
```rust
impl Backend {
    pub async fn operation(&self, param: Type) -> BackendResult<Answer> { … }
}
```
A view calls it off the main thread and picks up the answer on it:
```rust
let run = self.backend.run(move |b| async move { b.operation(param).await });
cx.spawn(async move |this, cx| {
    let answer = run.await;
    let _ = this.update(cx, |this, cx| { /* keep it */ cx.notify(); });
})
.detach();
```
Realtime data arrives as events, drawn at most once a frame (`bridge.rs`). A
notify redraws the view's whole pane, so notify only when something shown changed.

## Tuning Best Practices (for AI agents)
1. **Backend First**: Always write the backend operation and its tests before the view
2. **Plain words**: An error says what happened and what to do, where it happened
3. **Error Handling**: Backend operations return `BackendResult<T>`; the app never panics on bad data
4. **Performance**: Work goes off the main thread; nothing redraws while nothing changes
5. **Keyboard Navigation**: Follow standard ECU tuning hotkey patterns
6. **Legal Distinction**: All code must be original, never copied from proprietary software
7. **Git Workflow**: Commit changes but **NEVER push to remote** unless explicitly instructed by the user

## Keep the Docs Up to Date
A change that users can notice isn't finished until the same pull request has:
- **The manual** (`docs/src/`) saying how it works now. List a new page in
  `docs/src/SUMMARY.md`, and take out what no longer applies.
- **An entry in `CHANGELOG.md`** under Unreleased, in plain words: what changed
  for the user.

Changes users can't notice, such as refactoring, tests and CI, need neither.

## Recent Changes

See [CHANGELOG.md](CHANGELOG.md), and [docs/gpui/CHANGES.md](docs/gpui/CHANGES.md)
for how this app differs from the Tauri one.

## Notes
- The project is a git repository — commit incrementally on a feature branch.
- **Cross-platform directories** (resolved at runtime):
  - Projects: `~/Documents/LibreTuneProjects/` (or platform equivalent)
  - App Data: `~/.local/share/LibreTune/` (Linux), `~/Library/Application Support/LibreTune/` (macOS), `%APPDATA%\LibreTune\` (Windows)
  - Definitions: `<app_data_dir>/definitions/`
- Reference firmware checkouts live in the gitignored `reference/` (see "Firmware References & Evidence")
- **IMPORTANT**: Always use "AutoTune" not "VE Analyze", and avoid TunerStudio trademark terminology
