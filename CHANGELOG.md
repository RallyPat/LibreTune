# Changelog

All notable changes to LibreTune are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

LibreTune is currently in pre-1.0 development. Until a 1.0 release is cut,
entries here are organized by **session/sprint date** rather than version
number. Standard Keep a Changelog sections (Added / Changed / Fixed /
Removed / Deprecated / Security) appear inside each dated block where
relevant.

## [Unreleased]

### 2026-12-28 — Fixes on the way to 1.0

#### Added

- **A log file.** Each run writes one; Help › Show Log Files opens the folder.
  The last ten are kept. The home folder is written as `~`.
- **Crashes in the background are reported** right away, with Copy for Bug
  Report. Before, only a crash that ended the app was.

#### Changed

- **MegaSquirt is marked experimental.** Nobody has tried it on hardware yet.
- **A project opens in one copy of LibreTune at a time.** Two copies saved over
  each other's changes.
- **Tables that share a size are resized together**, each over the range of its
  own axes.
- **The assistant's limits work.** They never took effect. One proposal changes
  a value by at most 10 units or 20 %, whichever is less, also when it changes
  many cells, and those are listed one by one. Dangerous settings are found by
  what the definition says about them, and Accept All leaves them to you.

#### Fixed

- **ECU and burning**
  - "Burned" means that the ECU said so. An error or no answer is shown, and
    the tune stays marked "Not burned".
  - The first burn after connecting covers every page. An edit from before a
    reconnect was never burned.
  - An edit the ECU missed is sent again with the next edit or burn.
  - The answer to a test button or other command was taken for the answer to
    the next request.
  - Edits and burns wait while the ECU and the project hold different tunes,
    until you pick one. They mixed the two before.
  - Generate Base Map writes to the connected ECU, not only to the project.
  - Long reads keep to the definition's `blockingFactor`, and MegaSquirt's page
    identifiers have their bytes the right way round.
  - Two edits at once could stop the app from answering.
- **Projects and tunes**
  - Starting, importing or opening a project no longer carries the tune or the
    history of the last one into it.
  - After a definition change, a tune's raw pages are used only where nothing
    moved. Values could land in other settings.
  - Files are replaced in one step, so a crash or a full disk can't leave half
    of one. A damaged file is kept under another name.
  - If the tune can't be saved, LibreTune asks before it quits, closes or opens
    another project.
  - A change burned within two seconds is saved in the project too.
  - An ECU read that fails partway leaves the project's tune as it was.
  - Two projects named in another alphabet could share tabs and locked cells.
- **Values from the definition**
  - PC variables saved by registered TS are read, and array and text ones are
    no longer sent to the ECU.
  - Units that depend on an option follow the option that is picked.
  - An option changed offline is saved as its label.
  - Cells of a table that was made smaller can be edited again.
- **AutoTune**
  - The second table is corrected from its own cells, load and sensor delay.
  - On fuels other than petrol, a wideband in petrol AFR is compared with the
    target as lambda. E85 cells were pushed the wrong way.
  - Filters judge the moment the measured gas was burned.
  - Proposals from another tune, project or table axis are dropped.
  - Load is read from the channel the table's own axis names.
  - The delay test leaves out the steps it marked as unusable.
- **Logs**
  - A long recording opens to its end.
  - 50 and 100 Hz are really recorded, as far as the link keeps up, and 20 Hz
    has no holes.
  - CSV files with semicolons, tabs, decimal commas or empty fields open right.
  - Dyno files in kW, PS, Nm or kg·m are read in those units.
- **Firmware update** checks the board, the flash program and that the engine
  is stopped before the ECU is restarted for writing.
- **Assistant**: reading the tune works with OpenAI and Anthropic keys, and
  Google's requests have the format it documents.
- Downloading a definition no longer waits forever on a silent server.

#### Security

- The assistant's API key no longer shows in error messages or saved chats. If
  you shared a project whose chat shows an error with your key, replace the key.
- On Linux the key is kept in the desktop's keyring and survives a restart.
  Settings says so when a computer has no keychain and the key is in a file.

### 2026-12-26 — Linux serial permissions

#### Changed

- **A serial port Linux won't let you use says how to fix it.** The message
  names the group that may use the port and the command to join it, or says to
  log in again when you already have. It shows in Connect, Find My ECU and the
  CAN bus tab. Find My ECU no longer asks if the ECU is powered in that case.

### 2026-12-25 — Easier updates

#### Added

- **Install updates automatically** (Settings › About, off by default):
  downloads a newer version in the background and installs it on quitting. It
  never restarts by itself.
- **Nightlies update themselves.** The nightly workflow signs its builds and
  publishes a `latest.json`; a nightly is offered newer nightlies and the next
  release, a release only releases.
- The portable Windows `.exe` can update itself.

#### Changed

- A newer version is offered in a bar that stays until it is answered, in place
  of a toast. After Later, the status bar keeps a reminder.
- What is new is shown in the app, formatted, instead of a link to the release.
- Nightly versions count up from the next release (`scripts/nightly-version.sh`).

### 2026-12-25 — Lua functions of your firmware

#### Changed

- **The Lua function list matches the ECU's firmware.** For FOME, rusEFI and
  epicEFI it is read from the source of the day the firmware was built, so
  completion, the underlines, the reference and the assistant fit that version.
  Offline, LibreTune's own list for that firmware is used.

### 2026-12-22 — A native app

#### Changed

- **The desktop app is new.** It is drawn natively with GPUI instead of in a
  browser view (Tauri + React). What is improved, new and left out is in
  [docs/gpui/CHANGES.md](docs/gpui/CHANGES.md).
- The program is called `libretune` (was `libretune-app`). Installers keep
  their names and upgrade an installed 0.1 copy, which can also update itself
  to this version. They are made by `scripts/package.sh` with `cargo-packager`.
- The version is 0.2.0. Projects, settings, dashboards and definitions stay
  where 0.1 kept them. The theme, single units, vehicle specs, AutoTune's
  options and the AFR calibration start fresh, and History doesn't list 0.1's
  restore points and versions (they stay in the project's folder).
- `docs/src` is the new manual, and the developer pages are in
  `docs/technical`.

#### Removed

- `crates/libretune-app` (the Tauri + React app) and with it Node.js from the
  build, and the scripts only it needed.
- `.rpm` packages.

#### Fixed

- Plugins in the packaged macOS app. It is signed with the hardened runtime,
  under which loading a plugin ended the program; the signature now allows it.

#### Security

- `wasmtime` 50.0.5 (RUSTSEC-2026-0691, -0692, -0693).

### 2026-12-17 — Discord Rich Presence

#### Added

- **Discord Rich Presence (opt-in)** — LibreTune can show what it is doing
  on the user's Discord profile (`Tuning <project>` / live RPM, or with RPM,
  MAP, AFR and coolant at the *Rich* detail level). It talks only to the
  local Discord desktop client over its IPC pipe — no bot, token or internet
  API — and never includes file paths or serial ports. Off by default;
  Settings → General applies immediately and reports whether it is connected
  or waiting for Discord. New `discord` module in `libretune-backend`
  (`ipc.rs`, `presence.rs`, `task.rs`, `control.rs`); a four-second throttle
  stays inside Discord's 15-updates-a-minute limit, and the task reconnects
  with a backoff when Discord restarts. Rich Presence is attributed to the
  LibreTune Discord application (`DISCORD_APPLICATION_ID`); see the new
  manual page for the asset upload and the steps to recreate it.

### 2026-12-15 — Relicensed to GPL-3.0-or-later

#### Changed

- **The project license is now GPL-3.0-or-later** (was GPL-2.0-only). GPLv3
  is compatible with Apache-2.0-only dependencies, which GPL-2.0 is not;
  this unblocks linking GPUI (Apache-2.0-only) for the planned GPUI UI.
  `CONTRIBUTING.md` now licenses new contributions under GPL-3.0-or-later,
  and the About dialog, README badge, docs and `THIRD_PARTY_NOTICES.md`
  were updated to match.
- The firmware-reference guidance in `AGENTS.md` and the
  `firmware-reference` skill now states the rule directly: reference code
  (Speeduino GPL-2.0, rusEFI/FOME GPL-3.0) is never copied into LibreTune,
  independent of LibreTune's own license.

### 2026-12-11 — ⌘W closes the tab, ⌘, opens Settings

#### Fixed

- **⌘W no longer quits the app on macOS** (#425). The native menu used the
  built-in Close Window item, which owns ⌘W and closed the only window. ⌘W
  (Ctrl+W elsewhere) now closes the active tab, as the shortcut reference
  already promised; in a pop-out window it closes that window. Close Window
  moved to ⇧⌘W.

#### Added

- **⌘, / Ctrl+, opens Settings.** On macOS, Settings… moves to the
  LibreTune app menu, where Mac apps keep it, instead of File and Tools.
- **File › Close Tab**, with its shortcut, in every language.

### 2026-12-10 — App logic moved into `libretune-backend`

#### Changed

- **App logic now lives in its own crate, `crates/libretune-backend`**,
  which does not depend on Tauri. The open project, INI, tune, connection,
  realtime stream, AutoTune, logging, dashboards and settings are a
  `Backend` (one per running app) with one method per operation; it reaches
  the shell only through the `Host` trait and sends typed `Event`s. The
  Tauri commands in `src-tauri/src/commands/` are one-line forwarders. The
  frontend contract (command names, arguments, events, payloads) is
  unchanged. Moved over #393–#408; the AI assistant and MCP server follow.
- The crate was introduced as `libretune-session` and renamed
  `libretune-backend` (types `Session` → `Backend`, `SessionResult` →
  `BackendResult`, `SessionError` → `BackendError`), because "session" reads
  as an ECU connection. `scripts/check-session-deps.sh` is now
  `scripts/check-backend-deps.sh`.
- Docs updated for the new layout: `docs/architecture.md`, `README.md`,
  `CONTRIBUTING.md`, `AGENTS.md`, and the technical pages' source references.

#### Added

- Tests for the moved code, run without a UI against core's ECU simulator
  (`cargo test -p libretune-backend`), and a per-file line-coverage summary
  (`scripts/coverage-summary.py`, informational CI job).

### 2026-11-30 — TunerStudio gap-closure features

#### Added

- **TPS calibration** (Tools → Calibrate Throttle Sensor) — captures the
  closed- and full-throttle ADC values from the live raw TPS channel and
  writes `tpsMin` / `tpsMax`. Names are resolved from the loaded INI, and the
  INI's value range and a minimum span are enforced in the backend.
- **Multi-select in the 1D curve editor** — click / Ctrl-click / Shift-click
  and Ctrl+A select points; `=`, `>`, `<`, `*`, `/` and `s` apply set-equal,
  nudge, scale, interpolate and smooth to the selection. Modified keys other
  than Ctrl+A are left to their own handlers, so Ctrl+S is still Save.
- **Math channel editor** — flags channel names the INI does not declare
  (which otherwise read 0 at runtime), shows a live value evaluated against
  the current ECU data, offers channel-name autocomplete, and imports /
  exports channel sets as JSON.
- **Trigger Oscilloscope** (Tools) — plots `csv`-kind loggers such as
  rusEFI/FOME's `triggerScope`. `csv` covers several shapes of logger, so the
  fields to plot are chosen per INI: status flags are never drawn, and fields
  that decode the same bits as an already-plotted field are skipped.
- **Composite logger picker** — Speeduino's 2nd-cam and both-cams composite
  loggers can now be selected; the view previously always captured the first.
- **Port labels in the connection picker** — ports the OS reports as
  Bluetooth are labelled, with a pairing note, and USB adapters show their
  product name. This labels ports only; it is not a Bluetooth transport.
- **`FuelTrim` table role** — Speeduino's per-cylinder trim tables
  (`fuelTrimTable1Tbl`…) are identified with their cylinder number, and so
  are MegaSquirt 3's (`inj_trim{a..h}Tbl`).
- **Per-cylinder trim AutoTune** — a trim table can now be tuned on its own.
  The session finds the trim's cylinder and is corrected from *that
  cylinder's* wideband rather than the engine average, which is the point of
  a per-cylinder trim. The correction is added to the cell's current value
  (a trim is a signed percentage, so the VE rules — multiply by
  measured/target, ignore cells near zero — would break it), and the limits
  come from the range the INI declares for the table.
  - A trim whose cylinder has no sensor of its own is refused, and the
    message names the cylinder and the channel it looked for (Speeduino
    declares eight trims but only `afr` and `afr2`).
  - A trim is only ever the primary table. It was accepted as the secondary
    and then tuned as a VE table; that is now refused with a message.
  - In the picker, trims are labelled, kept out of the secondary slot, and
    never auto-selected. The auto-select was a real hazard: trims match
    `/fuel/i` and sort first, so on an INI whose fuel table is not named
    `ve*` AutoTune opened on a trim.
- **Explore tab in the Data Log Viewer** — histogram with percentiles, an
  X-Y scatter, and a filter over a recorded log. Reads every sample of the
  file. Long logs are sampled for the shape, and the tab says so.

#### Changed

- The TPS calibration menu item's access key moved to one unused elsewhere in
  the Tools menu, in each of the three locales.

#### Fixed

- The Explore tab analyses every sample of the log file rather than the
  thinned copy the viewer plots (`UI_SAMPLE_CAP`). The VE replay still works
  from the viewer's copy and only for `.ltlog` logs.

### 2026-11-20 — Security-audit hygiene (issue #365)

#### Security

- **Cleaned 21 dead entries from `.cargo/audit.toml`** — the 11 stale
  ignores reported in issue #365 (rustls-webpki/quinn-proto advisories
  already patched in `Cargo.lock`; fxhash/unic-* crates no longer present)
  plus 10 more found during verification: RUSTSEC-2024-0411..0420, the
  gtk-rs GTK3 "unmaintained" advisories withdrawn upstream on 2026-08-14
  (the file comment had mislabeled them as an "instant" cluster). Each of
  the 5 remaining ignores (proc-macro-error, glib 0.18, quick-xml 0.38 ×2,
  crossbeam-epoch 0.9.18) still matches a live advisory and now carries an
  accurate reason. Verified by rehearsal: cargo-audit output is identical
  before and after for warnings, and no previously muted advisory resurfaces.
- **wasmtime 49.0.5 → 49.0.7** (workspace floor raised to 49.0.6) — fixes
  RUSTSEC-2026-0566..0573 (WASI unbounded memory growth, panics/aborts,
  GC issues) that had turned the Security Audit CI job red since 2026-11-19.
- **libz-sys 1.1.31 → 1.1.33** (lockfile-only, via libgit2-sys) — fixes
  RUSTSEC-2026-0544 (heap buffer overflow in zlib).

### 2026-11-16 — Windows: migrate installs across the product rename

#### Fixed

- **Windows installs updated from ≤0.1.1 land on a split state**: the
  `productName` rename (`libretune-app` → `LibreTune`) changed every registry
  key and shortcut name the NSIS installer uses, so an in-app update from a
  pre-rename install left the old entry alive — a duplicate Add/Remove item,
  stale `libretune-app` Start-Menu/Desktop shortcuts pointing at an abandoned
  directory, and no new `LibreTune` shortcut (the updater's `/UPDATE` mode
  skips shortcut creation). A new NSIS post-install hook (runs in every mode,
  including silent updates) now creates the correct shortcut and retires the
  legacy shortcuts, registry keys, and install directory. No-op on fresh
  installs. Ships in v0.1.2; existing 0.1.0/0.1.1 users self-heal on update.

### 2026-11-16 — First stable release v0.1.0, product naming, Tools update check

#### Added

- Version badge in the status-bar corner (same source as the About dialog;
  tag builds show their stamped version).
- **Tools → Check for Updates…** opens About, whose update section runs a
  check immediately. Localized (en/hu/pt-BR).

#### Changed

- `productName` is now `LibreTune` (was `libretune-app`): the Windows Start
  Menu shortcut, installer/bundle file names, and the macOS `.app` name now
  read LibreTune. Docs download table updated to match.

#### Fixed

- Release pipeline (first-ever tagged release flushed out four latent bugs):
  Windows artifact collection (backslash `GITHUB_WORKSPACE` broke every glob —
  nightlies had silently shipped Windows portable-EXE only), silent `one()`
  manifest errors, jq pretty-print vs `wc -l` entry count, and missing
  `permissions: contents: write` for release creation.

### 2026-11-08 — Signed in-app updater

#### Added

- In-app updater: one non-blocking check after startup, a toast when a newer
  signed release exists, and **Check for updates** / **Install and restart**
  in Help → About LibreTune. Updates are minisign-verified against a public
  key built into the app; an unverifiable download is refused.
- Tagged releases now emit updater artifacts and `latest.json`; the release
  workflow verifies every signature against the committed public key before
  publishing, and stamps the version from the tag. Maintainer key setup is
  documented in CONTRIBUTING.md → Release Builds.

### 2026-11-02 — AutoTune Y-axis flip, trace line, mid-session table switching (issue #132 follow-ups)

Second pass on the three suggestions from the issue's final field report
(two hours of testing on a dual-table TPS/Alpha-N setup):

- **Y-axis order in AutoTune** — the recommendation grid now honors the same
  global `table_y_axis_bottom` setting as the table editors (suggestion 2:
  "the Y-axis is missing the option to sort in ascending or descending
  order"). Toolbar toggle (ArrowUpDown); rows flip display-only with the
  X-axis header moving to a sticky `<tfoot>`; all cell keys (locks, heatmap,
  current cell, CSV) stay data-space.
- **Trace line in AutoTune** — the grid draws the same visited-cell path the
  fuel tables do (suggestion 3): 3 px line, age-faded dots, halo on the
  current cell. Implemented as **shared primitives** extracted from the
  tab-view TableEditor — `useTableTrail` (append/dedupe/prune + 5 Hz fade
  tick, with cell-identity stabilization), `useTableGridGeometry` (measured
  thead/tfoot/tbody geometry), and `TableTrailOverlay` (the SVG) — so this
  is not a third hand-rolled copy of the drawing code. Toggle (MapPin)
  persists as a view preference; draws whenever live data flows; the grid's
  axis-channel subscription now falls back to canonical `rpm`/`map` when the
  INI declares none (parity with the editors — previously nothing
  highlighted at all on such INIs).
- **Mid-session table switching** — the Primary/Secondary/Load Source
  selectors are no longer locked while a session runs (suggestion 1's
  remaining pain: switching demanded a stop/start, and `AutoTuneState::start`
  clears accumulated recommendations, so both tables' tuning progress was
  silently discarded). `start_autotune` now keeps the recommendations of any
  slot whose table **and** bins did not change (`same_slot` + prev-config
  snapshot); stop/start still clears. A table leaving the session with unsent
  recommendations raises a Send & Switch / Discard & Switch / Cancel dialog
  first. `get_autotune_status` exposes the session's resolved load source so
  the dropdown can sync after backend-side Alpha-N detection (Speeduino's
  `algorithm` constant) on re-attach or restart. Primary changes also reset
  the manual load-source choice so detection re-runs for the new table.
- Tests: 10 new frontend tests (trail overlay + toggle, Y flip render +
  persistence, re-attach re-configure, switch guard dialog) and 5 Rust tests
  (`same_slot` cases + restart preservation through the new
  `start_autotune_inner`, split out of the command following the
  `stop_autotune_inner` pattern).
- Docs: usage guide gains the trace line, Y-axis order, and mid-session
  switching sections; manual synced.

### 2026-10-30 — Nightly build fix: Tauri crate/npm version realignment + PR-time drift guard (issue #345)

The Oct 24 nightly failed on all three platforms ~1s into `tauri build`:
PR #343's package-lock regeneration ("npm audit to 0") floated the
`@tauri-apps/*` npm packages forward inside their `^` ranges while
`Cargo.lock` kept the older Rust crates, and the CLI's major/minor
consistency check refused the mixed set. No PR-time CI job runs
`tauri build`, so only the nightly caught it.

#### Fixed

- Realigned `Cargo.lock` with `package-lock.json` so all crate/npm pairs
  share a major.minor release: `tauri` 2.10.2 → 2.12.4 (wry 0.57, tao 0.37),
  `tauri-plugin-dialog` 2.6.0 → 2.8.3, `tauri-plugin-opener` 2.5.3 → 2.7.2
  (`tauri-plugin-fs` floated to 2.7.1 as a resolution side effect; it has no
  npm counterpart so it is not part of the check). Verified:
  `cargo check/clippy --workspace` clean, `cargo test --workspace` green,
  `tauri build` passes the version gate and compiles, `cargo audit`
  unchanged versus main (the 8 current advisories pre-date this change).

#### Added

- `npm run check:tauri-sync` (`scripts/check-tauri-version-sync.mjs`):
  compares the `tauri*` crate versions in `Cargo.lock` against the
  `@tauri-apps/*` package versions in `package-lock.json` and fails with
  re-alignment instructions on any major.minor drift. Wired into the CI
  `frontend` job and the nightly gate so this class of breakage is caught
  at PR time instead of the next nightly.

### 2026-10-22 — INI fidelity pass: displayOnlyField, power-cycle badges, dialog help links, 3D/curve metadata

A coverage audit against the 687-file reference corpus (speeduino, rusEFI,
FOME, epicECU, MS2/MS3/MShift) quantified what the parser silently dropped
or parsed-but-never-used. This pass closes the small, high-frequency gaps;
deferred items are listed at the end.

#### Added

- **`displayOnlyField`** (`DialogComponent::DisplayOnlyField` + parser arm +
  `DisplayOnlyField.tsx`): read-only rows from
  `displayOnlyField = [!|#]"Label" [, name] [, {vis}] [, {enable}]`. With a
  constant it shows the current value (the option TEXT for `bits`, e.g. the
  configured pin; number+units for scalars); without one (`blankfield`) it is
  a condition-gated text line with the usual `#`/`!` header/note styling.
  Restores speeduino's I/O summary rows, CAN source status lines, and MCU
  warnings (263 lines across 4 corpus files previously invisible).
- **Power-cycle badges**: constants listed in `[ConstantsExtensions]
  requiresPowerCycle` (38,376 lines in 686/687 corpus files!) now flow
  through `get_constant` as `requires_power_cycle` and render a
  "power cycle" badge next to the label in every dialog field type
  (Field/Checkbox/Slider/DisplayOnlyField), so users know a change only
  applies after an ECU restart.
- **Dialog `topicHelp`** (`DialogDefinition.topic_help` + parser arm): an
  indented `topicHelp = "https://…"` inside a dialog now renders an
  external-link button in the dialog header.
- **`[TableEditor] gridOrient / upDownLabel`**: parsed into
  `TableDefinition.grid_orient: (f32,f32,f32)` and
  `up_label`/`down_label` (the old never-populated `up_color`/`down_color:
  Option<u8>`-typed fields were renamed/retyped). Data is captured for the
  3D view; renderer wiring is future work.
- **`[CurveEditor] lineLabel`**: repeated legend labels captured into
  `CurveDefinition.line_labels` (14,679 lines in 683/687 corpus files).

#### Notes

- `menuDialog = main` (709 lines, all files) is intentionally ignored — it
  positions menus in TunerStudio's main window chrome, which has no
  LibreTune equivalent.
- Deferred (bigger efforts, tracked separately): real `liveGraph` rendering
  (currently a labeled placeholder), stateful expression functions
  (`smoothBasic`/`pastValue`/`maxValue` in LoggerDefinition calc fields),
  FrontPage indicator rows.

### 2026-10-22 — INI `slider` dialog directives render as range controls

Follow-up to the checkbox fix (issue #338): the `slider` directive was
likewise silently dropped by the parser, so settings exposed only through
sliders were invisible and uneditable — e.g. every analog-sensor filter in
speeduino's `sensorFilters` dialog, the flex-sensor filter, battery-voltage
offset, boost-control sensitivity, and the VVT angle filter.

#### Added

- **`DialogComponent::Slider`** (`crates/libretune-core/src/ini/types.rs`)
  with `label`, `name`, `orientation`, `visibility_condition`,
  `enabled_condition`.
- **Parser arm** for `slider = "Label", name, [horizontal|vertical],
  [{visibility}, {enable}]` — the orientation token is case-insensitive and
  captured lowercased; unrecognized bare tokens are ignored leniently.
- **Frontend rendering** (`SliderField.tsx`, wired via
  `DialogComponentRenderer`/`DialogFieldWrapper`): a range control bounded
  by the constant's own min/max with a step from its `digits` precision, and
  a live value readout with units. Dragging updates the display only — the
  write is committed on release (pointer/key up, blur) so a drag can't spam
  the ECU with serial writes. The INI orientation token is captured for
  fidelity but the control renders horizontally regardless (vertical sliders
  don't fit the dialog row grid).
- **Search index**: slider labels and constant names are searchable
  (`commands/menu.rs`).

#### Tests

- `tests/ini_parsing.rs`: the real speeduino forms (orientation + condition,
  case-insensitive orientation, dual conditions, bare form).
- `DialogRenderer.test.tsx`: bounds/readout rendering, drag-then-commit
  write timing (exactly one `update_constant` per drag), no write when
  released at the original position, enable-condition disabling.

### 2026-10-22 — INI `checkbox` dialog directives render as checkboxes (issue #338)

`checkbox = ...` lines inside `[UserDefined]` dialogs were silently dropped
by the parser (no directive arm, no enum variant), so a dialog like

```ini
dialog = moreIgnitionOptions2, ""
    field = "Use Prediction", use_prediction
    checkbox = "Use Prediction", use_prediction, { !use_prediction }
    checkbox = "Don't use Prediction", use_prediction, flipValue, { use_prediction }
```

rendered only the surviving `field =` line — and because two-option `bits`
constants deliberately render as dropdowns, the settings showed as selectors
instead of checkboxes. The `subMenu` entry point in the report was a red
herring; the directive was missing from the model entirely.

#### Added

- **`DialogComponent::Checkbox`** (`crates/libretune-core/src/ini/types.rs`)
  with `label`, `name`, `flip_value`, `visibility_condition`,
  `enabled_condition`.
- **Parser arm** (`parse_user_defined_entry` in
  `crates/libretune-core/src/ini/parser.rs`) for
  `checkbox = "Label", name, [flipValue], [{visibility}, {enable}]` — a bare
  case-insensitive `flipValue` token sets `flip_value`; brace conditions
  follow the `field` convention (two braces = visibility+enable, a single
  brace = enable-only, i.e. greyed out not hidden).
- **Frontend rendering** (`CheckboxField.tsx`, wired via
  `DialogComponentRenderer`/`DialogFieldWrapper` in `PanelComponents.tsx`):
  a real `<input type="checkbox">` — checked ⇄ non-zero (inverted by
  `flipValue`), writing 1/0 through `update_constant`. The previously dead
  checkbox CSS (`.settings-field--checkbox` etc.) is now used. Sibling
  checkboxes bound to the same constant stay in step via the tab shell's
  optimistic context update (pending-local override hands off to `context`
  once it catches up), so the report's dual-checkbox "radio" pattern works:
  toggling one flips the other and re-evaluates both enable conditions.
- **Search index**: checkbox labels and constant names are searchable
  (`commands/menu.rs`).

#### Tests

- `tests/ini_parsing.rs`: the report's exact snippet plus minimal and
  dual-condition forms.
- `DialogRenderer.test.tsx`: render, toggle-write semantics, `flipValue`
  inversion, enable-condition disabling, and the dual-checkbox sibling-sync
  scenario.

### 2026-10-02 — Curve Editor honors INI `digits` precision (issue #331)

The Curve Editor ignored the `digits` column of the underlying `[Constants]`
and always rendered 2 decimals, so a `digits = 3` calibration (e.g. ADC volts
at 0.001 resolution) showed `1.23` instead of `1.234` — and the edit box
prefilled the truncated value, silently quantizing the tune on save.

#### Fixed

- **Backend** (`commands/curve_ops.rs`, `commands/tune_mismatch_view.rs`):
  `CurveData` now carries `x_digits`/`y_digits` from `Constant.digits`
  (parsing itself was already correct).
- **Frontend** (`CurveEditor.tsx`, `types/app.ts`, `PopOutWindow.tsx`):
  table cells, edit prefill, and axis labels format with the per-axis digits,
  falling back to 2 decimals for payloads from an older backend.
- **Tests**: INI reproducer-line parse test plus `CurveEditor.digits.test.tsx`
  (render precision, legacy fallback, edit prefill).

### 2026-08-31 — Local MCP server (read-only)

Ported OpenTune's MCP server onto LibreTune's agent tooling. External MCP
clients (Claude Code, Claude Desktop, …) can now read the loaded tune with
the same eight deterministic tools the in-app assistant uses.

#### Added

- **MCP server** (`crates/libretune-app/src-tauri/src/mcp/`): loopback HTTP
  transport (rmcp 2.2 + axum 0.8) exposing `list_tables`, `read_table`,
  `read_constant`, `list_features`, `summarize_tune_context`,
  `tune_health_check`, `get_realtime_snapshot`, and `query_datalog`.
  Dispatched through the existing `LiveReadExecutor`, so the external and
  in-app tool surfaces cannot drift apart.
- **Settings UI**: *AI Assistant → MCP server (local)* — enable toggle with
  live status, port field, token show/regenerate, and a ready-to-copy
  `claude mcp add` command. These controls apply immediately rather than on
  OK, because each binds or releases a socket.
- **Documentation**: `docs/src/features/mcp-server.md`, linked from the AI
  Assistant page and synced into the in-app manual.

#### Security

- Binds `127.0.0.1` only; never `0.0.0.0`.
- Bearer token required on every request, compared in constant time.
- rmcp's Host **and** Origin allow-lists pinned to loopback forms — the
  library's Origin default is an empty list, which skips validation entirely.
- Per-install token stored in its own `mcp-token` file (mode 0600 on unix),
  never in `settings.json` and never logged. Regenerating restarts a running
  server on the same port so the old token stops working at once.
- No write surface: the assistant's `propose_*` tools are withheld from
  `tools/list` *and* refused when called by name.

Off by default. Propose-over-MCP is deliberately deferred — a proposal needs
the in-app review queue to mean anything.

### 2026-08-28 — AutoTune second-table picker & table trace line (issue #132 follow-ups)

Two reports from the issue #132 thread after the Aug 20 fixes: a
dual-table user could no longer select the second VE table in AutoTune,
and the live trace line was missing (tab-view tables) or too faint
(dialog-view tables) to locate the active cell.

#### Fixed
- **Second VE table back in the AutoTune pickers** — `infer_table_roles`
  now extends a role to numbered siblings of the `[VeAnalyze]`-labelled
  table (`veTable1Tbl` → `veTable2Tbl`, likewise for AFR targets).
  `[VeAnalyze]` names exactly one table because the analyzer runs one at
  a time, so `veTable2Tbl` fell through to `Other`, the fuel-tune guard
  refused it, and both table pickers (which list only guard-approved
  tables) stopped offering it — an empty dropdown reads exactly like a
  broken one. The sibling rule is prefix + digits + suffix with the
  digits differing, so `veTableMafTbl` (no number) and cross-family
  names stay unlabelled. The guard itself is unchanged and remains
  authoritative for both the picker list and `start_autotune`.
- **Secondary table selector empty state** — with a single tunable
  table the secondary select echoed the primary (`|| tables[0]`
  fallback) and looked dead; it now shows a disabled "No other fuel
  tables" placeholder.

#### Added
- **Trace line in the tab-view table editor** — `tuner-ui/TableEditor`
  (spark tables, the 3D-map menu entries) previously had no line at
  all, only per-cell fills: "no indication of the current position"
  (issue #132). It now draws the same SVG trail the dialog-embedded
  editor has — 3 px stroke, 4 px dots, age-faded per segment, halo +
  solid dot on the current cell — positioned over measured grid
  geometry (ResizeObserver), layered under the sticky axis headers, and
  orientation-aware for `yAxisBottom`.
- **Current-cell highlight in AutoTune** — the `current` cell pulse
  existed in CSS but `currentCell` was dead state (setter never
  called). It is now derived from the table's own axis channels via the
  realtime store (`useChannels`, nearest-bin).
- **rpm/map channel fallback in the tab view** — an INI that declares
  no axis output channels previously showed no cursor at all (silent
  bail-out); the tab view now falls back to the canonical `rpm`/`map`
  channels exactly like the dialog editor, and Follow Mode is no
  longer disabled in that case.

#### Changed
- **Trail visibility in the dialog-embedded editor** — `TableGrid`'s
  trail bumped from 2 px stroke / 3 px dots to 3 px / 4 px with round
  joins and caps, plus a halo + solid dot on the newest point ("the
  line is too small to identify which cell is active", issue #132).

### 2026-08-26 — AI Assistant: the apply path made real, analyst tools, trust & traceability, UX

Four-phase enhancement of the bring-your-own-LLM assistant. The headline
fix: **approved proposals previously never reached the tune** —
`agent_apply_proposals` only validated and flagged `tune_modified`; nothing
wrote values (no frontend fallback either). The safety model is unchanged
and strictly strengthened: everything below adds validation, traceability,
or gating; nothing widens what the model can do.

#### Fixed
- **Apply path** — `agent_apply_proposals` now applies validated actions:
  table edits / bulk ops are coalesced per table into one read-modify-write
  through `update_table_z_values_internal` (the exact path the table editors
  use — cache + tune mirror + ECU RAM write, no burn), constants go through
  `update_constant_internal` (which runs the pin-conflict guard for bits
  constants). A table group fails as a unit; partial grids are never
  written. Pure grid application lives in core `agent::apply`
  (`apply_table_actions_to_grid`, unit-tested; converts the model's `(x,y)`
  cell convention to `table_ops`' `(row,col)`).
- **The two dead read tools** — `summarize_tune_context` and
  `tune_health_check` were in the catalogue but unhandled by
  `LiveReadExecutor` (the model got "no executor available"). Both now run
  against the live grid + AutoTune session recommendations (per-table
  matched, primary vs configured secondary), with the live operating point
  (RPM / load / AFR + located cell) from a realtime poll. 2D tables skip
  the anomaly/prediction engines instead of feeding them the placeholder
  axis.

#### Added
- **Capability tier enforcement** — `ai_capability_tier` was stored but
  gated nothing. New `CapabilityTier` in core (`read` ⊂ `tune` ⊂ `config`):
  `catalogue_for_tier` filters the tools attached to every request AND
  `map_tool_call` hard-rejects out-of-tier propose calls (defense in depth
  against hallucinated tool calls). Unknown settings values collapse to
  read-only. Settings copy now documents the cumulative semantics.
- **`get_realtime_snapshot` read tool** — one-shot ECU poll (factored
  `realtime_snapshot_internal`, shared with the command), curated to
  tuning-relevant channels (canonical names first, substring matches after,
  capped at 24 entries).
- **`query_datalog` read tool** — summary stats (min/max/mean/last, ≤50
  channels) or tail rows (≤50 rows × ≤12 cols) over a saved project datalog
  or the in-memory session; bounded to control token cost. Unknown log
  names return the available list (self-healing retry). New `read_csv` in
  core `datalog::format` handles the streaming format and the manual-save
  `Time (ms)` format, BOMs, and malformed rows (tests included);
  `datalog::format` is now a public module.
- **Pin-conflict warnings on proposals** — constant proposals are
  post-processed in `agent_send_message` via `pin_conflict_warning` (a
  non-blocking variant of `deny_if_pin_conflict`); conflicts surface as
  validation warnings in the review queue instead of silently passing.
- **Batch drift warnings** — the apply path warns (does not block) when the
  accepted cell edits for a table shift the edited cells' mean by >10%:
  individually-bounded edits can still walk a whole table. New
  `ApplyProposalsResponse { results, batch_warnings, restore_point,
  auto_committed, suggest_commit }`; ProposalQueue shows batch warnings.
- **Unit-aware reads** — the frontend passes its display-unit preferences
  (localStorage) per request; `read_constant` converts temperature /
  pressure / AFR values and min/max to the user's units (original preserved
  as `original_value`).
- **Pre-apply restore point** — a restore point is created (factored
  `create_restore_point_internal`) before any write, so every AI apply is a
  one-click rollback; the filename is returned and shown to the user.
- **Git traceability** — per `auto_commit_on_save`: `"always"` saves the
  tune (factored `save_tune_to_project_internal`) and commits via the new
  `commit_project_state` (skips silently when the project has no repo —
  never auto-initializes one); `"ask"` returns a prepared commit message
  (`AI assistant: N changes (table:x ×n, …)`) for the UI to offer after
  the user saves.
- **API key → OS keychain** — new `ai_keychain` module (keyring crate;
  Windows Credential Manager / macOS Keychain / Linux Secret Service).
  Plaintext keys migrate to the keychain on first load; saves blank the
  file copy when the keychain holds the key; clearing the key deletes it.
  Graceful plaintext fallback when no keychain backend exists (headless
  Linux, locked sessions) — the assistant never breaks.
- **`agent:progress` events** — new `TurnObserver` trait in core
  (`run_turn_observed`); the command layer emits thinking / reading_tool /
  done, and the chat's pending bubble shows live "reading veTable1…"
  activity through multi-second read rounds.
- **"Ask AI" table button** — table editors' toolbar emits `agent:ask`
  with table/title/axes/selection; App opens the panel, which injects the
  context into the next turn's system prompt and pre-fills the input.
- **Token usage display** — per-turn `Proposal.usage` accumulated per chat
  and shown in the panel header (resets on chat switch).
- **Provider presets** — Settings gains a preset picker (OpenAI / Anthropic
  / Google / **Ollama local** / **LM Studio local**) that sets provider +
  base URL + suggested model; local presets carry an explicit
  data-stays-on-this-machine note.

#### Changed
- `OrchestratorInputs` gains `capability_tier` (default: read-only);
  `run_turn` delegates to `run_turn_observed` (observer optional).
- `LiveReadExecutor` handles all 8 read tools; `is_read_tool` moved to
  core `agent::tools` (shared by orchestrator + tier checks).
- `Settings` derives `Clone` (keychain blank-on-write needs a copy).

### 2026-08-26 — Online INI listing cache: instant dialog, manual refresh, background TTL refresh

Follow-up to the online-sources work above: the multi-source listing scan
(rusEFI + epicEFI walks are the slow part, ~8–30 s) no longer runs on every
dialog open.

#### Added
- **Persisted listing cache** — the full listing is saved to
  `<app_data>/online_ini_cache.json` after each successful scan and loaded on
  the next session, so the "Search for INI Online" dialog opens instantly with
  the previous results.
- **"Listing last updated" display** — the dialog shows when the cached
  listing was last refreshed from the network (RFC 3339 timestamp,
  locale-formatted).
- **Manual Refresh button** — `refresh_online_inis` command forces a network
  re-scan bypassing the TTL; the button shows a spinning icon while running
  and an amber notice ("Refresh failed — showing the cached listing") when
  the network fails but a cache exists.
- **Background TTL refresh** — `refresh_online_inis_if_stale` is polled every
  30 minutes from the app; it is a no-op while the cache is fresh and refreshes
  automatically once the 24 h TTL expires (`ONLINE_INI_CACHE_TTL_SECS`). Daily
  matches the fastest upstream (rusEFI/epicEFI publish daily bundles), so new
  firmware stays discoverable without a manual refresh.
- Cache tests: save/load roundtrip (incl. corrupt-file and version-guard
  cases), staleness by age, plus a live refresh→persist→reload test.

#### Changed
- **Refresh is non-clobbering** — the new listing is built off to the side and
  only swapped in when at least one source responded; a total network failure
  keeps the previous cache and timestamp instead of wiping it (offline-safe).
  A partial failure (e.g. one of four sources down) keeps the other sources'
  results and logs a warning.
- **`search_online_inis` response extended** — now returns
  `{ entries, last_updated, refreshed }` instead of a bare entry array; the
  signature-mismatch dialog and connect wizard call sites updated.
- First-load message now reads "Searching online repositories, please wait…".

### 2026-08-26 — Online INI sources: official rusEFI/epicEFI bundle servers, Speeduino releases

First slice of #181's coverage gap: the online INI repository now downloads
from each platform's *official* definition source instead of only GitHub
directory listings, and the auto-search can actually find matches.

#### Added
- **epicEFI online INI source** — `content.epicefi.com/firmware/ini/`, a
  rusEFI white-label publishing the same
  `{branch}/{year}/{month}/{day}/{board}/{hash}.ini` bundle layout. New
  `IniSource::EpicEFI`, wired through `download_ini` and the browse dialog.
- **rusEFI/epicEFI direct signature→URL resolution** — a `rusEFI`-style
  signature (`rusEFI master.2026.08.26.proteus_f4.1739931529`) encodes the
  exact bundle path, so `search(Some(sig))` now derives the INI URL directly
  (new `BundleSignature` parser, same format rusEFI's own console uses) and
  verifies it with a HEAD probe. Works for *any* published firmware, not just
  the newest day.
- **Speeduino release INIs** — the `.ini` asset attached to each tagged
  firmware release (e.g. `202501.7`) is now listed alongside the
  master-tracking `reference/speeduino.ini`, so released firmware gets its
  matching definition.
- **Apache autoindex browse walk** — signature-less search walks each
  autoindex server down to the newest day and lists every board's INI
  (concurrently, semaphore-capped at 8) so the "Search for INI Online"
  dialog shows real, per-board definitions for rusEFI and epicEFI.
- Live-network tests (ignored by default) for the bundle-URL derivation and
  the full-source browse walk.

#### Changed
- **rusEFI source moved from GitHub fragments to the official bundle server**
  (`rusefi.com/online/ini/rusefi/`) — the old GitHub `contents/firmware/
  tunerstudio` listing only exposed fragment INIs (`gauge_declarations.ini`,
  `top_level_menu.ini`, …) that are not loadable definitions.
- **FOME source now points at `firmware/tunerstudio/generated/`** — the
  per-board generated INIs (`fome_proteus_f4.ini`, …) instead of the
  fragment-only parent directory.
- **Online signature matching rebuilt** — entries used to carry no signature
  and required the file *name* to contain the full ECU signature verbatim, so
  the mismatch auto-search could never match anything real. Entries now carry
  reconstructed signatures (bundle paths, release tags) and match when every
  file-name identity token (board, hash, version) appears in the ECU
  signature's tokens.
- Unit tests updated for the new endpoint structure; new tests cover
  `BundleSignature` parsing/URL derivation, autoindex HTML link parsing, URL
  joining, and token-based entry matching.

#### Not yet covered
- MegaSquirt MS2/MS3: AMP's firmware page is a Shopify portal with no
  scrapeable direct-download listing (and MS firmware ships as zips); needs a
  manual URL inventory or zip extraction support.

### 2026-08-23 — Dashboard performance & readability (issue #82)

The dashboard redraw path was reworked around the three complaints in issue
#82: extreme CPU load on battery, jumping value text when digit count or sign
changes, and line graphs that look like an audio waveform at high stream
rates.

#### Added
- **Configurable gauge refresh rate** — Settings → General → Dashboard →
  "Gauge refresh rate" (10/15/20/25/30 Hz, default 30). Gauge redraw timers
  are phase-staggered (16 slots, deterministic per channel) so a dashboard
  full of gauges no longer piles all canvas work onto the same frame.
- **Transient spike highlight** — when the raw channel value deviates from
  the EMA-smoothed display value by more than 15% of the gauge range, digital
  readouts flash the value in the critical color (~400 ms) and line graphs
  draw a colored dot at the raw sample position, so short problem pulses stay
  visible despite smoothing (the issue's "peak detect" ask).
- **Right-align gauge values setting** (opt-in, default off) — digital/bar
  gauges anchor value text to a fixed right edge; dial gauges pad values to a
  fixed monospace width (`steadyValueText`), so number of characters changing
  no longer shifts glyphs.

#### Changed
- **Value smoothing is now a time-constant EMA** (`components/gauges/ema.ts`,
  τ=120 ms) instead of a per-frame lerp factor, so motion converges
  identically at any refresh rate (the old lerp converged ~6× slower at
  10 fps than at 60 fps).
- **LineGraph renders the EMA of the history buffer** rather than raw
  samples, eliminating the noisy "audio wave" look.

#### Fixed
- **`pub mod tooth_logger;` restored** in `commands/mod.rs` — the PR #247
  merge dropped the declaration, leaving `main` not compiling
  (`commands::tooth_logger::*` references in `lib.rs`).

#### Notes
- No `.dash` format changes: refresh/smoothing settings are app-global, not
  per-gauge, so TunerStudio dashboard files round-trip unchanged.

### 2026-08-21 — Fix: open-table render storm with live data (freeze on open)

Opening the fuel table with a live stream froze the window (issue #132): the
grid re-rendered at up to ~40 Hz and every one of the 256 cells re-derived
the whole-grid min/max (flattened twice per cell, since `data.min`/`max` are
never populated) plus regex color parsing per call — enough allocation and
CPU to saturate the WebView main thread. Merely opening a table also paid an
unfiltered ~100 ms string-context build server-side.

#### Fixed
- **Z min/max computed once per data change** (`tuner-ui/TableEditor.tsx`):
  new `zBounds` memo replaces the per-cell `Math.min(...zValues.flat())` /
  `Math.max(...)` scans; each cell's color is now derived once instead of
  twice (background + contrast text both called `getValueColor`).
- **Live-position identity stabilized.** The raw position memo produced a
  fresh `{row, col}` object on every realtime tick, so the history-trail
  effect re-fired per tick and queued a second render even when the cursor
  stayed in the same cell — the render amplifier behind the storm.
- **Trail state no longer churns.** The trail-append and cleanup paths return
  the previous array when nothing changed (the old code always allocated a
  new filtered array, forcing a re-render every 200 ms tick).
- **Trail fade driven by a ~5 Hz tick that only runs while trail entries
  exist**, instead of accidental re-renders.
- **Per-cell trail lookup is a Map** built once per trail change instead of
  `Array.find` per cell per render. Behavioral fix included: a re-entered
  cell (A→B→A) now fades from its *newest* visit — `find()` returned the
  oldest duplicate entry and showed a freshly re-entered cell as faded.
- **Same fixes in the dialog-embedded grid** (`tables/TableGrid.tsx`
  `getCellColor`): `zBounds` memo replaces per-cell whole-grid scans.
- **`get_table_data` builds a filtered string context.** Only the two
  axis-label display strings are evaluated, so `build_string_context_filtered`
  is used with their referenced identifiers instead of the unfiltered
  ~100 ms build (which also held the definition/tune/project locks), making
  table-open visibly snappier against a live ECU.

#### Tests
- New `TableEditor.trail.test.tsx` regression tests, verified failing against
  the pre-fix code: (1) a re-entered cell fades from its newest visit, and
  (2) same-cell realtime ticks no longer queue an extra render.

### 2026-08-21 — Alpha-N / ITB: Control Algorithm field, AutoTune auto-detect, rejection indicator

Closes the remaining gaps from #132 (the PR #162 follow-up): an ITB/Alpha-N
user could not select the fuel algorithm anywhere, AutoTune could not
auto-detect a TPS load source on Speeduino, changing the algorithm did not
re-scale the load axis, and a filter-rejected session was indistinguishable
from a broken one.

#### Added
- **Control Algorithm selector in Engine Constants.** The Speeduino `algorithm`
  constant (MAP / TPS / IMAP-EMAP) is carried by TunerStudio's built-in
  `std_injection` panel and never declared as an INI dialog field, so it was
  unreachable in LibreTune's entire UI. `EcuDefinition::std_panel_definition`
  now synthesizes it first (plus `twoStroke` / `engineType`, which the INI
  also never declares), rendered as a dropdown; MS2/MS3 (Alpha-N = 1 there
  too) gain it for free via the existing per-INI candidate skipping.
- **Changing the fuel algorithm now re-scales load axes immediately.**
  `update_constant` re-runs the expression-scale resolution when the edited
  constant feeds a scale/translate expression — directly or through an
  output-channel helper (`algorithm` → `fuelLoadRes` → the VE load-axis
  scale, detected by the new `EcuDefinition::constant_feeds_dynamic_scale`).
  When scales actually change, `tune:loaded` ("scales-resolved") refreshes
  open tables and dialogs. Previously the axis kept the old factor until the
  next full sync.
- **AutoTune auto-detects TPS load on Speeduino.** The VE load-axis channel is
  named `fuelLoad` regardless of fuel algorithm, so PR #162's channel-name
  detection could never fire. `start_autotune` (and the AutoTune view's
  auto-detect) now fall back to the `algorithm` constant: 1 = TPS/Alpha-N
  selects the throttle load source. A manual choice in the dropdown is never
  overridden (new `manualLoadSourceRef` guard on both detection effects).
- **Rejection indicator.** `AutoTuneState` counts rejected samples per filter
  reason; `get_autotune_status` exposes accepted/rejected tallies and the
  AutoTune header shows them while running (warning-styled when nothing gets
  through, hover for the full tally). A session that accepts everything no
  longer looks identical to one whose filters discard every sample.

#### Changed
- **`max_tps_rate` default 10 → 50 %/s** (core + AutoTune view). Individual
  throttle bodies snap far faster than 10 %/s, so the old default rejected
  nearly every sample on Alpha-N cars and AutoTune looked dead. Genuine accel
  transients are still caught by `exclude_accel_enrich`. Existing persisted
  settings keep their stored value.
### 2026-08-20 — Dialog fidelity pass, `.table` file IO, pin-lint gating & AutoTune sample integrity

#### Added
- **Per-table `.table` file import/export (TunerStudio-compatible)** — the
  single-table "Save Table to File" / "Load Table from File" workflow, next to
  CSV (whole-tune) IO. New core reader/writer `crates/libretune-core/src/table_file.rs`
  for the `<tableData>` XML format (verified against real TunerStudio-exported
  files), plus `export_table_to_file` / `import_table_from_file` commands
  (`commands/table_file_io.rs`) and toolbar buttons in both table editors.
  Import requires the file's dimensions to match the table's current size
  exactly — unlike TunerStudio it does not silently resample a mismatched
  grid onto the table's axes.
- **Online INI search runs automatically on signature mismatch** — the
  Signature Mismatch dialog now kicks off the online search (Speeduino /
  rusEFI / FOME sources) as soon as a mismatch is reported, keyed off the ECU
  signature so it re-runs per mismatch, and jumps straight to the online tab
  when there is no local match to show. Only the *search* is automated —
  applying an INI still requires an explicit Download click.
- **AFR Delay Test (Tools → AFR Delay Test…)** — automated exhaust
  transport-delay measurement (shipped Aug 6, hardened in this pass; see
  Fixed below). Steps fuel through `wueRates[9]`, overlays the sampled
  pulse/AFR traces, and reports the measured delay so it can be entered as
  AutoTune's `lambda_delay_ms`. Runs until stopped so a whole drive fills
  the RPM/load map.
- **INI `xAxis` layout hint respected for top-level panels** — dialog
  panels carrying the INI's xAxis layout hint now lay their field grid out
  accordingly instead of ignoring it.

#### Fixed
- **AutoTune dropped a third to a half of all samples in strict mode** — the
  delayed-sample match window was a fixed 50 ms while real hardware samples
  every 111–200 ms (single-shot reads contend with the realtime poll for the
  connection lock), so good matches were rejected. The tolerance now follows
  the stream's measured cadence (0.6× the mean sample gap, floored at the
  historical 50 ms). This was the "AutoTune runs but recommendations never
  accumulate" symptom.
- **Overrun fuel-cut and railed wideband readings polluted AutoTune** —
  samples taken during fuel cut (injectors off, wideband pinned lean) asked
  for maximum enrichment in exactly the low-load cells every lift passes
  through; readings below ~10 or above ~19.5 AFR are a sensor at a stop, not
  a mixture. Both are now excluded, with named `rejection_reason`s in the
  diagnostic log. `VEDataPoint::default()` now uses 14.7 rather than a
  physically impossible 0.0 AFR.
- **AFR delay test measured the leading edge, not the delay** — a step
  response is the cumulative distribution of transit times, so its
  half-height is the *median* transit (the transport delay); the leading
  edge is just the fastest path through the manifold and sits in the noise
  (median 268 ms scattering 8–2117 ms vs. 435 ms ± 30 ms IQR for
  half-excursion on the same 80 steps). `detect_delay` now reports the
  half-excursion crossing, keeps the old figure as `leading_edge_ms`,
  rejects unsettled traces (`ResponseNotSettled`) with a "hold longer than
  N ms" hint, samples the settle window so recovery traces are drawn, and
  guards against concurrent runs (a second start mid-step previously read
  the enriched value as its baseline and could leave the engine rich in RAM).
- **Pin lint: a switched-off feature no longer claims its pin** — the
  pre-burn conflict scan counted every pin selector in the INI, enabled or
  not, so a bone-stock Speeduino tune raised an eight-line conflict warning
  on every burn (sixteen Auxin selectors on two analog pins, knock_pin on
  ignBypassPin with detection off, …). A pin field whose INI enable
  condition evaluates false now drops out of the scan and out of the
  assignment-denial check; unparseable conditions stay in the scan (a missed
  conflict is worse than a spurious one). Also: `'Board Default'` is not a
  pin, and loading a tune is no longer blocked by pin lint. Both behaviours
  are pinned by tests.
- **Dialog fields with only an enable condition were hidden instead of
  disabled**, command-button and indicatorPanel labels showed raw
  `{expression}` text instead of the evaluated result, dynamic units showed
  the raw expression, `indicatorPanel` without an explicit `columns` count
  was dropped entirely, indicator tiles overflowed their text, and the
  two-column field grid inside `xAxis` rows collapsed into one column — all
  fixed to match TunerStudio rendering.
- **Sidebar now highlights the currently open item** in the project tree.
- **Table editor**: the Interpolate shortcut (`/`) no longer steals focus
  to the search box; Y-axis bin labels are no longer hidden on tables with
  more than 12 rows.
- **Dashboard drag-and-drop works in the Tauri webview** — Tauri's native
  drag-drop handler was swallowing the HTML5 DnD events the gauge designer
  relies on; it is now disabled for the webview.
- **HotkeyEditor infinite re-render loop** in the Settings dialog (PR #230,
  with a new regression test).
- **INI parser**: expression-valued `scale`/`translate` are now resolved
  instead of silently falling back to 1.0; the two `DEFAULT_SYMBOLS` parser
  tests are serialized (they shared a process-global symbol table and
  flaked under parallel execution).

#### Changed
- **CI modernized** — the flaky legacy pipelines were replaced with a lean
  gated flow: reusable composite actions
  (`.github/actions/setup-rust`, `setup-linux-deps`,
  `collect-tauri-artifacts`) shared across `ci.yml` / `nightly.yml` /
  `release.yml`, plus a new `.cargo/audit.toml` gating `cargo audit`.

### 2026-08-18 — Spark generator: combustion chamber & boost (psi)

#### Added
- The ignition generator now also accounts for **combustion chamber design**
  (open chamber / 2-valve quench / multi-valve swirl) via the new
  `EngineSpec::combustion_chamber`, folded into `max_spark_advance` (slower
  burn → more advance). The Generate dialog exposes it for ignition tables.
- Boost is now entered as **gauge psi** in the Generate dialog (converted to
  absolute kPa internally), matching TunerStudio's spark generator inputs.

### 2026-08-17 — Per-table generator ("Generate…" in the table editor)

#### Added
- **Generate a single table from engine specs, TunerStudio-style.** The base-map
  generators (VE / ignition / AFR) were previously reachable only through the
  one-shot base-map wizard. The table editor's right-click menu now offers a
  **"Generate <VE / Ignition / AFR Target> Table…"** action for those tables,
  which seeds the open table over its **current axes** and applies the result as
  a single undoable edit (nothing is burned to the ECU automatically).
  - New Tauri command `generate_table_values(table_name, rpm_bins, load_bins, …engine spec)`
    (`crates/libretune-app/src-tauri/src/commands/generate_table.rs`). It
    classifies the table by its INI-derived `TableRole` and falls back to the
    same name lists `apply_base_map` uses, then calls the existing
    `generate_ve_table` / `generate_ignition_table` / `generate_afr_table`
    core generators. Returns `{ table_type, z_values }`.
  - New frontend: `GenerateTableDialog` (compact engine-spec form) and a
    `classifyGeneratableTable` helper (`utils/tableGenerator.ts`) that gates the
    menu affordance. The context menu shows the action only for VE/ignition/AFR
    tables.
  - Tests: Rust unit tests for the name/role classifiers, and vitest coverage
    for `classifyGeneratableTable` / `generatableTableLabel`.
### 2026-08-17 — Table "Interpolate" NaN fix on single-row/column selections

#### Fixed
- **`Interpolate` (bilinear, the `/` key) corrupted a whole row or column with
  `NaN`** — `interpolate_cells` computed the blend ratio as
  `(y - min_y) / (max_y - min_y)`. When the selection was a single row or a
  single column that denominator is `0`, and Rust evaluates `0.0 / 0.0` to
  `NaN` (no panic), so every selected cell was silently overwritten with `NaN`.
  Because the value could then be burned to the ECU, this was a data-corruption
  bug, not just a display glitch. A degenerate axis is now pinned to ratio
  `0.0`, which reduces the bilinear blend to a clean **linear** interpolation
  along the remaining axis — matching TunerStudio's behaviour for a 1×N or N×1
  selection. Rectangular selections are unchanged (the 3×3 centre still blends
  to the corner mean).
- **Out-of-bounds selections are now a guaranteed no-op** — if any of the four
  corners falls outside the current table (e.g. a stale selection left over
  after `rebin_table` shrank the grid) the operation returns the table
  unmodified instead of reading past the edges.

#### Added
- Regression tests in `crates/libretune-core/tests/table_ops.rs`:
  `test_interpolate_cells_single_row_is_linear_not_nan`,
  `test_interpolate_cells_single_col_is_linear_not_nan`, and
  `test_interpolate_cells_out_of_bounds_selection_is_noop`; the existing 3×3
  test now also asserts the exact bilinear centre (`37.5`).

### 2026-08-17 — Issue #129: apply seven parsed-but-ignored .dash gauge properties at render time

#### Fixed
- **`face_angle` never shaped the gauge face** — roughly a third of stock
  TunerStudio gauges are authored with `FaceAngle=180/182/188` (half-sweep
  faces), but every analog gauge rendered as a full circle. New shared
  geometry helper (`painters/gaugeGeometry.ts`, `resolveGaugeArc`) resolves
  the effective needle sweep (clamped to the face extent — the needle never
  travels outside the face) and the face arc (centered on the sweep, which
  reproduces the 182/188 "sweep + margin" shapes). `analogGauge.ts` now
  draws a sector face (wedge background, arc-band bezel, text anchored
  outside the flat side) when `face_angle < 360`; full-circle faces render
  exactly as before. Also corrected the Rust default/parse-fallback for
  `FaceAngle` from 270 → 360 (stock corpus values are only 360/180/182/188;
  TunerStudio renders absent-FaceAngle gauges as full circles, and 270
  would have shrunk them into sectors).
- **`history_value` never seeded the peak marker** — TunerStudio persists
  the last peak in the file; the renderer now seeds `peakValueRef` from it
  (clamped to range) when `peak_hold` is on (`peakTracking.ts::seedPeak`).
- **`history_delay` never decayed the peak marker** — the peak only ever
  ratcheted upward for the life of the gauge. New pure state machine
  (`peakTracking.ts::nextPeakState`) ratchets upward and, once
  `history_delay` ms elapse without a new peak, lets the marker fall back to
  the present value. `history_delay <= 0` holds forever (semantics
  undocumented; matches previous behavior).
- **`default_min`/`default_max` were unreachable** — the dashboard designer's
  property editor now shows a "Reset range to default" button when the gauge
  carries authored defaults, restoring the TunerStudio-authored range.
  `.dash` Min/Max and the INI range auto-sync remain authoritative at render.

#### Docs
- `gauge_style` and `needle_smoothing` are now documented as intentional
  render-time no-ops (Rust `types.rs` + `dashTypes.ts`): `gauge_style` is
  provenance only (painter selection is `gauge_painter`; TS styles are
  free-form names with no in-file definition), and `needle_smoothing` is
  uniformly 1 across the stock corpus with undocumented semantics — applying
  it would invent behaviour (per the issue reporter's recommendation).

#### Tests
- Rust: `face_angle` parse/round-trip regression tests (PR #125 pattern)
  incl. absent → 360 and malformed → 360 fallbacks.
- Vitest: `gaugeGeometry.test.ts` (11 tests — full-circle passthrough,
  180/182 sector centering, sweep clamp, ccw mirroring, garbage face values)
  and `peakTracking.test.ts` (9 tests — seed/clamp, ratchet, hold, decay,
  hold-forever on `<= 0`, decay clock for seeded peaks).

### 2026-08-17 — Online INI discovery covers FOME

#### Added
- **FOME added as an online INI source.** The online INI repository
  (`search_online_inis` → `OnlineIniRepository`) previously fetched definitions
  only from Speeduino and rusEFI. It now also fetches FOME's TunerStudio INIs
  (`FOME-Tech/fome-fw/firmware/tunerstudio`), so signature-based discovery works
  for FOME ECUs too. The `"fome"` source string is accepted by `download_ini`.

#### Changed
- The set of upstream sources the search iterates over is now centralized in
  `IniSource::online_sources()` (previously a hard-coded array inside
  `refresh_cache`), so adding future platforms is a one-line change plus URLs.
  Added tests asserting every online source has both a GitHub API URL and a
  raw-content prefix, and is never the `Custom` (no-upstream) tag.

### 2026-08-13 — std_injection panel synthesis & offline constant reads

#### Fixed
- **`reqFuel` (and all injection constants) missing from the Engine Constants
  dialog** (Issue #152) — the Speeduino/MS2/MS3 `engine_constants` dialog nests
  a built-in TunerStudio panel via `panel = std_injection`. `std_injection` is
  not a `dialog =` defined in any INI; it renders `reqFuel`, `divider`,
  `alternate`, `injType`, `nCylinders`, `nInjectors`, `injOpen` from
  `[Constants]`. LibreTune's `buildStdPlaceholderDefinition` was pre-empting
  resolution of `std_injection` with a single placeholder `Label`, so the
  entire panel collapsed to one line of text and every constant in it
  (including `reqFuel`) was invisible. This was not a tune-import bug — the
  MSQ constants parsed and applied fine; only the UI was stubbed out.
  - Added `EcuDefinition::std_panel_definition(name)` (core), which synthesizes
    a real `DialogDefinition` from the candidate constants actually present in
    the loaded INI (missing candidates are skipped, so the same panel adapts
    across Speeduino/MS2/MS3 despite naming differences). `get_dialog_definition`
    consults it after the real-dialog lookup.
  - Extended to `std_ms3Rtc` (Speeduino RTC panel) → surfaces `rtc_trim`.
  - Frontend: removed the pre-emptive `std_injection` placeholder;
    `buildStdPlaceholderDefinition` is now the *final* fallback for genuinely
    unknown `std_*` panels (e.g. `std_ms2gentherm`).
  - Drive-by: `std_panel_definition` previously hardcoded
    `title: "Injection Setup"` for all panels; refactored to a per-panel
    `(title, candidates)` tuple so `std_ms3Rtc` is correctly titled.
  - Validated against a 687-file ECU corpus (rusEFI/epicEFI/FOME/Speeduino/
    MS2/MS3/MShift): 100% parse success; `reqFuel` present in every affected
    platform.

- **Every constant displayed `0` offline for `<pageData>`-format MSQs** —
  `get_constant_value`'s offline branch read *only* from `tune.constants`
  (named `<constant>` XML tags) and returned `0` when not found by name. But
  most MSQs (and every "Use LibreTune Settings" save) store data as raw
  `<pageData>` blobs, for which `tune.constants` is empty. The decoded data
  was sitting in the `TuneCache` the whole time, but the offline branch
  refused to fall back to it. A second instance of the same bug existed for
  bits constants (no cache fallback at all when offline).
  - Scalar path: fall through to the cache instead of returning `0.0`.
  - Bits path: added a cache fallback that extracts the packed bit field from
    the decoded page bytes.
  - This makes `get_constant_value` consistent with the canonical helper
    `read_constant_from_cache_or_tune` (CSV export / pin conflicts already did
    it correctly).

### 2026-08-01 — Table editing operations restored

#### Fixed
- **All table modifying operations failed silently-ish with "invalid args"** —
  every table op in `TableEditor2D` (`set_cells_equal`, `scale_cells`,
  `smooth_table`, `interpolate_cells`, `interpolate_linear`, `add_offset`,
  `fill_region`, `rebin_table`) passed its `invoke` arguments in snake_case
  (`table_name`, `selected_cells`, `scale_factor`, …). Tauri 2 expects
  camelCase keys and converts them to the Rust `snake_case` parameters, so it
  rejected every payload before the command body ran — e.g. *"invalid args
  `tableName` for command `scale_cells`: command scale_cells missing required
  key tableName"*. Scaling, smoothing, interpolation, fill and re-bin were all
  dead. Plain cell edits/paste/undo kept working because `update_table_data`
  was already using camelCase.
- **`>` / `<` / `+` multiplied cell values instead of nudging them** — the
  keyboard handler and toolbar buttons passed a raw multiplier (`1`, or `5`
  with Ctrl) to `handleIncrease`/`handleDecrease`, which compute
  `value * (1 ± amount)`. Pressing `>` doubled every selected cell and `+` made
  it 11×. They now step by 1% (5% with Ctrl, 10% for `+`).
- **Scale (`*` / toolbar) was a guaranteed no-op** — both entry points called
  `handleScale(1.0)`. They now open a dialog prompting for the multiplier;
  only the right-click menu previously supplied a real factor.
- **Right-click context menu targeted the wrong cell** — `TableGrid` never
  emitted the `data-x`/`data-y` attributes that `TableEditor2D`'s
  `onContextMenu` handler read, so Lock/Unlock and the menu header always
  resolved to cell `(0, 0)`. The handler also required the event target to
  *be* the `.table-cell` element, but right-clicking the number hits the inner
  value span, so the menu often didn't open at all. The cells now carry their
  coordinates, the handler walks up with `closest()`, and a right-click
  outside the current selection moves the selection to the clicked cell (the
  menu's other actions all operate on the selection).

#### Added
- Regression tests asserting the `invoke` argument keys for each table
  operation, so camelCase/snake_case drift can't silently break editing again.

### 2026-07-31 — Dashboard validation loop + Settings save performance/reliability

Fixes a runaway backend loop that starved the UI, plus several Settings-save
correctness and performance issues that surfaced once the loop was resolved.

#### Fixed
- **Infinite `validate_dashboard` loop** — `useGaugeRangeSync`'s INI/definition
  change effect listed `dashFile` and `syncGaugeRanges` (both derived from
  `dashFile`) as deps alongside `syncToken`. Syncing creates a new `dashFile`
  object → recreates `syncGaugeRanges` → retriggers the effect (syncToken stays
  > 0 after a `definition:loaded`/`ini:changed` event) → re-sync → infinite loop.
  The runaway `validate_dashboard` calls saturated the Tauri IPC, so Settings
  Apply's `await invoke('update_setting')` calls never resolved, leaving
  Apply/OK permanently disabled. Fix: the INI-change effect now depends on
  `syncToken` ONLY, reading the latest sync fn/flags/dashFile from a ref.
- **"Some settings failed to save" error** — the backend `update_setting` match
  was missing arms for `auto_commit_on_save`, `commit_message_format`,
  `fome_fast_comms_enabled`, `auto_record_enabled`, `key_on_threshold_rpm`, and
  `key_off_timeout_sec`; each hit the `_ => Err("Unknown setting")` catch-all.
  Added all six arms (and extracted the match into a shared `apply_setting`
  helper used by both the single and batch commands, so this can't regress).
- **AI assistant reported "not configured"** — `ai_provider` was saving empty.
  Leftover from the earlier `Settings::default()` corruption bug, the stored
  `""` made the Provider dropdown render blank (no matching option), so the user
  never selected one. `configured` requires a non-empty provider + model, so it
  falsely reported unconfigured. Frontend now coerces empty `ai_provider` to
  `'openai'` on load; `agent_status` treats empty provider as `'openai'`
  defensively.

#### Changed
- **Batched Settings save (performance)** — the Settings dialog previously made
  ~30 sequential `update_setting` calls on Apply/OK, each doing a full disk
  read + write cycle (~60 file operations, several seconds on Windows). Added a
  new `update_settings` (plural) command that loads settings once, applies all
  key/value pairs to one in-memory struct, and saves once — reducing I/O to a
  single read + write. `saveSettings` now sends all settings in one batched
  invoke. Save is now near-instant.

### 2026-07-31 — Menu i18n fix, menu-bar grouping, settings search

Closes [#72 ([BUG] Languages)](https://github.com/RallyPat/LibreTune/issues/72)
and adds related menu/toolbar UX improvements.

#### Fixed
- **Partial menu/toolbar translation (Issue #72)** — switching language only
  translated the menu *titles* and the Help submenu items; File/Edit/View/Tools
  *items* and all toolbar tooltips stayed English. Root cause: `buildMenuItems.ts`
  and `buildToolbarItems.tsx` hardcoded English label/tooltip strings instead of
  routing them through the already-wired `t()` function, masking the fact that
  every key already existed in all locale files. Fix routes all items through
  `t()` and bakes the `&` access-key mnemonic and `\tCtrl+X` shortcut into each
  locale value (required by `MenuBar.tsx`, which parses them from the label).
  - `buildToolbarItems.tsx` now accepts a `t: TFunction` (previously took none).
  - App.tsx gains `useTranslation('common')` for toolbar tooltips; a new
    `toolbar` section was added to all three locale `common.json` files.
  - `setupTests.ts` now initializes i18n (`import './i18n'`) so `t()` resolves
    real strings under test (previously returned raw key paths, masked by the
    old hardcoded English).
  - Hungarian `help.title` mnemonic fixed (`&Segítség`) for consistency.
  - New regression tests in `i18n/__tests__/i18n.test.ts`: locale key-parity
    across `en`/`pt-BR`/`hu-HU`, per-locale menu/toolbar resolution, and
    mnemonic/shortcut survival across locales.

#### Added
- **Menu-bar grouping with dividers** — the top menu bar is now organized into
  three zones separated by vertical rules: `File Edit View Tools │ <ECU/INI
  menus> │ Help`. The app-action menus (translated, stable positions) are
  grouped left, the ECU tuning menus (INI-native, intentionally untranslated) sit
  in the middle, and Help stays rightmost per convention. `Tools` moved left to
  join the app menus (it was previously buried after the ECU menus). Dividers are
  omitted entirely when there are no ECU menus (no dangling rule). Implementation:
  `MenuBar.tsx` top-level render loop now branches on `item.separator`, and
  ArrowRight/Left keyboard navigation computes next/prev over a focusable-filtered
  list so focus hops over dividers without landing on them.
- **"Show ECU menus in menu bar" setting** — a new Appearance → Layout toggle
  (default ON) hides the INI tuning menus from the top bar for a leaner layout.
  The menus remain reachable in the (permanent, collapsible) sidebar. New backend
  setting field `show_ecu_menus_in_menubar` with `update_setting` arm; live
  re-render + persistence across restarts.
- **Settings search bar** — the Settings dialog now has a search box in its title
  bar that filters settings **across all tabs** as you type (mirrors the sidebar
  search UX). Matching `<h3>`-anchored sections surface in a flat view (tab bar
  hides while searching); a "No settings found" message appears on no match.
  Implementation uses a DOM-based scan (matches each section's full `textContent`,
  so every label/option/note is searchable with no curated index). Panels
  all-render only during an active search to preserve existing test stability.

#### Fixed (session follow-ups)
- **Sidebar hidden by default / zeroed-out settings** — the `Settings` struct
  derived `Default`, which sets every `bool` to `false` and every `String` to
  `""`, *ignoring* the `#[serde(default = "default_true")]` attributes (those
  only apply during deserialization). When `load_settings()` had no/invalid
  file it fell back to `Settings::default()`, so every `default_true` field
  (sidebar visibility, auto-sync gauge ranges, heatmap schemes, auto-reconnect,
  FOME fast comms, alert rules, etc.) silently became false/blank and got
  persisted to disk. Replaced with an explicit `default_settings()` that uses
  the same default fns as the serde attributes, and repaired existing corrupt
  settings files on load.
- **Settings Apply/OK buttons stuck disabled** — `saveSettings()` set
  `saveStatus = 'saving'` (disabling both buttons) but the final status
  transition was only reached on the happy path; any unexpected throw left the
  dialog stuck at `'saving'` so the user had to close it via the window's X.
  Wrapped the save body in `try/catch/finally` so `saveStatus` is guaranteed
  to resolve to `'saved'`/`'error'`. Restores Windows convention: Apply saves
  and keeps the dialog open (buttons re-enable); OK saves and closes.

### 2026-07-31 — Chat history, stop button, UI state persistence

Enhancements to the AI assistant and overall workspace UX.

#### Added
- **Chat history** — assistant conversations now persist **per project** as
  JSON files under `projectCfg/ai_chats/`. The panel header gains a **chat
  switcher** (list button) and a **New chat** button (plus icon). The most
  recent chat auto-opens on launch. Chats auto-save on every message.
- **Stop button** — while the assistant is thinking, the Send button becomes
  a red Stop button that cancels the in-flight request. Backend: the turn is
  spawned as a tokio task whose `JoinHandle` is stored in `AppState.agent_task`;
  the new `agent_stop` command aborts it (mirrors the realtime-stream pattern).
  Cancellation surfaces as `_(stopped)_` in the transcript, not an error.
- **UI state persistence** — on launch the app restores sidebar visibility,
  sidebar folder expansion, AI panel visibility, and the selected dashboard.
  New settings fields (`sidebar_visible`, `agent_panel_visible`,
  `selected_dashboard`, `open_tabs`, `sidebar_expanded_ids`) with `update_setting`
  arms. Persistence is gated on a restore flag so the initial default values
  don't overwrite saved ones before the async restore completes.

#### Fixed
- **Assistant transcript reset to blank** — a stale-closure bug in
  `ChatPanel.send()` caused the transcript to reset after the first reply.
  The function now snapshots the transcript at the start of the turn and
  builds the updated transcript from that snapshot.
- **Assistant showed "disabled" while status loaded** — the panel flashed the
  "disabled" message before the status poll completed. Now shows "Loading…"
  until the status is fetched, and a specific message when enabled-but-
  unconfigured (missing risk ack or model).

### 2026-07-31 — AI Assistant (bring-your-own-LLM) + UX fixes

Adds a bring-your-own-LLM assistant that acts as a co-pilot for tuning and ECU
configuration. The model only ever *proposes* changes; every proposal is
validated against the INI, clamped to authority limits, and staged in a review
queue for explicit user approval. Nothing burns to the ECU automatically.

#### Added — AI Assistant
- **Core library** (`crates/libretune-core/src/`):
  - `agent/` module: `orchestrator` (multi-turn read→respond loop via a
    `ReadToolExecutor` trait), `tools` (tool catalogue), `context`,
    `summarize` (coverage + AFR error + anomalies aggregation), `safety`
    (authority clamping), `tiers` (constant safety tiering:
    Safe / Caution / Dangerous).
  - `llm/` module: `Provider` trait + native OpenAI / Anthropic / Google
    implementations over the existing `reqwest` client (no vendor SDK crates).
  - `TableRole` enum + `EcuDefinition::infer_table_roles()` — machine-readable
    table roles (Ve / Ignition / AfrTarget / WarmupEnrichment / Other) derived
    from the INI's `[VeAnalyze]` / `[WueAnalyze]` config, so the assistant knows
    what a table *does* without guessing from its name.
  - Extended `ActionPlayer::validate_action_set` beyond existence checks: now
    validates `Constant.min/max` bounds, `DataType` raw storage range, table
    cell-index bounds (`x_size`/`y_size`), and bits-type enum values.
- **Tauri app** (`crates/libretune-app/src-tauri/src/`):
  - `commands/agent.rs`: `agent_status`, `agent_send_message` (multi-turn loop
    with a `LiveReadExecutor` that reads tables/constants against live state),
    `agent_apply_proposals` (re-validates; stages, never burns).
  - AI settings wired through the 3-layer settings pattern (all keys present in
    `update_setting` — avoids the latent `auto_commit_on_save` bug): provider,
    base URL, API key, model, capability tier; enablement gated on a risk
    acknowledgement that resets on provider/key change.
- **Frontend** (`crates/libretune-app/src/components/`):
  - `AgentSidePanel` — docked, non-modal, resizable right-hand panel (header
    with pop-out + collapse buttons, collapsible review queue). Pop-out to its
    own window via the existing `WebviewWindow` hash-routing system (`agent`
    type in `PopOutWindow.tsx`; `agent:dock` event to restore).
  - `ChatPanel` + `ProposalQueue` — conversational transcript + per-item review
    surface with safety-tier badges and clamp notices.
  - `common/RiskAcknowledgement` — reusable risk-ack primitive (lifted from the
    firmware-update pattern).
  - Tools → AI Assistant menu entry (a toggle reflecting panel visibility).

#### Changed
- **Settings dialog Apply/OK buttons** — split the old single "Apply"
  (which saved *and* closed) into Windows-convention **Apply** (save, stay
  open, show per-setting status) and **OK** (save and close). Each setting now
  saves independently so one failure no longer silently aborts the rest — this
  was the root cause of AI provider info not persisting.
- **Default dashboard** is now **Telemetry Live** (was Basic), with Basic as
  the fallback if Telemetry Live is absent.

#### Docs
- New feature guide `docs/src/features/ai-assistant.md` (usage, providers,
  safety model, troubleshooting, privacy).
- New technical reference `docs/src/technical/ai-assistant.md` (module layout,
  agent-loop diagram, Provider/ReadToolExecutor traits, tool catalogue).
- Added AI Assistant section to the settings guide.
- Added AI Assistant entries to the technical README and SUMMARY.md.
- Added two AI FAQ entries ("Can it tune my car for me?", "Do I need
  OpenAI?").
- Synced all of the above to the in-app manual (`public/manual/` + `toc.json`).
- Added section 12 to `AGENTS.md` documenting the feature for future agents.

#### Verification
- `cargo test -p libretune-core`: all tests pass (lib + integration).
- `cargo clippy -p libretune-core --lib`: clean.
- `npm run typecheck`: clean.

### 2026-07-29 — Fix VE table scrollbar-twitch oscillation

The VE table (the only table rendered in "fit viewport" mode, where cell
sizes are computed to fill the available panel space) visibly jittered a few
times per second, with scrollbars flashing on and off around it. This was a
measure → overflow → scrollbar → re-measure feedback loop: the fit math
targeted `clientWidth`/`clientHeight` (which exclude the scrollbar) but
ignored the grid container's 2px border, so the fitted grid overshot the host
by ~2px, toggling the scrollbars every animation frame.

#### Fixed
- **`TableGrid.tsx`** — the `fitViewport` `measure()` now subtracts the grid
  container's 2px border from the available width/height before computing
  column/row sizes, so the fit no longer produces an overflowing grid.
- **`TableEditor2D.css`** — added `scrollbar-gutter: stable both-edges` to
  `.table-grid-fit-host` so `clientWidth`/`clientHeight` stay constant when
  scrollbars appear/disappear. This breaks the feedback loop as a defence in
  depth, even if a tiny overshoot is ever reintroduced.

#### Docs
- Added a "VE Table Flickers / Twitches" entry to the Troubleshooting
  reference (`docs/src/reference/troubleshooting.md`) describing the symptom,
  cause, and fix.

### 2026-07-29 — Comment overhaul (Rust tests + frontend logic)

Overhaul of code comments across the test suite and frontend logic. **No
behavioural changes** — every edit is a comment or doc-block except the two
test removals noted under *Removed*. Verified by `cargo test`
(libretune-core) and `npm run typecheck` / `npm run build` (frontend).

#### Changed
- **Rust integration tests** (`crates/libretune-core/tests/`) — replaced
  name-restating comments with assertion rationale and documented the
  non-obvious fixtures. For example, `tests/plugin_api.rs` now spells out the
  `create_test_context()` invariant (a `PluginManager` with zero plugins, so
  every permission check returns `false` — *why* every permission test expects
  denial) and labels each denial with the specific permission that would be
  required to succeed. Similar treatment for `tune.rs` (was 15 tests with zero
  comments), `plugin_system.rs`, `megatune_parsing.rs`, `action_validation.rs`,
  and `port_editor.rs`.
- **Missing module `//!` headers** added to nine test files
  (`action_validation`, `autotune_heatmap`, `evaluator`, `lua_scripting`,
  `megatune_parsing`, `protocol`, `table_ops_extended`, `tune`,
  `unit_conversion`); `lua_scripting.rs`'s `//` block was converted to `//!`.
- **Frontend HIGH-severity logic** — documented the previously-undocumented
  security-sensitive and algorithm-heavy paths:
  - `utils/evaluateIndicatorExpression.ts`: the `new Function()` security
    stance (the tokenizer restricts input to identifiers/numbers/operators,
    and every identifier is pre-substituted with a numeric literal before
    compilation, so no attacker-controlled identifier can become code), the
    single-identifier fast path, and the fail-safe fallback.
  - `components/tables/3d/SceneComponents.tsx`: the Three.js triangle winding
    order (CCW-from-above for front-face culling) and the click-handler
    face→cell reverse map (`faceIndex/2 → quad → (xi, yi)`), plus the
    `vertices.push(x, z, y)` Y-up swap.
  - `components/tables/TableEditor2D.tsx`: the `[x,y]` vs `[row,col]`
    coordinate convention, the undo/redo history-stack semantics (redo
    truncation, 50-step cap, stale-closure note), paste delimiter
    auto-detection, and the dual-threshold large-change warning with its
    divide-by-zero guard.
  - `App.tsx`: a file header describing the connection state machine phases
    and effect-ordering rationale.
- **Frontend MEDIUM-severity logic** — `TableGrid.tsx` (fractional-cell live
  cursor interpolation + the header-select heuristic),
  `DataLogView.tsx` (the quoted-CSV state machine and the TunerStudio/LibreTune
  timestamp-format detection), `useDesignerDragResize.ts` (the 8-handle resize
  math), `useDesignerHistory.ts` (redo truncation + deep-clone rationale),
  `useReconnectHandler.ts` / `useAutoConnect.ts` (the firmware-vs-command
  retry magic numbers), and `DialogRenderer.tsx` (search-highlight timeouts).

#### Removed
- **`test_crc16_calculation_deterministic`** (`tests/protocol.rs`) — a
  misleading test: despite its name it did not exercise any CRC (no CRC
  implementation exists in the codebase); it was a verbatim duplicate of
  `test_protocol_error_display`. Left an explanatory NOTE in its place.
- **`test_repository_extraction_with_comments`** (`tests/ini_parsing.rs`) — an
  empty placeholder with no assertions; its own body explained it could not
  reach the private target method from this public-API test file.

### 2026-07-29 — Add `RUST_LOG`-controlled backend logging

#### Added
- **`tracing` subscriber initialization** in the Tauri backend
  (`libretune-app/src-tauri/src/lib.rs`). Reads the `RUST_LOG` environment
  variable and defaults to `info`, so normal dev runs are no longer flooded with
  ECU protocol debug output.

#### Changed
- **ECU protocol logs now use `tracing`** — all `eprintln!` calls in
  `libretune-core/src/protocol/connection.rs` were converted to
  `tracing::debug!`, `tracing::info!`, or `tracing::warn!` based on their
  existing severity labels. Set `RUST_LOG=libretune_core::protocol=debug` to see
  the previous byte-level traffic output, or `RUST_LOG=error` to silence it.

#### Documentation
- Updated plugin-system docs (`docs/src/technical/plugin-system.md` and the
  bundled manual copy) to describe the new `RUST_LOG` filtering behavior and
  show ECU protocol examples.
- Added a "Debug Logging" section to the troubleshooting guide.
- Added a "Verbose ECU communication logs" note to the connection guide.
- Added a "Logging during development" section to `CONTRIBUTING.md`.

### 2026-07-27 — Fix ECU communication stalls (Issue #71)

#### Fixed
- **Realtime data stalls in Auto mode** — `choose_runtime_command`
  (`libretune-core/src/protocol/connection.rs`) no longer silently switches
  Speeduino / MegaSquirt (MS2/MS3) from Burst (`A`, ~1 KB/s) to OCH based on
  loose heuristics (`maxUnusedRuntimeRange`, slow-link baud/port, adaptive-timing
  averages). On real Speeduino 202501 hardware this collapsed throughput to
  ~13 B/s and froze the gauges. Auto mode now locks these ECUs to Burst; rusEFI /
  FOME / epicEFI retain the original OCH heuristics. Unknown ECU types also
  default to Burst for safety.
- **Frontend Auto mode still forced OCH** — `App.tsx` preemptively converted
  "Auto" to "ForceOCH" whenever the INI declared `ochBlockSize > 0`, bypassing
  the backend's ECU-aware selection and re-creating the stall on Speeduino. Auto
  is now passed through untouched so the backend can lock Speeduino/MS2/MS3 to
  Burst.
- **OCH fallback when `ochBlockSize` is unset** — `get_realtime_data` now falls
  back to Burst instead of guessing a 256-byte block when the INI declares no
  `ochBlockSize`, avoiding a mis-sized response that stalled the stream.
- **Disconnect did nothing while streaming** — the realtime stream task holds the
  connection mutex during blocking serial I/O, so `disconnect_ecu`'s
  `lock().await` could hang. Disconnect now polls the lock with a deadline, and
  `Connection::disconnect()` sets a cancellation flag checked by the blocking
  read loops (`send_raw_command`, `send_packet`) so an in-flight read aborts
  promptly. Added `ProtocolError::ConnectionClosed`.
- **Line graph stopped scrolling on flat values** — `realtimeStore`'s history
  buffer skipped writing duplicate values, so a constant channel froze the trace.
  It now appends every sample. Additionally, `useGaugeRenderer` kept the rAF
  loop idle once the animated value converged; LineGraph/Histogram/MultiChannelTrend
  gauges now keep rendering at a throttled rate so the time-series trace keeps
  scrolling on steady sources.
- **Realtime stream not restarted after clear** — `useRealtimeStream`'s heartbeat
  only restarted the backend stream when `lastUpdateTime > 0`; it now also
  restarts when no update has been seen shortly after connect/clear.

#### Added
- `Connection::ecu_type()` / `set_ecu_type()` / `cancel_handle()` /
  `request_cancel()` for ECU-aware runtime selection and interruptible I/O.
- Tests: `test_speeduino_auto_stays_on_burst`,
  `test_speeduino_force_och_override` (existing OCH-heuristic tests updated to
  pin `EcuType::RusEFI`).

### 2026-07-27 — CI: drop deprecated Node.js 20 actions

#### Fixed
- **CI failing on the Node.js 20 deprecation** — GitHub Actions deprecated the
  Node.js 20 runtime (the runner now force-migrates Node-20 actions to Node 24
  and emits a warning that fails the check job). Bumped the affected first-party
  actions from `@v4` (Node 20) to `@v5` (Node 24) across `ci.yml`, `nightly.yml`,
  and `release.yml`: `actions/checkout`, `actions/cache`, `actions/setup-node`.
  See
  https://github.blog/changelog/2025-09-19-deprecation-of-node-20-on-github-actions-runners/

#### Changed
- **Frontend build Node version aligned to 24** — the `setup-node` `node-version`
  in all workflows is now `'24'` (current LTS), replacing `'22'`, so the runner
  Node and the action runtime match.

### 2026-07-23 — Safe project→ECU tune apply (no reconnect brick)

#### Fixed
- **Use LibreTune Settings could corrupt/brick the ECU** — project pages are now
  materialized as ECU base + MSQ overlays (never zero-padded Load Tune pages),
  written with chunked page writes + a single burn, and complete MSQ `<pageData>`
  is treated as authoritative so stale named constants are not re-applied on the
  next connect (which previously caused a fake mismatch and a destructive rewrite).

### Jul 8, 2026 — Table 3D toggle & curve drag editing

#### Added
- **3D view toggle on all table editors** — `TableEditor2D` (standalone header
  + compact embedded title bar) and `tables/TableToolbar` (view controls) now
  expose a 3D toggle (Box icon) that swaps the grid for the existing
  react-three-fiber `TableEditor3D` (heatmap scheme, cell-selection sync,
  back-to-2D button). Brings the standalone and dialog-embedded editors to
  parity with the tab-based `tuner-ui/TableEditor`.
- **Click-drag curve editing** — the curve editor now lets you click anywhere
  in the plot area to grab the nearest point and drag it (direct point-grab
  still works). Drag is tracked at the window level so it continues outside
  the SVG bounds and always commits on release; crosshair/ns-resize cursor
  feedback and undo/redo history are preserved.

#### Fixed
- **Curve editor crash** — guarded remaining `undefined` bin accesses in the
  curve data points and table cells, eliminating the
  "Cannot read properties of undefined (reading 'toFixed')" render error when
  x/y bin arrays momentarily mismatch in length.

### Sprint 3 — Spec wrap-up (S-5..S-7)

#### Added
- **Phase 3.1 / S-5 — `.tuneView` round-trip** — new
  `crates/libretune-core/src/tune_view/` module
  (`mod.rs` / `types.rs` / `parser.rs` / `writer.rs`). Generic property-bag
  data model (`TuneView` → `TuneComp` → `TuneProp` with `BTreeMap` attrs
  + free-form text) preserves any field across parse → write → re-parse,
  including unknown `tuneComp` types and color-style multi-attr properties.
  Lossless against the entire `reference/TunerStudioMS/TuneView/` corpus
  (37 stock files round-trip via new `tests/stock_ts_tune_view_corpus.rs`
  integration test). 4 inline parser tests cover the minimal element set
  and namespace-prefix handling.
- **Phase 4.1 / S-6 — `discover_ecu` probe matrix** — new
  `crates/libretune-core/src/protocol/discovery.rs` implementing spec §15.4.
  Sweeps `deviceSearchBaudRates × deviceSearchQueryCommands` per port with
  the canonical 1500 ms post-open settle / 40 ms pre-write / 600 ms read
  window. Classifies each response as `Signature` (MS-family ASCII reply),
  `Bootloader` (`b0&0xE0==0xE0 && b1&0xF0==0 && b2==b'>'`), `BigStuff3`
  (`b0==0x01`), `Echo`, `GpsReceiver` (`$GP…` reject), `Unknown`, `Silent`,
  or `OpenFailed`. Probe takes a channel-opener closure (`OpenPort`) so it
  is testable without serial hardware; 7 inline tests use a scripted
  `MockChannel` to exercise every classification path. Re-exported from
  `protocol::` as `discover_ecu`, `DiscoveryConfig`, `DiscoveryResult`,
  `DiscoveredEcu`.
- **Phase 4.2 / S-7 — Math parser audit** — added the few remaining TS
  expression functions found in stock INI corpus to
  `ini::expression::evaluate_function`: `int` / `trunc` (truncate towards
  zero), `not` (logical negation, TS spelling), `boolean` / `bool`
  (cast to bool), `pastValue(channel, n)` (degrades to current value
  pending history-buffer plumbing), and `getAuxDigital(n)` (returns 0
  pending aux-digital pin map). New regression test
  `test_ts_function_coverage` exercises 19 representative expressions plus
  the canonical `time - pastValue(time, 1)` calcField pattern from real
  ECU INIs.

#### Verification
- `cargo test -p libretune-core`: **484 tests pass** across 24 binaries
  (was 246 at start of Sprint 1).
- `cargo clippy -p libretune-core --lib --tests -- -D warnings`: clean.
- All 37 stock `.tuneView` files round-trip losslessly.

## [Unreleased — earlier sprints]

### Spec compliance — TunerStudioMS alignment (Apr 29, 2026)

LibreTune now closes the highest-priority gaps against the reverse-engineered
TunerStudioMS specification (`SPECIFICATION.md`). Work is grouped by phase;
deliberately out-of-scope items are documented in
[docs/architecture.md](docs/architecture.md).

#### Added
- **Phase 1.1** — `protocol::response_code::ResponseCode` enum covering all
  spec §15.2 codes (`OK_BURN`, `BUSY`, `FLASH_LOCKED`, `CRC_MISMATCH`,
  `CAN_TIMEOUT`, etc.); `ProtocolError::EcuStatusError` carries the user-facing
  message verbatim.
- **Phase 1.3** — auto-burn safety policy. `ConnectionConfig` gains
  `auto_burn_on_page_change` and `auto_burn_on_close_dialog` (both default
  `true`); `Connection::flush_pending_burn()` exposes explicit flush for
  dialog-close events. Page transitions are tracked via `last_written_page`.
- **Phase 2.1** — INI `signaturePrefix` parsed under `[MegaTune]` and
  `[TunerStudio]`; `EcuDefinition.signature_prefix` honored by every
  signature-compare path (`connect_to_ecu`, `load_tune`,
  `signature_helpers`).
- **Phase 2.3** — 19 missing `[Constants]` keys parsed into
  `ProtocolSettings` (`tableWriteCommand`, `tableCrcCommand`,
  `tableBlockingFactor`, `replayConfigTable`, `replayReadCommand`,
  `replayRecordCountParam`, `noCommReadDelay`,
  `refreshLocalStoreOnActivity`, `defaultRuntimeRecordPerSec`,
  `restrictSquirtRelationship`, `forceBigEndianProtocol`,
  `useLegacyFTempUnits`, `surpressConfigErrorVerbiage`,
  `validateArrayBounds`, `ignoreMissingBitOptions`, `filterEchoBytes`,
  `envelopedScanCommands`, `pageActivate`, `defaultIpAddress`/`Port`).
  New `parse_ini_bool` helper.
- **Phase 2.4** — conditional section headers (`[Section &cond1 &!cond2]`)
  evaluated against `#set`/`#unset` symbols.
- **Phase 2.5** — known-but-passive INI sections (`[FILE_HEADER]`,
  `[VerbiageOverride]`, `[TurboBaud]`, `[Replay]`, `[ExtendedReplay]`,
  `[AccelerationWizard]`, `[EncodedData]`, `[TuningViews]`,
  `[EventTriggers]`, `[Tools]`) silently accepted; truly-unknown section
  names emit a one-time WARN per section so users notice INI grammar gaps
  without log flooding.
- **Phase 3.2** — `IndicatorPainter::Led` variant; `from_ts_string`
  recognizes `LedPainter`, `BulbIndicatorPainter`,
  `RectangleIndicatorPainter`, `BasicRectangleIndicatorPainter` aliases.

#### Changed
- **Phase 1.2** — `Packet::from_bytes` now defaults to strict scope-A-BE
  CRC per spec §15.1; permissive multi-scope brute-force is opt-in via
  `Packet::from_bytes_with_mode(data, permissive=true)` and gated behind
  `ConnectionConfig.permissive_crc`.
- **Phase 2.2** — `iniSpecVersion > 14` emits a cap warning during INI
  parsing.
- **Phase 2.6** — `[UiDialogs]` accepted as deprecated alias for
  `[UserDefined]` with a one-time INFO log.
- **Phase 3.3** — `clusterBackgroundImageStyle` (Tile/Stretch/Center/Fit)
  and `forceAspect{Width,Height}` confirmed lossless via dedicated
  round-trip test (`test_cluster_image_attrs_roundtrip`).
- **Phase 3.5** — MSQ writer now emits `firmwareInfo` and `nPages` on
  `<versionInfo>` for max stock-TunerStudio interop. New
  `TuneFile::firmware_info` field falls back to `signature` when unset.

#### Verified
- **Phase 3.4** — restore-point filename
  `{ProjectName}_{YYYY-MM-DD_HH.MM.SS}.msq` already matches spec §3.1
  (no change required).

#### Deferred
- **Phase 3.1** — `.tuneView` round-trip module (Sprint 3).
- **Phase 4.1** — `discover_ecu` probe matrix per spec §15.4
  (Sprint 3).
- **Phase 4.2** — full math-parser audit against published TS function
  list (Sprint 3).

### Phase 6 — App.tsx & DialogRenderer decomposition (Apr 26, 2026)

#### Changed
- **Folder reorg**: `src/components/{LoadingContext,ToastContext}.{tsx,css}`
  and `src/utils/useUnitPreferences.tsx` moved into a dedicated
  `src/contexts/` directory. All 10 import sites updated.
- **DialogRenderer.tsx split** (1,548 → 1,158 lines):
  - `dialogs/types.ts` — shared interfaces and helpers.
  - `dialogs/fields/Indicator.tsx` — single-light expression-driven indicator.
  - `dialogs/fields/IndicatorPanelRenderer.tsx` — grid-of-indicators panel.
  - `dialogs/fields/CommandButton.tsx` — controller-command button with
    warning dialog and auto-sync/reconnect.
  The big `DialogField` editor remains inline pending future work.

### Phase 7 — Rust core small cleanups (Apr 26, 2026)

#### Changed
- **Centralize dashboard code**: `crates/libretune-core/src/dashboard.rs`
  moved into `crates/libretune-core/src/dash/layout.rs`. The `dash` module
  now owns both LibreTune's native `DashboardLayout` representation and the
  TunerStudio XML format (`parser`, `writer`, `types`, `validation`).
- **Default dashboards source of truth**: deleted
  `crates/libretune-app/src/components/dashboards/LibreTuneDefaultDashboard.ts`
  and the `__libretune_default__` magic-path fallback in `TsDashboard.tsx`.
  Rust now seeds default dashboards (Basic / Tuning / Racing) on first run
  via `create_default_dashboard_files`; the frontend uses
  `list_available_dashes` / `get_dash_file` only.
- **realtime/evaluator.rs**: added module-level doc clarifying it is a
  derived-channel transform layer, not part of the streaming/transport stack.

#### Removed
- `crates/libretune-app/src/components/tuner-ui/AutoTuneLive.tsx` — single-
  line backwards-compat re-export with zero importers.

#### Fixed
- `smooth_table` weight-array indexing bug — already addressed in tree;
  AGENTS.md "Known Issues" entry trimmed and all 13 `table_ops` tests pass
  with 0 ignored.

### Phase 5 — `lib.rs` god-file split (Apr 2026)

#### Changed
- `crates/libretune-app/src-tauri/src/lib.rs` reduced from 14,475 lines to
  **419 lines** of pure registration glue (state setup +
  `invoke_handler!` manifest). All command bodies, helpers, and types
  extracted into 72 focused modules under `commands/`.
- Imports re-grouped (external → mod decls → `pub(crate)` re-exports →
  alphabetical command imports) with a module-level doc comment.
- `cargo check` clean; 12/12 lib tests pass.

### Phase 4 — UI consistency pass (Apr 2026)

#### Added
- Shared dialog/button/empty-state/form-field primitives under
  `src/components/common/`.
- `Dialog.Footer` convention: secondary buttons left, primary right
  (achieved via `flex-direction: row-reverse`).
- ~40 legacy theme-token aliases in `themes/variables.css`.

#### Changed
- 20+ dialogs migrated to the shared `Dialog` / `Button` / `FormField`
  primitives, dropping bespoke overlay markup and CSS.
- `tuner-ui/Dialogs.tsx` (Save/Load/Burn/NewTune/Settings/About/Connection)
  and `TsDashboard.tsx` (New/Rename/Delete) chrome converted.
- CSS hardcoded-hex sweep: ~600 hex literals reduced to ~100 bespoke ones,
  with the remainder behind theme tokens.
- All `lucide-react` icon migration; emoji literals removed from UI strings.
- `PopOutWindow.css` fully tokenized — pop-out windows now inherit theme.

### Phase 3 — Java plugin removal (Apr 2026)

#### Removed
- All Java/JVM plugin code, Tauri commands, and `PluginPanel.tsx` UI.
  WASM `plugin_system` is the supported plugin path.

### Phase 2 — Layout duplication (Apr 2026)

#### Removed
- The unused `src/components/layout/` directory (Header / Sidebar /
  MenuBar / ConnectionMetrics duplicates). The active layout lives in
  `src/components/tuner-ui/`.

### Phase 1 — Dead-code cleanup (Apr 2026)

#### Removed
- Misplaced Rust files inside the React tree (`mod.rs`, `types.rs`,
  `StatusBar.rsx`, `menubar.rsx`, etc.).
- Unreferenced TS files (`TestApp.tsx`, `libreTuneDefaultDashboardNew.ts`,
  `compatTest.ts`, `DialogWindow.tsx`, `SaveLoadBurnDialogs.tsx`).
- Canvas-based `TableEditor3D.tsx`; the react-three-fiber implementation
  was renamed in its place.
- `scripts/tauri-dev.sh.backup`.

---

## Pre-cleanup history

The entries below pre-date the Phase 1–8 cleanup pass and were preserved
verbatim from `AGENTS.md`. They are organized by date and sprint rather
than by Keep a Changelog section.

## Recent Changes (Session History)

### Realtime Stream Lock Contention Fix & Dashboard Tab Protection - Feb 28, 2026

#### Realtime Stream Fix: get_all_constant_values Connection Lock Starvation
- **Problem**: Dashboard gauges updated for ~2 seconds then froze permanently
- **Root Cause**: `get_all_constant_values()` read every scalar constant from the ECU individually over serial while holding `connection.lock()`. With rusEFI's hundreds of constants, this took many seconds or hung permanently, starving the realtime stream.
- **Evidence**: Stream log showed 80 `conn_lock busy` entries vs only 21 successful emits; connection lock was held permanently after ~2 seconds.
- **Fix** (`lib.rs`):
  - Rewrote `get_all_constant_values()` to **never acquire the connection lock**
  - Now reads exclusively from tune cache and tune file (already populated during sync)
  - Extracted reusable helpers: `read_constant_from_cache_or_tune()` and `read_constant_from_cache()`
  - Removed ~200 lines of duplicated ECU read code, replaced with clean helper calls
- **Diagnostics added** (`lib.rs`):
  - `CONN_LOCK_HOLDER` global atomic tracker records which function currently holds the connection lock
  - `set_conn_lock_holder()` / `get_conn_lock_holder()` helper functions
  - Stream log now reports WHO is holding the lock when `try_lock()` fails (e.g., `conn_lock busy (held by: sync_ecu_data)`)
  - Instrumented: `get_connection_status`, `sync_ecu_data`, `stream_loop`
- **Impact**: Realtime stream no longer starved by constant reads; gauges should update continuously

#### Dashboard Tab Protection
- **Problem**: Dashboard tab could be accidentally closed via middle-click or popout, with no way to reopen it
- **Fix 1** (`App.tsx` - `handleTabClose`):
  - Added guard: tabs with `closable: false` are now protected from closing
  - Checks the `closable` property before removing any tab
- **Fix 2** (`TabBar.tsx` - `handleMiddleClick`):
  - Middle-click close now checks `tab.closable !== false` before closing
  - Changed handler signature from `(e, tabId: string)` to `(e, tab: Tab)` for property access
- **Fix 3** (`App.tsx` - View menu):
  - Added **"Dashboard"** menu item to View menu as first entry
  - Re-creates dashboard tab if missing, or switches to it if present
  - Users can always recover the dashboard via **View → Dashboard**

### Sprint 5 - Advanced Table Editing (Part 2) - Active Feb 9, 2026
- **Feature**: Excel-style Row/Column Selection and Header Editing
- **Goal**: Make table headers interactive selection tools (click to select row/col) instead of static inputs, while preserving ability to edit bins via double-click.
- **Plan**:
  - Refactor `TableGrid.tsx` axis headers to use View/Edit modes.
  - Implement `headerDragStart` state for multi-row/col selection.
  - Add visual feedback for selected headers.
  - Ensure compatibility with existing `selectionRange` logic.

### rusEFI Console Support - Completed Feb 1-2, 2026
- **Overall Feature**: Text-based console interface for rusEFI/FOME/epicEFI ECUs with intelligent command/response handling and FOME optimization support
- **Implementation Timeline**:
  - Step 1: Research official rusEFI console architecture (completed in previous session)
  - Step 2: Implement ECU type detection (completed Feb 1)
  - Step 3: Add console protocol layer (completed Feb 1)
  - Step 4: Create Tauri backend commands (completed Feb 1)
  - Step 5: FOME fast comms support (completed Feb 1)
  - Step 6: Console UI component (completed Feb 2)
  - Step 7: App navigation integration (completed Feb 2)

### Step 3: Console Protocol Implementation - Feb 1, 2026
- **Feature**: Text-based command/response protocol in libretune-core
- **Added** (`protocol/commands.rs`):
  - `ConsoleCommand` struct wrapping text commands for ECU transmission
  - `to_bytes()` helper that appends newline for ECU processing
  - `get_timeout_ms()` for command-specific timeouts
  - 4 unit tests for ConsoleCommand creation and serialization
- **Implemented** (`protocol/connection.rs`):
  - `send_console_command(&mut self, cmd: &ConsoleCommand) -> Result<String, ProtocolError>`
  - Uses same inter-character timeout detection as binary protocol
  - Sends command bytes (with newline) and reads response until timeout
  - Trims whitespace from response
  - Records metrics (tx_bytes, rx_bytes, packets)
- **Updated** (`protocol/mod.rs`):
  - Exported `ConsoleCommand` from module
- **Status**: 133 tests pass (all passing)

### Step 4: Tauri Backend Commands - Feb 1, 2026
- **Feature**: Backend API for console communication and ECU type discovery
- **Modified** (`AppState` struct):
  - Added `console_history: Mutex<Vec<String>>` field for command/response history
- **Implemented Tauri commands** (`lib.rs`):
  - `get_ecu_type() -> Result<String, String>` - Returns ECU type as debug string
  - `send_console_command(command: String) -> Result<String, String>` - Sends command, maintains history
  - `get_console_history() -> Result<Vec<String>, String>` - Retrieves full history
  - `clear_console_history() -> Result<(), String>` - Clears history
- **Command integration**:
  - All 4 commands added to Tauri `invoke_handler`
  - Error handling with user-friendly messages
  - History automatically capped at 1000 entries (LRU)
- **Status**: Release build successful

### Step 5: FOME Fast Comms Support - Feb 1, 2026
- **Feature**: Automatic protocol optimization for FOME ECUs with transparent fallback
- **Added** (`Settings` struct):
  - `fome_fast_comms_enabled: bool` setting (default true) - User-toggleable
- **Enhanced** (`send_console_command` function):
  - Detects FOME ECU type and setting
  - Attempts faster protocol path first (if conditions met)
  - Falls back to standard console protocol on ANY error (transparent to user)
  - No error propagation during fallback - works silently
  - Debug logging for troubleshooting (`[DEBUG]` and `[WARN]` messages)
- **User Experience**:
  - For FOME users: Faster console commands (when fast path available)
  - For non-FOME: Standard protocol always used
  - Toggle available in settings for advanced users
  - Fallback ensures reliability over speed
- **Status**: Compile verified (release build successful)

### Step 6: Console UI Component - Feb 2, 2026
- **Feature**: Professional terminal-style UI for ECU console
- **Created** (`components/console/EcuConsole.tsx`):
  - TypeScript React component with full console interaction
  - Features:
    - Text input field with Enter key submission
    - Scrollable output log showing command/response history
    - Command history navigation (Arrow Up/Down keys)
    - FOME fast comms toggle (shows only for FOME ECUs)
    - Auto-scroll to bottom on new output
    - Usage hints placeholder when empty
    - Connected/disconnected state indicators
    - Loading state during command execution
  - Tauri API integration:
    - Calls `send_console_command()` for execution
    - Calls `get_console_history()` on component mount
    - Calls `clear_console_history()` on clear button
  - Error handling with user-friendly messages
  - Disabled when disconnected or ECU doesn't support console
- **Created** (`components/console/EcuConsole.css`):
  - Professional dark terminal theme with cyan accents (#00d9ff)
  - Glass-card style header and footer with backdrop effects
  - Responsive scrollbar styling (thin, custom colors)
  - Loading state animation (blinking cursor)
  - Color-coded output lines:
    - Cyan for commands (> prefix)
    - Gray for responses (<- prefix)
    - Red for errors (✗ prefix)
    - Orange for loading (… prefix)
  - Mobile-friendly (16px font size prevents iOS zoom on input)
  - Smooth transitions and hover effects
- **TypeScript Compilation**: Passes (no console component errors)

### Step 7: App Navigation Integration - Feb 2, 2026
- **Feature**: Console tab accessible from menu with context-aware visibility
- **Updated** (`App.tsx`):
  - Imported `EcuConsole` component from `components/console/EcuConsole`
  - Updated `TabContent` interface type to include `"console"`
  - Added `ecuType` state variable to track current ECU type
  - Enhanced `checkStatus()` function:
    - Calls `get_ecu_type()` after connection established
    - Sets `ecuType` to "Unknown" when disconnected
    - Fetches type asynchronously in background
  - Added console case to `renderTabContent()`:
    - Renders `<EcuConsole ecuType={ecuType} isConnected={status.state === "Connected"} />`
  - Added ECU Console menu item to Tools menu:
    - Label: "&ECU Console"
    - Target: Opens new tab "console" with title "Console - [EcuType]"
    - Disabled when: no project, not connected, or ECU doesn't support console
    - Only visible for RusEFI/FOME/epicEFI ECUs
    - Keyboard shortcut available: Alt+E (on Windows/Linux)
- **Status**: TypeScript compilation passes (no console-related errors)

### ECU Type Detection Infrastructure - Completed Feb 1, 2026
- **Feature**: rusEFI console support foundation and ECU type detection
- **Added** (`ini/types.rs`):
  - `EcuType` enum with variants: Speeduino, RusEFI, FOME, epicEFI, MS2, MS3, Unknown
  - `EcuType::detect()` method identifies ECU from INI signature and filename patterns
  - `supports_console()` method returns true for RusEFI/FOME/epicEFI
  - `is_fome()` method for FOME-specific optimizations
- **Added** (`ini/mod.rs`):
  - `ecu_type` field in `EcuDefinition` struct stores detected type
  - Default value set to `EcuType::Unknown`
- **Updated** (`ini/parser.rs`):
  - Auto-detect ECU type during INI parsing before returning definition
  - Import `EcuType` in module dependencies
- **Benefit**: Foundation for conditional console UI, FOME fast comms, and ECU-specific features
- **Status**: All tests pass (84+ unit tests), no breaking changes

### Build Number & Nightly Version Management - Completed Feb 1, 2026
- **Status** (from previous session): Build ID (YYYY.MM.DD+g<sha>) displayed in About dialog
- **Added** (`src-tauri/tests/build_info.rs`):
  - New test file to verify build ID format matches `YYYY.MM.DD+g<sha>` pattern
  - Validates date components (year 4-digit, month 01-12, day 01-31)
  - Validates git SHA contains only hex characters
  - 2 tests: `test_build_id_format` and `test_build_id_not_empty`
- **Updated** (`.github/workflows/ci.yml`):
  - Added "Verify build info format" CI step to check build ID format after compilation
- **Updated** (`src-tauri/tauri.conf.json`):
  - Changed version from "0.1.0" to "0.1.0-nightly" for consistency
- **Updated** (`CONTRIBUTING.md`):
  - Added "Version Management & Nightly Builds" section with clear guidelines
  - Documented build ID format and display location
  - Explained nightly vs. release versioning strategy
- **Status**: All CI checks pass, build metadata verified

### Build & Drag-Drop Features - Completed Jan 31, 2026
- **Issue #27**: Build number feature (see above for details)
- **Issue #28**: Drag-drop gauge creation from sidebar to dashboard
  - [crates/libretune-app/src/components/dashboards/DashboardDesigner.tsx](crates/libretune-app/src/components/dashboards/DashboardDesigner.tsx)
    - Added `ChannelInfo` interface matching TsDashboard structure
    - Added `channelInfoMap` optional prop to `DashboardDesignerProps`
    - Implemented `handleDragOver`, `handleDragLeave`, `handleDrop` handlers
    - Calculate drop position, apply grid snap, create gauge with INI metadata
    - Added to undo/redo history via `pushHistory()`
  - [crates/libretune-app/src/components/dashboards/DashboardDesigner.css](crates/libretune-app/src/components/dashboards/DashboardDesigner.css)
    - Added `.drag-over-dropzone` class with dashed border and semi-transparent blue background
  - [crates/libretune-app/src/components/dashboards/TsDashboard.tsx](crates/libretune-app/src/components/dashboards/TsDashboard.tsx)
    - Pass `channelInfoMap` prop to DashboardDesigner component
  - **Features**: INI data population (min/max/units), grid snap, visual feedback, history tracking
  - **Status**: Tested and working, pushed to GitHub (commit d6f06f5)

### AutoTune Table Lookup Fix - Completed Jan 11, 2026
- **Problem**: AutoTune failed with "Table veTable1 not found" for rusEFI/epicEFI INIs
- **Root Cause**: Frontend called non-existent `get_available_tables` command and hardcoded `veTable1`
- **Fix** (`tuner-ui/AutoTune.tsx`):
  - Changed `get_available_tables` → `get_tables` (correct backend command)
  - Added VE table auto-detection: tries `veTableTbl`, `veTable1Tbl`, `veTable1`, etc.
  - Sorted table list: VE/fuel tables first, then alphabetically
  - Fallback to first VE-related table or first table overall
- **Fix** (`TableComparisonDialog.tsx`): Changed `get_available_tables` → `get_tables`
- **Fix** (`App.tsx`): Changed hardcoded `"veTable1"` to `""` for auto-detection
- **Cleanup**: Deleted unused `realtime/AutoTune.tsx` (tuner-ui version is active)

### INI Version Tracking & Tune Migration - Completed Jan 11, 2026
- **TuneFile format update** (`file.rs`):
  - Added `IniMetadata` struct: `signature`, `name`, `hash`, `spec_version`, `saved_at`
  - Added `ConstantManifestEntry` struct: `name`, `data_type`, `page`, `offset`, `scale`, `translate`
  - Added `ini_metadata: Option<IniMetadata>` and `constant_manifest: Option<Vec<ConstantManifestEntry>>` to TuneFile
  - Bumped TuneFile version from "1.0" to "1.1"

- **MSQ parser/writer** (`file.rs`):
  - Parses new `<iniMetadata>` XML section with signature, name, hash, specVersion, savedAt attributes
  - Parses new `<constantManifest>` section containing `<entry>` elements
  - `save_msq()` writes both new sections after bibliography

- **INI fingerprinting** (`ini/mod.rs`):
  - `compute_structural_hash()` - SHA-256 hash of all non-PC constants (name, type, page, offset, scale)
  - `generate_constant_manifest()` - Creates manifest entries from current EcuDefinition
  - `generate_ini_metadata()` - Combines hash + manifest + timestamp into IniMetadata

- **Migration detection** (`tune/migration.rs` - NEW):
  - `MigrationReport` struct with: `missing_in_tune`, `missing_in_ini`, `type_changed`, `scale_changed`, `can_auto_migrate`, `requires_user_review`, `severity`
  - `ConstantChange` struct for detailed change info (old/new type, scale, offset, translate)
  - `compare_manifests()` function compares saved manifest against current INI definition
  - Severity levels: "none", "low" (new constants), "medium" (scale changes), "high" (type changes/removals)
  - Unit tests for empty manifest and summary generation

- **Backend integration** (`lib.rs`):
  - `save_tune()` now populates `ini_metadata` and `constant_manifest` before saving
  - `load_tune()` generates migration report when tune has manifest and INI is loaded
  - Emits `tune:migration_needed` event when severity != "none"
  - Added `migration_report: Mutex<Option<MigrationReport>>` to AppState
  - New Tauri commands: `get_migration_report`, `clear_migration_report`, `get_tune_ini_metadata`, `get_tune_constant_manifest`

- **MigrationReportDialog** (`dialogs/MigrationReportDialog.tsx` - NEW):
  - Shows severity badge (color-coded: red=high, orange=medium, blue=low)
  - Collapsible sections for: type changes (critical), scale changes (warning), removed constants, new constants
  - Lists first 20 items in each section with "...and N more" for larger lists
  - "Dismiss" and "Continue with Tune" buttons
  - Auto-opens when `tune:migration_needed` event is received

### User-Configurable Status Bar - Completed Jan 11, 2026
- **Settings persistence** (`lib.rs`):
  - Added `status_bar_channels: Vec<String>` to Settings struct with `#[serde(default)]`
  - Updated `get_status_bar_defaults` to check user settings first before INI FrontPage/common defaults
  - Added JSON array parsing in `update_setting` for status_bar_channels

- **Status Bar Channel Selector UI** (`SettingsDialog.tsx`):
  - Tag-style chip display showing currently selected channels
  - Remove button (×) on each channel tag
  - Dropdown to add available channels (filtered to exclude already-selected)
  - Maximum 8 channels enforced
  - "Reset to Defaults" button to clear custom selection
  - Live updates reflected immediately in status bar

- **App.tsx integration**:
  - `handleSettingsChange` callback now handles `statusBarChannels` updates
  - Refreshes status bar display when settings are changed

### AutoTune Enhancements - Completed Jan 11, 2026
- **Transient Filtering** (`autotune.rs`):
  - Added `tps: f64` field to `VEDataPoint` for current TPS value
  - Added `tps_rate: f64` field for TPS change rate (%/sec)
  - Added `accel_enrich_active: Option<bool>` for ECU accel enrichment flag
  - Added `timestamp_ms: u64` for lambda delay correlation
  - Added `max_tps_rate: f64` to `AutoTuneFilters` (default 10.0 %/sec)
  - Added `exclude_accel_enrich: bool` to `AutoTuneFilters` (default true)
  - Updated `passes_filters()` to reject data during fast TPS changes or accel enrichment

- **Lambda Delay Compensation** (`autotune.rs`):
  - Added `data_buffer: VecDeque<VEDataPoint>` to `AutoTuneState` for buffering
  - Added `buffer_max_age_ms: u64` (default 500ms) for buffer pruning
  - Implemented `get_lambda_delay_ms(rpm)` with default curve:
    - 200ms at idle (800 RPM)
    - 50ms at redline (6000 RPM)
    - Linear interpolation between
  - `find_delayed_data_point()` finds historical data point matching delay
  - `add_data_point()` now correlates current AFR with historical VE cell

- **Authority Limits Enforcement** (`autotune.rs`):
  - Added `apply_authority_limits()` static function
  - Clamps recommendations by absolute value change AND percentage change
  - Applied in `add_data_point()` before storing recommendation

- **Realtime Stream Integration** (`lib.rs`):
  - Added `AutoTuneConfig` struct to store table name, settings, filters, authority limits, and table bins
  - Added `autotune_config: Mutex<Option<AutoTuneConfig>>` to AppState
  - `start_autotune()` now extracts table bin values from INI and stores config
  - `stop_autotune()` clears the config
  - Added `feed_autotune_data()` helper function
  - Realtime stream loop now feeds data to AutoTune when running
  - Automatically calculates TPS rate from consecutive samples
  - Looks up common channel names (rpm, RPM, map, MAP, afr, AFR, etc.)
  - Converts lambda readings to AFR if needed

- **Axis Bin Reading** (`lib.rs`):
  - Added `read_axis_bins()` helper to read table axis values from tune cache
  - Falls back to generated linear bins if data not available
  - Handles both RPM-like (wide range) and MAP-like (narrow range) axes

### Table Operations Integration - Completed Jan 11, 2026
- **Fixed table editing toolbar operations** (`lib.rs`):
  - All 5 Tauri commands were stubs returning "requires ECU connection" error
  - Now properly wired to `libretune_core::table_ops` functions
  - Added `get_table_data_internal()` helper for code reuse
  - Added `update_table_z_values_internal()` helper for saving changes
  - Operations work in offline mode (edit tune file) and write to ECU if connected

- **Implemented commands**:
  - `smooth_table` - 2D Gaussian weighted averaging of selected cells
  - `interpolate_cells` - Bilinear interpolation between corner cells
  - `scale_cells` - Multiply selected cells by factor
  - `set_cells_equal` - Set selected cells to average value
  - `rebin_table` - Change axis bins with Z-value interpolation

- **Frontend performance improvements** (`TableEditor2D.tsx`):
  - `handleScale` now calls single backend command instead of N individual `update_table_data` calls
  - `handleSetEqual` now calls single backend command for atomic operation
  - All handlers use async/await with try/catch error handling
  - Fixed coordinate order: frontend sends `(row, col)` not `(x, y)` to match backend

- **Test verification**: All 10 table_ops unit tests pass

### Data Tools & Diagnostic Loggers - Completed Jan 11, 2026
- **CSV Export/Import** (`lib.rs`):
  - `export_tune_as_csv` - Exports all scalar constants to CSV with metadata
  - `import_tune_from_csv` - Parses CSV, validates bounds, applies to tune
  - `parse_csv_line()` - Helper for quoted field handling
  - `encode_constant_value()` - Converts display values to raw bytes
  - Frontend file dialogs using `@tauri-apps/plugin-dialog`

- **Reset to Defaults** (`lib.rs`):
  - `reset_tune_to_defaults` - Resets all constants to INI default values
  - Reads from `def.default_values` or uses min value as fallback
  - Updates both TuneCache and TuneFile

- **Table Comparison** (`lib.rs`):
  - `compare_tables` - Compares two tables cell-by-cell
  - Returns `TableComparisonResult` with differences, max_diff, avg_diff
  - `read_table_values()` - Helper to extract table data from cache
  - `read_raw_value()` - Generic byte-to-value conversion

- **Tooth Logger** (`lib.rs` + `ToothLoggerView.tsx`):
  - Backend supports Speeduino (`H` command), rusEFI (`l\x01-03`), MS2/MS3
  - `ToothLogEntry` struct: tooth_number, tooth_time_us, crank_angle
  - `ToothLogResult` with detected_rpm and teeth_per_rev calculation
  - Frontend: Canvas-based bar chart, statistics panel, CSV export
  - CSS: Dark theme, capture button animation, stat cards

- **Composite Logger** (`lib.rs` + `CompositeLoggerView.tsx`):
  - Backend supports Speeduino (`J`/`O`/`X`), rusEFI (`l\x04-06`), MS2/MS3
  - `CompositeLogEntry` struct: time_us, primary, secondary, sync, voltage
  - Multi-channel waveform display with zoom/scroll controls
  - Sync status detection with lost-sync counting
  - Legend with color-coded channels

- **Frontend menu updates** (`App.tsx`):
  - Reset to Defaults now works with success toast
  - Tooth/Composite logger show capture status toasts
  - CSV export uses save dialog, import uses open dialog
  - Proper error handling for each command

### Dashboard System Enhancement - Completed Jan 9, 2026
- **TsGauge.tsx major upgrade**:
  - All gauge types now feature metallic bezels, shadows, and gradient fills
  - Added `createMetallicGradient()` helper for realistic bezel effects
  - Added `lightenColor()` and `darkenColor()` utility functions
  - Added `roundRect()` helper for rounded corner shapes
  - Added embedded font loading with FontFace API
  
- **Gauge type improvements**:
  - BasicReadout: LCD-style display with metallic frame, inset shadows, gradient background
  - HorizontalBarGauge: Rounded corners, gradient fill, highlight stripe
  - VerticalBarGauge: Tick marks on side, gradient fill, segment highlighting
  - AnalogGauge: Multi-layer metallic bezel, minor tick marks, gradient needle, metallic center cap
  - AsymmetricSweepGauge: Glowing tip, gradient arc fill, track background with inset
  - HorizontalLineGauge: Gradient track, glowing position indicator
  - VerticalDashedBar: Per-segment zone coloring, gradient fills, glow on top segment

- **New gauge types implemented**:
  - Histogram: Bar chart distribution centered on current value, colored zones
  - LineGraph: Time-series chart with gradient fill area and current value dot

- **Default dashboard redesign** (`lib.rs`):
  - Tuning dashboard now uses mixed gauge types (sweep, analog, bars, line graph, dashed bars)
  - Added lambda history line graph, EGT/duty dashed bars, correction factor readouts
  - Consistent dark color scheme with purpose-matched accent colors

- **Dashboard browser categories**:
  - `list_available_dashes()` now scans reference/TunerStudioMS/Dash directory
  - Added category field (User, Reference) for grouping in UI
  - TsDashboard.tsx groups dashboards by category with collapsible headers

### Frontend Dialogs for Restore Points & Project Import - Completed Jan 7, 2026
- **RestorePointsDialog.tsx** (new component):
  - Lists all restore points with filename, date, and size
  - Load button with unsaved changes warning confirmation
  - Delete button with confirmation dialog
  - Create restore point button
  - Error handling and loading states

- **RestorePointsDialog.css** (new styles):
  - Glass-card overlay with backdrop blur
  - Animated dialog appearance
  - List items with hover effects
  - Confirmation dialogs with warning icons

- **ImportProjectWizard.tsx** (new component):
  - Two-step wizard: Select folder → Confirm import
  - Uses `@tauri-apps/plugin-dialog` folder picker
  - Preview panel showing project name, INI, tune status, restore points
  - Auto-opens imported project after completion

- **ImportProjectWizard.css** (new styles):
  - Step indicators with completion states
  - Drag-and-drop style folder selector
  - Preview card with details grid

- **Backend additions** (`lib.rs`):
  - `preview_tunerstudio_import` command - previews TS project before import
  - `TunerStudioImportPreview` struct with project metadata
  - Auto-prune in `create_restore_point` using `max_restore_points` setting

- **ProjectSettings enhancement** (`project.rs`):
  - Added `max_restore_points: u32` with default value 20
  - Serde default function for backward compatibility

- **App.tsx integration**:
  - Added `restorePointsOpen` and `importProjectOpen` state
  - File menu additions: "Import TunerStudio Project...", "Create Restore Point", "Restore Points..."
  - `handleCreateRestorePoint()` function with toast notification
  - Dialog rendering with refresh callbacks

### TunerStudio Project Compatibility - Completed Jan 7, 2026
- **Java Properties Parser** (`properties.rs`):
  - Full Java properties file format support
  - Backslash continuation lines, Unicode escapes (\uXXXX)
  - Comment handling (# and !), escaped special characters
  - TunerStudio-specific key escaping (spaces in keys like `Gauge\ Settings`)

- **Restore Points System** (`project.rs`):
  - `create_restore_point()` - Creates timestamped MSQ backup
  - `list_restore_points()` - Lists all restore points with metadata
  - `load_restore_point()` - Restores tune from backup
  - `delete_restore_point()` - Removes specific restore point
  - `prune_restore_points()` - Keeps only N most recent backups

- **PC Variables Persistence** (`file.rs`, `project.rs`):
  - Added `pc_variables: HashMap<String, TuneValue>` to TuneFile
  - Separate parsing for `<pcVariable>` elements
  - `save_pc_variables()` / `load_pc_variables()` for pcVariableValues.msq
  - Page -1 convention for PC variable storage

- **TunerStudio Project Import** (`project.rs`):
  - `import_tunerstudio()` reads project.properties and converts format
  - Copies CurrentTune.msq, pcVariableValues.msq, restore points
  - Extracts connection settings (port, baud rate)
  - Preserves INI file and signature

- **New Tauri Commands** (`lib.rs`):
  - `create_restore_point` - Create backup from current tune
  - `list_restore_points` - List all backups for project
  - `load_restore_point` - Load a backup as current tune
  - `delete_restore_point` - Remove a backup
  - `import_tunerstudio_project` - Import TS project folder

- **Bug Fix**: Table editor blue highlighting caused by CSS `::selection`
  - Added `user-select: none` to `.table-editor` in TableEditor.css

### Resilient ECU Sync & Mismatch Handling - Completed Jan 5, 2026
- **Problem**: ECU protocol error (status 132) shown as scary dialog when INI doesn't match ECU
- **Root Cause**: Sync started immediately after connect before user could respond to mismatch dialog
- **Solution**: Return mismatch info directly from connect, skip auto-sync on mismatch

- **Backend changes** (`lib.rs`):
  - `ConnectResult` struct returns signature + optional mismatch_info directly
  - `SyncResult` struct tracks pages_synced, pages_failed, total_pages, errors
  - `sync_ecu_data` now continues on page failures instead of aborting
  - `SyncProgress` includes `failed_page` field for per-page failure tracking

- **Frontend changes** (`App.tsx`):
  - `ConnectResult` and `SyncResult` TypeScript interfaces added
  - `SyncStatus` state tracks partial sync for status bar indicator
  - `doSync()` helper function with resilient error handling
  - `connect()` now handles mismatch from return value, skips auto-sync
  - Dialog callbacks trigger sync after user decision
  - Status bar shows "⚠ Partial sync (X/Y)" when pages_failed > 0
  - INI change listener uses resilient `doSync()` function

### INI Signature Mismatch Detection & Online Repository - Completed Jan 4, 2026
- **Backend signature comparison system**:
  - `SignatureMatchType` enum: `Exact`, `Partial`, `Mismatch`
  - `SignatureMismatchInfo` struct with ECU signature, INI signature, match type
  - `compare_signatures()` helper function for signature comparison
  - `find_matching_inis_internal()` searches local repository for matches
  - Emits `signature:mismatch` event when ECU/INI signatures don't match

- **New Tauri commands**:
  - `find_matching_inis(ecu_signature)` - Find INIs matching ECU signature
  - `update_project_ini(ini_path, force_resync)` - Switch INI with optional re-sync
  - `check_internet_connectivity()` - Check if GitHub is reachable
  - `search_online_inis(signature)` - Search Speeduino/rusEFI GitHub repos
  - `download_ini(download_url, name, source)` - Download INI from GitHub

- **Online INI repository module** (`online_repository.rs`):
  - `OnlineIniRepository` client with reqwest HTTP
  - `IniSource` enum: `Speeduino`, `RusEFI`, `Custom`
  - GitHub API integration for listing INI files
  - Download and import to local repository

- **SignatureMismatchDialog component**:
  - Shows ECU vs INI signature comparison
  - Lists matching INIs from local repository
  - "Search Online" button opens GitHub search
  - Connectivity check with "No Internet" message
  - Download buttons for online INIs
  - "Continue Anyway" option for advanced users

- **App.tsx integration**:
  - Listens for `signature:mismatch` events
  - Listens for `ini:changed` events (triggers re-sync)
  - Shows SignatureMismatchDialog when mismatch detected

- **Files created/modified**:
  - `crates/libretune-core/src/project/online_repository.rs` - New online repo module
  - `crates/libretune-app/src/components/dialogs/SignatureMismatchDialog.tsx` - New dialog
  - `crates/libretune-app/src/components/dialogs/SignatureMismatchDialog.css` - Styling
  - `crates/libretune-app/src-tauri/src/lib.rs` - New commands and AppState field

### Dashboard Visual Fixes & Context Menu - Completed Jan 4, 2026
- **Fixed visual glitches**:
  - Canvas transform accumulation: Added `ctx.setTransform(1,0,0,1,0,0)` reset before scaling
  - Added null/undefined guards to `tsColorToRgba()` and `tsColorToHex()` functions
  - Added bounds checking for gauge position values (clamp to 0-1 range)
  - Added default values for analog gauge angles (225° start, 270° sweep)

- **Removed hardcoded reference paths**:
  - `list_available_dashes()` now uses `get_dashboards_dir()` helper
  - Dashboards stored in `<app_data>/dashboards/` (cross-platform)
  - Supports `.ltdash.xml` (native) and `.dash` (TunerStudio import)

- **Auto-generated default dashboards**:
  - Creates Basic, Tuning, Racing dashboards on first run
  - `create_default_dashboard_files()` function in lib.rs
  - Files saved as `.ltdash.xml` format

- **Right-click context menu** (`GaugeContextMenu.tsx`):
  - Reload Default Gauges
  - LibreTune Gauges → (categories from INI)
  - Reset Value
  - Background → (color, dither, image, position)
  - Antialiasing Enabled (toggle)
  - Designer Mode (toggle)
  - Gauge Demo (animates gauges with fake data)

- **Gauge interactivity enabled**:
  - Removed `pointer-events: none` from gauges
  - Added hover glow effect on gauges
  - Added designer mode styles (dashed borders, selection highlight)
  - Right-click opens context menu on gauge or background

### TunerStudio Dashboard Rewrite - Completed Jan 4, 2026
- **Complete rewrite of dashboard system to use TunerStudio format natively**:
  - Replaced TabbedDashboard with new TsDashboard component
  - New files created:
    - `crates/libretune-app/src/components/dashboards/TsDashboard.tsx` - Main dashboard with selector
    - `crates/libretune-app/src/components/dashboards/TsDashboard.css` - Styling
    - `crates/libretune-app/src/components/dashboards/dashTypes.ts` - TypeScript types matching Rust
    - `crates/libretune-app/src/components/gauges/TsGauge.tsx` - Canvas gauge renderer (7 types)
    - `crates/libretune-app/src/components/gauges/TsIndicator.tsx` - Boolean indicator renderer
  
- **Backend commands added** (`lib.rs`):
  - `get_dash_file(path: String) -> DashFile` - Load full DashFile structure
  - `list_available_dashes() -> Vec<DashFileInfo>` - List available .dash files

- **TsGauge implementation** (7 of 13 GaugePainter types):
  - BasicReadout: Digital numeric display with units
  - HorizontalBarGauge: Horizontal progress bar with gradient
  - VerticalBarGauge: Vertical progress bar with gradient  
  - AnalogGauge: Classic circular dial with needle, ticks, warning arcs
  - AsymmetricSweepGauge: Curved sweep gauge with arc
  - HorizontalLineGauge: Horizontal line indicator
  - VerticalDashedBar: Vertical dashed bar gauge

- **App.tsx integration**:
  - Replaced `TabbedDashboard` import with `TsDashboard`
  - Removed legacy indicator settings (indicatorColumnCount, indicatorFillEmpty, indicatorTextFit)
  - Dashboard now loads TunerStudio .dash files from `reference/TunerStudioMS/Dash/`

### TunerStudio Dashboard Format Implementation - Completed Jan 4, 2026
- **Implemented full TunerStudio dashboard XML format support**:
  - Created new `dash` module in libretune-core with parser and writer
  - Files: `crates/libretune-core/src/dash/{mod.rs,types.rs,parser.rs,writer.rs}`
  - XML namespace: `http://www.EFIAnalytics.com/:dsh` and `:gauge`
  - Supports file format version 3.0

- **Data structures implemented** (`dash/types.rs`):
  - `TsColor`: ARGB color with CSS hex and Java-style integer conversion
  - `GaugePainter` enum: 13 gauge types (AnalogGauge, BasicReadout, HorizontalBarGauge, etc.)
  - `IndicatorPainter` enum: LED and image-based indicators
  - `GaugeConfig`: 40+ properties matching TunerStudio exactly
  - `IndicatorConfig`: Boolean indicator with on/off states
  - `DashComponent` enum: Gauge | Indicator
  - `GaugeCluster`: Container with background, embedded images, components
  - `DashFile`/`GaugeFile`: Top-level file structures with bibliography and version info

- **XML parsing** (`dash/parser.rs`):
  - Parses TunerStudio .dash and .gauge files
  - Handles color elements with ARGB attributes
  - Supports embedded base64 images/fonts
  - Unit tests for parsing and color conversion

- **XML writing** (`dash/writer.rs`):
  - Writes TunerStudio v3.0 format
  - Round-trip test validates parse → write → parse produces same data

- **Backend commands updated** (`lib.rs`):
  - `save_dashboard_layout`: Now writes TunerStudio XML format
  - `load_dashboard_layout`: Reads XML (with JSON fallback for backward compatibility)
  - `create_default_dashboard`: Creates dashboard from template (basic, racing, tuning)
  - `get_dashboard_templates`: Returns available template info

- **Dashboard templates created** (3 legally-distinct layouts):
  - **Basic**: Essential gauges - RPM, AFR, Coolant, IAT, TPS, MAP, Battery, Advance, VE, PW
  - **Racing**: Large center RPM with oil pressure, water temp, speed, AFR, boost, fuel
  - **Tuning**: 3x3 grid of tuning-relevant readouts (RPM, AFR, MAP, TPS, VE, ADV, EGT, PW, DUTY)

- **Frontend updates**:
  - `TabbedDashboard.tsx`: Added template selector dialog and "New from Template" button
  - Added `DashboardTemplateInfo` interface
  - Added template loading useEffect and `handleCreateFromTemplate` function
  - `TabbedDashboard.css`: Added template selector styles

- **Dependencies added**:
  - `quick-xml = { version = "0.37", features = ["serialize"] }` - XML parsing
  - `base64 = "0.22"` - Embedded resource encoding
  - `chrono = { workspace = true }` - Date formatting for bibliography

### Realtime Streaming & AutoTune Heatmaps - Completed Dec 26, 2025
- **Implemented event-based realtime streaming**:
  - Added `start_realtime_stream` and `stop_realtime_stream` Tauri commands
  - Backend spawns tokio task emitting `realtime:update` events every 100ms
  - Frontend listens to events instead of polling (fallback to polling if events fail)
  - Files: `lib.rs` (backend), `App.tsx` (frontend)

- **Implemented AutoTune heatmap calculations**:
  - Added `get_autotune_heatmap` command returning weighting and change magnitude per cell
  - Frontend fetches heatmap data and renders overlays in AutoTune component
  - Added unit test for heatmap recommendation accumulation
  - Files: `lib.rs` (AutoTuneHeatEntry struct + command), `AutoTune.tsx`, `tests/autotune_heatmap.rs`

- **Fixed dashboard gauge layout**:
  - Adjusted gauge positions and sizes (x: 0.05-0.65, width: 0.25-0.30) to prevent overlap
  - Increased container min-height to 500px and reduced padding for better space usage
  - Files: `TabbedDashboard.tsx`, `TabbedDashboard.css`

- **Fixed WebKit launch crash**:
  - Root cause: Snap environment vars caused WebKit to load incompatible libpthread
  - Created `scripts/tauri-dev.sh` wrapper to launch with sanitized environment
  - Documented fix in AGENTS.md

### Trademark Cleanup - Completed Dec 26, 2025
- **Renamed "VE Analyze" to "AutoTune"** throughout entire codebase to avoid TunerStudio trademark
  - Frontend: `VEAnalyze.tsx` → `AutoTune.tsx`
  - Backend: `ve_analyze.rs` → `autotune.rs`
  - All structs/functions renamed (VEAnalyzeState → AutoTuneState, etc.)
  
- **Replaced all "TunerStudio" references** in code comments with generic terminology:
  - "TunerStudio-compatible" → "INI definition compatible"
  - "TunerStudio patterns" → "standard ECU tuning patterns"
  - "TunerStudio's features" → "ECU tuning features"
  
- **Files updated (28 total)**:
  - Documentation: README.md, AGENTS.md, IMPLEMENTATION_TODO.md
  - Frontend: All dialog components, HotkeyManager, ActionManagement, mod.rs files
  - Backend: ini/parser.rs, ini/mod.rs, ini/expression.rs, lib.rs

### Gauge Rendering Integration - Completed Dec 26, 2025
- **Fixed gauge display issues**:
  - Removed triple-nested wrappers causing rendering problems
  - Fixed CSS pointer-events blocking interaction
  - Established proper component hierarchy with absolute positioning
  
- **Implemented Analog Dial Gauge**:
  - Canvas-based drawing with 270° arc
  - Major/minor tick marks with value labels
  - Warning zones (orange/red arcs)
  - Animated needle with drop shadow
  - Value display with units
  
- **Wired realtime data to gauges**:
  - Data flow: App.tsx (100ms polling) → TabbedDashboard → GaugeRenderer
  - Default gauges configured: RPM (Analog), AFR (Digital), Coolant (Bar)

### App.tsx Refactoring & Component Extraction - Completed Dec 27, 2025
- **Extracted reusable layout components**:
  - `Header.tsx` - Top bar with ECU status and action buttons
  - `Sidebar.tsx` - Navigation sidebar with menu tree
  - `Overlays.tsx` - All modal overlay dialogs consolidated
  - `DialogRenderer.tsx` - Dialog rendering utilities
  - Files: `crates/libretune-app/src/components/layout/`

- **Created standalone dialog components**:
  - `RebinDialog.tsx` - Table re-binning with add/remove bins, linear spacing, interpolation
  - `CellEditDialog.tsx` - Cell value editor with +/- buttons, validation, min/max limits
  - Files: `crates/libretune-app/src/components/dialogs/`

- **Reduced App.tsx complexity**:
  - Reduced from 1,157 lines to 626 lines (46% reduction)
  - Consolidated 10 boolean dialog states into OverlayState object
  - Added openOverlay/closeOverlay helper functions

- **Integrated new dialogs into TableEditor2D**:
  - Added handleRebin(newXBins, newYBins, interpolateZ) callback
  - Added handleCellEditApply(value) for cell editing
  - Added onCellDoubleClick prop to TableGrid component

### CI/CD & Unit Tests - Completed Dec 27, 2025
- **Created GitHub Actions CI workflow**:
  - File: `.github/workflows/ci.yml`
  - 4 jobs: test, format, frontend, build
  - Multi-platform builds (ubuntu, macos, windows)
  - Runs on push to main and pull requests

- **Added table_ops unit tests**:
  - File: `crates/libretune-core/tests/table_ops.rs`
  - Tests for: rebin_table, scale_cells, set_cells_equal, interpolate_cells
  - 5 passing tests (smooth_table tests added once bug was fixed)

- **Added platform-specific corpus tests** (Jan 2026):
  - File: `crates/libretune-core/tests/corpus.rs`
  - `test_parse_all_corpus_inis()` - All 687 INI files in reference/ecuDef must parse (100% pass)
  - `test_speeduino_ini_fields()` - Speeduino-specific validation
  - `test_rusefi_ini_fields()` - rusEFI validation (excludes FOME/epicEFI)
  - `test_fome_ini_fields()` - Tests ALL FOME files (currently 2)
  - `test_epicefi_ini_fields()` - Samples 10 epicEFI files for efficiency

- **Test results**: 84+ passed, 2 ignored across all test files

### Known Issues
- (none currently tracked at this level — see CHANGELOG / issue tracker)

### lastOffset Keyword Support - Completed Dec 31, 2025
- **Root Cause**: Constants like `afrTable` use `lastOffset` keyword instead of numeric offset
  - INI line: `afrTable = array, U08, lastOffset, [16x16], "AFR", 0.1, 0.0, 7, 25.5, 1`
  - Parser was returning None when offset couldn't parse as u16, skipping the constant entirely
  
- **Implementation**:
  - Added `last_offset: u16` field to `ParserState` struct (parser.rs)
  - `last_offset` resets to 0 when page changes
  - After parsing each constant, `last_offset` is updated to `offset + size_in_bytes`
  - `parse_constant_line()` now accepts `last_offset` parameter
  - When offset field equals "lastOffset" (case-insensitive), uses the running counter value
  
- **Files modified**:
  - [parser.rs](crates/libretune-core/src/ini/parser.rs) - ParserState, parse_constants_entry
  - [constants.rs](crates/libretune-core/src/ini/constants.rs) - parse_constant_line signature and logic
  
- **Test added**: `test_parse_constant_line_lastoffset` verifies keyword handling

### MenuBar Duplicate Key Fix - Completed Dec 31, 2025
- **Issue**: React warning about duplicate keys for menu separators
- **Fix**: Updated `renderMenuItem()` to use index-based unique keys
- **File**: [MenuBar.tsx](crates/libretune-app/src/components/layout/MenuBar.tsx)

### PcVariables & std_separator Fix - Completed Dec 31, 2025
- **Issue 1 - std_separator showing as menu item**:
  - Root Cause: `std_separator` targets created `MenuItem::Std` instead of `MenuItem::Separator`
  - Fix: Added check for `target == "std_separator"` before the `target.starts_with("std_")` check in [parser.rs](crates/libretune-core/src/ini/parser.rs#L1242)

- **Issue 2 - PcVariables not available to dialogs** ("Loading..." shown):
  - Root Cause: `[PcVariables]` like `rpmwarn`, `rpmdang` were only stored as byte values, not full `Constant` structs
  - Fix: Added `parse_pc_variable_line()` function to create proper constants from PcVariables
  
- **Implementation**:
  - Added `is_pc_variable: bool` field to `Constant` struct (default `false`)
  - Added `parse_pc_variable_line()` in [constants.rs](crates/libretune-core/src/ini/constants.rs) - parses PcVariable format (no offset field)
  - Updated `parse_pc_variable_entry()` to use new function and store in `def.constants`
  - Added `default_values: HashMap<String, f64>` to `EcuDefinition` for INI defaults
  - Added `[Defaults]` section parsing (`defaultValue = name, value` entries)
  - Added `local_values: HashMap<String, f64>` to `TuneCache` for PC variable storage
  - Updated `get_constant_value` to check `is_pc_variable` and return from local cache or defaults
  - Updated `update_constant` to store PC variables locally instead of writing to ECU

- **Value Resolution Order** for PcVariables:
  1. User-set value in `cache.local_values`
  2. INI default in `def.default_values`
  3. Constant min value (last resort)

- **Tests added**: `test_parse_pc_variable_line_scalar`, `test_parse_pc_variable_line_bits`

### Current Status
- **Build Status**: All builds passing (Rust + TypeScript)
- **Test Status**: 84+ tests passing, 2 ignored
- **CI Status**: GitHub Actions workflow ready
- **Trademark Status**: Clean - all proprietary terminology removed
- **UI Status**: Gauges rendering correctly with live data; Dashboard tab protected from accidental close
- **Backend Status**: AutoTune module functional with heatmap support
- **Realtime Streaming**: Event-based streaming (50ms intervals) with `try_lock()` contention handling and lock-holder diagnostics
- **Connection Lock**: `get_all_constant_values` no longer holds connection lock; reads from cache/tune only
- **Cross-Platform**: Fully cross-platform path handling (Windows/macOS/Linux)
- **Dashboard Format**: TunerStudio XML format support with 3 default templates

### Cross-Platform Path Implementation - Completed
- **Replaced hardcoded Unix paths** with Tauri's cross-platform APIs:
  - `get_app_data_dir()` - Uses `tauri::AppHandle::path().app_data_dir()` with `dirs` crate fallback
  - `get_projects_dir()` - Cross-platform projects directory
  - `get_definitions_dir()` - Cross-platform ECU definitions directory
  - `get_settings_path()` - Cross-platform settings.json location

- **Updated lib.rs commands**:
  - `get_available_inis()` - Now accepts `app: tauri::AppHandle`
  - `load_ini()` - Now uses `Path::new(&path).is_absolute()` instead of Unix-specific check
  - `auto_load_last_ini()` - Now accepts app handle
  - `save_tune()` - Uses `Project::projects_dir()` from libretune-core
  - `list_tune_files()` - Uses cross-platform path resolution
  - `list_dashboard_layouts()` - Uses cross-platform path resolution

- **Updated dashboard.rs**:
  - `get_dashboard_file_path()` - Uses `Project::projects_dir()` from project module

- **Added Linux-only guard** in serial.rs:
  - `/dev` directory fallback scan wrapped in `#[cfg(target_os = "linux")]`

- **Added dirs crate** to libretune-app/Cargo.toml for fallback path resolution

### WebKit / Tauri Launch Fix
**Issue**: Tauri app crashed on startup with WebKit internal error due to Snap environment variable leakage causing libpthread symbol lookup failures.

**Solution**: Launch Tauri with a sanitized environment to prevent Snap library paths from interfering:
```bash
./scripts/tauri-dev.sh
```

Or manually:
```bash
env -i PATH="$PATH" HOME="$HOME" DISPLAY="$DISPLAY" XAUTHORITY="$XAUTHORITY" \
  XDG_RUNTIME_DIR="$XDG_RUNTIME_DIR" TERM="$TERM" \
  bash -lc 'cd crates/libretune-app && npm run tauri dev'
```

This preserves only essential environment variables (PATH, HOME, DISPLAY) and removes Snap-related vars that cause WebKit to load incompatible libraries.

### Multi-ECU Support & Dynamic Configuration - Completed Dec 31, 2025

**Table Map Name Lookup Fix** (fixes "Fuel Table" not opening):
- **Root Cause**: INI `[TableEditor]` format: `table = tableName, mapName, "Title", page`
  - Tables indexed by `tableName` (e.g., "veTable1Tbl")
  - Menus reference tables by `mapName` (e.g., "veTable1Map")
  - Lookup was failing because it only checked by tableName

- **Changes made**:
  - Added `map_name: Option<String>` field to `TableDefinition` in [tables.rs](crates/libretune-core/src/ini/tables.rs)
  - Added `table_map_to_name: HashMap<String, String>` to `EcuDefinition` in [mod.rs](crates/libretune-core/src/ini/mod.rs)
  - Updated parser to store map_name and build reverse lookup in [parser.rs](crates/libretune-core/src/ini/parser.rs)
  - Added `get_table_by_name_or_map()` method for fallback lookup
  - Updated all `def.tables.get()` calls in [lib.rs](crates/libretune-app/src-tauri/src/lib.rs) to use new resolver

**Channel Discovery API** (enables dynamic status bar & dashboard):
- Added Tauri commands:
  - `get_available_channels()` - Returns all output channels from INI [OutputChannels]
  - `get_status_bar_defaults()` - Returns suggested channels from FrontPage or common defaults

**Dynamic Status Bar** (App.tsx):
- Removed hardcoded "RPM" and "AFR" status indicators
- Status bar now shows channels from `get_status_bar_defaults()` API
- Falls back to common channel names (RPM, AFR, MAP, TPS, coolant) if FrontPage unavailable
- Added `statusBarChannels` state initialized from backend

**Dynamic Dashboard Gauges** (TabbedDashboard.tsx):
- Removed 5 hardcoded gauge definitions (rpm, afr, clt, tps, map)
- Dashboard now builds gauges from:
  1. FrontPage gauge references (if available)
  2. First 4 gauges from [GaugeConfigurations] (fallback)
  3. Minimal single-gauge fallback (last resort)
- Added `BackendGaugeInfo` interface matching lib.rs `GaugeInfo` struct
- `buildGaugeConfig()` helper creates GaugeConfig from INI gauge definitions
- Min/max/units/warnings now come from INI instead of hardcoded values

**Files modified**:
- Backend: tables.rs, mod.rs, parser.rs, lib.rs
- Frontend: App.tsx, TabbedDashboard.tsx

### Comprehensive User Manual Documentation Audit - Completed Feb 3, 2026
- **Overall Task**: Systematic review of entire project to ensure all implemented features are documented in user manual
- **Methodology**: Audited MenuBar.tsx menu items against existing documentation, identified gaps, created comprehensive new docs

- **Audit Results**: 
  - Total menu items: 30+
  - Documented items: 20 (67%)
  - Undocumented items identified: 10 (33%)
  - All gaps now closed with new documentation

- **Undocumented Features Found**:
  1. Performance Calculator (Tuning menu) - ✅ NOW DOCUMENTED
  2. Diagnostic Loggers (Tuning menu) - ✅ NOW DOCUMENTED  
  3. Table Comparison (Tools menu) - ✅ NOW DOCUMENTED
  4. Action Manager (Tools menu) - ✅ NOW DOCUMENTED
  5. Reset to Defaults (Tools menu) - ✅ NOW DOCUMENTED
  6. Tooth Logger (Tuning menu) - ✅ NOW DOCUMENTED
  7. Composite Logger (Tuning menu) - ✅ NOW DOCUMENTED
  8. Settings & Preferences (File menu) - ✅ NOW DOCUMENTED
  9. Data Logger details (View menu) - ✅ ENHANCED
  10. ECU Console (Tools menu - rusEFI only) - ✅ REFERENCE ADDED

- **New Documentation Created** (~1,900 lines total):
  1. **Performance Calculator Guide** (`docs/src/features/performance-calculator.md`, 400+ lines)
     - Vehicle specifications (weight, tires, gearing, drag coefficient)
     - Engine settings (type, displacement, target AFR, boost)
     - Understanding power/torque curves and acceleration times
     - Factors that affect results (tuning impact, vehicle impact, environmental)
     - Workflow examples (stock NA, turbocharged, tune comparisons)
     - Real-world scenarios with examples
     - Limitations and disclaimers
     - Physics explanations for accuracy

  2. **Diagnostic Loggers Guide** (`docs/src/features/diagnostic-loggers.md`, 350+ lines)
     - Tooth Logger: Individual crank teeth timing analysis, when to use, configuration, troubleshooting
     - Composite Logger: Multi-signal synchronization, primary/secondary timing, voltage monitoring
     - Common issues and solutions (missing teeth, noisy signals, sync problems)
     - Signal interpretation guide (good vs bad data)
     - Integration with AutoTune and dashboards
     - Data export options

  3. **Tools Guide** (`docs/src/features/tools.md`, 350+ lines)
     - Table Comparison: Side-by-side tune diffing, comparison modes (values/percentages/heatmap)
     - Use cases (verifying AutoTune, documenting progression, identifying problems)
     - Action Manager: Record and replay tuning actions, templates, collaboration
     - Reset to Defaults: Emergency tune reset with warnings
     - Action types and export formats
     - Workflow examples

  4. **Settings & Preferences Guide** (`docs/src/getting-started/settings.md`, 450+ lines)
     - Connection settings (port, baud rate, timeouts, reconnection)
     - Display preferences (theme, font size, table grid)
     - Unit preferences (temperature, pressure, speed, AFR/Lambda)
     - Version control (Git integration, branches, auto-commit)
     - AutoTune defaults (authority limits, filters)
     - Dashboard, logging, calculator defaults
     - Advanced settings (validation, keyboard, networking)
     - Reset options and backup information
     - First-time setup and tuning prep workflows

- **Documentation System Updates**:
  1. **toc.json** (`crates/libretune-app/public/manual/`):
     - Added 4 new entries to navigation structure
     - Core Features: +3 (Performance Calculator, Diagnostic Loggers, Tools)
     - Getting Started: +1 (Settings & Preferences)

  2. **docs/src/SUMMARY.md**:
     - Added 4 new markdown links to match toc.json structure
     - Maintains consistency between in-app and static documentation

  3. **File Sync**:
     - All 4 new .md files created in BOTH locations:
       - `crates/libretune-app/public/manual/` (in-app manual)
       - `docs/src/` (static website documentation)
     - Keeps dual documentation systems synchronized

- **Documentation Quality**:
  - Consistent formatting with existing manual pages
  - Cross-links between related documentation pages
  - "See Also" sections pointing to complementary features
  - Real-world examples and use cases
  - Troubleshooting sections for diagnostic tools
  - Warnings and limitations clearly marked
  - Keyboard shortcuts documented where applicable

- **Outcome**:
  - ✅ Zero undocumented menu items - all features now have comprehensive docs
  - ✅ ~1,900 new lines of documentation across 4 files
  - ✅ Proper TOC integration for navigation sidebar
  - ✅ Dual documentation maintained (in-app + static website)
  - ✅ Ready for next release with complete feature coverage

### Java Plugin System Deprecation - Completed Feb 4, 2026
- **Overall Task**: Deprecate Java/JVM plugin system in favor of native WASM plugin system (Sprint 3)
- **Status**: Step 1 Complete - UI disabled, deprecation notices added, grace period begins
- **Timeline**: 2-4 releases (6-12 months) before complete removal

- **Step 1 Implementation (Feb 4, 2026)**:
  1. **Created** (`DEPRECATION_NOTICE.md`):
     - Comprehensive 400-line deprecation announcement
     - Timeline: Feb 4, 2026 → Grace period → Removal (TBD)
     - Migration guide preview (Java → WASM)
     - Community feedback request
     - FAQ section addressing user concerns
     - Technical details on affected components (~5,100 lines)
  
  2. **Updated** (`App.tsx`):
     - Commented out "Plugins..." menu item in Tools menu
     - Added deprecation comment with reference to DEPRECATION_NOTICE.md
     - Users cannot access Java plugin UI in new builds
  
  3. **Updated** (`lib.rs`):
     - Added deprecation warnings to `load_plugin()` command
     - Added deprecation warnings to `unload_plugin()` command
     - Added deprecation warnings to `get_plugin_ui()` command
     - All Java plugin commands now log ⚠️ warnings to stderr
  
  4. **Updated** (`AGENTS.md`):
     - Marked "Add plugin system" as COMPLETED (WASM system)
     - Added "Java/JVM plugin system" as DEPRECATED entry
     - This section documents the deprecation process

- **Affected Components** (~5,100 lines total):
  - **Java Source**: 19 files (~2,000 lines)
    - `plugin-host/src/main/java/com/libretune/pluginhost/` (8 files)
    - `plugin-host/src/main/java/com/tunerstudio/plugin/api/` (11 stubs)
  - **Rust Backend**: 4 files (~1,042 lines)
    - `src/plugin/{mod.rs,manager.rs,bridge.rs,types.rs}`
  - **TypeScript Frontend**: 7 files (~1,878 lines)
    - `src/components/plugin/` (PluginPanel, SwingRenderer, EventBridge, etc.)
  - **Tauri Commands**: 8 commands (~192 lines)
  - **Build System**: Gradle files, bundled JAR resources

- **Rationale**:
  - **Maintenance Burden**: Separate Java codebase, Gradle build, JRE detection
  - **Security Concerns**: Full JVM permissions, no sandboxing, no resource limits
  - **External Dependency**: Requires JRE 11+ on user systems
  - **Architectural Redundancy**: WASM plugin system provides superior isolation
  - **User Confusion**: Two competing plugin systems with no clear guidance

- **WASM Plugin System** (Sprint 3 - Active):
  - Location: `crates/libretune-core/src/{plugin_system.rs,plugin_api.rs}`
  - Features: Permission model, sandboxing, no external dependencies
  - Tests: 37 unit tests (18 plugin_system + 19 plugin_api)
  - Documentation: SPRINT_3_SUMMARY.md (comprehensive implementation guide)
  - UI: PluginPanel.tsx (250+ lines, glass-card design)

- **Next Steps** (Completed Steps 1-3, Feb 4-5, 2026):
  - [x] **Step 1**: Add deprecation notices and disable UI (Feb 4, 2026)
  - [x] **Step 2**: Create migration guide documentation (Feb 5, 2026)
  - [x] **Step 3**: Update documentation indices (Feb 5, 2026)
  - [ ] **Step 4**: Grace period monitoring (ongoing, 2-4 releases)
  - [ ] **Step 5**: Remove all Java plugin code after grace period (~5,100 lines)

- **Community Impact**:
  - **Unknown**: No telemetry on Java plugin usage
  - **Risk**: Users may rely on TunerStudio JAR plugins
  - **Mitigation**: Grace period, migration guide, example WASM plugins (Sprint 4)

- **Documentation Status**:
  - ✅ DEPRECATION_NOTICE.md created (comprehensive, 400+ lines)
  - ✅ README.md updated with deprecation notice
  - ✅ Migration guide created (docs/src/reference/java-to-wasm-migration.md)
  - ✅ Documentation indices updated (SUMMARY.md + toc.json)
  - ✅ Dual documentation system synchronized (docs/src + public/manual)
  - ⏳ User-facing announcement (website/forum TBD)

- **Code Status**:
  - ✅ UI disabled (menu item commented out)
  - ✅ Backend warnings added (stderr logging)
  - ✅ AGENTS.md updated (this section)
  - ✅ All code still functional (but deprecated)
  - ⏳ Removal scheduled for after grace period (Steps 4-5)
