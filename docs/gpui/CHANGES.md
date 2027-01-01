# What the GPUI app changes

This file lists what the native GPUI app on the `gpui` branch
(`crates/libretune-gpui`) does differently from the Tauri + React app that
`main` ships (`crates/libretune-app`, removed on this branch), with what to test
and what to look for.
It is for maintainers and users reviewing the work, and is updated with each
migration step. The full checklist is [parity.md](parity.md); the design
decisions are in [PLAN.md](PLAN.md).

Entries marked *(waiting for the hand test)* are built but not yet tried by
hand; [HANDTEST.md](HANDTEST.md) is the checklist. Run the app with
`cargo run --release -p libretune-gpui` (debug builds are much slower), or make an
installer with `scripts/package.sh`.

## Improved

### Window and navigation

- **Native menus** — the system menu bar on macOS, title-bar menus on Windows and Linux; INI menus only in the sidebar. Test: open each menu with and without a project. Look for: unbuilt features greyed out; the title-bar menus on Windows and a real Linux desktop (testers wanted).
- **Sidebar search and icons** — "/" searches, Enter opens the first result; a row found by a field inside opens at that field, lit; nearly every menu label has an icon. Test: search "dwell", press Enter; expand all folders. Look for: rows found by a field name; missing or odd icons.
- **Open sidebar folders kept per project** — Test: open some folders, restart. Look for: the same folders open.
- **The app reopens as it was left** — panes, tabs and each view's state come back after a quit or crash. Test: arrange tabs, scroll a table, quit, reopen. Look for: everything back in place.
- **Every tab can close, the Dashboard too** — an empty pane says how to open something. Test: close all tabs. Look for: the Dashboard coming back from the title bar.
- **Ctrl+Tab / Ctrl+Shift+Tab work** — never wired in React. Test: cycle tabs with them.
- **Crash report instead of an error boundary** — shown at the next start, with Copy for Bug Report. Test: debug build with `LIBRETUNE_DEBUG_PANIC=1`, restart. Look for: the report dialog.
- **Esc closes only the top dialog** — Test: open a confirm from a dialog, press Esc. Look for: only the confirm closes.
- **Undo and Redo reach the focused view** — Edit › Undo/Redo undo the last tune change. Test: edit a table, press ⌘Z outside it. Look for: the change undone.
- **Title bar instead of a toolbar** — items wrap instead of hiding. Test: narrow the window. Look for: nothing lost.

- **Updating from 0.1** — opens the same projects, dashboards, settings, definitions and assistant key, from the folders 0.1 used; metric or imperial carries over. The theme, single units, vehicle specs, AutoTune's options and the AFR calibration start fresh (they were in the web view's storage). History starts empty: 0.1's restore points and git versions stay in the project's folder but aren't listed (Load Tune… › Choose File… opens a restore point). *(waiting for the hand test)* Test: back up `Documents/LibreTuneProjects`, then install over 0.1.2. Look for: the last project opening with its tune and your dashboard.

### Settings and appearance

![Settings › Appearance: ten themes, each with a night and a day side.](screenshots/settings-appearance.png)

- **Settings is a view, changes apply at once** — no Cancel / Apply / OK; a tab when a project is open. Test: change units with a table open beside it. Look for: the table follows at once.
- **Settings search finds single settings** — Test: search "fahrenheit". Look for: the temperature unit setting.
- **Unit preferences apply everywhere** — dashboard, status bar, tables, curves and dialogs (React only used them in the AI assistant). Test: switch to °F and PSI, open a dashboard, a table and a dialog. Look for: ranges converted; typed values taken in those units.
- **Temperatures in the definition** — the INI's CELSIUS switch is a per-project setting, asked once. Test: open a project on an INI that branches on CELSIUS. Look for: the question once; no auto-connect meanwhile.
- **Keyboard shortcut editor** — real key capture, clashes asked about, custom keys replace the defaults. Test: rebind Burn, open the Edit menu. Look for: the new key shown; the old key no longer burning.
- **Themes** — ten (React has nine), and each has a night and a day side that follows the system or stays fixed: Graphite, Ink, Carbon (true black), Slate (softer grey), Ember (warm and dim, for night driving), Lager, Cobalt, Dusk, Pine, and Contrast (bright sun, red-green colour blindness). Tests hold the eight newest to a minimum text contrast, numbers on heatmaps included. Test: go through them with a table and the dashboard open, night and day. Look for: anything hard to read; Contrast outdoors.
- **Status bar channels and toasts** — channels apply at once; toasts stack bottom right; no loading flash. Test: reorder channels; `LIBRETUNE_DEBUG_TOAST=1` in a debug build. Look for: no restart needed; one toast of each kind.

### Tables and curves

- **One table editor** — React's two editors become one, also used inside dialogs. Test: open the VE table as a tab and in its dialog. Look for: the same tools in both.
- **Grid reading** — axis bins stay put while scrolling; cells size to the view. Test: scroll a large table in a small pane. Look for: headers following the values.
- **Whole tables on screen** — rows and columns get smaller when that lets the whole table show, and short panels over a table share a row. Test: open a 32×32 VE table in a big window, in its page and as a tab. Look for: every row and column without scrolling; the usual size in a small window.
- **Table colours** — Calm (the theme's own soft colours) or Vivid (blue to red, toned down so the numbers stay readable); two choices in place of main's six schemes, used by tables, the 3D view, curves and logs. Test: Settings › Appearance › Table colours, with the VE table open. Look for: readable numbers and a visible live trail, night and day.

  | Calm | Vivid |
  |:-:|:-:|
  | ![Calm, dark](screenshots/table-calm-dark.png) | ![Vivid, dark](screenshots/table-vivid-dark.png) |
  | ![Calm, light](screenshots/table-calm-light.png) | ![Vivid, light](screenshots/table-vivid-light.png) |

- **Typing values** — just type to edit; every selected cell takes the value; a refused value shows why. Test: select a block, type a value out of range, press Enter. Look for: the reason, nothing written.
- **Axis bins are saved** — double-click a bin to edit; React never saved it. Test: edit an X bin, reopen the table. Look for: the bin kept; an out-of-order bin refused.
- **Locked cells really lock** — every change skips them, and they are saved per project. Test: lock cells, smooth the table, restart. Look for: locked cells unchanged and still locked.
- **One undo history for the whole tune** — ⌘Z / ⇧⌘Z walk File › History across tables, curves and dialogs (React's redo was broken). Test: edit two tables and a dialog, undo three times, redo. Look for: changes undone in order.
- **Jump to the live cell (G)** — a no-op in React. Test: press G on the demo. Look for: the live cell selected and centred.
- **Operations and menu key hints** — Multiply / Add, Interpolate, Smooth, Fill and "Back to When Opened"; the cell menu's key hints now match the real keys. Test: each on a selection. Look for: results held to the INI min/max, with a note.
- **Copy and paste** — paste blocks from a spreadsheet; one value fills the selection. Test: paste a block. Look for: locked cells skipped, values held to the limits.
- **Re-bin is reachable** — ⋯ › Re-bin…; React had no way to open it. Test: re-bin RPM evenly. Look for: out-of-range or repeated bins refused.
- **Generate writes the new bins** — ⋯ › Generate…, one undo step. Test: generate a VE table, undo. Look for: values and bins back.
- **Large-change warning** — a line under the grid instead of a toast. Test: multiply a block by 1.5. Look for: the line.
- **Burn without a dialog** — Burn (⌘B) burns at once and is filled while changes aren't burned; pins used twice ask first. Test: change a table, burn on the demo and a real ECU. Look for: Burn going plain after.
- **Live position** — the live cell, trail and 3D point follow the table's axis channels; F turns them off. Test: run the demo with a table open. Look for: the trail fading, the value readable through it.
- **Curves** — editable X bins, keyboard selection, working undo. Test: drag a point, edit an X bin, undo. Look for: values within the INI range.
- **Flip a table from its ⋯ menu** — Put the First Bin at the Bottom / Top; the same as Settings › Tables › Y axis. Test: open two tables, flip one. Look for: both turned; the setting changed too.
- **3D view can edit** — it starts from the low-load side, whichever way up the grid is; drag turns, scroll zooms, arrows and typing edit the marked value. Test: edit a cell in 3D, switch to Grid. Look for: the low bins in front; the same value. (Pan, picking, wireframe and trail not built yet.)
- **Table `.table` files** — Load / Save Table in the ⋯ menu; a load is one undo step. Test: save, change, load back. Look for: a size mismatch refused.

### Dialogs

- **Layout** — a page uses the window's width, by the same rules for every ECU's INI: a table fills the room beside its settings, short panels stack beside a long one, and long lists of settings run on in a second column. Test: a General Purpose PWM page, Trigger, the fuel trims and a user table; narrow the window. Look for: a PWM page on one screen; labels near their controls; one column when it's narrow.
- **Pins and their tests** — pages that list outputs show one row per pin: its name, the pin and its Test button; a small icon marks what needs a power cycle. Test: a rusEFI input/output page. Look for: each Test beside its own pin.
- **Fields** — bit pairs as switches, arrays as "N values", expression units evaluated, values clamped with a note. Test: edit a scalar past its max. Look for: the note, the clamped value written.
- **Help** — a "?" tooltip on fields; Help opens a link or the INI help as a tab. Test: a dialog with `topicHelp`. Look for: clean text.
- **Command buttons** — first use warns, with Always Allow remembered. Test: press a command button twice. Look for: the warning only until Always Allow.
- **Preset drop-downs** — show which preset the tune matches, or "Custom". Test: pick a preset, change one of its fields. Look for: "Custom".
- **Embedded tables and curves** — full editors in the page, their cells growing to fill it, with Grid / 3D and "Open in a Tab". Test: edit an embedded table with its tab open; switch it to 3D. Look for: both updated; the wheel scrolling the page, and zooming the 3D view with ⌘ (Ctrl) held.
- **Gauges and live graphs** — gauges as a number over a bar with its limits marked; live graphs drawn (React: placeholder text). Test: Fuel › Long term fuel trims, connected. Look for: ranges from the INI, in your units.
- **Status lights and live values** — in the INI's columns, or fewer where they don't fit. Test: the same page in a narrow window. Look for: whole words, nothing overlapping.
- **Wideband live status** — λ, temperature, heater and state on the CAN wideband panel. Test: with a CAN wideband controller. Look for: sane values (not yet seen with a real one).
- **AFR sensor calibration** — the INI's presets or a two-point line, with the curve and a checked Write. Test: write a calibration on a Speeduino. Look for: the checked result (not yet run on hardware).
- **Temperature sensor calibration** — one page using the INI's thermistor options, with the fitted curve. Test: pick an INI option in °F, write it. Look for: the checked result.
- **Throttle sensor calibration** — live raw reading, Capture into fields. Test: Tools › Calibrate Throttle Sensor, capture closed and WOT. Look for: closed < WOT enforced.

### Dashboard

![The default dashboard: instrument cards on a reflowing grid, with the engine traces below.](screenshots/dashboard.png)

- **Redesigned as cards** — built-in and imported registered TS `.dash` dashboards as flat cards on a reflowing grid; channels, ranges and order kept, looks not. Test: import a few `.dash` files, resize the window. Look for: every gauge present.
- **Histogram and Reset Peak work** — the histogram shows real history; Reset Peak resets. Test: a dashboard with both.
- **Replace a gauge from the INI** — card search offers the INI's gauges with their settings. Test: Edit Layout, search a gauge title.
- **Range sync in the backend** — no rewrite of the file on load; ⋯ › Sync Ranges from INI saves. Test: import a `.dash`, diff it. Look for: the file unchanged until you sync.
- **Missing channels said in place** — instead of a Validate panel. Test: import a dashboard made for another firmware.
- **Designer** — Edit Layout keeps cards live; drag to swap, a settings panel, undo. Test: edit, Cancel. Look for: Cancel asks when there are changes.
- **Import several `.dash` files at once** — Keep Both / Replace / Skip per taken name. Test: import the same file twice.
- **Smooth needles, exact numbers** — gauges glide and cost nothing when still. Test: the demo dashboard in a release build. Look for: low CPU with the engine still.

### Projects and connecting

- **Welcome screen** — tiles for new, open, demo and import; recent projects; delete with a confirm. Test: delete a scratch project. Look for: the confirm saying all files go.
- **Connect ECU wizard in two steps** — connect and detect, then the matched definition; WiFi projects now connect. Test: create a project over TCP and over USB. Look for: a failed detect staying on step one with the reason (not yet checked over serial, Bluetooth or with a downloaded definition).
- **ECU › Connect… dialog** — TCP needs no serial port; settings kept per project; no silent fallback port. Test: connect over TCP with no serial device present.
- **Disconnect asks about unburned changes** — Test: change a value, disconnect.
- **Auto-connect** — when the port appears or comes back, not after a manual Disconnect. Test: unplug and replug the ECU. Look for: "Waiting for the ECU on <port>".
- **Firmware/definition mismatch** — "Back Up the ECU's Tune" saves the ECU's pages in the project. Test: connect with a definition from another firmware version. Look for: the backup file in the project.
- **Tune difference after connecting** — the dialogs that differ, project beside ECU. Test: change a value offline, then connect. Look for: only that dialog listed.
- **Load audit as a toast** — with Review, instead of a modal. Test: open a project on a large INI. Look for: file:line per issue.
- **INI migration report** — one dialog, only sections with entries. Test: load a tune from an older definition version (not yet seen on screen).
- **Generate Base Map** — one form, one history entry. Test: Tools › Generate Base Map… on a rusEFI or Speeduino project, then Undo.
- **Import a registered TS project** — one dialog listing what comes across. Test: File › Import TS Project… on a real project folder.
- **ECU definitions library and online search** — import several INIs, include folders; Search for INI Online works without a project. Test: Settings › ECU definitions.

### Tune files and history

- **Autosave instead of Save** — every change reaches the project's tune within seconds and before quitting. Test: edit offline, force-quit, reopen. Look for: the edit kept.
- **History panel** — File › History… replaces restore points: what each entry touched, who made it, Go Back Here. Test: make a few edits, go back two entries. Look for: "Now" and "Undone" agreeing with ⌘Z.
- **⌘S adds a checkpoint** — a named history marker; Save As becomes Export Tune…. Test: ⌘S, then File › History….
- **Load Tune** — a restore point first, then an offer to send it to the ECU. Test: load a tune while connected, then undo.

### Logging

![A log while recording: lanes of channels on one timeline, markers, and the values at the cursor.](screenshots/log.png)

- **One Log tab** — record and stop there (⌘L); recording goes on with the tab closed. Test: record, close the tab, reopen. Look for: the recording still running.
- **Whole logs** — React kept only 4096 samples. Test: open a long log.
- **Record when the engine runs** — thresholds on the Log page, applied at once. Test: on the demo, change the threshold mid-run.
- **More log formats** — `.ltlog`, `.csv`, `.mlg`, `.msl` and `.log`. Test: open each kind you have.
- **Timeline** — lanes of channels, cursor readouts, zoom, an overview strip, playback; each log keeps its lanes. Test: add a lane, reopen the log later. Look for: the same lanes.
- **Table, Scatter and Stats lenses with one filter bar** — replace Explore. Test: filter to warm samples, switch lenses. Look for: the filter kept.

### Diagnostics

- **One Trigger tab** — tooth logger, composite logger and trigger scope together; captures saved and marked for gaps and wrong tooth counts. Test: capture on the demo, then on real hardware.
- **Data link tab** — replaces Output Channel Status: reads, failures and the read mode. Test: Tools › Data Link while connected.
- **CAN bus tab** — an SLCAN adapter: frames, IDs with rates, a filter, Save as Text. Test: a real adapter on a live bus. Look for: frames and rates matching the bus (not yet tried on a real adapter).

### AutoTune

![AutoTune after a session: proposed changes coloured on the table, why samples were left out, and the slice through the picked cell.](screenshots/autotune-review.png)

- **Preflight checklist** — Start lists each problem with a one-button fix. Test: start with a cold-engine filter set too high. Look for: the fix offered and applied.
- **The definition's own filters are applied** — `[VeAnalyze]` filters were unused; now each is a switch. Test: a rusEFI or FOME project, check the filter list.
- **Coolant floor in the right unit** — rusEFI-family definitions read it as °F and rejected warm samples. Test: AutoTune there with a warm engine. Look for: samples accepted.
- **Review before anything is written** — Stop opens a review; accepting writes one undoable entry, not burned. Test: accept a few, undo. Look for: the grid back to before.
- **Cell locks reach the backend** — the session skips locked cells. Test: lock a cell, drive. Look for: no proposal for it.
- **Session survives the tab** — Test: start, close the tab, reopen.
- **Live status in plain words** — samples used and left out, with why; the grid coloured by the change. Test: watch on the demo.
- **Set-up kept per table** — Test: change the set-up, restart.
- **AutoTune from a log** — replaces Analyse, with the same filters and review. Test: run it on a recorded log, apply. Look for: one undo step.
- **AFR delay test as a tab** — step tests, a fit, and "Use in AutoTune". Test: on a running engine whose definition has warm-up rates. Look for: the step restored after Stop (only checked from screenshots so far).
- **Demo ECU supports AutoTune** — the simulator fills the AFR and VE load channels. Test: AutoTune on the demo.

### Console and Lua

![The ECU console: the transcript, the ECU's own command list, and a command that changes the ECU asking first.](screenshots/console.png)

- **ECU console** — Tools › ECU Console: Tab completion and a Commands panel from the ECU's `help`; risky commands ask first. Test: on a FOME board, run `help`, `triggerinfo`, then a command that asks.
- **Lua editor** — Tools › ECU Lua Editor: highlighting, the error line, changes against the ECU's copy, Send to ECU, an Output pane. Test: on a FOME board, read, change and send the script. Look for: output and errors appearing.

### AI assistant

![The assistant's review: each proposed change with old → new, accepted or rejected one by one before anything is written.](screenshots/assistant-review.png)

- **Assistant panel** — the right column (⌘I); chats per project reopen as left; its steps shown, with Stop. Test: ask about the VE table, stop mid-answer, restart.
- **Review of proposals** — old → new per cell, risk tags, drift warnings; Apply is undoable, not burned. Test: accept some, reject some, apply, undo.
- **Ask from a table** — an Ask button opens the panel with the table as context. Test: Ask on the ignition table, then on another.
- **Assistant in its own window, same chat** — the header's ↗; React's pop-out started an empty, separate chat. Dock puts it back; it reopens where it was. Test: chat, pop out, keep chatting, restart, Dock.
- **AI settings** — one list of providers; the key in the keychain. Test: set up a local Ollama and a cloud key. Look for: the key never shown in full.
- **MCP server settings** — switch, port, token and a command to copy. Test: connect an MCP client with the copied command. Restart the app: the client still connects.

### Plugins

- **Plugins tab** — the same WASM plugins as main: add a `.wasm` file, grant permissions one by one, run, remove. Each permission says what it allows, the result of the last run shows under the plugin (what it returned, settings it wrote, actions it asked for), and adding one works offline (main asks for a connection). Test: Tools › Plugins…, add a plugin, tick one permission, Run. Look for: only the ticked permission listed; settings a plugin writes show as unburned.

### Dyno

- **Dyno tab** — the dynamometer runs main imports (CSV, TXT, TSV), now with power and torque on their own axes instead of one shared scale, kW · Nm next to hp · lb·ft, and a compare that draws the other run dashed with the average change and the difference curves below. Several files can be added at once, and the runs come back when the tab reopens. Test: Tools › Dyno Data…, add two exports of the same car, click one, Compare the other. Look for: peaks marked at the right RPM; the change's sign matches the curves.

![The dyno tab: two runs compared](screenshots/dyno.png)

### User manual

- **Rewritten for this app** — 38 short pages in the order a newcomer needs them, with this app's menus, buttons and screens (main's 57 000 words describe React's, and some features that aren't reachable). The shortcuts page lists your own keys as they are set; Help › Keyboard Shortcuts opens it. They replace main's in `docs/src`; developer pages are in `docs/technical`. Test: follow a page you know well step by step, such as Your First Project or Reviewing the Changes. Look for: anything named that isn't there, or works differently.
- **Manual tab** — in a tab: the contents grouped like the online manual (Getting Started, Tuning…), a search over every page, "On this page" for long pages, links to a heading landing on it, Back, and Open in browser. It reopens at the page and place it was left. Test: Help › User Manual, search "wideband", open a result, follow a link, Back. Look for: the heading list follows the scroll; web links open the browser.

![The manual tab](screenshots/manual.png)

### Firmware

- **Firmware tab** — main's update and DFU recovery as a page instead of a dialog: the progress streaming in, and the result and log kept with the tab. The write button says what's still missing (a file, a connection, the risk tick), and every write asks first. After a successful OpenBLT update it connects again on its own. Test (needs a board you can re-flash): Tools › Update ECU Firmware…, choose DFU and a `.hex`, Write firmware; and Tools › Enter DFU Mode…. Look for: the log as it happens; the reconnect afterwards. *(waiting for the hand test)*
- **OpenBLT updates built in** — LibreTune updates rusEFI, FOME and epicEFI boards through their own bootloader over the USB cable, with nothing to install; main needed BootCommander and objcopy, and then refused. It takes the release's `_update.srec`, leaves the bootloader alone (rusEFI's newer firmware, whose definition no longer has the command, is restarted through its console), checks the file first, and finds an ECU that a stopped update left in its bootloader. Test (a board you can re-flash): connect, Tools › Update ECU Firmware…, choose `fome_update.srec` or rusEFI's `…_update.srec`, Write firmware; then again, pulling the cable halfway, plugging it in and writing once more without connecting. Look for: the progress in the log; the ECU back on its new firmware and connected on its own. *(waiting for the hand test)*
- **DFU built in** — LibreTune writes over the chip's own USB loader itself: it erases only what the file needs, writes, reads it all back and starts the ECU, with nothing to install on a Mac; main needed STM32CubeProgrammer or dfu-util. Those are used only when the system doesn't let LibreTune open the board. It refuses a file that wouldn't start the chip, or whose write would take the bootloader with it, before erasing anything, and won't write when it sees another board in DFU mode. The app can't be quit, nor the tab closed, until the write is done. The `.deb` adds the Linux device rule; the manual has it for the AppImage. Test (a board you can re-flash): connect, choose DFU and the release's `.hex` or `.bin`, Write firmware; then Recovery with the board in DFU mode. Look for: Erasing, Writing and Checking counting up in the log; the ECU starting afterwards; on Windows and Linux, whether the board opens. *(waiting for the hand test)*
- **A `.bin` goes where it belongs** — the flash address is read from the file, and asked for only when the file doesn't say; main put every `.bin` at 0x08008000, where a file that holds the bootloader too (FOME's `fome.bin`, rusEFI's `rusefi.bin`) doesn't start. Recovery takes such a file alone. Test: choose `fome.bin` or `rusefi.bin` from a release. Look for: the note saying what's in the file and its address.

- **Firmware releases for your board** — for FOME and rusEFI, the tab lists the project's releases that have a build for the connected ECU's board, marks the one it runs, and Download picks the right file and its definition. Builds for other boards are never shown, and a download for another board isn't written. epicEFI and Speeduino: choose a file, as before. Test: open a FOME or rusEFI project, Tools › Update ECU Firmware…, Download a release, switch between OpenBLT and DFU. Look for: the board's name under the list; "On your ECU" on the right release; the file changing with the method. *(waiting for the hand test)*

![The firmware tab after a write](screenshots/firmware.png)

![Releases for the ECU's board](screenshots/firmware-releases.png)

### Translations

- **Language setting** — Settings › Language: English, Português (Brasil) or Magyar, each with how much of the app it covers, applied at once without a restart; with none chosen the system's language is used. Every menu, the top bar and the status bar are translated (main: the menus, the toolbar and a few dialogs); INI text and channel names stay as the ECU gives them. GPUI's own new menu labels are drafted in Portuguese and Hungarian and need a native speaker's check. Test: switch languages and open each menu. Look for: nothing left in English that main translated; no label cut off in the top bar.

![Settings › Language](screenshots/language.png)

### Comparing

- **Table Compare** — a tab instead of a dialog. B lists only tables the size of A (main listed all and failed after Compare), it compares as soon as both are picked, and the result is the table itself on A's axes, each cell showing B − A in blue (lower) or orange (higher), with main's High/Medium/Low counts. Main's ± colour was always the same (it read a field that doesn't exist). Test: Tools › Table Compare, two VE tables. Look for: the right cells coloured; Swap flips the signs.
- **Tune File Diff** — A is the open tune as it is now, edits included; main compared two files, so after a merge the merged settings stayed listed. A list shows how many of its entries changed, and the biggest change. Taking settings from B is one step in the history (Undo puts them back), the open tables update, and with an ECU connected it offers Write and Burn (main changed the app's copy only, never the ECU). Test: Tools › Tune File Diff…, choose another tune for B, tick a few, Take. Look for: they leave the list; Undo brings them back.

![Tune File Diff](screenshots/tune-diff.png)

### Logo and icon

- **A new logo** — the same shape, a cam lobe and a rotor in one, redrawn as a clean vector in blue and orange. No background, except on macOS, where the system puts one behind any icon without it. Test: install it on each system. Look for: the new icon in the Dock, taskbar, file manager and installer, clear on light and dark.

### About and updates

- **About** — a Settings section instead of a dialog: version and build, GitHub and Documentation, the licence, and the update check. Help › About LibreTune and Tools › Check for Updates… open it. A newer version shows its notes, formatted. Test: Help › About LibreTune, Check now. Look for: "LibreTune 0.1.0 is the newest" or the newer version's notes; offline, a plain "Couldn't check".

![Settings › About](screenshots/about.png)

- **A newer version is offered in a bar** under the title bar, with What's new, Later and Update and restart. It stays until you answer (main: a toast that went away after 10 s). After Later, the status bar keeps "Update available". It asks first when the tune isn't burned or a log is running (main restarted at once), then shows the download's progress. A `.deb` gets a Download button. Test: only with a signed newer version. Look for: the new version in About, everything open as it was. *(waiting for the hand test)* ([the bar](screenshots/update-bar.png))
- **Install updates automatically** — new, in Settings › About, off to begin with. Downloads in the background, says so in the bar, and installs on quitting. Test: turn it on with a newer version out, quit, open again. Look for: no restart by itself; the new version after opening. *(waiting for the hand test)* ([Settings › About](screenshots/update-about.png))
- **Nightlies update themselves** — new: a nightly is offered the next nightly, a release only releases. The portable Windows `.exe` can now replace itself too. *(waiting for the first signed nightly)*

### Installers and building

- **Smaller, one program** — no browser engine or web files; the manual, demo definition, fonts and translations are inside the program. Same installers and names as main (AppImage, `.deb`, `.dmg`, setup `.exe`, `.msi`, portable `.exe`), without the `.rpm`. Test: install over the Tauri app. Look for: one LibreTune, not two, and its old files gone. *(built and run on macOS only so far)*
- **Updating from the Tauri app** — the same signing key and release feed, so 0.1 copies are offered this app as an ordinary update. Test: with the first release. Look for: the update installing and starting.
- **One script to build with** — `scripts/package.sh` makes the installers here as in CI; no Node.js or npm. `scripts/setup-dev.sh` installs what Linux needs.

### Start Here

- **Start Here instead of the onboarding cards** — main shows seven cards once. Here a short welcome leads to the demo or a new project, then a tab goes along: make a project, connect, check the sensors, record a log, AutoTune, burn. Each step says what it needs and has its button; steps tick themselves, and the status bar names the next one. Help › Start Here. Test: a first start on fresh app data, Try the Demo; then record a short log. Look for: the log's step ticking by itself after Stop; the tab opening once per project, never when the box under the list is unticked.

![Start Here: the steps to a tuned engine, the next one open beside them.](screenshots/start-here.png)

## New

### Window and navigation

- **Main window place remembered, full screen everywhere** — centred if its display is gone; ⌃⌘F on macOS, F11 elsewhere. Test: move and resize, restart; unplug its display.
- **Sidebar on the left or right** — Test: switch sides, restart.
- **Tiled panes** — drop a tab on a pane's edge to split; saved per project. Test: put a table beside its dialog. Look for: an empty pane closing (not the last).
- **Tab menu** — Duplicate, Pin, Move, Close Other Tabs. Test: duplicate a table, edit one copy. Look for: the other copy following.
- **Busy dot on tabs** — for work running out of sight. Test: start recording, switch tabs.
- **Browser-style tab keys** — ⌘1–⌘9, ⇧⌘T reopens closed tabs. Test: close three tabs, reopen them. Look for: each back where it was.
- **Asks before quitting or closing busy work** — unburned changes, AutoTune, recording, capture or CAN bus. Test: start a recording, press ⌘Q.
- **Tabs in windows of their own** — the tab menu's Open in New Window, the ↗ on the active tab, or a double click; the window has Burn and Dock, shows the same view (no copy to sync), and comes back where it was after a restart. Opening a popped item brings its window forward. Test: pop out the Dashboard and a table, edit the table, quit and reopen, Dock. Look for: live values in both windows; the Dashboard never twice.

![The Dashboard in a window of its own, with Burn and Dock in its header.](screenshots/popout-dashboard.png)

- **Text size, density, accent** — Test: Settings › Appearance with a table open beside it.

- **Find anything (⌘K or ⌘P)** — one search over every dialog, table and field in the INI, the live channels, the app's commands and Settings, grouped, with the best group first and recent picks on top. Enter on a field opens its dialog scrolled to it and lit; ⌘Enter opens it beside; a switched-off field says which condition it needs. Test: ⌘K, "idle tar", Enter on a field; Tab to narrow; ">" for commands. Look for: the right field, lit; commands running where you were.

![Find anything: fields, tables and live channels for "idle tar", the picked one described on the right.](screenshots/palette.png)

- **Tour and Show me where** — Help › Tour of the Window walks round five places; a Start Here step's Show me where points at the real control with the rest dimmed, and pressing the control goes on. Test: the tour with → and Esc; Show me where on the log step, pressing Log. Look for: the ring exactly on the control, also after resizing the window.

![The tour: the window dimmed but for its search, with a card that says what it's for.](screenshots/tour.png)

### Status bar

- **"Not burned" item** — Test: change a value while connected, then burn. Look for: the item going away.
- **The connection in the status bar connects** — press "Not connected".

### Tables and curves

- **Slice view and changed-cell dots** — the picked row and column as lines against the opening values; changed cells get a dot. Test: smooth a block. Look for: the edits as bumps.
- **Tables follow a log** — tables follow the Log cursor; "Find This Cell in the Log". Test: play a log with the VE table open.

### Dashboard

- **Reset Dashboards to Defaults** — ⋯ menu, with a confirm. Test: change a built-in dashboard, reset.

### Projects and connecting

- **Find my ECU** — a four-step wizard asks every USB port who's there, finds the speed, says when another program holds a port or the board isn't an ECU, warns when the firmware isn't the project's, then connects and reads the tune. From Start Here or Connect…'s Find My ECU. Test: start it with the ECU unplugged, plug it in. Look for: it's found without picking a port or speed; with another program on the port, the help for that opens.

![Find my ECU: the ports, the one that answered, and the help for when none does.](screenshots/find-ecu.png)

- **Linux: help with a refused port** — the message names the group that may use it (`dialout`, `uucp`) and the command to join it, or says to log in again when that is all that is left. Test: on Linux, as a user outside that group, use Find My ECU and Connect. Look for: the right group and command; after joining and before a new login, the message about logging in. ([how it looks](screenshots/linux-port-refused.png))
- **Sensor check** — in Start Here: coolant, air, manifold pressure, throttle, battery and engine speed beside what each should be with the engine off, and what's wrong when one isn't, with a way to its settings. Test: ECU connected, ignition on, engine off; press the throttle once. Look for: a sensible verdict on each; none given while the engine runs.
- **Open the last project at startup** — Settings › General. Test: turn it off, restart.
- **Open another project while one is open** — no Close Project first.
- **Lost-link detection** — the link closes with a message; auto-connect picks it up again. Test: unplug the ECU while connected.

### Logging

- **Log markers** — Space or the Marker button while recording. Test: add markers, open the log.
- **Rename logs** — from the row, or asked after Stop. Test: rename a log that has a CSV copy.
- **Crash-safe recordings** — a power cut loses a couple of seconds at most. Test: kill the app mid-recording, open the log.
- **Channels to log** — a switch per channel, kept per ECU signature. Test: turn off half, record, open the log.
- **Settings › Data logging and CSV copy** — start mode, rate and folder; "Also save a CSV". Test: record with it on, open the CSV.
- **Events found in a log** — pulls, knock, fuel cut and rev limiter, stepped through. Test: a log with a pull and a limiter hit.
- **Compare two logs, or show them side by side** — Compare… overlays another log; or duplicate a Log tab into another pane. Test: compare runs before and after a change.

### AutoTune

- **Smooth the changes** — a review toggle that evens changes with their neighbours. Test: toggle it on a noisy review. Look for: a smoother "After" line.
- **Side panels resize and hide** — AutoTune, Trigger, CAN bus and Log. Test: hide the panel, restart.

### Lua

![The Lua editor: the reference beside it, completion and hover, and the assistant's lines marked green to accept or reject.](screenshots/lua.png)

- **Editor help** — completion, hover cards, and underlines for syntax errors, functions the firmware lacks and misspellings. Test: type a misspelt function and `tostring(x)`. Look for: both underlined.
- **The assistant writes Lua** — it puts a checked script in the editor with Accept / Reject (Config tier; nothing runs until Send to ECU). Test: on a FOME board, ask for a small script, accept, send; then ask it to fix an ECU error. Look for: only functions the firmware has.
- **Other AI apps write Lua too** — over MCP they read the script, the ECU's sensors, channels, CAN settings and pins, check a script, and (Config tier) propose one into the editor with Accept / Reject; nothing runs until Send to ECU. Test: connect Claude Code (Settings › AI Assistant), choose "Propose configuration changes", ask it for a small script with another tab in front. Look for: a "Review" note, then the green lines; after Accept or Reject, the app knows which.
- **Lua reference panel** — the ECU's Lua functions, searchable, beside the editor. For FOME, rusEFI and epicEFI the list is read from the firmware's source of the day it was built (downloaded once), so completion and the underlines fit that version. Test: open it on a rusEFI, a FOME and an epicEFI project, then offline. Look for: the note under the list saying where it came from.

### Math channels

![Math channels: the list with live values, the formula with completion, and its last 30 s.](screenshots/math-channels.png)

- **Math channels tab** — Tools › Math Channels…: a list with each channel's live value and formula; an editor with name, unit, decimals and a formula field that completes ECU channels, other math channels and functions, underlines unknown names (each reads 0), previews the value and a 30 s graph, and lists what uses it under "Used in". Delete… says what uses it; import and export to a JSON file. Improved over main: renaming keeps its place, decimals are new, bad or clashing names are refused with a reason, and unsaved work comes back after a restart. Test: Tools › Math Channels…, New channel, type a formula with a typo in a channel name, then save and put it on a dashboard gauge. Look for: the underline, the live graph, the dashboard listed under "Used in".

### AI assistant

- **Proposed cells on open tables** — outlined, rejected ones struck through. Test: get a proposal with the table open.

## Left out or not yet built

- **Linux and Windows need testers** — on Linux the demo has run on Ubuntu 24.04 (arm64) on a virtual display only; no window has been opened on Windows. Test: install it, open the demo, connect an ECU over USB. Look for: a blank window (seen on Ubuntu 22.04 with software graphics), smooth scrolling and gauges on Intel, AMD and NVIDIA cards, Wayland and X11, file dialogs, the serial port showing up.
- **Translating the rest of the app** — settings pages, dialogs and messages (about 2,350 strings) are in English only; open for contributors, like a native speaker's check of the drafted Portuguese and Hungarian menu labels.
- **`.rpm` packages** — the packaging tool can't make them; Fedora users have the AppImage.
- **Menus and toolbar** — Edit › Reset to Defaults, View › Dashboard and Theme ▸, Help › Keyboard Shortcuts; title-bar Open Tune, Connect and Settings.
- **Sidebar and tabs** — greyed items with the reason their condition fails (the palette says it); the dirty dot on tabs; status bar paging.
- **Tables** — the big step, PageUp/PageDown and step sizes; the λ preview beside AFR tables; live readout for GPPWM and user tables; curve Scale and axis Min/Max; a gauge beside curves; 3D wireframe, pan, picking, trail, axis box and info bar.
- **Themes** — React's Synthwave, Solarized, Nord and Dracula have no counterpart; an own accent colour goes on any theme.
- **Dashboard (dropped with the redesign)** — free placement, backgrounds, images and the asset manager, snap / lock / align options, the legacy layout toggle and compatibility banner; hysteresis and per-light conditions in the designer.
- **Port editor dropped** — `std_port_edit` notes that pins are set in the ECU's own dialogs.
- **Projects and history** — changing a project's definition from Settings; commit message format; git commits at markers, View Changes and branches in History; older restore point files; renaming on registered TS import; welcome-screen gauges; reconnect after firmware updates.
- **Logging** — a shareable graph setup file (dropped: each log keeps its lanes); fixed lane min/max, colour choice and peak markers.
- **AutoTune** — switching tables mid-session; reference CSV load/save; target AFR, algorithm and load source choice; reference tables; the tune health card; editing filter values other than the coolant floor.
- **FOME fast comms** — not carried over: on main the toggle is a checkbox nothing reads, so it switched nothing. It comes back when FOME says what it should do.
- **Plugins, kept as on main** — plugins aren't kept between runs and carry no manifest of their own; more waits for firmware makers' feedback.
- **Not ported (unreachable in React)** — the SettingsView tab, New Tune / Open Tune dialogs, performance fields, quick start guide, action recorder, annotations panel, indicator panel settings, custom heatmap stops, volume and fuel-economy units; each still to be decided.
