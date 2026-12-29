# GPUI migration plan

Replace the Tauri + React UI with a native Rust UI built on
[gpui-kit](https://github.com/longbridge/gpui-kit), on top of the
Tauri-free `libretune-backend` crate (step 1, merged as #393–#422).

## How we work

- All GPUI work lives on one long-lived branch, `gpui`, pushed to the
  maintainer's fork after every working session. No pull requests until the
  whole migration is done; then one PR (or a split) and the licence change.
- Main is merged in about weekly. Never rebased, never force-pushed.
- The Tauri app was left untouched on this branch until 2026-12-22, so merges
  from main stayed clean, then removed (M11). From here a merge that changes
  `crates/libretune-app` conflicts: keep the deletion, and port the change.
  The new UI is its own crate, `crates/libretune-gpui`.
- gpui-kit is pinned (`=0.13.0`, on gpui `=0.3.0`) and bumped on purpose.
- Logic stays in `libretune-backend` / `libretune-core`; the UI crate only
  draws and forwards.
- Every milestone ends with a build the maintainer tests by hand.
- `parity.md` lists every screen, dialog and command of the current app.
  "Done" means every line is ticked.

## Running

```bash
cargo run -p libretune-gpui          # uses the saved appearance (Settings, ⌘,)
cargo run --release -p libretune-gpui   # judge smoothness here: debug GPUI is far slower
LIBRETUNE_APPEARANCE=day cargo run -p libretune-gpui   # night/day for this run only
LIBRETUNE_DEBUG_OPEN="Trigger,Settings:Units" cargo run -p libretune-gpui
LIBRETUNE_DEBUG_SEARCH="dwell" cargo run -p libretune-gpui   # start with a sidebar search
LIBRETUNE_DEBUG_TOAST=1 cargo run -p libretune-gpui            # one toast of each kind and the error dialog
LIBRETUNE_DEBUG_OPEN=Settings LIBRETUNE_DEBUG_SETTINGS_SEARCH="status bar" cargo run -p libretune-gpui
# Turn the mouse wheel at a point of the window (x,y,by), 8 s after the start:
LIBRETUNE_DEBUG_WHEEL="900,500,-600" cargo run -p libretune-gpui
```

`LIBRETUNE_DEBUG_OPEN` (debug builds only) opens tabs at start by sidebar
label, and `LIBRETUNE_DEBUG_SIZE=900x700` sets the first window's size, for
screenshots. `LIBRETUNE_DEBUG_DATA=<folder>` uses that folder instead of the
real app data (appearance, layout, pane layouts), so test runs never change
the user's. Such a run is a screenshot run: its window floats without focus,
doesn't bring the app forward, and lets clicks through (macOS), so it never
takes input meant for the user's own LibreTune window.
`LIBRETUNE_DEBUG_MENUS=1` puts the menus in the title bar on macOS too, to
check it as Windows and Linux have it. `LIBRETUNE_LOG=info` (release builds
too) prints what GPUI logs, such as the graphics card it chose.
`LIBRETUNE_DEBUG_SLOW_MOTION=30` slows every animation 30 times, to see one
or screenshot it mid-way; `LIBRETUNE_DEBUG_OPEN=…,Sidebar` toggles the
sidebar two seconds after start, and `…,Folders` opens or closes every
sidebar folder, and `…,Tool:<id>` opens a Tools menu tool (ids in
`libretune_core::tools_menu`), and `…,Table:<name>` opens a table by its
INI name (`Table:veTableTbl`), sidebar entry or not;
`LIBRETUNE_DEBUG_TABLE_SCROLL=300,400` starts its values scrolled, to see
the headers follow. `LIBRETUNE_DEBUG_TABLE_EDIT=55.5` types into the
first cell once a table loads (`55.5!` also presses Enter), one key at a time;
`LIBRETUNE_DEBUG_TABLE_SELECT=c0,r0,c1,r1[,…]` selects a block first (each
further four add one); `LIBRETUNE_DEBUG_TABLE_OP=interpolate|across|down|smooth|equal|multiply[:n]|add[:n]|copy|paste|lock|select:c0,r0,c1,r1|save:<path>|load:<path>|rebin|rebinx:<first>,<last>|generate|generated[:rebuild]|reset|flip|fillright|filldown` (`rebin` opens the dialog; `rebinx` spreads the X bins evenly and prints `[rebin]`) then runs operations in turn, `+` between them (an amount applies Multiply / Add, without one its bar stays open; `copy` writes the real clipboard, so leave it out of screenshot runs); `LIBRETUNE_DEBUG_TABLE_UNDO=n` then undoes n changes. `LIBRETUNE_DEBUG_OPEN=Dialog:<name>` opens an INI dialog (or `std_*` panel) by name, `Help:<name>` an INI help topic; `LIBRETUNE_DEBUG_DIALOG_OP=set:<constant>,<value>` writes once through it (`ask:<command>` opens a command button's warning instead; nothing is sent), and every read of the page prints it on one line as `[dialog]`. `Std:<name>` opens a built-in `std_*` view (`Std:std_ms2geno2`). `LIBRETUNE_DEBUG_INI=<file>` runs the demo on another ECU definition (a Speeduino one has the calibration presets).
`LIBRETUNE_DEBUG_TABLE_CLICK=c,r` clicks a cell after typing (a click away).
`LIBRETUNE_DEBUG_TABLE_STEPS=n` presses Increase n times at once (a held key;
set `LIBRETUNE_DEBUG_TABLE_EDIT=` empty to run the hooks without typing). `LIBRETUNE_DEBUG_PANIC=1` crashes two
seconds after start, to see the crash report at the next start. The appearance is saved in `appearance.json` in the
app data folder.
`LIBRETUNE_DEBUG_TABLE_MODE=3d[:yaw,pitch]` opens tables as surfaces.
`LIBRETUNE_DEBUG_OPEN=…,Tab:<duplicate|pin|unpin|left|right|pane|close|others>@<index>` runs a tab menu command on the focused pane's tab. `LIBRETUNE_DEBUG_OPEN=…,Curve:<name>` opens a curve; `LIBRETUNE_DEBUG_CURVE_OP=select:a,b|interpolate|smooth|set:<v>|x:<i>,<v>|drag:<i>,<fy>|undo` (`+` between) runs curve edits and prints `[curve]` lines. `LIBRETUNE_DEBUG_OPEN=…,Burn` burns 3 s after start and prints `[burn] <result>` (pins used twice raise a native prompt: don't use it in screenshot runs while the demo has them).

At start it reopens what was open when it quit: the demo ECU, else the last
project, else the welcome screen (New Project, Open Project…, Demo ECU and
the recent projects). Settings, dashboards and projects are where LibreTune
0.1 keeps them (`com.libretune.app` in the app data folder,
`LibreTuneProjects` in Documents, the INI library in `LibreTune/definitions`);
a `LIBRETUNE_DEBUG_DATA` run keeps everything in its own folder, and
`LIBRETUNE_DEBUG_KEYCHAIN=off` keeps a run off the system keychain.
`LIBRETUNE_DEBUG_START=demo|welcome|last|<project folder>` picks what opens
(a screenshot run starts the demo unless told otherwise);
`LIBRETUNE_DEBUG_NEW_PROJECT=1` opens the New Project wizard on the welcome screen (`=offline`: the definition-first dialog) and
`LIBRETUNE_DEBUG_CREATE=<name>,<ini file>` imports the INI, makes a project
with it and opens it.
`LIBRETUNE_DEBUG_CONNECT=dialog` opens ECU › Connect… once a project is open;
`LIBRETUNE_DEBUG_CONNECT=tcp:<host>:<port>[,disconnect:<s>]` connects there
(and disconnects later), printing `[connect]` lines. `LIBRETUNE_DEBUG_TUNE_DIFF=ecu|project`
settles a tune difference found on connect without the dialog. `LIBRETUNE_DEBUG_INI_MISMATCH=[backup,]continue|disconnect|use`
answers the different-firmware dialog the same way (use: the first
definition offered), printing `[ini-mismatch]` lines. `LIBRETUNE_DEBUG_NEW_PROJECT=1` opens the New Project wizard (`=offline`: the definition-first dialog); with it `LIBRETUNE_DEBUG_NEW_ECU=tcp:<host>:<port>` fills in TCP and presses Detect, `LIBRETUNE_DEBUG_NEW_ECU_INI=<file>` stands in for Choose .ini… and `LIBRETUNE_DEBUG_NEW_ECU_CREATE=1` presses Create and Connect. `LIBRETUNE_DEBUG_START=welcome LIBRETUNE_DEBUG_IMPORT_TS=<folder>` shows the import preview for a TS project folder and `LIBRETUNE_DEBUG_IMPORT_TS_GO=1` presses Import. `LIBRETUNE_DEBUG_OPEN=BaseMap` opens Tools › Generate Base Map… and `LIBRETUNE_DEBUG_BASE_MAP_WRITE=1` writes it at once. `LIBRETUNE_DEBUG_OPEN=History` opens File › History… 4 s in (after start-up edits) and `…=Checkpoint` the checkpoint dialog; `LIBRETUNE_DEBUG_CHECKPOINT=<name>` adds one 3 s in (`[checkpoint]`). `LIBRETUNE_DEBUG_LOAD_TUNE=<file>` loads a tune as Load Tune would (`[load-tune]`); `LIBRETUNE_DEBUG_OPEN=LoadTune` opens the dialog and `…=Audit` the load audit. `LIBRETUNE_DEBUG_TEMP_UNITS=c|f` answers the temperature-units question (`[temp-units]`). `LIBRETUNE_DEBUG_ONLINE_INI=1` opens
Search for INI Online once the session is open (seed
`<data>/online_ini_cache.json` with a fresh listing so it doesn't scan the
real sources). A simulator served over
TCP stands in for an ECU.

## Status

- **M0 done (2026-12-11)**: window, Graphite night/day theme from
  `lt.css` (tested against it), backend bridge with coalesced realtime
  updates, the INI front page's gauges live from the demo ECU (INI titles,
  units, decimals, warning/danger colours), stream rate in the status bar.
  After the first hand test: ⌘Q quits (native app menu), closing the
  window quits, and text is one step larger (body 14, labels 13). M1 adds a
  text-size setting on top.
- **M1 done (built 2026-12-11, hand-tested 2026-12-14)**: unified title bar
  (sidebar toggle, ECU name, save/burn/settings; the connection state is in the status bar), sidebar
  tree from the INI `[Menu]` (hidden entries left out, disabled ones greyed,
  icons for dialog/table/curve/built-in/help), tabs (open or switch, close,
  ⌘W, Ctrl+Tab), a placeholder for each kind naming the milestone that brings
  it, status bar with labelled channels. App menus File/Edit/View/ECU/Help:
  the system menu bar on macOS, gpui-kit's `AppMenuBar` in the title bar
  elsewhere; commands of later milestones show greyed out. Settings →
  Appearance: Graphite/Ink, follow system/night/day (follows system changes
  live), comfortable/compact, four text sizes (also ⌘+/⌘−/⌘0), accent.
  Not yet seen: the Windows/Linux title-bar menus (no machine here).
  After the hand test: sizes, fonts and layout now follow the canvas
  (`Main.dc.html`, `Appearance.dc.html`): Inter and IBM Plex Mono bundled,
  the type scale from `lt.css` (body 13, tree 13, tabs and buttons 12.5,
  status bar 12, page headings 20; tested against the file), 52 px title bar,
  240 px sidebar with a filter and expand/collapse all (folders open by
  default). `docs/gpui/lt.css` is the canvas copy again: M0's "one step
  larger" edit is undone, and the Text size setting replaces it.
  Then: the title bar fits narrow windows (text goes step by step: search
  prompt, view labels, pill text, Save/Burn labels, signature and undo/redo;
  steps measured, and wider with larger text), the sidebar resizes by
  dragging its edge (180–420 px, double-click resets to 240), width and
  visibility are kept in `layout.json`, and the window's commands are
  app-level so ⌘\ / ⌃⌘S, ⌘W, ⌘, and Ctrl+Tab work wherever focus is.
  Tabs scroll sideways when they overflow (the active one is brought into
  view), reorder by drag and drop (drop on a tab to take its place, on the
  empty end to move last), and close on middle-click.
  Also built early (from M9): tiled panes (#424, `panes.rs`: drop on an
  edge to split, dividers, keyboard commands, layout saved per project in
  `panes/<project>.json`) and the quit check (#425, `leaving.rs`: ⌘W never
  closes the window, ⇧⌘W does, and leaving asks about an unburned tune).
- **M2–M5 done (hand-tested 2026-12-14)**: table editor and curves, INI
  dialogs, dashboard, project and connection flows. `parity.md` has their
  rows ticked; the ones still open are not built yet, belong to a later
  milestone, can't be tried on macOS, or are left out pending a decision.
- **M10 in progress**: mockups agreed 2026-12-22 (the "Guidance (M10)" row
  of the canvas).
  1. Start Here. *Built 2026-12-22, hand-tested 2026-12-22.* A tab
     (`guide_view.rs`, `ui/steps.rs`) with six steps, five on the demo,
     which has nothing to burn. Backend `guide.rs` works out what's done
     from the project itself (connected, burned and named a checkpoint: its
     change history; logs: the folder; AutoTune: when changes are taken),
     keeps it in `guide/<project>.json` so a done step stays done, and is
     asked every 3 s while the tab or the status bar's "Next: …" shows. The
     tab opens by itself once per project unless `onboarding_completed`
     (main's setting) is on. The sensor check is a page of the tab; core
     `sensor_check` judges the readings, and says nothing it can't know
     with the engine turning. The welcome shows only when nothing opens.
  2. Show me where, and the tour of the window. *Built 2026-12-22, hand-tested
     2026-12-22.* `workspace/hints.rs`: controls keep their place as
     they're laid out (`marked`, `spot`), and an overlay in the workspace
     dims round the one a hint names, its hole left open to the pointer. A
     step's hints go on when their control is pressed; the tour's don't.
     The sensor step has none: its button leads straight there.
  3. The Connect wizard. *Built 2026-12-22, hand-tested the same day.* `connect_wizard.rs`, over the workspace's own
     connect. Backend `probe_port` asks a port for a signature, the
     project's speed and 115 200 first, the slower ones only when no port
     answered; it tells silence, noise and a held port apart. USB ports are
     asked by themselves once the wizard is open, others when pressed. The
     Connect dialog stays, with Find My ECU… in it.
  4. The manual's pages rewritten for this app. *Built 2026-12-22, hand-tested
     2026-12-22.* 38 short pages in `docs/src`, read
     into the binary instead of main's, which stay as they are for the
     Tauri app. They follow a newcomer's order (Getting Started, Tuning,
     AutoTune, Watching and Logging, Your Tune's Files, Tools, AI
     Assistant, Reference); what only developers need is in `docs/technical`.
     Tests check every link, heading and picture, and that each menu item
     and Settings section named exists. The shortcuts page is filled in
     with the keys as they are set (Help › Keyboard Shortcuts opens it).
     Open in browser works once the pages are on main. The
     empty Settings › AutoTune page went too: its set-up is on the tab.
  5. Dropped 2026-12-22: translating the rest of the app (about 2,350
     strings) isn't part of this work. It's open for contributors.
- **M11 started (2026-12-22)**, after the "More themes" row of the canvas.
  1. More themes. *Built 2026-12-22, hand-tested 2026-12-22.* Eight:
     Carbon, Slate, Ember, Lager, Cobalt, Dusk, Pine and Contrast, each a
     whole night and day palette in `lt.css` and `theme/palettes.rs`. Tests
     hold them to `lt.css` and to a minimum contrast, stricter for
     Contrast. The picker shows one card per theme, night and day side by
     side; Mode alone picks the side. A knob or dot on a very light accent
     is dark (`Colors::knob`), and a held button in a theme with strong
     borders takes the accent's tint (`ui::held_button`).
  2. Remove Tauri. *Built 2026-12-22, hand-tested 2026-12-22.* The demo
     definition, translations and icons moved out of `libretune-app` first,
     then the manual became `docs/src`. `scripts/package.sh` makes the
     installers with `cargo-packager`, by the same makers as Tauri's bundler:
     the identifier, product name, package name and MSI upgrade code are kept,
     so an installed 0.1 copy is upgraded, and so are the release feed's keys
     and the signing key, so it can be updated to this app from inside.
     "Install and restart" is `cargo-packager-updater`'s installing, on our
     own reading of the feed (its reader refuses the `.deb` entry). The whole
     update was run on macOS against a local feed with a stand-in new version
     (`LIBRETUNE_DEBUG_OPEN=About:install` in a debug build made with
     `LIBRETUNE_UPDATE_FEED` and `LIBRETUNE_UPDATE_KEY`). The macOS signature
     needs `packaging/entitlements.plist`, or loading a plugin ends the app.
     The `.deb` and AppImage are made on Ubuntu 22.04 (arm64), and the app
     runs on 24.04 on a virtual display. That run found the title bar pushed
     out of the window by the menus, menus that never refreshed, and a
     program running on unseen when no window could open; all fixed. Under
     22.04's software renderer (Mesa 23.2) the window stays blank, as frames
     are drawn but never shown; not tried on 22.04 with a real graphics card.
     Windows and x86_64 Linux are built by CI on the fork, on every push to
     `gpui` until 2026-12-22; from then on by the pull request.
  3. LibreTune's own folders and keychain entry. *Done 2026-12-22*: the
     folders above, instead of the `LibreTune-gpui` ones used until now.
     Tried on data written by v0.1.2's own code: the project with its tune,
     math channels and chat, the dashboards, the INI library and the settings
     are all there, and only `settings.json` changes (new entries). Its git
     history and restore point still read with core, but History doesn't list
     them. What 0.1 kept in the webview's storage can't be
     read: the theme, single units (metric or imperial carries over), vehicle
     specs, AutoTune's options and the AFR calibration start fresh.
     The version is 0.2.0, or test builds would be offered 0.1.2 as an update.
  4. The new logo and app icon. *Built 2026-12-22, hand-tested
     2026-12-22.* The shape alone, without a background, for Windows, Linux, About
     and the README; on a dark tile for macOS, which puts its own behind an
     icon that has none. `branding/` has the vectors and says which file is
     made from which.
- **M9 built (2026-12-21), hand-tested 2026-12-22** in
  `HANDTEST.md`, after the "Palette" and "Windows" boards of the canvas. Panes and the quit prompt were built early (M1).
  1. Find anything, the command palette (#423). *Built 2026-12-21,
     hand-tested 2026-12-22.* Backend `search_index`: every menu entry,
     every field of their dialogs (label, constant, value, units, help,
     the condition it misses, hidden or not), tables and curves drawn
     inside dialogs, and the live channels, checked against the tune each
     time it's read. Core `find_anything` ranks on the fuzzy matcher (the
     title, then where it is, then INI names, then other words; recent
     picks first) and groups. `palette.rs` (pieces in `ui/palette.rs`)
     adds the app menus' commands with their keys and Settings' topics;
     ⌘K or the title bar's search opens it, "/" stays the sidebar's.
     Enter on a field opens its dialog scrolled to it, lit
     (`motion::found`); ⌘Enter opens beside (`Panes::open_beside`); a
     channel goes into or out of the status bar; recent picks are kept per
     project. The sidebar's search reads its words from the same index and
     opens a dialog found by a field at that field.
  2. Tabs in windows of their own (#424). *Built 2026-12-21, hand-tested
     2026-12-22.* `workspace/popouts.rs`: the tab menu's Open in New
     Window, the ↗ on the active tab or a double click moves the tab out
     of its pane into `Panes::popped`, kept with the layout with its
     window's place. The window draws the tab's own view (so nothing is
     copied or synced) under a header with Burn and Dock; ⌘W, ⇧⌘W and its
     close button close the tab, asking first about work that ends with
     it; ⌘⇧T reopens it in a pane. `Panes::open` of something popped
     brings its window forward (the Dashboard is never drawn twice). A
     project closing closes the windows and leaves the tabs popped; the
     main window closing quits.
  3. The AI assistant in a window of its own. *Built 2026-12-21, hand-tested
     2026-12-22.* The panel's ↗ moves the same `Assistant` (one
     chat, never two) into a 460 × 720 window; its header becomes the
     title bar, with Dock in place of Hide. Closing the window hides the
     assistant; ⌘I and a table's Ask bring it forward. Whether it is out,
     and where, is in `layout.json`. With this, M9 is built.
- **M8 built (2026-12-19 to 2026-12-21), hand-tested 2026-12-22**
  in `HANDTEST.md`: console and Lua mockups agreed
  2026-12-19 (the "Console" and "Lua script" boards of the canvas, from
  FOME's real commands and replies). In order: the console, the Lua tab
  (with its reference and room for the assistant), the assistant, then the
  rest.
  1. The ECU console. *Built 2026-12-19, hand-tested 2026-12-22.*
     Tools › ECU Console opens a tab (`console_view.rs`): the transcript
     (time, the command in accent, error replies in warn), the line with
     completion from the ECU's commands (Tab), ↑ ↓ through earlier
     commands, Enter sends; a command that changes the ECU (resetconfig,
     stopengine, set_sensor_mock…) asks first in the transcript; Clear,
     Save… as text. The Commands side panel (resizes, hides, has a search)
     is the ECU's own answer to `help`, grouped and described where the
     backend knows the command (`console.rs` `CATALOG`, read from the
     firmware's sources), the rest by name. The backend says why it can't
     be used (demo, no console on this ECU, not connected). The transcript
     and the commands sent are kept with the tab. The simulator answers a
     scripted console (`script_console`) for the tests.
  2. The Lua tab. *Built 2026-12-20, hand-tested 2026-12-22.*
     Tools › ECU Lua Editor opens it (`lua_view.rs`): the editor with Lua
     highlighting (gpui-component's tree-sitter-lua, coloured from the
     palette), the line an error stopped the script at marked, "Changed
     here" against the ECU's copy, the size against the constant's;
     Read from ECU (asks before replacing changes), Open / Save a .lua file,
     Send to ECU (backend `send_lua_script`: write `luaScript`, burn,
     `luareset`). The Output pane shows what the ECU prints, read every
     half second while the tab is open (core `poll_text`, one `G`), and the
     script's state comes from FOME's "LUA " lines. The reference on the
     left (resizes, hides, searches) is core `lua_reference`: FOME's 77
     functions in LibreTune's own words, checked against the definitions
     proposed in FOME-Tech/fome-fw#888 (which may move to FOME's wiki) and
     the names the firmware registers. *Since 2026-12-24* also rusEFI's, and
     both read from the source of the day the ECU's firmware was built (core
     `lua_source`, backend `lua_source`); epicEFI's
     comes from the source in its firmware bundles (2026-12-25). The
     editor's text, the ECU's copy, the output and the picked function are
     kept with the tab. The assistant's column comes with step 3.
  2b. Editor help, asked 2026-12-20 ("like in VS Code"). *Built
     2026-12-20, hand-tested in the demo 2026-12-20 (which uses FOME's
     list; Tab takes the picked completion).* Core `lua_assist`, no language
     server: completion of FOME's functions, `math`, the methods of a
     Timer / Pid / Sensor the script made, sensor names inside
     `getSensor("…")`, keywords and the script's own names; a hover card
     per function; and underlines, rechecked 300 ms after typing stops: a
     syntax error (compiled, never run, by the embedded Lua 5.4), and for
     FOME what its Lua lacks (only `math` is loaded: no base library, so no
     `tostring`, `pairs`, `pcall`; no `string` or `table`), misspelt
     functions, methods and sensors (with "did you mean"), extra `print`
     arguments (FOME prints the first), no `onTick`. The header counts the
     problems; Send to ECU asks first when the script won't load. Next, the
     assistant runs its Lua through the same check.
  3. The AI assistant. *Built 2026-12-20, hand-tested 2026-12-22.*
     Settings › AI Assistant (`settings_ai.rs`, backend `ai_setup`): one
     list of choices (ChatGPT plan, Anthropic, OpenAI, Google, Ollama, LM
     Studio, another OpenAI-compatible server), each opening to what it
     needs (sign-in, address, key, model); the key saved to the keychain
     under the GPUI app's own entry and shown only by its last four; the
     risk to accept, the on switch, the capability tier; and the local MCP
     server (switch, port, token with Show / Copy / New Token, the ready
     command). The panel (`assistant.rs`, backend `agent_review`): the
     window's right column (⌘I, the title bar's sparkles, View menu;
     resizes, hides, kept in the layout), chats per project (history,
     delete, reopened as left with the review's decisions), the steps it
     takes in plain words with Stop, the review (cells per table with old →
     new and change %, settings with their risk, clamp notes, warnings,
     errors; accept / reject each or all; Apply N writes through the
     backend after a restore point, undoable, not burned), the applied note
     with the restore point and commit kept in the chat, proposed cells
     outlined on open tables (and tables inside dialog pages), and an Ask
     button on every table.
  3b. The assistant writes Lua. *Built 2026-12-21, hand-tested
     2026-12-22.* The "Lua script" board: the same right-hand column, not a
     second one. With the Lua tab in front a turn carries the script and
     the ECU's latest output (backend `lua_prompt`) and offers the Lua
     tools (core `lua_catalogue`, kept out of the MCP list):
     `read_lua_reference` and `check_lua_script` (the editor's own checks)
     at every tier, `propose_lua_script` at Config only. A proposed script
     is a field of the turn's result, never an action, so only Send to ECU
     runs it. It replaces the editor's text with the new and changed lines
     green (core `lua_changed_rows`, a line LCS) and a bar under the editor:
     "N lines from the assistant", Reject (puts the old text back), Accept;
     kept with the tab until decided. The Lua header wraps instead of
     pushing its buttons off the edge when the column is open.
  4. Math channels. *Built 2026-12-21, hand-tested 2026-12-22.* The
     "Math channels" board: the tab (`math_view.rs`) with the list on the
     left (live value and formula; resizes, hides) and the open channel on
     the right: name, unit, decimals (new, saved as `digits`), the formula
     in a code editor with completion (core `formula_completions`: the
     ECU's channels, the math channels, `MATH_FUNCTIONS`) and unknown names
     underlined (`check_math_expression`, core `formula_names`); the value
     now and over 30 s (core `recent_trace`; a formula being typed is
     previewed with `preview_math_expression`), and "Used in" (backend
     `math_channel_uses`: dashboards and other formulas). Save goes through
     backend `save_math_channel`, which renames in place (main locks the
     name) and refuses names a formula can't read or that clash; Delete
     asks and names what uses it; import/export JSON. Saving refreshes the
     window's channel list (gauges, status bar). The open channel and an
     unsaved draft come back as left.
  5. Plugins, parity only (asked 2026-12-21: firmware makers such as FOME
     have their own ideas, so plugins wait for their feedback). *Built
     2026-12-21, hand-tested 2026-12-22.* The tab (`plugins_view.rs`):
     add a `.wasm` file, the consent step inline (the four permissions, none
     ticked, each saying what it allows), the list (version, state,
     description, what it was granted, how often it ran), Run with the last
     run's result (return value, settings written, actions asked for and
     not run), Remove. The manifest is made from the file name in the
     backend (`load_wasm_plugin_file`), as main's panel makes it; plugins
     aren't kept between runs, as on main. Unlike main, adding one doesn't
     need a connection (the snapshot comes from the tune). The board's extra
     ideas (switches, dashboard cards, review of proposed tables, updates)
     wait for that feedback.
  6. Dyno. *Built 2026-12-21, hand-tested 2026-12-22.* Tools › Dyno
     Data… opens a tab (`dyno_view.rs`): runs added from a dynamometer's
     CSV, TXT or TSV export (several at once), power and torque against RPM
     on two axes (`ui::series_plot`, laid out by core `dyno_chart`), the
     peaks marked, Both / Power / Torque, hp · lb·ft or kW · Nm. The runs on
     the right (resize, hide): click one to draw it, Compare draws another
     dashed, with the average change in a tile and the difference curves
     below (core `difference_chart`). The runs' files, the picks and the
     units are kept with the tab and read again on opening. The board's
     "pulls found in a log" (power estimated from how fast the car gained
     speed, the car's weight and gearing, a weather correction) isn't on
     main; it is left for later.
  7. The user manual. *Built 2026-12-21, hand-tested 2026-12-22.*
     Help › User Manual opens a tab (`manual_view.rs`) with the pages main
     ships, read into the binary (`rust-embed` on
     `libretune-app/public/manual`). The contents on the left come from
     mdBook's `SUMMARY.md`, grouped by its parts (main's `toc.json` has no
     groups); they resize, hide, and search every page (title matches
     first, a line of the text under each). The page is cut at its `##`
     headings (core `manual::page_sections`), so "On this page" on the right
     jumps to them and marks the one at the top, and a link with `#anchor`
     lands on its heading. Links to other pages open here (core
     `resolve_link`, relative to the page), web links in the browser; Back,
     Home, Previous / Next, Open in browser. The page, where on it, the
     search and the column come back with the tab. The pages' own text was
     main's until M10 rewrote it.
  8. Firmware, screens at parity (asked: the screens only; I never write
     firmware myself, the hand test does). *Built 2026-12-21; the page tried by hand,
     writing to a board not yet.* Tools › Update ECU Firmware… opens a tab
     (`firmware_view.rs`) laid out like the "Firmware" board, with main's
     content: Update (the file, the backend's guidance and risk, the
     companion file it notices, the flash address for a raw `.bin`, the high
     risk tick) and Recovery (bootloader and application files, address,
     full erase); what writes the file;
     the progress streaming into the log; the result; then the
     workspace connects again (8 s, up to 10 tries) with the last connect's
     settings. The write button says what it still needs (backend
     `update_blocker` / `recovery_blocker`), refuses the demo, and always
     asks first. Main's guidance recommended OpenBLT, which its own update
     refused; since 2026-12-24 LibreTune writes through OpenBLT itself
     (core `openblt`, backend `openblt_update`), with no BootCommander or
     objcopy, and recommends it where the INI has it. Tools › Enter DFU
     Mode… asks, then sends the INI's DFU command (20 s limit). The board's
     downloads from the firmware projects' releases weren't on main (upstream
     #444): built 2026-12-24 for FOME and rusEFI (core `firmware_releases`
     reads the board from the signature, picks its bundles and unpacks them;
     backend `firmware_releases` lists, caches, downloads and checks them,
     and refuses to write a download to another board). epicEFI and
     Speeduino have no list yet; "go back to the old version" is an older
     release in the list. DFU is written by LibreTune too (upstream #445,
     built 2026-12-24, not on a board yet): core `dfu` speaks ST's protocol
     and is tested against a simulated chip, backend `dfu_usb` opens the
     board through `nusb`, `dfu_update` runs the update and the recovery;
     STM32CubeProgrammer and dfu-util stay for boards the system won't let
     it open. Speeduino's own loaders are what is left of #445.
  9. Translations at parity. *Built 2026-12-21, hand-tested
     2026-12-22.* Settings › Language, as the "Language" board draws it (English,
     Português (Brasil), Magyar, each with how much of the app it covers;
     none chosen: the system's language), applied at once. The
     strings are main's locale files, embedded, with GPUI's own labels on
     top (`libretune-gpui/locales`: main's tests want its files to have
     the same keys in every language). Core `i18n` does the lookup, the
     English fallback, `{{name}}` filling and the `&`/shortcut marks.
     Translated: every menu, the top bar and the status bar (main: menus,
     toolbar and a few dialogs). The Portuguese and Hungarian of GPUI's own
     labels are drafts for a native speaker to check. Translating the rest
     of the app is left to contributors.
  10. Table Compare and Tune File Diff at parity. *Built 2026-12-21,
     hand-tested 2026-12-22.* Two tabs (`table_compare_view.rs`,
     `file_diff_view.rs`). Table Compare offers B only among tables the
     size of A (backend `comparable_tables`, `same_size`), compares at once
     and draws the result as the table with B − A on the diverging ramp.
     Tune File Diff compares the open tune as it is now (backend
     `compare_open_tune_with`, which copies the cache into a clone the way
     saving does, `copy_cache_into_tune`) or two files; core `TuneDiff`
     gained the filter, search, sort, severity and value display main kept
     in React. A merge is one history entry ("Merged N settings from
     file"), the open tabs read again, and with an ECU connected it offers
     Write and Burn, as Load Tune does.
  11. About and the update check at parity. *Built 2026-12-21, hand-tested
     2026-12-22.* Settings › About (`about.rs`), as the boards put
     it in the Settings list; Help › About and Tools › Check for Updates…
     open it (the latter checking at once). Core `updates` reads main's
     release feed (`latest.json`) and compares versions; backend
     `check_for_update` fetches it. A quiet check runs at start with a
     toast when there's news. Installing in place needs a signed package,
     so it waits for M11; until then the button opens the release page.
  12. Getting Started (main's onboarding) at parity. *Built 2026-12-21,
     hand-tested 2026-12-22.* `onboarding.rs`: seven steps in a dialog
     laid out as the Quick start board lays out its steps, opened at start
     until finished or turned off, and from Help › Getting Started. The
     copy is new: main's named menus that don't exist. Backend
     `set_onboarding_completed` lets "Don't show this at start" be
     unticked. *Replaced 2026-12-22 by M10's Start Here.*
  13. FOME fast comms: not built, by decision. Main's toggle is a local
     checkbox nothing reads; there is no faster path behind it. Ask FOME
     what it should be (with the plugin questions).
- **M7 done (2026-12-18 – 2026-12-19)**: mockups agreed 2026-12-18 (the
  "AutoTune (M7)" row of the canvas). In six steps, each hand-tested:
  1. The AutoTune tab, watching: Start/Stop, the table picker (with a
     second fuel table), the grid coloured by the proposed change with
     few-sample cells hatched, the selected cell, why samples were left out,
     the engine now; it finds a session already running when reopened.
     *Built and hand-tested 2026-12-18.* Starts with the
     backend's `autotune_defaults` (the coolant floor in the definition's
     unit: the 160 default is °F and blocked every sample on a °C INI; the
     cell limits from the table's range) until step 2 lets them be edited.
     The demo simulator now fills `AFRValue` and `veTableYAxis`, which it
     left at 0, so AutoTune works on the demo ECU.
  2. Before starting: the preflight as a checklist, each problem with its
     fix; target, samples kept (with the definition's own filters),
     weighting, limits and delay as rows to edit, kept per table; the
     disconnected state.
     *Built 2026-12-18, hand-tested 2026-12-19.*
  3. Review: changes accepted or rejected one by one or all, Changes /
     Coverage / Before, smoothing the changes, locked cells; accepting
     writes to the ECU's memory as one undoable step, Burn keeps it.
     *Built 2026-12-18, hand-tested 2026-12-19.* "Reject All" turns
     every change down (each can be taken back); then "Done" lets them
     go. Locks are kept with the table's set-up.
  4. The slice view under the grid, in AutoTune and the table editor.
     *Built 2026-12-19, hand-tested 2026-12-19.* Through the picked
     cell, else the engine's; shown at first in AutoTune, hidden at first
     in the table editor (a toggle beside Grid / 3D), kept either way.
  5. AutoTune from a log, with the strip of where samples came from.
     *Built 2026-12-19, hand-tested 2026-12-19.* "From a Log…" on the
     AutoTune heading, or AutoTune on a finished log in the Log tab, runs
     the log through the live session's set-up and filters (the same
     sample reading as live, in the backend). Its page shows the numbers
     (samples, used, left out, cells changing, the held-back check), the
     strip of where in the log the samples came from (hover, the picked
     cell's visits as ticks), the reasons, and the grid; "Review N
     Changes…" opens the usual review (Log Summary goes back). Settings…
     re-runs it; Close lets the proposals go. Kept with the tab.
  6. The AFR delay test: set-up, running, its rpm × load table, and using
     the fitted delay in AutoTune. Built 2026-12-19, hand-tested
     2026-12-19 from screenshots (a real run waits for a car whose
     definition has wueRates): Tools › AFR Delay Test opens a tab (`afr_delay_view.rs`). "Each
     test" (fuel %, for, then wait, tests or until stopped, with the time it
     takes); while running, the step drawn over the earlier ones (fuel-step
     band, half-way mark, the step's rpm and load, left-out reasons);
     "Measured so far" by rpm × load (mean · tests, spread on hover, the
     engine's cell outlined, Clear asks once); the fit to every test with
     "Use in AutoTune", which saves the model and puts it in every kept
     AutoTune set-up (new ones start with it). A side column says what
     happens, ticked as it goes. The tests are kept with the project
     (backend `afr_delay_tests.json`), so there is no "save" step; the
     backend says why the test can't run (demo, no project, no warm-up
     curve, not connected, not read). The tab shows as busy and is asked
     about before closing or quitting; closing stops the test, which puts
     the step back.
- **M6 done (2026-12-16 – 2026-12-17)**, in five steps, each hand-tested:
  1. The Log tab and recording (built): the title bar's Log, Tools › Data
     Logging and ⌘L (ECU › Start/Stop Logging). Start/Stop tile; how a
     recording starts (Start and Stop, when the engine runs, the whole time
     connected: backend `record_mode`, acted on in the backend); sample
     rate; the logs in the datalogs folder, newest first, with length and
     size (a log cut short by a crash gets its length from its samples);
     quitting finishes a recording.
  2. Timeline lens (built, hand-tested 2026-12-17): lanes in real
     units, live while recording (follows the newest samples, Stop in the
     bar) and for an opened log; cursor readouts, a dragged selection's
     min/mean/max, zoom (wheel, +/−, Zoom to Selection) and scroll, the
     whole-log overview (drag the window to move it, its grips to resize). Lanes start from the channels' roles (rpm/map,
     AFR/lambda, advance, TPS/pulse width), leaving out the ones that never
     moved. A side panel with two tabs: Values (the cursor's readout, a
     selection's min/mean/max) and Channels (the lanes with what's in
     them, and every channel of the log, searchable; pointing at one shows
     its lane numbers to put it there, + for a new lane). It resizes by
     its edge and hides from the bar's panel button; its state carries to
     the next log for the session. A lane chip still changes or removes
     its channel from a quick list.
     Deleting a log from the list (permanently, after asking). Esc goes
     back to the list (after clearing a selection). A Log tab duplicates
     (its menu's Duplicate) into a copy showing the same log, so two logs
     sit side by side in panes; the values column narrows with the pane.
  3. Table, Scatter and Stats lenses, the filter bar; the log cursor on
     open tables. The lenses switch in the log's bar (with icons) and
     share one filter (steady throttle, warm, no fuel cut, an expression),
     each kept with the Log tab. Stats: every channel, sortable, the flat
     ones behind a button. Scatter: X against Y coloured by a third. Table:
     a two-axis table's cells (AutoTune's VE table first) with AFR or
     lambda − target or any channel, few-sample cells hatched, a lambda
     delay, a cell panel (spread, the table's value and the log's
     correction for a fuel table) and the cell's visits marked on the
     timeline. Open tables follow the Log tab whose cursor moved last:
     their live cell and trail come from the log at the cursor ("Following
     <log> · 00:08.7", × goes back to the ECU), and "Find This Cell in the
     Log" marks a picked cell's visits on that Log tab and moves its
     cursor there. The link isn't kept between launches: it follows a
     cursor, and the Log tab keeps its cursor, so its first move links
     again. Space (or the bar's ▷) plays the log from the cursor in real
     time, the window sliding along. Not done from the mockup: the table's side list of visits
     (the Log tab's chip steps through them). Not done from the mockup: sending the cells to the table as
     proposals, which waits for M7's proposals in the table editor; the
     lambda delay is a fixed number until AutoTune's settings come to GPUI
     (M7).
  4. Events found in a log (pulls, knock, fuel cut, rev limiter); Compare
     two logs. Events (built, hand-tested 2026-12-17): core
     `datalog::events` finds them (throttle ≥ 90 % for 1 s, knock retard
     or a rising knock count, the fuel-cut flag for 0.3 s, the limiter flag
     or RPM within 50 of the tune's hard limit), the backend's
     `log_events` picks the channels; they're marked on the overview in
     their colours and stepped through from a row under the log's bar
     (‹ ›, or a kind's chip for its next one); going to one selects it so
     the panel sums it up. Found again every 5 s while recording.
     Compare (built, hand-tested 2026-12-17): the bar's Compare… lists
     the folder's other logs; the picked one is drawn faintly under this
     one in the same colours, its channels found by name or role, lined
     up at the starts or at both logs' first pulls; the panel shows both
     values ("This", "Compared"). Kept with the Log tab; a log since
     deleted is dropped.
  5. Diagnostics loggers: tooth, composite, trigger scope, CAN monitor.
     Built (mockups `DiagTooth`, `DiagComposite`, `DiagScope`, `DiagCan`
     on the canvas); the composite logger and scope hand-tested
     2026-12-17, the tooth logger and CAN monitor accepted then (the CAN
     monitor to be checked on an SLCAN adapter). The
     demo's simulator turns a 36-1 wheel for the composite logger and
     scope. One Trigger tab
     (`trigger_view.rs`): Tools › Tooth Logger, Composite Logger and
     Trigger Scope all open it, a switch picks among the loggers the INI
     declares. Capture for 1–600 s; each capture is saved as CSV under the
     project's logs (`datalogs/diagnostics/`) and comes back with the tab.
     A tooth log is a bar per tooth (gaps amber, odd teeth red, the
     mean ± spread shaded) over the speed each tooth gives; the panel
     reads it (core `diagnostics::tooth`): gaps, revolutions with the
     wrong count, teeth far off their neighbours, stepped through with
     ‹ ›. Teeth per rev comes from the tune, editable. Composite and scope
     captures draw a lane per INI field. Over the legacy (no-CRC) link a
     capture is refused above 1 500 rpm: the page says so before Capture
     is pressed, from the live rpm. The CAN bus tab (`can_view.rs`, core
     `diagnostics::can`): an SLCAN adapter on its own port, the newest
     10 000 frames newest first, changed bytes lit, the IDs heard (click
     one to see only it), a filter, Save as Text. It follows the newest
     at the top and holds still scrolled down. Closing the tab stops
     listening.
  Decided 2026-12-17: logs are never deleted for you (the Tauri app never
  did either; the mockup's "oldest deleted past 2 GB" is dropped). The
  Log page shows the folder's size and warns past 2 GB. Deleting from the
  list is done; the Keep pin is dropped (nothing deletes on its own). The
  key-on/off thresholds sit under "When the engine runs" on the Log page
  with whether the engine runs now (not in Settings: they belong to that
  choice); a log opens with the lanes it was left with; playing goes at
  0.25×–4×; `.msl`/`.log` text logs open; the Compare tile opens the newest
  log over the one before (built and hand-tested 2026-12-17).
  The output channel status is the Data link tab (`link_view.rs`;
  hand-tested 2026-12-17). M6 is done. A graph setup file to
  share is dropped (decided 2026-12-17): each log keeps its lanes and the
  Log tabs come back as left.

## Look

The design system on the mock canvas (`lt.css`) is the source of the theme
values: Graphite (night) with a day palette, Ink and Light variants, a
comfortable/compact density switch, an accent seed the palette is derived
from, and overridable meaning colours (ok/warn/danger). No duplicated menus:
INI `[Menu]` entries live only in the sidebar tree; app menus are in the macOS
system menu bar, or in the custom title bar on Windows and Linux.

## Decisions

### Table slice view, with M7 (2026-12-15)

Not a third mode beside Grid and 3D drawing every row as a line (16+ lines
is a tangle), but a slice view under or beside the grid that follows the
selection: the selected cell's row as a line across X (VE against RPM) and
its column as a line across Y (VE against load), the neighbouring rows
faint. Drawn over them, dashed: the values when the table was opened, or
AutoTune's proposal, so a change is seen to smooth the curve or add a bump
before it is accepted. It lands with M7, where before and after matter
most; the mocks' switch is Grid | 3D, as the app's.

### Settings is a tab (2026-12-15)

With a project open, Settings opens as a tab like everything else, so it can
sit split beside a table and show what a change does (colours, units, text
size) while it's made. One Settings tab at most: ⌘, brings it forward, and
⌘, on it (or ⌘W) closes it. It isn't restored on launch. On the welcome
screen, with no panes to put it in, it still takes the whole window, with
Back and Esc.

### Lua: the assistant and the reference beside the editor, with M8 (2026-12-15)

Most people won't know the firmware's Lua functions, so the Lua tab opens
with the AI assistant docked beside the editor: describe the script, and its
code lands in the editor as a change to accept or reject; errors from the
Output pane go back to it to fix. Only the user sends a script to the ECU,
and writing Lua needs the top capability tier (a script drives outputs).

A Reference panel lists the Lua functions the firmware offers, searchable,
grouped, each with its signature, what it returns and an example; hovering
a call in the editor shows the same. Its data comes from the firmware
project's own published Lua reference (rusEFI, FOME and epicEFI each from
their own, never mixed), kept per firmware version, bundled so it works
offline and refreshed with the definitions. The assistant reads the same
list, so the two can't disagree. Speeduino and MegaSquirt have no Lua: the
Lua tab doesn't appear for them.

### Logging: one Log tab, four lenses (2026-12-15)

A log opens as one Log tab with four lenses on the same samples: Timeline
(stacked lanes in real units on one time axis, a readout column of every
channel at the cursor, a whole-log overview with the events found in it),
Table (a histogram on a tune table's axes, e.g. mean AFR − target per VE
cell, sparse cells hatched, sent to the table as proposals), Scatter and
Stats. One filter bar serves every lens. The log and the tune are linked
both ways: the log cursor shows on open tables, and picking a table cell
finds its visits in the log. Recording is the user's: Start/Stop by default;
"when the engine runs" and "the whole time I'm connected" are settings they
turn on. Mockups: the "Logging, redesigned (M6)" row of the design canvas.

### Motion is part of the design system (2026-12-11)

Animation is limited to four kinds, built only through `ui/motion.rs` and
listed in `lt.css` ("Motion"): a **slide** for selection indicators (the
segmented switch's raised piece, the Settings section highlight, the tab
underline: the indicator moves to the new pick and resizes on the way,
180 ms ease-out), an **appear** for new content (a Settings page
when it changes, banners; a tab's content shows at once: a 120 ms fade with a 4 px rise; overlays and drop
previews only fade; sidebar rows a folder adds cascade in 15 ms apart and
rows it removes fade out before the folder closes), a **reveal** for panels opening and closing (the
sidebar grows or shrinks, sliding out towards its own side, its content
clipped rather than reflowed, 180 ms), and a **fade** for colours that
follow a slide or a selection ring coming on. Live values, hover and table cells are never
animated: tuning data must not lag behind the ECU. GPUI shows end states when
the system asks to reduce motion. A new animation uses one of these kinds or
adds a kind here, in `lt.css` and in `motion.rs` together.

### Pages use page-size controls from the design system (2026-12-11)

The canvas's control sizes (28 px buttons, 24 px small buttons, 20 px
keycaps, 12 px grey group labels) are chrome sizes; on a full page such as
Settings they read as too small. Pages now use page controls: 32 px buttons
and icon buttons, a 36 px search field with an icon, 15 px semibold group
headings with a count, rows in a bordered panel with dividers, larger tags and
26 px keycaps. They are recorded in `lt.css` ("Page controls") and built only
through `src/ui/`, one function per class; views don't style their own controls,
and `.small()` stays for chrome strips (the tab strip). Layouts are checked
against Mobbin references before they are built.

`crates/libretune-gpui/src/ui/` is the component library: one file per kind
(`button`, `field`, `layout`, `feedback`, `keycap`, `chrome`), indexed in
`mod.rs` with each component's `lt.css` class. Anything reusable goes there,
not into a view. A debug-only gallery page (`LIBRETUNE_DEBUG_OPEN=Components`,
every component in every state, night and day) can be added later, with each
file supplying its own `preview`.

### Units are how values are shown (2026-12-11)

React has two unit settings that overlap: `units_system` (metric/imperial),
which sets the INI's `CELSIUS` symbol so the definition itself reports °C or
°F and has to reload, and display units in localStorage (°C/°F/K,
kPa/PSI/bar/inHg, AFR/λ, km/h/mph, fuel), which only the AI assistant reads.
GPUI's Settings › Units is the display units, applied to every value shown:
the dashboard and status bar now, tables, curves and dialogs as they arrive
(M2, M3). The conversion lives in core (`display_units`): units are matched
exactly ("deg" of timing or "sec" are never temperatures; React's patterns
match any unit ending in C), every conversion is linear so it serves limits
too, and decimals follow the scale (100 kPa → 14.5 PSI, AFR 14.7 → λ 1.00).
Limits and levels stay in the INI's units. The INI's own `CELSIUS` choice is a
project setting and comes with M5. Saved in `units.json` with the keys the
assistant reads, so M8 can pass them on as they are.

### Command palette and the search index (2026-12-11)

The palette (#423) waits for M9, after M2–M8, so that everything it can go
to exists by then: tables, dialog fields, curves, gauges and channels, logs,
AutoTune, settings, and every command. It goes with an index of all of
them, built in the backend, not in the UI:

- One entry per thing: its kind (command, menu item, table, curve, dialog
  field, channel, setting), label, other words (INI name, units, help
  text), where it lives (menu path, dialog, panel), and how to go there
  (what to open and which field to focus). A command's entry carries its
  shortcut.
- Built when the INI loads. Entries keep the INI's enable conditions,
  re-checked as the tune changes, so a disabled field shows why.
- It replaces today's `get_searchable_index`, which maps a sidebar item to a
  flat list of words: enough to say a dialog matches, not which field
  matched or how to get there.
- Going to a field opens its dialog or table, scrolls to the field and
  flashes it (what the React sidebar search does, parity M1 and M3).
- Commands come from `app_menus.rs`, settings from `settings_model.rs`.

Until M9, ⌘K and "/" focus the sidebar search, as in React; the title-bar
search button shows where the palette will be. In M9 the palette takes ⌘K,
and the sidebar search moves onto the same index.

### The app reopens as it was left (2026-12-11, widened 2026-12-17)

The rule (also in AGENTS.md): everything is kept like a snapshot, by
default. Quit or crash and reopen, and the app is back exactly, or almost
exactly, as it was: windows, panes, tabs, and the state inside each view.
It is saved as it changes (a moment after the last change), not only on
quit, so a crash loses little. What no longer exists is dropped quietly.

Saved so far: the window's place, size and maximized or full-screen state,
the sidebar (width, shown, side); per project the panes (tabs, order,
active tab, splits, focus), the open sidebar folders, and each Log tab
(`log_tabs.rs`: its log, lanes with their colours, the stretch on screen,
the side panel; the lanes also carry to the next log opened in the tab,
and Duplicate copies all of it), Settings and new tabs, and what is inside
each view (`view_state.rs`, `view_state/<project>.json`, keyed by the
view's kind, target and copy): scroll positions (tables, curves, dialogs,
help, Settings, the sidebar, the log list), a table's Grid | 3D mode, its
3D angle and zoom and its selection, Settings' section, and the same for
the tables and curves inside a dialog. Views are asked every two seconds
and on quit; the file is written only when something changed. A scroll
offset waits for its content to load before it is put back. A window
whose display is gone opens centred.

Left out on purpose: a log's cursor and selection (quick to put back, and
a stale one misleads), a half-typed search.

### Settings is a view of the app, not a tab or a window (2026-12-11)

Settings takes the place of the sidebar and panes, under the title bar,
until Esc, ⌘W, ⌘, or its back button. A section list with icons and a
search box on the left (`Appearance.dc.html`), the page on the right;
search finds settings across all sections, including those still to come.
Every section is listed from the start; one not built yet says which
milestone brings it. The sections and the search are `settings_model.rs`,
tested. A Settings tab comes back with the layout, at the section it was
left on (since 2026-12-17; it used to be dropped).

### Autosave and history (2026-12-11)

There is no Save. Every change is kept as it happens, in a per-project
change history; **Burn stays a separate, deliberate action**, because it
decides what the engine runs after the next key-off and flash wears.

- Edits are grouped into entries (a run of edits to one table or dialog,
  closed on a tab switch or a pause: "VE Table: 12 cells, +3% avg"), each
  with its source: you, AutoTune, the AI assistant, a loaded tune, a reset.
- Burns and connects/disconnects are markers, so "back to what last ran on
  the engine" is one step. Git commits happen at markers only; restore
  points become named entries in the same history.
- Undo/redo walks the same history, so ⌘Z and the history panel agree.
- ⌘S adds a named checkpoint; Save As becomes Export Tune…; Load Tune is
  recorded as an entry and can be undone.
- Two states, shown in the title bar next to Burn and in the status bar:
  kept here (always) and in the ECU (after a burn).
- The log, grouping and markers are built in the backend (core
  `tune::history`, backend `history.rs`; M5): changes are found by
  comparing the tune's pages with how the history last saw them, so no
  write path reports itself. Autosave (every 2 s) records the user's
  edits; the backend's bulk changes (load, reset, base map, AutoTune, the
  assistant, reading the ECU) record what was pending as the user's first,
  then their own under their source. ⌘Z / ⇧⌘Z, the title bar's buttons and
  the History panel all move one cursor; the tables' and curves' own undo
  now hands over to it. Kept in the project's `history.json` with the
  definition's fingerprint (another definition starts it again). Open: the
  connect prompt when the ECU's tune differs, View Changes, git commits at
  markers, branches, and compacting old entries into daily snapshots.

### Redrawing (live data)

GPUI redraws the window whenever any view changes, and rebuilds every
uncached view. Live data arrives 20 times a second, so:
- The title bar, sidebar, panes, settings and each table are cached views
  (`workspace::Region`, `TableView`): they redraw only when the workspace or
  the table itself changes.
- Live data notifies only what shows it: the status bar (at most 5 times a
  second, as fast as numbers can be read) and the dashboard (at the
  display's rate, and only while on screen; see below). It never calls the workspace's
  `cx.notify()`; data starting or stopping does, once.
- Anything new that shows live values (live cursor, AutoTune) is a view of
  its own that the live tick notifies, not part of a cached region.
- Two rates, kept apart. The data rate (how often the ECU is polled) is a
  setting, defaulting per ECU and capped by what the link sustains; today
  it is fixed at 20 Hz (`STREAM_INTERVAL_MS`). The dashboard (M4) draws at
  the display's rate (60 Hz at least, 120 Hz on ProMotion) while it is on
  screen: its needles, bars, sweeps and graphs glide between samples on
  animation frames and stop asking for frames once they reach the latest
  value, so a still engine costs nothing. Numbers do not glide: they show
  the latest sample. The status bar stays at 5 Hz.

Measured on the demo, release build: ~3 % CPU on the dashboard.

## Milestones

| # | What | Done when |
|---|---|---|
| M0 | Skeleton: window, theme from the design tokens, backend bridge (`Host` events become UI updates, coalesced to one per frame) | A window shows the project name and live RPM from the simulator |
| M1 | App frame: native macOS menu bar / title-bar menus elsewhere, toolbar, sidebar tree from the INI with icons, tabs, status bar, theme settings (incl. text size) | Every sidebar item opens something, even a placeholder |
| M2 | Table editor (VE first): heatmap, Set Equal / Scale / Interpolate / Smooth / Re-bin, copy/paste, keyboard, live cursor and trail, undo (through the change history), burn, `.table` import/export, 2D curves | VE table edited against the simulator and burned |
| M3 | INI dialogs: every field type, enable conditions, panels, indicator panels, synthesized `std_*` panels | Most of the sidebar tree works |
| M4 | Dashboard, redesigned (2026-12-12): flat instrument cards on a reflowing grid; every TS painter maps to one of five cards; `.dash` import re-skinned; designer for order, tile size and properties | The default dashboards show today's channels, ranges and limits as cards |
| M5 | Project and connection flows: welcome / project picker, new project, connect wizard, signature mismatch, ECU sync, autosave and the change history (replacing Save, restore points and tune history), TS project import | A full new-project-to-tuning loop |
| M6 | Logging: data log + playback, log charts, tooth / composite logger | |
| M7 | AutoTune and the AFR delay test; the table editor's slice view (see "Table slice view"). Mockups: the "AutoTune (M7)" row of the design canvas, in flow order: before starting (the preflight as a checklist, each problem with its fix), watching, review, AutoTune from a log (the old datalog viewer's Analyse), the delay test set-up and running (its rpm × load table, as the backend keeps it); second pass 2026-12-17, agreed 2026-12-18 | |
| M8 | The rest: AI assistant, MCP settings, firmware update, console, Lua editor, WASM plugins, math channels, dyno, 3D table, manual viewer, i18n | `parity.md` complete |
| M9 | Workspace: the search index and the command palette on it (#423, see "Command palette and the search index"), drag/split panes and pop-outs (#424), save prompt on quit (rest of #425) | ⌘K finds any command, menu item, table, field, channel or setting, and going to a field opens its dialog at it |
| M10 | Guidance (asked 2026-12-17): a first-run walk-through and wizards that hold a newcomer's hand (connect, a first tune, a first log, AutoTune), and help finding their way around (where things are, what to do next); the manual's pages rewritten for this app (they still describe main's menus, keys and screens). Designed first: mockups on the canvas and a Mobbin look, agreed before any is built | A newcomer gets from first launch to a connected, logging, tuning ECU without the manual |
| M11 | More themes (asked 2026-12-21; built 2026-12-22, ten in all). Hardware pass (FOME board, Speeduino), remove Tauri (the locale files move out of `libretune-app` first: the GPUI app reads them from there; `docs/src` takes the GPUI manual's pages, and the manual tab gets Open in browser back), PR (the relicense to GPL-3.0-or-later landed on main with #441, 2026-12-17) | |

### The PR's review (from 2026-12-23)

Comments on the draft PR, in the order they are taken:

1. Dialogs: gauges and live graphs drawn, lights and live values in fewer
   columns where the INI's don't fit, Grid / 3D on tables in dialogs. Built
   2026-12-23.
2. Page layout: the window's width used and columns balanced, PWM and user
   tables beside their settings, the input/output report as one row per pin.
   Mockups agreed and built 2026-12-23 (`dialog_layout.rs`, one set of rules
   for every INI; the backend marks which panels stand beside each other).
3. Livelier heatmap colours: a Table colours setting, Calm (the default, as
   before) and Vivid. Built 2026-12-23. Calm keeps its eight
   separate colours (decided 2026-12-23, compared side by side with blending).

## Early risks

- **Disk**: GPUI's dependency tree is large; the worktree may share a build
  folder.
- **Realtime rate**: updates are coalesced per frame so the UI keeps up with
  the ECU's full stream rate.
- **gpui-kit's table**: if it can't do a cell-editable heatmap grid, M2 draws
  its own grid with GPUI directly.

## Testing

- Logic and view state: GPUI's headless test context, against the backend's
  ECU simulator.
- Looks: screenshots of the app's own window (`screencapture -l`), plus a
  manual test by the maintainer at every milestone.
- A notify inside a pane redraws the whole pane: GPUI marks every ancestor
  dirty, and a cached view that redraws throws away the caches below it.
  So a table's 3D surface repaints whole whenever its view redraws; the
  live point on it moves at most 10 times a second, and the grid redraws
  only when the live cell changes.
