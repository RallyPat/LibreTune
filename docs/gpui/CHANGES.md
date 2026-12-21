# What the GPUI app changes

This file lists what the native GPUI app on the `gpui` branch
(`crates/libretune-gpui`) does differently from the Tauri + React app that
`main` ships (`crates/libretune-app`), with what to test and what to look for.
It is meant for maintainers and users reviewing the work when it is proposed.
It is updated with each step of the migration; the full feature checklist is
[parity.md](parity.md) and the design decisions are in [PLAN.md](PLAN.md).

Entries marked *(waiting for the hand test)* are built but have not been tried
by hand yet. Run the app with `cargo run --release -p libretune-gpui` (debug
builds are much slower).

## Improved

### Window and navigation

- **Native menus** — macOS uses the system menu bar (App, File, Edit, View, ECU, Window, Help); Windows and Linux get menus in the title bar. INI `[Menu]` entries live only in the sidebar, so menus are no longer duplicated. Test: open each menu with and without a project. Look for: commands of unbuilt features greyed out; on Windows/Linux, check the title-bar menus at all (not yet tried on those systems).
- **Sidebar search** — ⌘/Ctrl+K or "/" focuses it, Enter opens the first result, a row found by a field inside it shows that field's name beside it. Test: search "dwell", press Enter. Look for: parent folders open while searching and close again after; "/" doesn't steal focus while typing in a field.
- **Sidebar icons** — the React rules plus 45 more, so nearly every Speeduino, rusEFI and FOME menu label gets an icon; tabs show their row's icon. Test: expand all folders. Look for: labels without an icon, or an icon that doesn't fit.
- **Open sidebar folders kept per project** — Test: open some folders, restart. Look for: the same folders open; folders the INI no longer has dropped quietly.
- **The app reopens as it was left** — panes, tabs and what is inside each view (scroll, a table's Grid | 3D mode, its angle, zoom and selection, Settings' section, each Log tab) come back after a quit or a crash. React wrote the open tabs but never read them. Test: arrange a few tabs, scroll a table, quit, reopen. Look for: everything back in place; missing items dropped without errors.
- **Every tab can close, the Dashboard too** — a closed Dashboard stays closed after a restart and opens again from the title bar, the sidebar or a new tab; an empty pane says how to open something. Test: close all tabs. Look for: the empty-pane message; the Dashboard coming back from the title bar.
- **Ctrl+Tab / Ctrl+Shift+Tab work** — listed in React's shortcut editor but never wired. Test: cycle tabs with them. Look for: the active tab scrolls into view.
- **Crash report instead of an error boundary** — a crash is reported at the next start with where it happened and a backtrace, with Copy for Bug Report; a view whose data fails to load shows the reason and Try again. Test: run a debug build with `LIBRETUNE_DEBUG_PANIC=1`, restart. Look for: the report dialog with version and build id.
- **Esc closes only the top dialog** — React closed every stacked dialog. Test: open a confirm from a dialog, press Esc. Look for: only the confirm closes.
- **Undo and Redo reach the focused view** — Edit › Undo/Redo and the title bar's buttons undo the last change to the tune (React's Edit menu only showed a "use table controls" toast). Test: edit a table, press ⌘Z outside it. Look for: the table change undone.
- **Title bar instead of a toolbar** — its items wrap on narrow windows instead of hiding in an overflow menu; Log opens the Log tab; Burn is filled with the accent while changes aren't burned. Test: narrow the window. Look for: nothing lost, text shortening step by step.

### Settings and appearance

- **Settings is a view, changes apply at once** — no Cancel / Apply / OK; with a project open it is a tab that can sit beside a table; sections General, Appearance, Connection, Units, Data logging, AutoTune, AI Assistant, Keyboard, ECU definitions; Esc, ⌘W, ⌘, or Back close it. Test: change units with a table open beside it. Look for: the table follows at once.
- **Settings search finds single settings** — also by other words ("dark", "fahrenheit"). Test: search "fahrenheit". Look for: the temperature unit setting.
- **Unit preferences apply everywhere** — temperature, pressure, AFR/λ, speed and fuel type now apply to the dashboard, status bar, tables, curves and dialogs; React only passed them to the AI assistant. Units are matched exactly, so timing "deg" or "sec" are never taken for temperatures. The Custom preset is kept (React saved it as Metric). Test: switch to °F and PSI, open the dashboard, a table and a dialog. Look for: limits and ranges converted too; typed values taken in the chosen units.
- **Temperatures in the definition** — the INI's CELSIUS switch is a per-project setting (Settings › Units), asked once when a project opens; it reopens the project and is refused while connected. Test: open a project on an INI that branches on CELSIUS. Look for: the question once; nothing auto-connects while it is open.
- **Keyboard shortcut editor** — real key capture, a key another shortcut has asks "Use it here", clashes only count within a scope (a table's "/" and the app's "/" don't clash), the menus show new keys at once, and custom keys replace the defaults (in React the default keys kept working too). Test: rebind Burn, open the Edit menu. Look for: the new key shown; the old key no longer burning.
- **Themes** — Graphite and Ink, each with night and day, following the system or fixed (React has nine themes). Test: switch appearance while a table and the dashboard are open. Look for: readable heatmaps and cards in all four.
- **Status bar channels** — picked in Settings › Appearance, applied at once; "Use the INI's defaults" clears the choice. Test: add and reorder channels. Look for: the status bar following without a restart.
- **Toasts and loading overlay** — toasts stack bottom right and fan out on hover; the loading overlay shows only after 300 ms so quick starts don't flash. Test: `LIBRETUNE_DEBUG_TOAST=1` in a debug build. Look for: one toast of each kind.

### Tables and curves

- **One table editor** — React had two (tab and dialog) with different features; GPUI has one with the union of both, also used inside dialogs. Test: open the VE table as a tab and inside its dialog. Look for: the same tools and keys in both.
- **Grid reading** — axis bins stay put while values scroll; every table sizes its cells to the view; the status line shows size, the cell's value and its allowed range. Test: open a large table in a small pane and scroll. Look for: headers following the values.
- **Typing values** — Enter, F2, double-click or just typing edits; Backspace starts blank; every selected cell takes the typed value; values are typed in the preferred units; a refused value stays open with the reason under the grid. Test: select a block, type a value out of range, press Enter. Look for: the reason shown, nothing written.
- **Axis bins are saved** — double-click a bin to edit it; it is checked against the INI range and its neighbours and written to the ECU (React kept it locally and never saved it). Test: edit an X bin, reopen the table. Look for: the new bin kept; an out-of-order bin refused.
- **Locked cells really lock** — Lock / Unlock in the cell menu works on the whole selection, every change (typing, steps, operations, paste) skips locked cells, and locks are saved per project. React locked only the right-clicked cell, only stopped paste, and forgot locks. Test: lock cells, smooth the table, restart. Look for: locked cells unchanged and still locked.
- **One undo history for the whole tune** — ⌘Z / ⇧⌘Z (rebindable) walk the same history as File › History, across tables, curves and dialogs; re-bin, Generate, Set Table Size and axis edits are undoable too. React's redo was broken in the tab editor and the curve editor. Test: edit two tables and a dialog, undo three times, redo. Look for: each change undone in order.
- **Jump to the live cell (G)** — a no-op in React; now selects the live cell and scrolls it to the middle. Test: press G while connected or on the demo. Look for: a message when there is no live data.
- **Operations** — Multiply… / Add… in the toolbar with the cell count, Interpolate (per block), Across / Down, Smooth, Fill Right / Fill Down, and "Back to When Opened" in the cell menu (replaces Esc's reset; Esc now just clears the selection). Increase/Decrease step one unit of the last digit shown, Shift ten. Test: each on a selection. Look for: results held to the INI min/max, with a note saying how many cells stopped there.
- **Context menu key hints match the real keys** — several were wrong in React. Test: right-click a cell and use the keys it lists.
- **Copy and paste** — copies at up to six decimals in the preferred units; paste reads tab-, comma-, semicolon- or space-separated values and decimal commas, one value fills the selection. Test: paste a block from a spreadsheet. Look for: locked cells skipped, values stopping at the table's limits.
- **Re-bin is reachable** — React had no way to open it; now ⋯ › Re-bin…, with even spacing per axis and "Move the values onto the new bins". Test: re-bin RPM evenly. Look for: bins sorted, refused outside the INI range or repeated.
- **Generate writes the new bins** — ⋯ › Generate… on tables the backend can generate; "Rebuild the bins" is off by default and, unlike React, writes the bins to the tune; one undo step. Test: generate a VE table, undo. Look for: values and bins back.
- **Large-change warning** — a line under the grid instead of a toast ("Large change in 12 cells…"). Test: multiply a block by 1.5. Look for: the line when over the Settings › Tables thresholds.
- **Burn without a dialog** — Burn (title bar, ⌘B, Edit menu) burns at once and is dimmed with no ECU; pins used twice ask first with Cancel / Burn Anyway; a toast when done, the reason when not. Test: burn on the demo and on a real ECU. Look for: the Burn button going plain after the burn.
- **Live position** — the live cell, trail and 3D point follow the table's axis channels (rpm/map fallback, falling bins, clamped at the edges); F or Follow turns them off; cursor and trail colours are swatches; trail fade is 4 s / 8 s / 15 s / 30 s / Never. Test: run the demo with a table open. Look for: the trail fading and the live value readable through it.
- **Curves** — X bins editable (kept in order), ←/→ and Shift/⌘ selection, the live point ringed in the value strip, undo that works. Test: drag a point, edit an X bin, undo. Look for: values rounded to the digits shown, within the INI range.
- **3D view can edit** — Grid | 3D switch; drag turns and tilts, scroll zooms, double-click resets; the value being edited is marked with its bins, arrows move it, `<` `>` step it, typing sets it. Test: edit a cell in 3D, switch to Grid. Look for: the same value in the grid. (Pan, picking, wireframe and the trail are not built yet; see below.)
- **Table `.table` files** — Load / Save Table from the toolbar's ⋯ menu; a load is one undo step and other copies of the table follow. Test: save a table, change it, load the file back. Look for: a size mismatch refused with the reason.

### Dialogs

- **Layout** — West/East panels and `xAxis` hints become columns that share the width and wrap; nested panels are resolved by the backend in one read; no name-based special cases, so launch control, WMI and hardware test dialogs get their split from the INI layout. Test: open launch control, WMI, the bench test and a user table. Look for: settings above tables; columns wrapping in narrow panes.
- **Fields** — false/true bits pairs shown as a switch; array constants shown as "N values" (React fell back to one number field); `{expr}` units and labels evaluated; values typed in preferred units and kept within min/max with a note saying so; "Needs a power cycle" tag. Test: edit a scalar past its max. Look for: the note, the clamped value written.
- **Help** — a "?" tooltip on fields with help; a Help button opens a web link or the INI help topic as a tab with plain text. Test: open a dialog with `topicHelp`. Look for: tags and entities cleaned up in the text.
- **Command buttons** — first use warns with Cancel / Send Once / Always Allow, remembered in the backend (React used browser storage); 20 s timeout; the result under the page. Test: press a command button twice. Look for: the warning only until Always Allow.
- **Preset drop-downs** — the backend says which preset the tune matches ("Custom" when none) and writes a preset's constants in order. Test: pick a preset, then change one of its fields. Look for: "Custom" shown.
- **Embedded tables and curves** — the full editors drawn in the page with "Open in a Tab"; a write in one copy makes the others read again. Test: edit an embedded table with its tab open beside it. Look for: both showing the new values.
- **Wideband live status** — tiles for λ, sensor temperature, ESR, heater, pump, state, command state and LSU type at the end of the `canReWidebandNewTools` panel. Test: with a CAN wideband controller. Look for: sane values (not yet seen with a real controller).
- **AFR sensor calibration** — a tab with the INI's presets or a two-point line, reference correction, the curve at 0 / 2.5 / 5 V with a clipping warning, Write with a checked result; choices remembered. Test: write a calibration on a Speeduino. Look for: the checked result (Write not yet run on hardware).
- **Temperature sensor calibration** — one page instead of a three-step wizard, using the INI's thermistor options and bias resistors (React hard-coded its own presets); the fitted curve over the ECU's ADC bins, per-point errors, Export CSV. Test: pick an INI option in °F, write it. Look for: the checked result.
- **Throttle sensor calibration** — live raw reading, the range swept, Capture into fields, Save through the backend's checks; stored values now read from tunes kept as page bytes (they showed blank). Test: Tools › Calibrate Throttle Sensor, capture closed and WOT. Look for: closed < WOT enforced.

### Dashboard

- **Redesigned as cards** — every dashboard, built-in or imported from registered TS `.dash` files, is drawn as flat cards (dial, bar, number, graph, trend) on a grid that reflows with the window; channels, titles, ranges, limits, digits, peak hold and order are kept, colours, fonts, images and geometry are not. Test: import a few `.dash` files and resize the window. Look for: every gauge present, in reading order; unknown painters shown as numbers.
- **Histogram shows real data** — shown as the channel's history line; React drew a made-up bell curve. Test: a dashboard with a histogram gauge.
- **Replace a gauge from the INI** — the card's search offers the INI's gauges before plain channels, filling in title, units, range, limits and decimals (React called a backend command that doesn't exist, so only a fixed fallback list worked). Test: Edit Layout, change a card's channel by searching a gauge title.
- **Reset Peak works** — React only logged it. Test: on a card with peak hold.
- **Range sync in the backend** — ranges sync from the INI on load without rewriting the file; ⋯ › Sync Ranges from INI saves and says how many changed. Test: import a `.dash`, reopen it in registered TS or a diff tool. Look for: the file unchanged until you sync by hand.
- **Missing channels said in place** — instead of a Validate panel, a card whose channel the ECU doesn't send says so. Test: import a dashboard made for another firmware.
- **Designer** — Edit Layout keeps cards live; drag a card onto another to take its place; tile size Small / Wide / Large / Full; a side panel with the card's settings in preferred units and "Use the INI's Range"; undo where a run of typing is one step; Add Card and Add Light. Test: edit, Cancel. Look for: Cancel asks when there are changes.
- **Import several `.dash` files at once** — one question per taken name: Keep Both, Replace, Skip; a toast with the count. Test: import the same file twice.
- **Smooth needles, exact numbers** — graphics glide between samples at the display's rate and stop costing anything when still; numbers always show the latest sample. Test: the demo dashboard in a release build. Look for: low CPU with the engine still.

### Projects and connecting

- **Welcome screen** — New Project, Open Project…, Demo ECU and Import TS Project… tiles, recent projects with "3 hours ago", delete with a confirm. Test: delete a scratch project. Look for: the confirm naming that all files go.
- **Connect ECU wizard in two steps** — step one is the connection form (USB/serial with Bluetooth ports labelled, or WiFi/TCP) with Detect ECU or Start Without an ECU; step two shows the signature, the matched definition and the name, then Create and Connect. The definition search (library, the firmware's published file, online candidates, Choose .ini…) is in the backend. WiFi projects now connect (they never did in React). Test: create a project over TCP and over USB. Look for: a failed detect stays on step one with the reason (not yet checked over serial or Bluetooth, or with a published or online download).
- **ECU › Connect… dialog** — TCP no longer needs a serial port selected; host and port remembered per project; the INI's suggested baud and timeout offered with Use These; no silent fallback to another port; "access denied" hints to replug. Test: connect over TCP with no serial device present.
- **Disconnect asks about unburned changes** — Burn and Disconnect / Disconnect / Cancel. Test: change a value, disconnect.
- **Auto-connect** — polled every 500 ms; connects when the port appears at open or comes back, but not right after a manual Disconnect; three tries. Test: unplug and replug the ECU. Look for: "Waiting for the ECU on <port>" in the status bar.
- **Firmware/definition mismatch** — "Back Up the ECU's Tune" reads the ECU's pages into `ecuBackups/` inside the project (React saved the shown tune, sometimes the project's, to a path relative to the app's folder); after switching definitions the link is closed and the connect starts over. Test: connect with a definition from another firmware version. Look for: the backup file in the project.
- **Tune difference after connecting** — a list of the dialogs that differ (named as in the sidebar) and, for the one picked, only the changed settings, project beside ECU; Decide Later / Use the ECU's / Use the Project's. Test: change a value offline, then connect. Look for: only that dialog listed.
- **Search for INI Online without a project** — adds to your definitions; with a project open while connected, using a definition closes the link and says to connect again.
- **Load audit as a toast** — "74 warnings while loading" with Review, instead of a modal. Test: open a project on a large INI. Look for: file:line for each issue.
- **INI migration report** — one dialog with a severity tag and only the sections that have entries. Test: load a tune made with an older definition version (not yet seen on screen).
- **Generate Base Map** — one form, checked before anything runs, written as one "Base map" history entry that Undo takes back (no preview tabs). Test: Tools › Generate Base Map… on a rusEFI or Speeduino project, then Undo.
- **Import a registered TS project** — one dialog listing what comes across (project, definition, tune, restore points, PC variables, port and baud); a folder without its project file is refused with a toast. Test: File › Import TS Project… on a real project folder.
- **ECU definitions library** — Import INI File… (several at once), Search Online…, Remove asks in the row; include folders with "Look for Folders" and a Not found tag. Test: Settings › ECU definitions.

### Tune files and history

- **Autosave instead of Save** — every change is written to the project's tune within 2 s and before closing or quitting, never to the file it was loaded from. Before this, offline edits could be lost at quit. Test: edit offline, force-quit the app, reopen. Look for: the edit kept.
- **History panel** — File › History… replaces restore points and the tune history: latest first, each entry saying what it touched ("VE Table · 16 values") and who made it (AutoTune, AI assistant, Loaded, Reset, ECU, Changed outside LibreTune), markers for burns, connects and checkpoints; Go Back Here (writes to the ECU when connected, not burned). Test: make a few edits, go back two entries. Look for: "Now" and "Undone" marks agreeing with ⌘Z.
- **⌘S adds a checkpoint** — a named marker in the history (prefilled with the date and time). Save As becomes Export Tune… (⇧⌘S). Test: ⌘S, then File › History….
- **Load Tune** — the current tune goes into restore points first; when connected it asks "Send the loaded tune to the ECU?" (Write and Burn / Not Now); a load is a history entry. Test: load a tune while connected, then undo.
- **Burn state shown** — the title bar's Burn is filled while changes aren't burned, with a tooltip saying which. Test: change a table, look at Burn, burn, look again.

### Logging

- **One Log tab** — the title bar's Log, Tools › Data Logging or ⌘L; recording starts and stops there; each recording is its own `.ltlog`, listed newest first with length and size; it keeps going with the tab closed and quitting finishes it cleanly. Test: record, close the tab, reopen. Look for: the recording still running.
- **Whole logs** — React kept only 4096 samples; GPUI reads the whole log. Test: open a long log.
- **Record when the engine runs** — "When the engine runs" on the Log page with its RPM and timeout thresholds and whether the engine runs now; changes apply at once (React needed a stream restart, half-second timeouts failed to save, and its auto-record switch was never read). Test: on the demo, change the threshold mid-run.
- **More log formats** — Open a log file… reads `.ltlog`, `.csv`, `.mlg`, `.msl` and `.log` (units row skipped, On/Off as 1/0). Test: open each kind you have.
- **Timeline** — any number of lanes, several channels per lane, starting from the channels' roles (rpm/map, AFR/lambda, advance, TPS/pulse width) and leaving out flat ones; cursor readouts, selection min/mean/max, zoom (wheel, +/−, 0, Zoom to Selection), an overview strip to move and resize the window; Space plays at 0.25×–4×; each log keeps its lanes. Test: open a log, add a lane, reopen it later. Look for: the same lanes.
- **Table, Scatter and Stats lenses with one filter bar** — replace the datalog viewer's Explore: steady throttle, warm, no fuel cut or an expression; Stats has every channel sortable with P5 / median / P95; Table shows AFR or λ − target per cell with few-sample cells hatched. Test: filter to warm samples, switch lenses. Look for: the filter kept across lenses.

### Diagnostics

- **One Trigger tab** — Tools › Tooth Logger, Composite Logger and Trigger Scope open the same tab with a switch among the loggers the INI declares; captures of 1–600 s are saved as CSV under `datalogs/diagnostics/` and come back with the tab. The tooth view marks gaps, revolutions with the wrong tooth count and odd teeth, stepped through with ‹ ›; composite and scope draw a lane per INI field with wheel zoom. Over the legacy link a capture is refused above 1 500 rpm and the page says so first. Test: capture on the demo (it turns a 36-1 wheel), then on real hardware.
- **Data link tab** — replaces Output Channel Status: reads per second, failures and skips over the last minute, what a read brings in, the read mode with why. Test: Tools › Data Link while connected.
- **CAN bus tab** — an SLCAN adapter on its own port; newest 10 000 frames, changed bytes lit, the IDs heard with their rates (click to filter), a filter field, Save as Text, baud up to 921 600; closing the tab stops listening. Test: with a real SLCAN adapter on a live bus. Look for: frames and rates matching the bus (not yet tried on a real adapter).

### AutoTune

- **Preflight checklist** — Start opens "Start AutoTune on …": a verdict ("Won't work yet" / "Worth checking"), what AutoTune will do with ✓ / ⚠ / ✕ per row, each problem with a one-button fix ("Use 71 °C"), Fix It and Start or Start Anyway; it can be set up offline. Test: start with a cold engine filter set too high. Look for: the fix offered and applied.
- **The definition's own filters are applied** — `[VeAnalyze]` filters were read but no session used them; now each is a switch. Filters where the channel runs into the operator (rusEFI family) are read correctly, and an unreadable filter is left out instead of read as "= 0". Test: a rusEFI or FOME project, check the filter list.
- **Coolant floor in the right unit** — on definitions that never test CELSIUS (rusEFI family) the coolant floor was read as °F, so a 160 floor rejected every sample from a warm engine. Test: AutoTune on a rusEFI-family project with a warm engine. Look for: samples accepted.
- **Review before anything is written** — Stop opens "Review changes to …": accept (✓) or reject (✕) each change or all, Changes / Coverage / Before views, largest changes first with ‹ ›; accepting writes to ECU memory as one AutoTune history entry that Undo takes back; Burn stays separate. Test: accept a few, undo. Look for: the grid back to before.
- **Cell locks reach the backend** — Lock / Unlock in the Cell card while watching and on rejected changes; the running session leaves them alone and they are kept for the next session (React's lock was local only and its buttons always disabled). Test: lock a cell, drive. Look for: no proposal for it.
- **Session survives the tab** — the session lives in the backend; reopening the tab picks it up. Test: start, close the tab, reopen.
- **Live status in plain words** — "N samples used, M left out" and why, with bars; the grid coloured by the proposed change (blue richer, orange leaner), cells under 20 samples hatched; a Cell card instead of a hit-count badge. Test: watch on the demo.
- **Set-up kept per table** — weighting, filters, limits ("At most") and delay kept in the project's `autotune.json`. Test: change the set-up, restart.
- **AutoTune from a log** — replaces the datalog viewer's Analyse: "From a Log…" or AutoTune on a finished log runs it through the same set-up and filters as live, with the held-back check, a strip of where in the log samples came from, the reasons, and the usual review. Test: run it on a recorded log, review, apply. Look for: the changes as one undo step.
- **AFR delay test as a tab** — "Each test" set-up with a time estimate, the step drawn over earlier ones with the half-way mark, "Measured so far" by rpm × load, the fit with "Use in AutoTune" (saves the delay model into every kept AutoTune set-up); tests are kept with the project; closing or quitting asks and stops the test, putting the warm-up value back. Test: on a running engine whose definition has warm-up rates. Look for: the step restored after Stop (only checked from screenshots so far; a real run needs an engine).
- **Demo ECU supports AutoTune** — the simulator now fills the AFR and VE load channels it left at 0. Test: AutoTune on the demo.

### Console and Lua

- **ECU console** — Tools › ECU Console: a transcript with times, errors highlighted, Tab completion from the ECU's own commands, ↑/↓ history, Clear and Save…; commands that change the ECU (resetconfig, stopengine, set_sensor_mock…) ask first; a Commands panel built from the ECU's `help` reply, grouped and described where known (replacing fixed quick commands, several of which FOME doesn't have); the reason shown when it can't be used. Test: on a FOME board, run `help`, `triggerinfo`, then a command that asks first. *(waiting for the hand test)*
- **Lua editor** — Tools › ECU Lua Editor: highlighting, the line an error stopped at marked, "Changed here" against the ECU's copy, the size against the constant's, Open / Save `.lua`, Send to ECU (write, burn, `luareset`), and an Output pane showing what the ECU prints (React only showed command replies). Test: on a FOME board, read the script, change it, send it. Look for: output and errors appearing. *(waiting for the hand test)*

### AI assistant

- **Assistant panel** — the window's right column (⌘I, the title bar's sparkles, View menu), resizable and kept in the layout; chats per project reopen as left; the steps it takes shown in plain words with Stop; provider errors with Try Again and Settings…; one "not set up" state naming what's missing. Test: ask about the VE table, stop mid-answer, restart the app. *(waiting for the hand test)*
- **Review of proposals** — cells grouped per table with old → new and change %, settings with their risk tag, clamp notes and drift warnings (React cleared drift warnings before they could show); Apply N writes after a restore point, undoable, not burned; the applied note stays in the chat. Test: accept some, reject some, apply, undo. *(waiting for the hand test)*
- **Ask from a table** — an Ask button in every table's heading opens the panel with the table as context and "About <table>: " typed. Test: Ask on the ignition table. *(waiting for the hand test)*
- **AI settings** — one list of choices (ChatGPT plan, Anthropic, OpenAI, Google, Ollama, LM Studio, another OpenAI-compatible server), each opening to what it needs; the key saved to the keychain under the GPUI app's own entry and shown by its last four characters; risk acknowledgement, on switch and capability tier. Test: set up a local Ollama and a cloud key. Look for: the key never shown in full. *(waiting for the hand test)*
- **MCP server settings** — switch, port, token with Show / Copy / New Token, and the ready-made command with a Copy button. Test: enable it and connect an MCP client with the copied command. *(waiting for the hand test)*

## New

### Window and navigation

- **Main window place remembered** — position, size, maximized or full screen; centred when its display is gone (React only remembered pop-outs). Test: move and resize, restart; unplug the display it was on.
- **Sidebar on the left or right** — View menu or Settings › Appearance. Test: switch sides, restart.
- **Tiled panes** — drop a tab on a pane's edge to split it, in the middle to move it; dividers drag (double-click for half and half); Split Right ⌥⌘\\, Split Down ⌥⌘-, move tabs between panes; layout saved per project. Test: put a table beside its dialog. Look for: an empty pane closing (not the last).
- **Tab menu** — right-click a tab: Duplicate (each copy has its own view and reads again when another writes), Pin / Unpin (pinned tabs stay through Close Other Tabs and ⌘W), Move Left / Right, Move to New Pane, Close, Close Other Tabs. Test: duplicate a table, edit one copy.
- **Busy dot on tabs** — a tab busy out of sight shows a dot (AutoTune watching, a log recording, a trigger capture, the CAN bus listening), saying what on hover. Test: start recording, switch tabs.
- **Browser-style tab keys** — ⌘1–⌘8 a tab, ⌘9 the last, ⌥⌘→/← and ⌘}/⌘{ (macOS) or Ctrl+PgDn/PgUp (elsewhere) next/previous, Ctrl+Shift+PgUp/PgDn moves the tab, ⇧⌘T reopens closed tabs in their places. Test: close three tabs, reopen them. Look for: each back where it was.
- **Asks before quitting or closing busy work** — Quit, Close Window and the close button ask while the tune isn't burned (Burn and Quit / Quit Without Burning / Cancel) and while AutoTune, a recording, a trigger capture or the CAN bus runs (Keep Running is the default); a burn in progress can't be quit; closing a tab whose work ends with it asks too; ⌘W never closes the window (⇧⌘W does). Test: start a recording and press ⌘Q.
- **Text size, density, accent** — four text sizes (also ⌘+ / ⌘− / ⌘0), comfortable / compact, an accent colour seed and overridable ok / warn / danger colours. Test: Settings › Appearance with a table open beside it.
- **Full screen on every platform** — ⌃⌘F on macOS, F11 elsewhere.

### Status bar

- **"Not burned" item** — shown while the ECU has changes it would lose at power-off; the logging pill opens the Log tab. Test: change a value while connected, then burn. Look for: the item going away.

### Tables and curves

- **Slice view** — under the grid, the picked cell's row and column as lines (neighbours faint) with the values when the table opened dashed, so edits show as bumps; through the picked cell, else where the engine is; toggled beside Grid / 3D. Test: smooth a block and watch the slice.
- **Changed-cell dots** — cells changed since the table opened get a dot. Test: edit a few cells.
- **Tables follow a log** — open tables can follow the Log tab's cursor ("Following <log> · 00:08.7", × goes back to the ECU), and "Find This Cell in the Log" marks a cell's visits on the timeline. Test: play a log with the VE table open.

### Dashboard

- **Reset Dashboards to Defaults** — ⋯ menu, with a confirm (the backend had it, React had no button). Test: change a built-in dashboard, reset.

### Projects and connecting

- **Open the last project at startup** — Settings › General (on by default); off starts at the welcome screen. Test: turn it off, restart.
- **Open another project while one is open** — File › New Project… / Open Project… replace what is open (React needed Close Project first).
- **Lost-link detection** — when the connected port goes away, the link closes with "Lost the ECU: <port> went away" and auto-connect picks it up when it's back. Test: unplug the ECU while connected.
- **Own data folders** — the GPUI app keeps its settings and projects in `LibreTune-gpui` (app data) and `LibreTuneProjects-gpui` (Documents), never the Tauri app's; its definitions library starts empty. Test: run both apps. Look for: neither changing the other's files.

### Logging

- **Log markers** — Space (outside text fields), Log › Add Marker or the Marker button puts "Marker N" in the recording; shown as green lines on the lanes and ticks on the overview, stepped through with a chip. Test: add markers while recording, open the log.
- **Rename logs** — the pencil on a log's row or a click on its name; "Name each log when it stops" (on by default) asks after Stop; its CSV copy, lanes and open tabs follow. Test: rename a log that has a CSV copy.
- **Crash-safe recordings** — synced to disk every 2 s and on Stop, so a power cut loses a couple of seconds at most. Test: kill the app mid-recording, open the log.
- **Channels to log** — the definition's channels with a switch each, a find field and All On, kept per ECU signature, used from the next recording. Test: turn off half, record, open the log.
- **CSV copy** — "Also save a CSV" copies each finished recording to `datalogs/csv/`. Test: record with it on; open the CSV in a spreadsheet.
- **Settings › Data logging** — how a recording starts, samples a second, the log folder with Show Folder; mirrors the Log page both ways. The Log page shows the folder's size and warns past 2 GB; logs are never deleted automatically.
- **Events found in a log** — wide-open-throttle pulls, knock, fuel cut, rev limiter, marked on the overview and stepped through with ‹ › or a kind's chip; found again every 5 s while recording. Test: a log with a pull and a limiter hit.
- **Compare two logs** — Compare… draws another log faintly under this one, channels matched by name or role, lined up at the starts or at both logs' first pulls; the panel shows both values. Test: compare two runs before and after a change.
- **Two logs side by side** — Duplicate a Log tab into another pane. Test: show two logs in split panes.

### AutoTune

- **Smooth the changes** — a toggle in the review evens each change with its neighbours (weighted by samples), keeping the table's own shape. Test: toggle it on a noisy review. Look for: the slice's "After" line getting smoother.
- **Side panels resize and hide** — AutoTune, Trigger, CAN bus and the Log timeline: drag the edge (double-click resets), a toggle hides it; kept with the tab. Test: hide the panel, restart.

### Lua

- **Editor help** — completion of FOME's Lua functions, `math`, the methods of timers, PIDs and sensors the script made, sensor names inside `getSensor("…")` and the script's own names; a hover card per function; underlines for syntax errors (compiled by an embedded Lua 5.4, never run), functions FOME's Lua lacks (no base library, `string` or `table`), misspellings with "did you mean", extra `print` arguments and a missing `onTick`; Send to ECU asks when the script won't load. Test: type a misspelt function and `tostring(x)`. Look for: both underlined. (Checked in the demo; on a real FOME board *(waiting for the hand test)*.)
- **The assistant writes Lua** — with the Lua tab in front, describe the script and the assistant reads the firmware's Lua functions, checks its script with the editor's own checks, and puts it in the editor: new and changed lines green, with Reject and Accept under them. It needs the Config tier; nothing runs the script until you press Send to ECU. Errors in the Output pane go to it with your next question. Test: on a FOME board at the Config tier, ask for a small script, accept it, send it; then ask it to fix an error the ECU printed. Look for: only real FOME functions; Reject putting your text back; at the Tune tier it explains instead of writing. *(waiting for the hand test)*
- **Lua reference panel** — FOME's 77 Lua functions in LibreTune's own words, searchable, beside the editor; none yet for rusEFI or epicEFI. Test: search "Timer". *(waiting for the hand test)*

### AI assistant

- **Proposed cells on open tables** — cells the assistant proposes are outlined on open tables (also tables inside dialog pages), rejected ones struck through. Test: get a proposal with the table open beside the panel. *(waiting for the hand test)*

## Left out or not yet built

- **Not yet seen on Windows/Linux** — title-bar menus with Alt access keys; translated menus and the language setting (i18n) are not built.
- **Menus and toolbar** — Edit › Reset to Defaults, View › Dashboard and Theme ▸, Help › Keyboard Shortcuts; title-bar buttons for Open Tune, Connect/Disconnect and Settings.
- **Sidebar and tabs** — items whose condition fails shown greyed with the reason; the sidebar search scrolling to and flashing the matching field (waits for the command palette); the dirty dot on tabs; status bar paging.
- **Tables** — the "+" big step, PageUp/PageDown steps and configurable step sizes; the λ preview beside AFR tables; the live readout for GPPWM and user tables; heatmap scheme choice (one palette per theme instead); curve Scale and axis Min/Max; a gauge beside curves and in dialogs; liveGraph in dialogs; 3D wireframe, pan, picking, trail, axis box, info bar and its keys.
- **Themes** — React's nine themes are replaced by Graphite and Ink (night and day).
- **Dashboard (dropped with the redesign)** — free placement, backgrounds, images and the asset manager, snap / free move / lock / right-align options, the legacy layout toggle and compatibility banner; no hysteresis field in the designer; no per-light conditions.
- **Port editor dropped** — `std_port_edit` opens a note that pins are assigned in the ECU's own dialogs.
- **Projects and history** — changing a project's ECU definition from Settings; commit message format; git commits at markers, View Changes and branches in History; older restore point files not listed; renaming on registered TS import; live gauges on the welcome screen; reconnect after firmware updates.
- **Logging** — a shareable graph setup file (dropped: each log keeps its lanes); fixed min/max per lane, colour choice and peak markers.
- **AutoTune** — switching tables mid-session; reference CSV load/save; target AFR / algorithm / load source choice; reference tables; the tune health card; editing filter values other than the coolant floor.
- **Still to come in M8** — firmware update and DFU recovery, the FOME fast comms toggle, WASM plugins, math channels, Table Compare, Tune File Diff, dyno, the user manual viewer, onboarding, and the About page with its update check. Their Tools entries open a tab saying when they arrive.
- **Still to come in M9** — the command palette on a backend search index, pop-out windows and the assistant's pop-out.
- **Not ported (unreachable in React)** — the SettingsView tab, New Tune / Open Tune dialogs, performance fields, quick start guide, action recorder, annotations panel, indicator panel settings, custom heatmap stops, volume and fuel-economy units; each still to be decided.
