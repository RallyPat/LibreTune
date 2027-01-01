# GPUI parity checklist

Every user-visible feature of the Tauri + React app, read from its source
(`crates/libretune-app/src`, Tauri shell `crates/libretune-app/src-tauri/src`;
removed on this branch 2026-12-22, still on `main`).
The GPUI migration is done when every box in this file is ticked
(see [PLAN.md](PLAN.md)).

- **Ticking**: change `- [ ]` to `- [x]` once the feature works in
  `crates/libretune-gpui` and has been tried by hand. A parent is ticked when
  all its children are.
- **Grouping**: items sit under the milestone that delivers them (M0–M9 in
  PLAN.md). A menu item belongs to M1 even when what it opens comes later
  (M1 only needs it to open something, even a placeholder).
- **Paths**: after the `—` is where the feature lives in React, relative to
  `crates/libretune-app/src/`.
- **Dead or half-built in React**: marked *(React: …)*. Port the intent, not
  the bug. Features nobody can reach in React are under "Decide: port or
  drop" at the end. Ticking one of those means it was decided and done.
- **Appendix**: lists the Tauri commands (= `Backend` methods). It is a
  reference and is not ticked.

## M0 — skeleton (done)

- [x] Native window, one main window; closing it quits the app — `menus/buildMenuItems.ts` (`quitApp`)
- [x] ⌘Q quits (native LibreTune app menu) — `menus/useNativeMacMenu.ts`
- [x] Night/day appearance follows the system (Graphite night + day palette from `lt.css`) — `themes/`
- [x] Backend bridge: realtime updates coalesced to one UI update per frame — `hooks/useRealtimeStream.ts`, `stores/realtimeStore.ts`
- [x] INI front-page gauges shown live as readouts (INI title, units, digits, warn/danger colours) — `components/dashboards/TsDashboard.tsx` *(M0 stand-in; replaced in M4 by the dashboard's cards)*
- [x] Status bar: live / waiting / error state, stream rate — `components/tuner-ui/StatusBar.tsx`
- [x] Demo badge and ECU signature in the header — `components/WelcomeView.tsx`

## M1 — app frame

### Menus (macOS system menu bar; title-bar menus on Windows/Linux)
- [x] App menu (macOS): Services, Hide, Hide Others, Show All, Quit — `menus/useNativeMacMenu.ts` *(GPUI: built 2026-12-11, also About and Settings; ⌘H / ⌥⌘H)*
- [x] Window menu (macOS): Minimize, Maximize, Close Window, Bring All to Front — `menus/useNativeMacMenu.ts` *(GPUI: built 2026-12-11, Maximize is Zoom; Windows/Linux have no App or Window menu: Settings… and Exit are in File, About in Help)*
- [ ] Title-bar menu bar (Windows/Linux): Alt+access-key opens a menu, ←/→ between menus (skipping dividers), ↑/↓ in a menu, Enter, Esc, hover-switch, nested submenus, checked items, disabled items, shortcut column, "⋯ More menus" overflow — `components/tuner-ui/MenuBar.tsx`
- [ ] Menu labels translated, with access keys and shortcuts in the locale strings — `i18n/locales/*/menu.json`
- File menu, with a project open — `menus/buildMenuItems.ts`
  - [x] Connect ECU / New Project… (Ctrl/⌘+N) — *built, hand-tested 2026-12-14: File › New Project… (⌘N), see the wizard row*
  - [x] Import TS Project… — *built, hand-tested 2026-12-14 (see the wizard row)*
  - [x] Search for INI Online… — *built, hand-tested 2026-12-14*
  - [x] Close Project
  - [x] Add Checkpoint… (Ctrl/⌘+S) — replaces Save Tune *(changed: PLAN "Autosave and history")* — *built, hand-tested 2026-12-14 (`history_view.rs`): a name (prefilled with the date and time), Enter or Add; a checkpoint marker in the history*
  - [x] Export Tune… (Ctrl/⌘+Shift+S) — replaces Save Tune As *(changed: PLAN "Autosave and history")*
  - [x] Load Tune… (Ctrl/⌘+O)
  - [x] History… — one panel for restore points and tune history *(changed: PLAN "Autosave and history")* — *built, hand-tested 2026-12-14: latest first under Today / Yesterday / the date; each edit with what it touched ("VE Table · 16 values"), who made it when not you (AutoTune, AI assistant, Loaded, Reset, ECU, Changed outside LibreTune), markers for burns, connects and checkpoints, "Now" on where the tune is and "Undone" on what's ahead; pick one and Go Back Here (or double-click). Older restore point files aren't listed yet*
  - [x] Burn to ECU (Ctrl/⌘+B; disabled unless connected and modified)
  - [x] Exit
- File menu, no project: Connect ECU / New Project…, Import TS Project…, Search for INI Online…, Settings…, Exit — `menus/buildMenuItems.ts`
  - [x] Settings… is in File only when no project is open (it moves to Tools)
- Edit menu (project open only) — `menus/buildMenuItems.ts`
  - [x] Undo, Redo, Cut, Copy, Paste: OS edit roles on macOS, routed to the focused table/curve/text field *(React: elsewhere they only show a "use table controls" toast)* *(GPUI: Undo/Redo reach a focused table)*
  - [x] Select All (macOS role) — `menus/useNativeMacMenu.ts`
  - [ ] Reset to Defaults (`reset_tune_to_defaults`, toast with the count)
- View menu — `menus/buildMenuItems.ts`
  - [ ] Dashboard (re-creates or activates the Dashboard tab)
  - [x] Toggle Sidebar
  - [ ] Theme ▸ (checked list of themes)
  - [x] Enter Full Screen (macOS role) — `menus/useNativeMacMenu.ts` *(GPUI: Toggle Full Screen on every platform, ⌃⌘F on macOS, F11 elsewhere)*
- Tools menu (items gated by INI capabilities, project and connection) — `menus/buildMenuItems.ts` *(GPUI, 2026-12-11: the list and its gating are in core, `libretune_core::tools_menu`, tested; each tool opens a tab naming its milestone until it's built)*
  - [x] AutoTune (needs a project)
  - [x] CAN Traffic Monitor (SLCAN) (always shown)
  - [x] Data Logging, Datalog Viewer…, Output Channel Status (INI has datalog entries or output channels)
  - [x] Tooth Logger, Composite Logger, Trigger Scope (INI has logger definitions)
  - [x] ECU Console (console support; needs a connection)
  - [x] ECU Lua Editor (INI has a luaScript constant)
  - [x] Update ECU Firmware… (INI has a DFU or OpenBLT command)
  - [x] Enter DFU Mode… (INI has a DFU command; needs a connection; confirm prompt)
  - [x] Table Compare
  - [x] Tune File Diff…
  - [x] Dyno Data…
  - [x] Math Channels…
  - [x] AFR Delay Test…
  - [x] Calibrate Throttle Sensor…
  - [x] Generate Base Map… — *built, hand-tested 2026-12-14 (see the dialog row)*
  - [x] Plugins…
  - [x] AI Assistant (checked toggle)
  - [x] ECU Connection… *(changed: in the ECU menu only, as Connect…)*
  - [x] Settings… *(changed: in the app menu on macOS, File elsewhere; not repeated in Tools)*
  - [x] Check for Updates… (opens About, which checks right away)
- Help menu — `menus/buildMenuItems.ts`
  - [x] User Manual
  - [x] Keyboard Shortcuts (manual at `reference/shortcuts`) *(GPUI: the page lists the keys as they are set now; built 2026-12-22, hand-tested 2026-12-22)*
  - [x] About LibreTune
- [x] By design, no INI `[Menu]` entries in the menu bar (PLAN "Look"): they live only in the sidebar, so the `show_ecu_menus_in_menubar` setting and the three-zone divider layout are dropped — `menus/buildMenuItems.ts`

### Toolbar — `menus/buildToolbarItems.tsx`, `components/tuner-ui/Toolbar.tsx`
- [ ] Open tune (Load dialog)
- [x] No Save button; a kept / not-burned state next to Burn *(changed: PLAN "Autosave and history")*
- [x] Burn: red "burn pending" when connected and modified; tooltip says disconnected / pending / nothing to burn
- [ ] Connect / Disconnect toggle (opens the ECU Connection dialog; shows active when connected)
- [x] Connection info: Rx/Tx bytes/s and runtime packet mode — `components/layout/ConnectionMetrics.tsx` *(GPUI: in Settings › Connection (Traffic, Runtime packet mode), not the status bar)*
- [x] Realtime (goes to the Dashboard; INI has a front page or gauges)
- [x] Start/Stop logging (`start_logging` at 10 Hz / `stop_logging`; INI has datalog or output channels) *(changed: the title bar's Log opens the Log tab, where recording starts and stops; ⌘L and ECU › Start/Stop Logging toggle it from anywhere; the status bar's logging pill opens the tab; hand-tested 2026-12-17)*
- [ ] Settings
- [x] Overflow "more" menu when the toolbar is too narrow *(changed: the title bar's items wrap instead of hiding in a menu; hand-tested 2026-12-17)*

### Sidebar (INI menu tree) — `components/tuner-ui/Sidebar.tsx`, `utils/buildSidebarItems.ts`
- [x] Tree from INI menus: submenus are folders; table, dialog, std and help items are leaves
- [ ] Items whose condition fails are shown disabled, with the tooltip "Condition not met: <expr>"
- [x] Header shows the project name
- [x] Per-node icons from label keywords (~60 rules) with per-type defaults — `utils/nodeIcons.tsx` *(GPUI: hand-tested 2026-12-14: Tauri's rules in the same order, then 45 more measured on the Speeduino/rusEFI/FOME menus (341 of 346 labels get an icon), in core `sidebar_icons` (tested); tabs show their row's icon; a label no rule knows keeps the icon of what it opens)*
- [x] Search box: Ctrl/⌘+K or "/" focuses it, Esc clears and blurs, × clears *(GPUI: built, hand-tested 2026-12-14; "/" only when not typing in a text box; also View › Search the Sidebar; Enter opens the first result)*
  - [x] Matches label, id and the deep field index (`get_searchable_index`) *(GPUI: built; a row found by a field inside it shows that field, faint, beside its name)*
  - [x] Keeps parent folders and expands them while searching; restores the previous expansion afterwards *(GPUI: built for the filter box)*
  - [x] Highlights matches; "N results" / "No results for …" *(GPUI: built)*
  - [ ] The search term goes to the opened dialog, which scrolls to and flashes the matching field — `services/openTarget.ts` *(waits for M3's dialogs)*
- [x] Expand All / Collapse All toggle *(GPUI: collapses all when any folder is open, else opens all)*
- [x] Expanded folders saved (`sidebar_expanded_ids`); ids that no longer exist are pruned *(GPUI: per project, `sidebar/<project>.json`; built, hand-tested 2026-12-14)*
- [x] The main window reopens where it was left: place, size, maximized or full screen; centred instead when its display is gone (`layout.json`) *(new in GPUI: React only remembers pop-outs; built, hand-tested 2026-12-14)*
- [x] Click opens a leaf: std targets via the std handler, help topics via the help viewer, otherwise table → curve → dialog → port editor; an already-open tab is re-activated; toasts for "definition still loading" / "could not open" — `services/openTarget.ts`, `App.tsx`
- [x] std targets: `std_realtime` → Dashboard, `std_port_edit` → Port Editor, `std_ms2geno2` → AFR calibration, `std_ms2gentherm` → temperature calibration, `std_separator` → nothing, unknown → tried as a dialog — `App.tsx` (`handleStdTarget`)
- [x] Highlights the leaf of the active tab
- [x] Resizable width (150–400 px); show/hide saved (`sidebar_visible`)
- [x] Sidebar on the left or the right (View menu, Settings › Appearance), saved in `layout.json` *(new in GPUI)*

### Tabs — `components/tuner-ui/TabBar.tsx`, `App.tsx`
- [x] Tab strip with per-type icon and title; the active tab scrolls into view
- [x] Close with × or middle-click; Dashboard can't be closed; closing the active tab activates the last one *(changed 2026-12-18, asked by the user: every tab closes, the Dashboard too; a closed Dashboard stays closed after a restart and opens again from the title bar, the sidebar or New Tab; with nothing open the pane says how to open something. Built, hand-tested 2026-12-18)*
- [x] *(new, asked 2026-12-18)* A tab busy out of sight shows a dot after its title, saying what on hover: AutoTune watching, a log recording (on the first Log tab), a trigger capture, the CAN bus listening — *built, hand-tested 2026-12-18*
- [x] Drag to reorder, with a drop-target highlight
- [x] *(GPUI only)* Right-click menu: Duplicate (tables, and dialogs showing a table: each copy has its own view, numbered "(2)", and reads again when another copy writes), Pin / Unpin (pinned tabs first, with a pin for ×; ×, middle-click, ⌘W and Close Other Tabs leave them), Move Left / Right (not across the pinned edge), Move to New Pane, Close, Close Other Tabs *(built, hand-tested 2026-12-14)*
- [x] Overflow "▾" list of all tabs, each with a close button *(GPUI: built per pane, shown only when the tabs overflow; hand-tested 2026-12-14)*
- [ ] Dirty dot (●) on tabs with unsaved edits *(React: exists but is never set)*
- [x] Last active tab restored on launch (tool tabs by id; content tabs tried as table → curve → dialog → port editor) — `App.tsx` *(React also writes `open_tabs` but never reads it)* *(GPUI: the whole snapshot comes back: panes, Settings and new tabs, each Log tab, and what is inside each view (scroll, a table's Grid | 3D, angle, zoom and selection, Settings' section); built, hand-tested 2026-12-17)*
- [x] Each tab's content is wrapped in an error boundary: "Something went wrong", expandable details, Try Again — `components/common/ErrorBoundary.tsx` *(changed: Rust has no render-time catch that GPUI survives, so a crash is reported at the next start instead: `crash.rs` keeps the panic, its place and backtrace, and the error dialog shows them with Copy for Bug Report. A tab whose data fails to load shows an error with Try again: built with the first view that loads data, M2)*

### Status bar — `components/tuner-ui/StatusBar.tsx`
- [x] Connection item, click opens ECU Connection. Colour: green connected, amber pulsing busy, amber signature warning, grey disconnected. Labels: ECU name, Connecting/Syncing (port)…, Waiting for <port>…, Auto-connecting (port)…, Connected — INI mismatch, Disconnected — `utils/connectionWorkflow.ts`
- [x] Live channel cells (label, value, units) while connected; INI defaults or the user's selection — `hooks/useIniDefaultsLoader.ts` *(React: INI defaults may overwrite the saved selection)*
- [x] "Partial sync (n/total)" warning; tooltip lists the failed pages — `App.tsx`
- [ ] Paging ‹ › with Alt+< / Alt+> *(React: pages only the static items, so it never does anything useful)*
- [x] Logging indicator: "Not logging", or a blinking dot with "Logging mm:ss" (polled every second) *(GPUI: built; the recording side shows once M6 can start a log)*
- [x] App version, build id in the tooltip *(GPUI: built; the id is the commit's date and hash, so a commit always gets the same one)*

### Appearance and app-wide settings
- [x] Settings dialog shell: tabs General / Appearance / ECU Definitions / Keyboard Shortcuts; Cancel / Apply / OK; footer "Saving… / Settings saved. / Some settings failed (details in tooltip)"; Esc closes — `components/tuner-ui/dialogs/SettingsDialog.tsx` *(changed: PLAN "Settings is a view of the app": a full view with sections General, Appearance, Connection, Units, Data logging, AutoTune, AI Assistant, Keyboard, ECU definitions; changes apply at once, so no Cancel/Apply/OK; Esc, ⌘W, ⌘, or ← close it. Built, hand-tested 2026-12-14)*
- [x] Settings search in the title bar: hides the tabs, shows matching sections from all tabs, "No settings found", × clears; cleared on close — `SettingsDialog.tsx` *(GPUI: search box above the section list; finds single settings across all sections, also by other words ("dark", "fahrenheit"); picking a section clears it. Built, hand-tested 2026-12-14)*
- [x] Theme picker: cards with a preview and a check mark. React has 9 themes (Dark, Light, Midnight, Carbon, Synthwave, Solarized, Nord, Dracula, High Contrast); GPUI has the `lt.css` set (Graphite and Ink, each night and day; eight more since M11, 2026-12-22, one card per theme, hand-tested 2026-12-22) — `components/dialogs/ThemePicker.tsx`, `themes/theme-context.tsx`
- [x] Night/day/system appearance setting (replaces the env var)
- [x] Density: comfortable / compact (PLAN "Look")
- [x] Accent colour seed and overridable ok/warn/danger colours (PLAN "Look")
- [x] Text size setting (PLAN M1)
- [x] Units preset: Metric (°C, kPa) / Imperial (°F, PSI) / Custom (`units_system`) *(React: Custom is saved as Metric)* — `SettingsDialog.tsx` *(GPUI: built; Custom shows when the units below are a mix; the INI's `CELSIUS` switch is the project's "Temperatures in the definition", PLAN "Units are how values are shown")*
- Unit preferences, applied app-wide (gauges, tables, dialogs, AI unit hints) — `contexts/useUnitPreferences.tsx`, `utils/unitConversions.ts` *(React: only the AI assistant reads them. GPUI: built in core `display_units`, applied to the dashboard and status bar; tables and dialogs with M2/M3, the assistant with M8)*
  - [x] Temperature: °C / °F / K
  - [x] Pressure: kPa / PSI / bar / inHg
  - [x] Air-fuel ratio: AFR / Lambda
  - [x] Speed: km/h / mph
  - [x] Fuel type for λ↔AFR: Gasoline 14.7 / E85 9.8 / Ethanol 9.0 / Methanol 6.4 / Diesel 14.5
- [x] Status-bar channel selector (Settings → General → Status Bar, `status_bar_channels`, up to 64) — `components/dialogs/StatusBarChannelSelector.tsx` *(GPUI: Settings › Appearance › Status bar channels; built, changes apply at once)*
  - [x] Selected list: drag to reorder, move up/down, remove; shows name, label, units *(GPUI: move up/down and remove, gauge title with the raw name; no drag yet)*
  - [x] Available list: search by name or label, "N available", add (+) *(GPUI: built; the whole row adds; lists 200 at a time, search for the rest)*
  - [x] Reset to Defaults (rpm, afr, map, coolant, if the INI has them); empty means INI auto-detect *(GPUI: "Use the INI's defaults" clears the choice, so the INI's front-page gauges apply)*

### Keyboard shortcuts
- [x] Ctrl/⌘+N Connect ECU / New Project — `hooks/useGlobalShortcuts.ts` — *built, hand-tested 2026-12-14: opens the New Project wizard*
- [x] Ctrl/⌘+O Load Tune — `hooks/useGlobalShortcuts.ts`
- [x] Ctrl/⌘+S adds a named checkpoint *(changed: PLAN "Autosave and history")* — *built, hand-tested 2026-12-14*
- [x] Ctrl/⌘+B Burn (only when connected and modified) — `hooks/useGlobalShortcuts.ts`
- [x] Ctrl/⌘+K and "/" focus the sidebar search — `components/tuner-ui/Sidebar.tsx` *(since M9 (2026-12-21) ⌘K opens the command palette and "/" the sidebar search)*
- [ ] Alt+letter opens a menu (title-bar menus) — `components/tuner-ui/MenuBar.tsx`
- [x] Settings → Keyboard Shortcuts tab: rebindable actions — `components/dialogs/HotkeyEditor.tsx`, `components/HotkeyManager.ts` *(GPUI: Settings › Keyboard; the catalogue is core `hotkeys`, every app shortcut plus the table ones; built, hand-tested 2026-12-14)*
  - [x] Actions (22): table navigate ↑↓←→, Set Equal `=`, Increase `>`, Decrease `<`, Scale `*`, Interpolate `/`, Interpolate H `h`, Interpolate V `v`, Smooth `s`, Toggle Follow `f`, Copy Ctrl+C, Paste Ctrl+V; dialog Save Ctrl+S, Undo Ctrl+Z, Redo Ctrl+Y, Cancel Esc; navigation Next Tab Ctrl+Tab, Prev Tab Ctrl+Shift+Tab, Jump to Active `g`
  - [x] Category filter (All / Table Editing / Dialogs / Navigation) *(GPUI: grouped General / View / Tabs and panes / Table editing, with a search box instead of a filter)*
  - [x] Click a binding to edit it, with real key capture *(React: plain text field)*; per-row reset; "modified" style *(GPUI: built; keys are caught before any shortcut fires; Esc cancels, Backspace leaves it without keys)*
  - [x] Conflict banner; saving is blocked while there are conflicts *(GPUI: keys another shortcut has ask first, "Use it here" moves them; clashes only within a scope, so a table's "/" and the app's "/" don't clash; a hand-edited file's clashes show as a warning)*
  - [x] Reset to Defaults (all); Export Scheme (JSON of changed bindings) *(GPUI: built)*
  - [x] Saved with `save_hotkey_bindings` on Apply/OK; custom bindings replace the defaults *(React: the default keys keep working too)* *(GPUI: saved and applied at once, the menus show the new keys; stored platform-neutral, `secondary` = ⌘ or Ctrl)*
- [x] Ctrl+Tab / Ctrl+Shift+Tab next/previous tab (default bindings in the editor, never wired in React)

### Notifications and shared UI
- [x] Toasts: success / warning / error / info; stacked; click or × dismisses; 4 s default, longer per toast — `contexts/ToastContext.tsx` *(GPUI: built on gpui-kit's notifications, bottom right above the status bar; 5 s default (the kit's), `toast_for` for longer; stacked as a deck that fans out on hover)*
- [x] Global loading overlay with a message ("Initializing LibreTune…", "Loading project…", "Loading tune file…", "Syncing with ECU…") — `contexts/LoadingContext.tsx` *(GPUI: built, shown after 300 ms so a quick start doesn't flash it; "Initializing LibreTune…" at start, the other messages come with M5)*
- [x] Error details dialog: message, details, "Copy for Bug Report" (date, platform), Close — `components/dialogs/ErrorDetailsDialog.tsx` *(GPUI: built; the report also gives the version and build id; used when the demo ECU fails to start)*
- [x] Modal dialog primitive: sm/md/lg/xl/full sizes, close ×, Esc and backdrop close (can be locked while busy); Esc closes only the top dialog *(React: closes all stacked dialogs)* — `components/common/Dialog.tsx`
- [ ] Risk acknowledgement banner with a required checkbox (high/medium) — `components/common/RiskAcknowledgement.tsx`
- [ ] Native confirm / prompt replacements for the places React uses `alert` / `confirm` / `prompt` (signature backup, math channels, tune history, "Set Equal" prompt)
- [x] Window title "<project> — LibreTune" or "LibreTune" — `hooks/useEcuEventListeners.ts` *(GPUI: built)*

## M2 — table editor and curves

React has two table editors: the tab editor (`components/tuner-ui/TableEditor.tsx`) and the editor embedded in dialogs (`components/tables/TableEditor2D.tsx`, always `embedded`). GPUI should have one editor with the union of both.

### Grid and display
- [x] Grid with an X-axis header row and a Y-axis label column; "Y / X" corner labels; units — `tuner-ui/TableEditor.tsx`, `tables/TableGrid.tsx` *(GPUI: the bins stay put while the values scroll; the corner names both axes, full names and units on hover; built, hand-tested 2026-12-14)*
- [x] Y-axis zero at bottom/top flip (global setting `table_y_axis_bottom`) — `utils/useTableOrientation.ts` *(GPUI: built, hand-tested 2026-12-14)*
- [x] Value precision from the INI; bin labels drop noise decimals; dense X labels thinned (>12 bins); numbers hidden or shortened in narrow cells, full precision on hover — `tables/TableGrid.tsx`
- [x] Heatmap colouring, toggleable ("Cell Color By Value"); scheme from settings incl. custom stops; contrast text; grey for locked cells — `utils/heatmapColors.ts`, `utils/useHeatmapSettings.ts`
- [x] VE tables size their cells to fit the view, with a minimum size and scrolling — `tables/TableGrid.tsx` *(GPUI: every table, cells 52–88 px; built, hand-tested 2026-12-14)*
- [x] Editor status line: table name, "Selected: N cell(s)", units — `tuner-ui/TableEditor.tsx` *(GPUI: under the grid, with the size, the cell's value and the allowed range; built, hand-tested 2026-12-14)*
- [x] Error state "Table Data Error" with Go Back — `tables/TableEditor2D.tsx` *(GPUI: the reason and Try again, in the tab; built, hand-tested 2026-12-14)*
- [x] Open tables reload on `tune:loaded` and when their tab is activated — `hooks/useTableCurveRefresh.ts` *(GPUI: tables and curves read again on TuneLoaded and when the page cache finishes loading, and when their tab comes to the front; built, hand-tested 2026-12-14)*

- [x] *(new, M7 step 4)* The slice under the grid: the cell's row and column as lines, with the rows and columns either side faint and the values when the table opened dashed ("When opened", where they differ, so edits show); through the picked cell, else where the engine is; a toggle beside Grid / 3D shows it (off at first), kept with the view — *built, hand-tested 2026-12-19*

### Selection and editing
- [x] Click; drag a rectangle; Shift+click extends from the anchor — `tables/TableGrid.tsx` *(GPUI: built, hand-tested 2026-12-14)*
- [x] Click a row/column header selects the row/column; drag across headers; Shift+click extends — `tables/TableGrid.tsx` *(GPUI: Shift+click or Shift+drag adds a cell, block, row or column to the selection instead of stretching it (the user's choice; Shift+arrows still stretch); dragging across headers not yet; hand-tested 2026-12-14)*
- [x] Arrow keys move; Shift+arrow extends ("up" follows the Y orientation); Ctrl/⌘+A selects all; Esc clears — `tuner-ui/TableEditor.tsx` *(GPUI: Esc, or clicking outside the table, leaves nothing selected; a click, ⌘A or an arrow brings it back; built, hand-tested 2026-12-14)*
- [x] Type or Enter / double-click edits a cell in place; Enter/blur commits, Esc cancels — `tuner-ui/TableEditor.tsx` *(GPUI: also F2, and Backspace starts blank; only digits, minus and one decimal mark go in; every selected cell shows the value as it is typed and gets it; typed in the preferred units; a refused value stays open on Enter with the reason under the grid; built, hand-tested 2026-12-14)*
- [x] Cell edit dialog: [col,row], X/Y bin values, −1 / −.1 / +.1 / +1, validation against INI min/max — `components/dialogs/CellEditDialog.tsx` *(changed: cells are typed in place, with the reason under the grid when refused; no separate dialog)*
- [x] Axis bin editing: double-click a header, Enter/blur commits, Esc cancels, saved to the ECU *(React: local only, never saved)* — `tables/TableGrid.tsx` *(GPUI: typed in the axis's preferred units; refused outside its INI range or out of order with its neighbours (core `table_grid::check_bin`), the reason under the grid; written with the backend's `update_table_axis`, then the table is read again and other copies follow. Not in undo yet; built, hand-tested 2026-12-14)*
- [x] Esc on a selection resets those cells to their values when the editor opened ("Reset to Original") — `tuner-ui/TableEditor.tsx` *(GPUI: changed: "Back to When Opened" in the cell menu (Esc clears the selection, as everywhere else); one step to undo; built, hand-tested 2026-12-14)*
- [x] Every edit is written to ECU RAM at once (`update_table_data`); failures show a toast — `tables/TableEditor2D.tsx` *(GPUI: the cells change at once, a refused write puts them back and says why under the grid; then the table is read back; built, hand-tested 2026-12-14)*
- [x] Results checked against the INI min/max — `utils/tableAdjustInput.ts` *(GPUI: typed values are refused outside them (core `table_grid::check_range`); steps and operations stop at them and say how many cells did; built, hand-tested 2026-12-14)*
- [x] Large-change warning toast (thresholds from settings) — `tables/TableEditor2D.tsx` *(GPUI: not a toast: a warning line under the grid ("Large change in 12 cells: up to 20.88 % (50 % of the value)"), core `large_change` with React's rule (either threshold); not for Generate; built, hand-tested 2026-12-14)*

### Operations (toolbar, keys, context menu) — `tables/TableToolbar.tsx`, `tuner-ui/table-editor/TableToolbar.tsx`, `tables/TableEditor2D.tsx`
- [x] Set Equal (=): average of the selection (`set_cells_equal`); also "Set Value…" to type a value *(GPUI: `=` or the toolbar's Set Equal opens the cell editor on the selection's average, Enter sets every selected cell to it or to what is typed over it; built, hand-tested 2026-12-14)*
- [x] Increase / Decrease (> . q / < , - _): step by a percentage (1%, Ctrl 5%) or an absolute step (0.1, Shift 1) — React's two editors differ; pick one and make it configurable *(GPUI picked the absolute step: one unit of the last digit shown, Shift ten; Multiply… covers percentages. Making it configurable waits for the hand test)*
- [ ] "+" bigger step (10%, Ctrl 50%) *(left out with the step choice above)*
- [ ] PageUp/PageDown ±0.1 (Shift ±1, Ctrl ±0.05) *(left out with the step choice above)*
- [x] Add Amount / Subtract Amount / Multiply (×, `*`) dialog: rejects ≤0, VE 0–255, λ 0.55–1.55, shows the cell count, Enter applies — `components/tables/TableAdjustDialog.tsx` *(GPUI: in the toolbar rather than a dialog: Multiply… (`*`) or Add… shows Multiply | Add, the amount (in the preferred units, the last one offered again), the cell count, Apply and Cancel; Multiply refuses 0 and below, a minus subtracts; Enter applies, Esc closes; built, hand-tested 2026-12-14)*
- [x] Scale / Offset with an inline value (context menu) (`scale_cells`, `add_offset`) *(GPUI: the toolbar's Multiply / Add, above; built, hand-tested 2026-12-14)*
- [x] Interpolate between corners (/) (`interpolate_cells`) *(GPUI: per block of the selection; a single row or column from its ends (core `table_grid::apply`); built, hand-tested 2026-12-14)*
- [x] Interpolate along rows (H) and along columns (V) (`interpolate_linear`) *(GPUI: toolbar Across / Down; built, hand-tested 2026-12-14)*
- [x] Smooth (S) (`smooth_table`) *(GPUI: toolbar Smooth; built, hand-tested 2026-12-14)*
- [x] Fill Row Right / Fill Col Down (`fill_region`); Flood Fill *(GPUI: Fill Right / Fill Down in the cell menu, core `table_grid::fill`, Down from the top row as shown (follows "zero at bottom"); no Flood Fill; built, hand-tested 2026-12-14)*
- [ ] Set step amount, step multiplier (Ctrl), step percent (Shift) *(React: saved but never used)* — `tuner-ui/table-editor/TableContextMenu.tsx` *(left out: React saved them but never used them)*
- [x] Lock / Unlock cells (grey with a lock mark); locked cells are skipped by every operation *(React: locks only the right-clicked cell, stops only paste, and is not saved)* *(GPUI: from the cell menu; Lock on cells all locked unlocks them; every change (typing, steps, operations, paste) leaves them; saved per project (`locks/<project>.json`). Changed cells get a dot (`.mod`, against the values when the table opened); built, hand-tested 2026-12-14)*
- [x] Copy (Ctrl/⌘+C): TSV to the OS clipboard at full precision *(GPUI: one block, rows as the grid shows them, in the preferred units, up to six decimals; also Edit › Copy; built, hand-tested 2026-12-14)*
- [x] Paste (Ctrl/⌘+V): TSV or CSV from the OS clipboard, anchored at the selection, clipped at the edges, skips locked cells, selects the pasted area *(GPUI: tab-, comma-, semicolon- or space-separated, decimal commas read; at the selection's top left on screen; one value fills the selection; values stop at the table's limits; also Edit › Paste; built, hand-tested 2026-12-14)*
- [x] Undo / Redo (Ctrl/⌘+Z, Ctrl/⌘+Y, Ctrl+Shift+Z); 50 steps; covers Z and axes *(React: redo is broken in the tab editor and the curve editor)* *(GPUI: ⌘Z / ⇧⌘Z (rebindable), Edit menu and the title bar's buttons, which follow the focused pane's table; 200 steps per table, values only until axes are editable; one history for the whole tune with M5; built, hand-tested 2026-12-14)* *(M5: now one history for the whole tune: ⌘Z anywhere outside a text field undoes the last change to the tune, whatever table, curve or dialog made it; the table's ⌘Z waits for its writes to go in first. Re-bin, Generate with bins, Set Table Size and axis edits are undoable too; 2 000 entries kept per project)*
- [x] Context menu at the cell: "Cell [x,y] Val:" header and every operation above, with key hints that match the real keys *(React: several hints are wrong)* — `tables/TableContextMenu.tsx`, `tuner-ui/table-editor/TableContextMenu.tsx` *(GPUI: a right-click on a cell outside the selection selects it; heading with the cell and its value (or the count); every operation with the key it has now, Copy, Paste, Lock / Unlock; built, hand-tested 2026-12-14)*
- [x] Re-bin dialog: per-bin X/Y inputs, "Linear" spacing per axis, add/remove last bin, reset, "Interpolate Z values" checkbox, size preview, Apply sorts the bins (`rebin_table`) — `components/dialogs/RebinDialog.tsx` *(React: no reachable entry point)* *(GPUI: ⋯ › Re-bin…: a field per bin in the preferred units, Even spacing per axis, "Move the values onto the new bins" (on), checked in core (`check_bins`: numbers, INI range, no repeats) and sorted; an untouched field keeps its exact value. No add/remove bin (the count is the INI's; Set table size is separate). Not undoable: says so, and the history starts again; built, hand-tested 2026-12-14)*
- [x] Set table size (resizable tables): columns/rows with cell-budget validation (`resize_table_size`) — `components/dialogs/SetTableSizeDialog.tsx` *(GPUI: ⋯ › Set Table Size… on tables the INI lets resize: columns and rows with their ranges, checked by core's `TableSizeInfo::allows` (limits and cell budget); not undoable, says so. Not run: the demo INI has no resizable tables; built, hand-tested 2026-12-14)*
- [x] Generate table (VE, ignition, AFR): fuel, aspiration, stroke, idle/redline RPM, boost (when boosted), chamber/octane/compression (ignition), WOT AFR (AFR/VE), "Rebuild RPM/Load axes" (rebins first) (`generate_table_values`) — `components/dialogs/GenerateTableDialog.tsx` *(GPUI: ⋯ › Generate…, only on tables the backend has a generator for (new `table_generator`); boost in the preferred pressure units above atmosphere, the WOT target in the preferred mixture units; one step to undo. "Rebuild the bins" is off by default (React: on) and, unlike React, writes the new bins to the tune; then the history starts again; built, hand-tested 2026-12-14)*
- [x] Load Table from File / Save Table to File (`.table`, TS-compatible; import requires the same size) (`import_table_from_file`, `export_table_to_file`) *(GPUI: in the toolbar's ⋯ menu; native file pickers; Save suggests `<table>.table` in Documents; a load is one step to undo (values), reread, and other copies of the table follow; the result or the reason under the grid; built, hand-tested 2026-12-14)*
- [x] Ask AI: opens the assistant with the table, title, axes and selection as context and a prefilled "About <table>: " (event `agent:ask`) *(M8, with the assistant)* — *GPUI: hand-tested 2026-12-22: an Ask button in the table's heading; the table's title as context (the model reads axes and values itself)*
- [x] Burn button (opens the Burn dialog) *(GPUI: the title bar's Burn, for every table at once (a burn writes the whole tune); built, hand-tested 2026-12-14)*
- [x] Open in new tab (from an embedded table) *(M3, with dialogs that embed tables)*

### Live position
- [x] Follow mode (F; on by default): live cursor at the interpolated position from the table's axis channels, rpm/map fallback, handles descending bins and clamps at the edges — `tables/TableEditor2D.tsx` *(GPUI: live cell in the grid and live point on the surface (core `table_surface::bin_position`, rpm/map fallback, falling bins, clamped); F or the toolbar's Follow turns the live cell, point and trail off and on; the live cell takes the cursor colour setting; built, hand-tested 2026-12-14)*
- [x] History trail: polyline + dots + head halo; sampled 250 ms; last 50 points; fades over `table_trail_fade_sec` — `tables/TableTrailOverlay.tsx`, `hooks/useTableTrail.ts` *(GPUI: on the grid (not the 3D view): core `table_grid::Trail`, sampled 4 times a second, the last 50, fading over the setting's seconds (0 never), in the trail colour setting or the accent; light enough to read the live value through; built, hand-tested 2026-12-14)*
- [x] Jump to active cell (G) *(React: a no-op)* *(GPUI: G or the cell menu selects the live cell and scrolls it to the middle; with no live data it says so; built, hand-tested 2026-12-14)*

### Companion panels
- [ ] Lambda preview next to `afrTable*`: read-only λ grid, fuel selector E0/E10/E30/E85/E100 (remembered), live λ / AFR / E% readouts — `components/tables/LambdaPreviewTable.tsx`
- [ ] Live readout panel for GPPWM and user tables (switch, x, y, output; "Connect ECU for live values") — `components/tables/TableLiveReadout.tsx`

### Table settings (Settings dialog)
- [x] Heatmap scheme for value tables (`heatmap_value_scheme`): TunerStudio Classic / Pastel / Thermal / Viridis / Plasma / Grayscale (colourblind-safe marked) — `SettingsDialog.tsx` *(changed: one perceptual heat palette per theme (PLAN "calm pro tool"); the scheme choice is left out unless the hand test misses it)*
- [ ] *(new, 2026-12-23)* Table colours: Calm or Vivid, in Settings › Appearance (`look::TableColours`) — *built, waiting for the hand test*
- [ ] Heatmap scheme for change displays (`heatmap_change_scheme`) *(changed: one perceptual heat palette per theme (PLAN "calm pro tool"); the scheme choice is left out unless the hand test misses it)*
- [ ] Heatmap scheme for coverage displays (`heatmap_coverage_scheme`) *(changed: one perceptual heat palette per theme (PLAN "calm pro tool"); the scheme choice is left out unless the hand test misses it)*
- [x] Table Y axis zero at bottom (`table_y_axis_bottom`) *(GPUI: Settings › Tables › Y axis; open tables flip at once; built, hand-tested 2026-12-14)*
- [x] Live cursor colour (`table_cursor_color`, #00ff00) *(GPUI: six swatches (the theme's, green, yellow, cyan, magenta, orange) instead of a free colour picker; curves use it too; built, hand-tested 2026-12-14)*
- [x] Trail colour (`table_trail_color`, #4A90E2) *(GPUI: the same swatches; built, hand-tested 2026-12-14)*
- [x] Trail fade time in seconds, 0 = never (`table_trail_fade_sec`, 8) *(GPUI: 4 s / 8 s / 15 s / 30 s / Never instead of a number; built, hand-tested 2026-12-14)*
- [x] Warn on large table changes (`alert_large_change_enabled`) *(GPUI: Settings › Tables, Off / On; built, hand-tested 2026-12-14)*
- [x] Absolute change threshold (`alert_large_change_abs`, 5) *(GPUI: presets 1 / 2 / 5 / 10 / 20; built, hand-tested 2026-12-14)*
- [x] Percent change threshold (`alert_large_change_percent`, 10) *(GPUI: presets 5 / 10 / 20 / 50 %; built, hand-tested 2026-12-14)*

### Burn
- [x] Burn dialog: not-connected warning or explanation; pin-conflict check (`check_pin_conflicts`) listing pins with an "I understand — burn anyway" checkbox; success / error text (`burn_to_ecu`) — `components/tuner-ui/dialogs/BurnDialog.tsx` *(GPUI: no dialog: Burn (title bar, ⌘B, Edit menu) burns at once, dimmed with no ECU; pins used twice ask first, listing them, Cancel / Burn Anyway; a toast when done, a dialog with the reason when not. The demo's false pin conflict is fixed in #431; built, hand-tested 2026-12-14)*
- [x] Unsaved/unburned state polled (`get_tune_info`) and shown on the toolbar burn button and the Burn menu item — `hooks/useTuneModified.ts` *(GPUI: not polled: the workspace marks table and curve writes, a burn clears them; the title bar's Burn fills with the accent while some aren't burned, plain otherwise, with a tooltip that says which. Not on the native Edit menu's item. Constant writes join in M3; built, hand-tested 2026-12-14)*

### Curve editor — `components/curves/CurveEditor.tsx`
- [x] Opens as a tab and embedded in dialogs; title "Label (name)"; error state with diagnostic details *(GPUI: as a tab (title, then "Curve · name"), error with Try again; inside dialogs comes with M3; built, hand-tested 2026-12-14)*
- [x] Graph: grid, axis labels with INI digits, axis titles, polyline and points; axis range from the INI or automatic *(GPUI: core `curve_plot`: INI span or the values' own with room; round ticks in the preferred units; built, hand-tested 2026-12-14)*
- [x] Drag a point vertically (clamped); click the plot to grab the nearest point; write on release (`update_curve_data`) *(GPUI: rounded to the digits shown, within the INI range; one step to undo; built, hand-tested 2026-12-14)*
- [x] Live cursor: vertical line and dot at the interpolated Y on the X channel *(GPUI: in the table cursor colour; the strip rings the nearest point; "Live: x → y" under it; built, hand-tested 2026-12-14)*
- [x] X/Y value table with heatmap; double-click to edit (clamped); Enter/blur commits, Esc cancels *(GPUI: a strip under the plot, a column per point; X bins edit too (kept in order); built, hand-tested 2026-12-14)*
- [x] Row selection: click, Ctrl/⌘+click toggles, Shift+click range, Ctrl/⌘+A, Esc *(GPUI: click, Shift+click, ⌘/Ctrl+click, ←/→ (Shift extends), ⌘/Ctrl+A, Esc; built, hand-tested 2026-12-14)*
- [x] Keys: = set equal, > / < nudge 1% of the span, * scale, / interpolate, s smooth *(GPUI: =, / and s as in tables; Increase/Decrease step the last digit shown, not 1% of the span (as tables do); no Multiply yet; built, hand-tested 2026-12-14)*
- [x] Context menu: Set Equal…, Increase, Decrease, Scale…, Interpolate, Smooth, Clear Selection; Y and X axis Set Min/Max…, Auto Scale *(GPUI: right-click on the plot or the strip: Set Equal, Increase, Decrease, Interpolate, Smooth, Select All, Clear Selection, with their keys; no Scale and no axis Set Min/Max / Auto Scale (the plot fits the INI range or the values); built, hand-tested 2026-12-14)*
- [x] Undo / Redo (Ctrl/⌘+Z / Y) *(GPUI: also the title bar's buttons and Edit menu; built, hand-tested 2026-12-14)*
- [x] Burn button (no Save: edits are kept as they happen) *(changed: PLAN "Autosave and history")*
- [ ] Gauge next to the curve (INI `gauge`) — `components/gauges/GaugeLiveReadout.tsx` *(M4, with the gauges)*
- [ ] Read-only mode (tune-diff preview) *(with the tune-diff view (M5))*

## M3 — INI dialogs

### Dialog shell — `components/dialogs/DialogRenderer.tsx`
- [x] Opens as a tab: Back closes it; title from the menu label or the INI *(GPUI: a tab like tables (no Back: tabs close); the heading is the INI title, else the menu label; built, hand-tested 2026-12-14)*
- [x] `topicHelp` button opens the help URL *(GPUI: a Help button: an http(s) link opens the browser, a `[Help]` topic name its tab; built, hand-tested 2026-12-14)*
- [x] Description panel: label and help of the selected field, or "No description available" *(GPUI: click a row (or focus its field) and its label and help show in a note under the page; the row is marked; built, hand-tested 2026-12-14)* *(changed after the hand test, 2026-12-14: the panel is gone; a field's help is its "?" tooltip, as the user preferred)*
- [x] Search term from the sidebar scrolls to the matching field and flashes it for 2 s *(GPUI: a row found by a field inside it opens its dialog scrolled to the field, which lights and fades over 1.6 s; built 2026-12-21 on the search index, hand-tested 2026-12-22)*
- [x] "?" help icon on every field, or only fields with help (`show_all_help_icons`); hover shows the help, click puts it in the description panel — `components/dialogs/fields/DialogField.tsx` *(GPUI: a "?" after the label of fields with help, hover shows it, a click on the row puts it under the page; the show-on-every-field setting stays in "Decide" with its SettingsView; hover not tried; built, hand-tested 2026-12-14)*
- [x] Refetches on `tune:loaded`; constant/menu refetch after each write — `components/dialogs/PanelComponents.tsx` *(GPUI: every open dialog page reads itself again on a tune load and after any dialog's write; built, hand-tested 2026-12-14)*

### Layout — `components/dialogs/DialogComponentsLayout.tsx`, `components/dialogs/dialogLayout.ts`
- [ ] *(new, 2026-12-23)* Pages laid out for the width: a table fills the room beside its settings, short panels stack beside a long one, long lists run on in columns, an output's pin and its test share a row (`dialog_layout.rs`) — *built, waiting for the hand test*
- [x] West/East positions give two columns; other positions stack *(React: North/Center/South are not laid out)* *(GPUI: West/East panels side by side; built, hand-tested 2026-12-14)*
- [x] Dialog `layout_hint` xAxis places top-level panels side by side (yAxis stacks) *(GPUI: yes; built, hand-tested 2026-12-14)*
- [x] Nested panels resolved recursively: indicatorPanel → readoutPanel → dialog → table → curve → portEditor → std panel; "Loading X…"; "Panel X could not be loaded" — `PanelComponents.tsx` *(GPUI: new backend `dialog_page` resolves the whole page (dialog, std_* panel, table, curve) in one read, 8 levels at most; tables and curves are an Open row; indicator/readout panels, port editors and gauges say they aren't drawn yet; a missing panel is named; built, hand-tested 2026-12-14)*
- [x] Panel title shown when it differs from the name; two columns at ≥8 fields; compact grid for command-only panels; gauge-only dialogs as a gauge stack *(GPUI: first-level panels are titled sections, deeper ones a sub-heading; a panel of three or more commands is a grid of buttons named for them; changed: no two-column split at ≥8 fields, the label-left rows read better full width and side-by-side panels already wrap; gauge stacks wait for M4; built, hand-tested 2026-12-14)*
- [x] Special layouts: user tables (settings above the table), WMI and launch control (config/live split), dual-settings and table-settings splits, hardware test dialogs (ioTest/injTest command rows) *(GPUI: changed: no name-based special cases. West/East and `xAxis` panels are columns that share the width and wrap (at least 280 px each), which gives launch control and WMI their config/live split and the bench test two columns of commands; a table with settings (user and script tables) is a page with the settings above the table, and only a dialog that is nothing but a table opens as the table (core `table_only_dialog`); built, hand-tested 2026-12-14)*

### Field types — `components/dialogs/fields/`
- [x] Scalar: number input, decimal filter, clamp to min/max on blur, Enter commits, dynamic `{expr}` units, "requires power cycle" badge — `DialogField.tsx`, `PowerCycleBadge.tsx` *(GPUI: Enter or leaving writes; kept within min/max with a note saying so; units in the preferred units, `{expr}` units evaluated; "Needs a power cycle" tag (since 2026-12-23 an icon, explained at the top of the page); built, hand-tested 2026-12-14)*
- [x] String constant: text input, written on blur (`update_constant_string`) — `DialogField.tsx` *(GPUI: written on Enter or leaving; built, hand-tested 2026-12-14)*
- [x] Bits as dropdown: INVALID options removed (a value on INVALID is fixed to the first valid option), quotes stripped, empty label "Not Assigned", warning when the INI has no options — `DialogField.tsx` *(GPUI: INVALID removed, quotes stripped, empty → "Not Assigned"; a false/true (no/yes, off/on, disabled/enabled) pair is a switch instead; no warning for option-less bits yet; built, hand-tested 2026-12-14)*
- [x] Bits/scalar as checkbox: `flipValue`, paired checkboxes kept in sync, "value: N" hint for odd values — `CheckboxField.tsx` *(GPUI: a switch, `flipValue` honoured; paired boxes stay in step because the page is read again after each write; no "value: N" hint; built, hand-tested 2026-12-14)*
- [x] Slider: range in engineering units, step from digits, writes on release, value and units label — `SliderField.tsx` *(GPUI: gpui-kit's slider (`ui::slider_field`) over the range in the preferred units, step from the digits, written on release, the value and units beside it. Not run: the demo INI has no sliders; built, hand-tested 2026-12-14)*
- [x] Array constants (`update_constant_array`) *(React: no renderer, falls back to one scalar input)* *(GPUI: shown as "N values", no editor (React has none either); built, hand-tested 2026-12-14)*
- [x] Display-only field: bits text, number + units, or string; text lines with "#" header and "!" note styles — `DisplayOnlyField.tsx` *(GPUI: bits text, number + units, or a text line with the `#`/`!` styles; built, hand-tested 2026-12-14)*
- [x] Label: URLs as links, "#" section header, "!" note — `PanelComponents.tsx` *(GPUI: a URL in a label is a link that opens the browser; `#` heading and `!` note styles; built, hand-tested 2026-12-14)*
- [x] Runtime value: live channel readout with a visibility condition — `RuntimeValueReadout.tsx` *(GPUI: a row with the live number in the preferred units (never animated); its visibility condition is evaluated against the tune; built, hand-tested 2026-12-14)*
- [x] Single indicator: LED and on/off label, `{expr}` labels — `Indicator.tsx` *(GPUI: a light (`ui::light`), lit while its expression holds over live channels and the constants it names (sent with the page); `{expr}` labels evaluated; built, hand-tested 2026-12-14)*
- [x] indicatorPanel: INI-coloured tiles or LED rows, columns, live channels and constants, dynamic labels (`get_indicator_panel`) — `IndicatorPanelRenderer.tsx` *(GPUI: lights in the INI's columns, INI colours mapped to theme tones (red → danger, green → ok, yellow/orange → warn, blue/cyan → accent; white/black/grey say nothing); lit ones not seen yet: the demo stream doesn't carry those bits; built, hand-tested 2026-12-14)*
- [x] readoutPanel: live rows "Title (units)", two columns at ≥4 (`get_readout_panel`) — `ReadoutPanelRenderer.tsx` *(GPUI: live rows in the INI's columns, "Title" and value with units; built, hand-tested 2026-12-14)*
- [ ] Gauge in a dialog (`get_gauge_config`) — `DialogGauge.tsx` *(GPUI: `ui::gauge_plain`, a number over a bar with the INI's limits marked, its range worked out for the tune; gauges in a row share it where they fit; built 2026-12-23, waiting for the hand test)*
- [x] commandButton: `execute_controller_command`; first-use warning Cancel / Execute Once / Always Allow (remembered); enable condition on live data; `{expr}` label; "Executing…", 20 s timeout, toast; abort buttons full-width — `CommandButton.tsx` *(GPUI: a Send button in the row ("Sending…" while it runs), greyed by its enable condition (evaluated against the tune, not live data); first use warns with Cancel / Send Once / Always Allow, remembered in the new backend setting `controller_commands_allowed` (React: localStorage); 20 s timeout; the result under the page, not a toast; abort buttons aren't full-width; built, hand-tested 2026-12-14)*
- [x] Setting selector: preset dropdown that writes several constants, synthetic "Custom" entry — `SettingSelectorField.tsx` *(GPUI: a drop-down; the backend says which option the tune matches ("Custom" when none, not pickable) and new `apply_preset` writes its constants in order; built, hand-tested 2026-12-14)*
- [x] Embedded table (the M2 editor, compact) or "Open Table: X" link; embedded curve with its gauge — `PanelComponents.tsx` *(GPUI: the M2 table and curve editors drawn in the page at a fixed height, without their own heading, live cursor included, with "Open in a Tab"; a write in either place makes the other copies read again; the embedded curve's gauge waits for M4; built, hand-tested 2026-12-14)*
- [ ] liveGraph component *(React: placeholder text only)* *(GPUI: `ui::trend_plain`, each channel's last 15 s on its own range, latest values in the legend; built 2026-12-23, waiting for the hand test)*
- [x] Wideband live status panel next to `canReWidebandNewTools`: λ, sensor temp, ESR, heater, pump, state, command status, LSU type — `components/hardware/WidebandLiveStatus.tsx` *(GPUI: at the end of the `canReWidebandNewTools` panel: tiles for λ, sensor temp (in your units), ESR, heater, pump, state code, the command state with a coloured dot, and the LSU type from the ESR; rules in the backend's `dialog_page::wideband`. Not seen with a real controller (the demo has none); built, hand-tested 2026-12-14)*

### Conditions
- [x] Field `visibility_condition` false → hidden — `PanelComponents.tsx` *(GPUI: evaluated in the backend; built, hand-tested 2026-12-14)*
- [x] Field `enabled_condition` (or legacy `condition`) false → shown greyed out *(GPUI: yes; built, hand-tested 2026-12-14)*
- [x] A constant's own condition is used when the field has none *(GPUI: as its enable condition, as React does; built, hand-tested 2026-12-14)*
- [x] Panel visibility/enable condition false → panel hidden *(GPUI: yes; built, hand-tested 2026-12-14)*
- [x] Failed evaluation → shown and enabled *(GPUI: yes; built, hand-tested 2026-12-14)*
- [x] Sibling fields re-evaluate immediately after an edit (optimistic context update) — `TabContentRouter.tsx` *(GPUI: the page is read again after each write (no optimistic update); other open dialogs read again too; built, hand-tested 2026-12-14)*

### Synthesized and INI-std panels
- [x] `std_*` panels synthesized from the INI (`std_injection` incl. reqFuel, `std_ms3Rtc`); placeholder text for ones the backend can't build — `components/dialogs/types.ts` *(GPUI: dialog pages use the backend's `std_panel_definition` for `panel = std_*`; one the backend can't build is left out of the page; built, hand-tested 2026-12-14)*
- [x] INI `[Help]` topics: help viewer with plain text, "User Manual", "Open Web Help" (http(s) only); web-only topics open the browser (`get_help_topic`) — `components/dialogs/HelpViewer.tsx` *(GPUI: a tab with the text as plain paragraphs (new backend `help_page` / `plain_help`: tags dropped, `<br>`/`<p>`/`<li>` as breaks, entities decoded, tested) and "Open Web Help" for http(s) links; a dialog's Help button opens its topic's tab; no "User Manual" button, and a web-only topic shows the button instead of opening the browser at once; built, hand-tested 2026-12-14)*

### Sensor calibration (std targets and Tools)
- [x] AFR sensor calibration (`std_ms2geno2`): wideband preset dropdown or "Custom Linear WB…" with two V/AFR points; reference correction Off / single point / two point; live curve preview at 0/2.5/5 V with clipping warning; Write (`write_afr_calibration`), verified result; settings remembered — `components/dialogs/AfrCalibrationDialog.tsx` *(GPUI: a tab with the INI's presets (unusable ones greyed) or the two-point line, Off / One point / Two points correction, the backend's curve plotted with the 0 / 2.5 / 5 V values and the clipping warning, Write and its checked / not-checked result; the choices are kept in `afr_calibration.json` when written. Write not run: needs a Speeduino; built, hand-tested 2026-12-14)*
- [x] Temperature sensor calibration (`std_ms2gentherm`): CLT/IAT target, offline preview badge, verified result (`write_temperature_calibration`) — `components/dialogs/TemperatureCalibrationDialog.tsx` *(GPUI: one page instead of the three-step wizard: Coolant / Intake air, the INI's thermistor options with their bias resistor (React hard-codes its own presets), the fit's curve over the ECU's ADC bins (CRC or legacy, said which), Write and its checked result; seen with the INI's GM option in °F; built, hand-tested 2026-12-14)*
  - [x] Thermistor wizard step 1: preset (GM IAT, GM CLT, Bosch NTC, Custom), temperature/resistance points, add/remove, ≥3 required — `components/wizards/ThermistorWizard.tsx` *(GPUI: changed: points list with add/remove (three or more), presets from the INI's thermOptions, not GM/Bosch hard-coded; built, hand-tested 2026-12-14)*
  - [x] Step 2: Steinhart-Hart A/B/C, average error, per-point table *(GPUI: A/B/C and the mean error under the curve, each point's error beside it; the fit is core's `ThermistorFit::from_many`; built, hand-tested 2026-12-14)*
  - [x] Step 3: min/max temperature, table size, bias resistor, lookup preview (temp, resistance, 10-bit ADC), Export as CSV; Apply (`build_thermistor_curve`) *(GPUI: changed: the preview is the 32-point curve the ECU gets (ADC, volts, Ω, temperature) instead of a separate min/max/size table, Export CSV writes it; built, hand-tested 2026-12-14)*
- [x] TPS calibration (Tools): INI names (`get_tps_calibration_info`), live raw value, sweep seen, Capture Closed / Capture WOT, manual inputs, validation (closed < WOT, span ≥ 20, INI range), Save (`write_tps_calibration`) — `components/dialogs/TpsCalibrationDialog.tsx` *(GPUI: a tab from Tools › Calibrate Throttle Sensor: live raw reading and the range swept, Capture into typed fields, Save through the backend's checks, then Burn keeps them; stored values now also read from page bytes (they showed blank for page-byte tunes); built, hand-tested 2026-12-14)*

## M4 — dashboard

Redesigned, not ported (decided 2026-12-12): the React gauges (metal
bezels, LCD frames, needles) and TS's free-placed look are not carried
over. Every dashboard, ours or an imported `.dash`, is shown as flat
instrument cards in the app's colours on a grid that reflows with the
window. Each TS painter maps to the nearest of five cards (dial, bar,
number, graph, trend); a file keeps its channels, titles, ranges, limits,
digits, peak hold and reading order, and drops its colours, fonts, images
and geometry. Rows that only made sense for TS's look moved to "Decide" as
dropped.


### Dashboard tab — `components/dashboards/TsDashboard.tsx`
- [x] Dashboard tab (not closable *(changed 2026-12-18: closable, see the tabs row)*); starting dashboard: last selected (`selected_dashboard`) → Telemetry Live → Basic → first LibreTune → first *(GPUI: built, hand-tested 2026-12-14)*
- [x] Loading, error (with "Select Dashboard") and empty states *(GPUI: a message in place of the grid for each; the header's switcher stays, so another dashboard can be picked from an error; built, hand-tested 2026-12-14)*
- [x] Header: title and "Change ▼" — `components/dashboards/components/DashboardHeader.tsx` *(GPUI: the title is the switcher; a ⋯ menu beside it holds New, Duplicate, Rename, Delete, Import, Export, Reset; built, hand-tested 2026-12-14)*
- [x] Selector grouped by category (User, Reference, A–Z) with counts, current highlighted, path tooltip, "Import TS Dashboard Files…" — `components/DashboardSelectorOverlay.tsx` *(GPUI: a menu under the title: LibreTune, then Imported from TS, by name, the current one ticked, Import Dashboards… last; changed: no counts or path tooltips; built, hand-tested 2026-12-14)*
- [x] New dashboard (name, from the Basic template), Duplicate ("(Copy)"), Rename, Delete with confirm — `components/dashboards/hooks/useDashboardCRUD.ts`, `components/DashboardManagementDialogs.tsx` *(GPUI: built, hand-tested 2026-12-14)*
- [x] Export to `.ltdash.xml` / `.dash` / `.gauge` (`export_dashboard`) *(GPUI: a save dialog in Documents; the extension picks the format; built, hand-tested 2026-12-14)*
- [x] Sync Ranges from INI `[GaugeConfigurations]` (min/max, warn/danger, units, title, digits); automatic on load and INI change when `auto_sync_gauge_ranges` — `hooks/useGaugeRangeSync.ts` *(GPUI: moved to the backend, `sync_dash_ranges`; automatic on loading a dashboard or an INI, shown only; ⋯ › Sync Ranges from INI also saves the file and says how many changed; built, hand-tested 2026-12-14)*
- [x] Validate (nE/nW) button and panel of errors/warnings (`validate_dashboard`) — `components/ValidationPanel.tsx` *(changed: no Validate panel; its warnings (overlap, tiny, contrast, out of bounds) can't happen on the grid, and a card whose channel the ECU doesn't send says so in place ("This ECU doesn't send …"); GPUI: built, hand-tested 2026-12-14)*
- [x] Per-gauge `enabled_condition` (re-evaluated every 250 ms) and extra clusters with their own conditions — `hooks/useEnabledCondition.ts` *(GPUI: every condition in one backend call, `evaluate_conditions`, every 250 ms while data arrives; a card or light shows while its cluster's and its own hold, or while one can't be evaluated; extra clusters' cards follow the first's on the same grid; built, hand-tested 2026-12-14)*
- [x] Startup sweep of the dials and bars when the engine is off — `hooks/useGaugeSweep.ts` *(GPUI: on opening a dashboard while no RPM channel is above 50: every graphic and number goes min → max → min over 1.5 s, eased, then back to the live values; built, hand-tested 2026-12-14)*
- [x] Gauge Demo (all gauges sweep through their range) — `hooks/useGaugeDemo.ts` *(GPUI: ⋯ or a card's menu › Gauge Demo / Stop Gauge Demo: a slow wave through each range, each card a little behind the last; built, hand-tested 2026-12-14)*
- [x] Changes outside the designer (sync ranges, background, replace gauge) are saved *(React: memory only until a designer Save)* *(GPUI: Sync Ranges from INI saves; the automatic sync doesn't, so a TS file isn't rewritten just by opening it)*
- [x] Default dashboards Basic, Tuning and Telemetry Live show the same channels, ranges and limits as today's, as cards — `src-tauri/src/lib.rs`, `crates/libretune-core/src/dash/layout.rs` *(changed: not their look; Racing is already retired by the backend; GPUI: built, hand-tested 2026-12-14)*
- [x] Reset dashboards to defaults (`reset_dashboards_to_defaults`; no React UI) *(GPUI: ⋯ › Reset Dashboards to Defaults…, with a confirm; built, hand-tested 2026-12-14)*

### Gauge context menu — `components/dashboards/GaugeContextMenu.tsx`
- [x] Reload Default Gauges *(GPUI: Reload Dashboard (reads the file again); built, hand-tested 2026-12-14)*
- [x] Replace gauge from INI gauge categories (designer mode) *(React: calls the unregistered `get_gauge_categories`, so only a hardcoded fallback list works)* *(GPUI: changed: the card's search offers the INI's gauges (by title, name or channel) before the channels; picking one gives the card its channel, title, units, range, limits and decimals. No categories: core doesn't read `gaugeCategory`; built, hand-tested 2026-12-14)*
- [x] Reset Value (peak) *(React: logs only)* *(GPUI: Reset Peak, on cards that hold one; built, hand-tested 2026-12-14)*
- [x] Designer Mode toggle *(GPUI: Edit Layout, in the ⋯ menu and a card's right-click menu; the cards stay live while editing, and every card shows whatever its condition; built, hand-tested 2026-12-14)*
- [x] Gauge Demo / Stop Gauge Demo *(built, hand-tested 2026-12-14)*

### Gauge cards — `ui/gauge.rs` (replace `components/gauges/painters/`)
- [x] Dial (thin 270° arc, number inside, limit stretches as an outer ring, peak tick): AnalogGauge, BasicAnalogGauge, CircleAnalogGauge, AsymmetricSweepGauge, Tachometer, RoundGauge, RoundDashedGauge, FuelMeter, AnalogBarGauge, AnalogMovingBarGauge *(GPUI: built, hand-tested 2026-12-14)*
- [x] Bar (number over a thin bar, limit marks, ends below): HorizontalBarGauge, VerticalBarGauge, HorizontalLineGauge, HorizontalDashedBar, VerticalDashedBar *(GPUI: built, hand-tested 2026-12-14)*
- [x] Number (label and big number): BasicReadout *(GPUI: built, hand-tested 2026-12-14)*
- [x] Graph (number over the channel's last 15 s, limit lines): LineGraph, TelemetryStat (one cell); Histogram *(changed: shown as its history line, not a distribution; React drew a fake bell curve)* *(GPUI: built, hand-tested 2026-12-14)*
- [x] Trend (several channels, each on its own range, legend with latest values in preferred units; app series colours): MultiChannelTrend, series 2–12 *(GPUI: built, hand-tested 2026-12-14)*
- [x] Unknown painter names fall back to Number — `painters/index.ts` *(GPUI: core's painter parser falls back to BasicReadout, which is a Number card; built, hand-tested 2026-12-14)*
- [x] Shared: warn/critical zones low and high with hysteresis (limits outside the range ignored), peak hold with TS history decay, EMA smoothing of the graphic only (numbers show the latest value), `peg_limits`, unit preferences *(GPUI: built, hand-tested 2026-12-14; changed: no spike flash)*
- [x] Indicators as a strip of lights above the cards (lit: tinted pill, red/amber/accent from the file's on colour) — `components/gauges/TsIndicator.tsx` *(GPUI: built, hand-tested 2026-12-14)*
- [x] Grid: cards packed in reading order (the file's canvas order, or the designer's), small cards fill gaps, 190 px minimum cell, reflows with the width, scrolls *(GPUI: built, hand-tested 2026-12-14)*

### Designer — `components/dashboards/DashboardDesigner.tsx`, `designer/`
- [x] Toolbar: Undo, Redo, Copy, Paste, Delete, Save, Exit — `DesignerToolbar.tsx` *(changed: no grid toggle, snap or align: the grid places cards)* *(GPUI: Undo, Redo, Add Card, Cancel (asks when there are changes), Save; duplicate and delete are on each card's toolbar instead of Copy / Paste; built, hand-tested 2026-12-14)*
- [x] Keys: Del/Backspace, Ctrl/⌘+Z, Ctrl+Shift+Z / Ctrl+Y, Ctrl/⌘+C / V, Ctrl/⌘+S, Esc deselect — `useDesignerKeyboard.ts` *(GPUI: ⌘S, ⌘Z, ⇧⌘Z / ⌘Y, Delete / Backspace, Esc closes the card's settings, then the designer; no ⌘C / ⌘V (Duplicate); keys other than ⌘S wait while a field has focus; built, hand-tested 2026-12-14)*
- [x] Undo history; paste gets a new id and goes after the copied card — `useDesignerHistory.ts` *(GPUI: a run of typing into one card is one step; a duplicate gets a new id and goes after its card; built, hand-tested 2026-12-14)*
- [x] Select, drag to reorder on the grid, tile size Small / Wide / Large / Full — `useDesignerDragResize.ts` *(changed from free move and resize handles)* *(GPUI: click a card for its settings (ringed in the accent), drag it onto another to take that place; the toolbar shows on hover; built, hand-tested 2026-12-14)*
- [x] Card palette: the five cards — `GaugePalette.tsx` *(changed from the 20 TS painters)* *(GPUI: Add Card (header and a dashed tile after the cards) adds a Number card and opens its settings, where the kind is picked; built, hand-tested 2026-12-14)*
- [x] Drop a channel to create a readout (range from INI scale/translate) — `useDesignerDrop.ts` *(GPUI: changed: a channel search in the card's settings; picking one fills in the INI's title, units, range and limits; built, hand-tested 2026-12-14)*
- [x] Card list: order, select, ▲/▼, hide/show, delete — `LayerPanel.tsx` *(changed: no stacking, cards don't overlap)* *(GPUI: not built: the grid is the list (each card's toolbar selects, duplicates and deletes; drag to reorder); no hide/show)*
- [x] Card properties: title, channel, min, max, reset range, units, warning, critical, kind, tile size, digits, enabled condition, peak hold, hysteresis; trend lines 2–12 (channel, label, min, max) — `PropertyEditor.tsx` *(changed: no X/Y/W/H, aspect or line colours)* *(GPUI: all but hysteresis, in a side panel; ranges and limits in the preferred units (an untouched field keeps the file's exact value); “Use the INI's Range”; a field that isn't a number is named under the form and keeps the last value; built, hand-tested 2026-12-14)*
- [x] Indicator properties: channel, on/off labels, colour (plain / warning / fault), enabled condition — `PropertyEditor.tsx` *(changed: one light style, no position)* *(GPUI: channel (search), labels on and off, Plain / Warning / Fault when on, delete; Add Light after the lights; lights share the cards' undo. No per-light condition: the file format has none (a light follows its cluster); built, hand-tested 2026-12-14)*

### Import `.dash` — `components/dialogs/ImportDashboardDialog.tsx`
- [x] Pick several `.dash`/`.xml` files; status per file (checking / conflict / ready / importing / done / error); remove from list *(GPUI: changed: no list dialog; the picker takes several files and each is imported in turn, a toast says how many and names the failures; built, hand-tested 2026-12-14)*
- [x] Per conflict: rename (re-checked) or overwrite; Overwrite All / Skip All (`check_dash_conflict`, `import_dash_file`) *(GPUI: changed: one question per taken name: Keep Both (the backend's free name), Replace, Skip; no "All" answers; built, hand-tested 2026-12-14)*
- [x] Counts, "Import N Files", Done; selects the first imported dashboard *(GPUI: a toast with the count; shows the first imported; built, hand-tested 2026-12-14)*

### Dashboard settings (Settings → General → Dashboard)
- [x] Auto-sync gauge ranges from INI (`auto_sync_gauge_ranges`, on) *(GPUI: Settings › Dashboards; turning it on syncs the dashboard shown, off shows the file's own ranges again; the sync isn't saved to the file; built, hand-tested 2026-12-14)*
- [x] Gauge refresh rate 10 / 15 / 20 / 25 / 30 Hz (`dashboard_refresh_hz`, 30) *(GPUI: Settings › Dashboards; the dashboard takes values at most that often and the cards glide between them; built, hand-tested 2026-12-14)*

## M5 — project and connection flows

### Startup and projects — `App.tsx`
- [x] Startup: INI repository init, INI and project lists, settings restore, hotkeys, onboarding check, reopen last project (`last_project_path`), restore last tab — *built, hand-tested 2026-12-14: reopens the demo if it was open at quit, else the last project, else the welcome screen; tabs come back per project (M1); onboarding is M8* *(M5: Settings › General › "Open the last project at startup" (on by default, new `open_last_project`); off starts at the welcome screen; built, hand-tested 2026-12-14)*
- [x] Welcome screen (no project): ECU status card (state, signature, definition); Connect ECU, New Offline Project, Open Existing Project (folder picker), Import TunerStudio Project — `components/WelcomeView.tsx` — *built, hand-tested 2026-12-14: New Project, Open Project…, Demo ECU tiles (`welcome.rs`); Import TS Project… tile added (the four tiles two by two); New Project opens the Connect ECU wizard; no ECU status card (nothing is connected before a project opens)*
  - [x] Recent projects (8): name, signature, modified; click opens — *built, hand-tested 2026-12-14 ("3 hours ago")*
  - [x] Delete project with a two-click confirm (`delete_project`) — *built, hand-tested 2026-12-14: the trash icon on hover, then "Delete it and all its files?" Cancel / Delete*
  - [ ] Live gauges on the welcome screen *(React: four hardcoded tiles)*
- [x] New project dialog step 1: INI dropdown, Browse… (imports the INI), project name, Create — `components/dialogs/NewProjectDialog.tsx` — *built, hand-tested 2026-12-14 (`new_project.rs`): one dialog, definition + Import .ini…, name, Start from (empty or a tune file)*
- [x] Step 2: Import Existing Tune (.msq/.xml), Generate Base Map, or Skip — *changed: "Start from" in the one dialog; Generate Base Map is its own command (below)*
- [x] Create/open project: loading overlay, menus, default tabs, error details dialog on failure (`create_project`, `open_project`) — *built, hand-tested 2026-12-14*
- [x] Close project returns to the welcome screen (`close_project`) — *built, hand-tested 2026-12-14 (File › Close Project; the next start shows the welcome screen too)*
- [x] Open another project while one is open (no React path; Close Project first) — *built, hand-tested 2026-12-14: File › New Project… / Open Project… replace what is open*
- [x] Temperature-units prompt when the INI branches on CELSIUS: Celsius / Fahrenheit, saved and the project reopened (`get_temperature_units_status`, `set_temperature_units`) — *built, hand-tested 2026-12-14: asked once when a project opens, as a system alert (Celsius is the default); nothing auto-connects while it's open; also Settings › Units › "Temperatures in the definition" per project, which reopens the project (refused while connected)*
- [x] Generate Base Map dialog: cylinders, displacement, injector size, fuel (Gasoline/E85/E100/Methanol/LPG), aspiration, stroke, injection mode, ignition mode, idle/redline, boost target, WOT AFR; preview (reqFuel, prime pulse, RPM range; VE / Ignition / AFR / Enrichments tabs); Edit Specs; Apply to Current Tune / Use as Starting Tune (`generate_base_map`, `apply_base_map`) — `components/dialogs/BaseMapDialog.tsx` — *built, hand-tested 2026-12-14 (`base_map_view.rs`, Tools › Generate Base Map…): one form (cylinders, displacement, injectors, fuel, aspiration, engine, injection, ignition, idle, redline, boost above atmosphere in the preferred units when boosted, optional WOT target in the preferred mixture units), checked before anything runs; Write to the Tune generates and writes (`generate_base_map`, `apply_base_map`) as one "Base map" history entry, so Undo takes it back. Changed: no preview tabs and no "Use as Starting Tune" (Undo and History cover trying one). Checked on a real rusEFI definition: VE, ignition and target AFR written*
- [x] Import TS project wizard: pick folder (needs project.properties), "What gets imported"; preview (name, INI, tune, restore points, PC variables, port @ baud); Import, then open with a Dashboard (`preview_tunerstudio_import`, `import_tunerstudio_project`) — `components/dialogs/ImportProjectWizard.tsx` — *built, hand-tested 2026-12-14 (`ts_import.rs`): File › Import TS Project… and a welcome tile pick the folder, then one dialog lists what comes across (project, definition, tune, restore points, PC variables, port at baud) above the folder's path; Import leaves the demo, imports and opens the project. A folder without projectCfg/project.properties is a toast; a name already taken is said in the dialog. Checked with a scratch folder holding a real rusEFI definition and tune. Not yet: renaming on import*

### Connecting
- [x] Connect ECU wizard (Ctrl/⌘+N): "Step N of M", Cancel / Back / Next / Finish — `components/dialogs/ConnectEcuWizard.tsx`, `utils/connectEcuWizard.ts` — *built, hand-tested 2026-12-14 (`new_ecu.rs`, backend `identify.rs`). Changed: two steps, not five. Step one is the Connect dialog's form (USB/Serial with Bluetooth ports labelled and the pairing hint, or WiFi/TCP 192.168.4.1:29000, baud, timeout, data mode) with Start Without an ECU (the definition-first New Project dialog) and Detect ECU; step two shows the signature, the definition and the project name, with Back and Create and Connect. Detect reads the signature over a connection of its own, closed again (`read_ecu_signature`; the signature is cleaned of padding in the backend, not the UI). The definition search is in the backend (`find_definition`): library exact then close match, then the firmware's published one (rusEFI/FOME per build, Speeduino's release), then up to 8 online candidates with Download & Use, then Choose .ini…. Create and Connect makes the project, opens it and connects as step one said; the new project takes the ECU's tune without the difference dialog. Checked over TCP with the simulator on a real rusEFI definition (the published URL 404ed and said so; the definition came from a file). Not checked: serial, Bluetooth, a successful published download, online candidates*
  - [x] Transport: USB/Serial, Bluetooth, WiFi/TCP, "No connection right now" — *built, hand-tested 2026-12-14 (see the wizard row)*
  - [x] Serial/BT: port list scanned on entry, Refresh, baud 9600–921600, Bluetooth pairing hint — *built, hand-tested 2026-12-14 (see the wizard row); changed: the Connect dialog's bauds (9600–115200)*
  - [x] WiFi: host (192.168.4.1) and TCP port (29000) *(React: WiFi projects never connect)* — *built, hand-tested 2026-12-14 (see the wizard row)*
  - [x] Connect: reads and cleans the signature, "✓ ECU detected" or error + Retry — *built, hand-tested 2026-12-14 (see the wizard row); a failed detect stays on step one with why, and Detect ECU is the retry*
  - [x] Resolve INI: local match (exact, then partial), derived rusEFI/FOME/Speeduino download with Retry, online search (8, "Download & use"), "Choose .ini manually…" — *built, hand-tested 2026-12-14 (see the wizard row)*
  - [x] Name step (offline: INI dropdown and Browse); Finish creates the project and connects — *built, hand-tested 2026-12-14 (see the wizard row)*
- [x] ECU Connection dialog — `components/tuner-ui/dialogs/ConnectionDialog.tsx` — *built, hand-tested 2026-12-14: ECU › Connect… (`connect.rs`), needs an open project*
  - [x] Mode Serial/USB or TCP/WiFi (locked while connected) *(React: TCP needs a serial port to be selected)* — *built, hand-tested 2026-12-14; TCP connected to the simulator; the dialog only opens while disconnected*
  - [x] Serial port list labelled with product or "Bluetooth", Refresh, Bluetooth latency hint, last successful port note — *built, hand-tested 2026-12-14: the project's port, else the last that worked, else the first USB port is picked*
  - [x] Baud 115200 / 57600 / 38400 / 19200 / 9600 — *built, hand-tested 2026-12-14*
  - [x] TCP host and port — *built, hand-tested 2026-12-14: remembered per project (`links.json`)*
  - [x] Timeout 1000 / 2000 / 3000 / 5000 ms — *built, hand-tested 2026-12-14: the definition's unless picked*
  - [x] Runtime packet mode Auto / Force Burst / Force OCH / Disabled — *built, hand-tested 2026-12-14 (Auto / Burst / OCH / Off)*
  - [x] INI defaults (baud, timeout, interWriteDelay, delay after open) with "Apply INI defaults" — *built, hand-tested 2026-12-14: "The definition suggests …" with Use These, for the baud rate and timeout (the delays aren't settings)*
  - [x] Status line (Connected / Connecting / Syncing N% / Waiting / Auto-connecting / Disconnected); Connect / Disconnect / Close; closes after connecting — *built, hand-tested 2026-12-14: the status bar says Connecting… / Reading the tune… N% / Connected (· n of m pages read); the dialog shows Connecting… and why it failed, and closes once connected; Disconnect is in the ECU menu*
- [x] Connect pipeline: falls back to the first port with a warning; saves port and baud; "Access denied" releases port blockers and hints to replug; sync with progress; partial sync feeds the status bar — `App.tsx` (`connect`, `doSync`) — *built, hand-tested 2026-12-14: no silent fallback to another port (the dialog picks one you see); "access denied" hints to replug; a different firmware asks Disconnect / Continue Anyway before the tune is read (the full mismatch dialog is below)*
- [x] Disconnect stops the stream and logging (`disconnect_ecu`) — *built, hand-tested 2026-12-14: asks Burn and Disconnect / Disconnect / Cancel when unburned; the cards show "—" again*
- [x] Auto-connect when the project's port appears (polled every 400 ms; serial only; "Auto-connected" toast) — `hooks/useAutoConnect.ts` — *built, hand-tested 2026-12-14 (`auto_connect.rs`): changed: polled every 500 ms; connects when the port is there at project open or comes back after being gone, not again right after a Disconnect (unplug and plug it in first); 3 tries 2 s apart; the status bar says "Waiting for the ECU on <port>"; new: when the connected port goes away (unplugged, the ECU reset) the link is closed with "Lost the ECU: <port> went away", and auto-connect picks it up when it's back*
- [ ] Reconnect after controller commands / firmware (8 s × 10 or 2 s × 4 tries; toasts) — `hooks/useReconnectHandler.ts` — *React's controller-command path is never triggered (nothing sends `reconnect:request` with that source); a command that resets the ECU drops its port, which the lost-link check and auto-connect above handle; the firmware reconnect comes with Firmware (M8)* *(GPUI: after a firmware write, with `auto_reconnect_after_firmware` on, it reconnects to the last link, 8 s × 10 tries, with toasts; built 2026-12-21 with the firmware tab, waiting for the hand test)*
- [x] Signature mismatch dialog: ECU vs INI signature, partial/full text — `components/dialogs/SignatureMismatchDialog.tsx` — *built, hand-tested 2026-12-14 (`ini_mismatch.rs`), for a full mismatch (a partial one is a toast and the sync goes on, as in React): changed: Save ECU Tune First is "Back Up the ECU's Tune", which reads the ECU's pages into `ecuBackups/<signature>_<time>.msq` in the project and changes nothing else (`backup_ecu_tune`; React's synced then saved the shown tune, the project's when they differ, to a file named relative to the app's folder); online results show in the dialog; after a switch the link is closed and the connect starts over under the new definition (the protocol is fixed at the handshake); Disconnect / Continue Anyway / Use Selected*
  - [ ] Save Current ECU Tune First (sync, save `ecu_backup_<time>.msq`)
  - [x] Local matches with Exact/Partial badges; Browse for INI; Search Online
  - [x] Online tab (automatic when nothing local): connectivity check, results with Download, retry states
  - [x] Cancel / Continue Anyway / Use Selected INI (`update_project_ini` with resync)
- [x] Search for INI Online dialog: filter, "Use local file…", Refresh (cache fallback notice), last-updated line, Download & Use — `components/dialogs/OnlineIniDialog.tsx` — *built, hand-tested 2026-12-14 (`online_ini.rs`, File › Search for INI Online…): changed: with no project open it only adds to your definitions ("Download", "Add Local File…"); with one, using a definition while connected closes the link (its protocol came from the old one) and says to connect again*
- [x] Background stale INI-listing refresh every 30 min (`refresh_online_inis_if_stale`) — *built (`Workspace::keep_online_listing_fresh`); nothing to see, the listing is just fresh*
- [x] Tune mismatch "Difference Report" after sync: one changed INI dialog per page, project vs ECU side by side (read-only, changed fields highlighted), Previous/Next, Use LibreTune Settings / Ignore / Use ECU Settings — `components/dialogs/TuneMismatchDialog.tsx` — *built, hand-tested 2026-12-14 (`tune_diff.rs`): changed: a list of the dialogs that differ (named as in the sidebar) and, for the one picked, only its changed settings, project beside ECU (a table or array as "N values differ"); Decide Later / Use the ECU's / Use the Project's (writes and burns)*
- [x] INI changed while connected → "Syncing with ECU…" and resync; demo mode change → refresh — `hooks/useEcuEventListeners.ts` — *changed, hand-tested 2026-12-14: a definition switched while connected closes the link (its protocol came from the old definition) and says to connect again; with auto-connect on it connects again by itself; the demo is its own session, opened from the welcome screen*

### Tune files
- [x] Autosave: every change kept in the project as it happens, grouped into history entries with their source (you, AutoTune, AI, load, reset) *(changed: PLAN "Autosave and history")* — *autosave built, hand-tested 2026-12-14: the tune goes to the project's `CurrentTune.msq` within 2 s of a change (and before closing, opening another project or quitting), never back to a file it was loaded from (`autosave_tune`); a failure says so once. Checked: an offline table edit survived the app being killed. The history entries: see the History panel row. Before this, GPUI never wrote the tune: offline edits were lost at quit*
- [x] Export Tune… (.msq/.json) replaces the Save dialog *(changed: PLAN "Autosave and history")* — `components/tuner-ui/dialogs/SaveDialog.tsx` — *built, hand-tested 2026-12-14 (`tune_files.rs`): a copy of the tune as it is now; the project keeps its own file (`export_tune`)*
- [x] Load dialog: recent tune files (click selects, double-click loads), Browse… (.msq/.json), Load — `components/tuner-ui/dialogs/LoadDialog.tsx` — *built, hand-tested 2026-12-14: other projects' tunes, latest first (click picks, double-click loads), Choose File…; the tune before it goes into the project's restore points first; connected, it asks "Send the loaded tune to the ECU?" Write and Burn / Not Now (`use_project_tune`, merged onto the ECU's pages)*
- [x] Open tables and curves refresh after a load (`tune:loaded`) — *built (`TuneLoaded` reloads every open view)*
- [x] History panel: entries with source and summary, burn / connect markers, named checkpoints (were restore points), View Changes (constants old/new), go back to any entry; git commits at markers; branches kept *(changed: PLAN "Autosave and history")* — `components/dialogs/RestorePointsDialog.tsx`, `components/TuneHistoryPanel.tsx` — *built, hand-tested 2026-12-14: see File › History…; edits are found by comparing the tune's pages (core `tune::history`), grouped per thing and source within 15 s, kept in the project's `history.json`; going back while connected writes the bytes to the ECU (not burned). Not yet: View Changes (old/new values), git commits at markers, branches (a change after going back drops what was ahead, as undo does). A tune with no page images (never read from an ECU, nor saved by LibreTune) isn't seen by the history: its tables and curves keep their own undo*
- [x] INI migration report after a load: severity, sections Type Changed / Scale-Offset Changed / Storage Changed / Removed / New (20 each), warning; Continue / Dismiss — `components/dialogs/MigrationReportDialog.tsx` — *built, hand-tested 2026-12-14: one dialog, a severity tag, only the sections that have entries (20 each, "and N more"), OK; not yet seen on screen (no test tune from another definition version)*
- [x] Load audit prompt "N errors, M warnings": Not now / Review (list with file:line and source) — `components/dialogs/LoadAuditDialog.tsx` — *built, hand-tested 2026-12-14: changed: a toast at project open ("74 warnings while loading") with Review, not a modal; the list has each issue's severity, text and file:line*

### Project, connection and definitions settings
- [x] Auto-connect to ECU when the port is available (per project, `update_project_auto_connect`) — *built, hand-tested 2026-12-14: Settings › Connection, Off / On, with why it can't work yet (no project, TCP, no port known)*
- [ ] Project ECU definition: shows the INI, Change… picks another (`update_project_ini`)
- [x] Default runtime packet mode (`runtime_packet_mode`) — *built, hand-tested 2026-12-14: Auto / Burst / OCH / Off in Settings › Connection; the Connect dialog starts from it*
- [x] Auto-sync and reconnect after controller commands (`auto_reconnect_after_controller_command`, on) — *dropped: React never acted on it (see Reconnect above)*
- [ ] Auto-reconnect after firmware updates (`auto_reconnect_after_firmware`, on) — *with Firmware (M8)* *(GPUI: built 2026-12-21 with the firmware tab: 8 s, then up to 10 tries, with the last connect's settings; waiting for the hand test)*
- [x] Live connection metrics (Rx/Tx B/s) in settings — *built, hand-tested 2026-12-14: Settings › Connection › Traffic: "In 45.5 KB/s · Out 220 B/s · 40 packets/s" once a second while connected (checked against the TCP simulator); the demo says it has none; only the settings page redraws for it*
- [x] Demo mode (simulated ECU), applied at once and starting/stopping the stream (`set_demo_mode`) — *built, hand-tested 2026-12-14: Settings › General › Demo mode: Start the Demo / Leave the Demo (back to the welcome screen); also the welcome screen's Demo tile*
- [x] Auto-burn on close: offer to burn unburned changes on close or disconnect (`auto_burn_on_close`) *(changed: PLAN "Autosave and history")*
- [x] Auto-commit on save: dropped; git commits at burn / connect markers instead *(changed: PLAN "Autosave and history")*
- [ ] Commit message format with {date}, {time}, {table} (`commit_message_format`) *(React: {table} is not filled in)*
- [x] ECU Definitions tab: Import INI File…, imported list (name, signature), Remove with confirm (`import_ini`, `list_repository_inis`, `remove_ini`) — *built, hand-tested 2026-12-14 (`settings_definitions.rs`, Settings › ECU definitions): Search Online… beside Import INI File… (imports several at once); Remove asks in the row; the list follows downloads from Search Online; GPUI keeps its own library, so it starts empty*
- [x] INI include folders: Add Folder…, Find TS Folder (`detect_ts_include_dirs`), Remove, takes effect on the next load (`ini_include_dirs`) — *built, hand-tested 2026-12-14: "Look for Folders" lists those found with Add; a folder that's gone is tagged Not found*

## M6 — logging

### Data logging tab — `components/tuner-ui/DataLogView.tsx`
- [x] Live / Playback badge, loaded file name, load errors *(GPUI: the log's bar shows its name and length, a recording is followed with Stop in the bar, a file that can't be read says why; covered by the Log tab, hand-tested 2026-12-17)*
- [x] Chart mode: Graph Log (stacked panes) or Overlay *(changed: lanes stacked, several channels in one lane drawn over each other; hand-tested 2026-12-17)*
- [x] Sample rate 1 / 5 / 10 / 20 / 50 / 100 Hz *(GPUI: on the Log page; hand-tested 2026-12-17)*
- [x] Record / Stop, appending until Clear; recording keeps going with the tab closed (`start_logging`, `stop_logging`, `get_logging_status`) *(changed: each recording is its own `.ltlog` in the datalogs folder, listed newest first with length and size, so there is no Clear; it keeps going with the tab closed and quitting finishes it; hand-tested 2026-12-17)*
- [x] Auto-record on key on/off with key state shown *(GPUI: the Log page's "When the engine runs", with its two thresholds and whether the engine is running now; a change applies at once (React: after a stream restart) and a disconnect counts the engine as stopped; built, hand-tested 2026-12-17)*
- [x] Clear; Save as `.ltlog` (timestamped name); Load (`.ltlog`, `.mlg` via backend; `.csv`, `.msl`, `.log` parsed) — `utils/parseLogFile.ts` *(changed: each recording is its own `.ltlog`, so no Clear or Save; Open a log file… reads `.ltlog`, `.csv`, `.mlg` and now `.msl`/`.log` (core `read_msl`: a preamble and units row skipped, On/Off as 1/0, times put in order from 0); built, hand-tested 2026-12-17)*
- [ ] Export / Import graph setup JSON (tabs, scales, sample rate) *(GPUI: not as a file: each log keeps its own lanes (the newest hundred, with the project) and the Log tabs come back as left; a setup file to share isn't built)*
- [x] Status: Recording / Loaded / Stopped, samples, duration, channels, streamed file *(GPUI: the Log page says "Recording to <file>" or "Not logging", the Start/Stop tile the length, rate and channels; hand-tested 2026-12-17)*
- [x] Playback: Play/Pause, speed 0.25×–4×, seek slider with times, click chart to seek, Load Another, Back to Live *(GPUI: Space or the bar's ▷ plays the Log tab from its cursor in real time (from the start at the end), the window sliding along; a click or an arrow seeks while it plays; open tables follow; built, hand-tested 2026-12-17. The speed (0.25×–4×, beside Play, kept with the tab) hand-tested too)*
- [x] Overlay mode: channel checklist (max 6) with colours and values, auto-scaled lines, playback cursor *(GPUI: open tables follow the Log tab's cursor — live cell and trail from the log, "Find This Cell in the Log" marks the cell's visits on the timeline; built, hand-tested 2026-12-17)*
- [x] Stats panel: single channel card (mean, median, std dev, min, max, P25, P75, IQR) or multi-channel table — `components/tuner-ui/LoggerStatsPanel.tsx` *(GPUI: the Log tab's Stats lens, every channel sortable with P5/median/P95 and a spread; built, hand-tested 2026-12-17)*
- [x] Keeps the whole log, not 4096 samples *(React: capped at 4096)* *(GPUI: reads the whole log; hand-tested 2026-12-17)*

### Graph log — `components/tuner-ui/GraphLog.tsx`, `stores/graphLogStore.ts`
- [x] Tabs: rename (double-click), add, remove; default Fuel and Ignition tabs *(changed: the Timeline lens; a Log tab duplicates for a second view, and the lanes start from the channels' roles; hand-tested 2026-12-17)*
- [x] 4 panes per tab, left and right channel each; quick channel picker *(changed: any number of lanes, any channels in a lane with a scale each side; a lane chip's quick list and + ; hand-tested 2026-12-17)*
- [ ] Pane config: channels by category, auto scale, min/max *(GPUI: the panel's Channels tab lists every channel, searchable; lanes scale to their channels. No fixed min/max for a lane yet)*
- [ ] Colours, peak marker, live value in the label *(GPUI: theme series colours, the value at the cursor in each chip. No colour choice or peak marker yet)*
- [x] Zoom: Q / A, buttons, wheel; scroll: drag, Shift+wheel, scrollbar; "Jump to newest" *(changed: wheel, + / − and 0, Shift+wheel, the overview's window and grips instead of a scrollbar, Jump to Newest while recording; no Q / A; hand-tested 2026-12-17)*
- [x] Data cursor: click to place, ←/→ (Shift ×10), Esc clears; hover marker; time axis *(GPUI: Shift steps a second; Esc clears a selection, then goes back to the list; hand-tested 2026-12-17)*
- [x] Layout and scales remembered *(GPUI: with the Log tab, and each log keeps its lanes; hand-tested 2026-12-17)*
- [x] Hide a pane (store has it, no UI) *(GPUI: a lane goes when its last channel is removed; hand-tested 2026-12-17)*

### Datalog viewer (offline log analysis) — `components/tuner-ui/DatalogViewer.tsx`
- [x] Open `.ltlog` / `.csv` / `.msl` / `.mlg` / `.txt`; table picker; Analyse; Apply N cells (`analyse_log_file`, `update_table_data`) *(GPUI: AutoTune › From a Log…, or AutoTune on a log in the Log tab: any format, the tune's or second table; the review applies the cells as one undoable step; built, hand-tested 2026-12-19)*
- [x] Missing rpm/load/AFR channel warning; channel names mapped from aliases *(GPUI: the Table lens names a missing or never-changing axis channel; built, hand-tested 2026-12-17)*
- [x] Sub-tabs Analyse / Traces (graph log) / Explore *(GPUI: AutoTune's log page, the Log tab's Graph and Table/Scatter/Stats lenses; built, hand-tested 2026-12-19)*
- [x] Settings: weighting, confidence weight, smallest change, steady ms, min coolant, max throttle rate, exhaust delay *(React: target AFR, rpm range, authority hardcoded)* *(GPUI: the log runs with AutoTune's own set-up and filters, Settings… re-runs it; built, hand-tested 2026-12-19)*
- [x] Unseen-sample score (gain %, % worse, folds); "Why samples were dropped" table *(GPUI: "Checked on held-back samples" tile, per cell on the cell card, "Why samples were left out" card; built, hand-tested 2026-12-19)*
- [x] Result grid in Change or Coverage mode; cell details (VE now/proposed/change, samples, confidence, measured/target AFR) *(GPUI: the Table lens: any two-axis table, AFR or lambda − target or any channel, mean/min/max/samples, few-sample cells hatched, lambda delay; cell panel with spread, VE now → corrected, visits marked on the timeline; built, hand-tested 2026-12-17. Sending the cells as proposals comes with M7's proposals in the table)*
- [x] Timeline strip coloured by accept/reject reason, legend, hover, ticks for the selected cell *(GPUI: the strip on AutoTune's log page, with % per reason; built, hand-tested 2026-12-19)*
- [x] Explore: histogram channel and bins (1–200); scatter X/Y; filter expression; histogram stats (min, max, mean, median, p05–p95); scatter counts; "N of M samples" (`analyse_datalog`) — `components/tuner-ui/LogExplore.tsx` *(GPUI: the Scatter and Stats lenses under one filter bar: steady throttle, warm, no fuel cut, an expression; built, hand-tested 2026-12-17)*

### Diagnostics loggers — `components/diagnostics/`
- [x] Tooth logger: duration 1–600 s, teeth/rev, Capture/Stop, live records, auto-save CSV to `datalogs/`, Export CSV, stats (RPM, teeth/rev, avg, variability, min/max µs, missing tooth), coloured bar chart — `ToothLoggerView.tsx` *(GPUI: the Trigger tab; auto-saved under `datalogs/diagnostics/`, and the panel adds revolutions with the wrong count and odd teeth with ‹ ›; built, accepted 2026-12-17)*
- [x] Composite logger: logger picker, Capture/Stop, auto-save, Export, zoom 1–10× and scroll, stats (rate, samples, duration, pulses, sync lost), Primary / Secondary / Sync / Voltage traces — `CompositeLoggerView.tsx` *(GPUI: the Trigger tab; wheel zoom and pan, a lane per INI field, sync found/lost and crank edges per cam pulse, the overview's window grips, out-of-order records put in time order; built, hand-tested 2026-12-17)*
- [x] Trigger oscilloscope (INI csv loggers): picker, Capture/Stop, zoom/scroll, traces from INI record fields, stats, Export CSV — `TriggerScopeView.tsx` *(GPUI: the Trigger tab; inputs switched on and off, peak to peak per input; built, hand-tested 2026-12-17 in the demo)*
- [x] Output channel status (every 2 s): channel summary, protocol (block size, blocks/read), transfer mode, stream stats, data rates — `OutputChannelStatus.tsx` *(GPUI: the Data link tab, every second: reads a second, received, sent and failed reads over their last minute; the reads since connecting (answered, skipped, failed, the average); what a read brings in; the read mode said with why; notes when reads fail or are skipped or a log misses samples; Tools › Data Link, found in New Tab by its tab name; hand-tested 2026-12-17)*
- [x] CAN traffic monitor (SLCAN): port, baud 9600–460800, CAN bitrate 10–1000 k, Start/Stop, frame table (time, ID, std/ext, data/remote, bytes; last 10k), Save .txt, Clear, count — `SlcanMonitor.tsx` *(GPUI: the CAN bus tab; adds changed bytes lit, the IDs heard with their rates (click to filter), a filter field; baud up to 921 600; built, accepted 2026-12-17 without an adapter: check on one around 2026-12-31)*

### Discord Rich Presence (Settings → General; from main, 2026-12-18) — `DiscordPresenceSection.tsx`
- [x] On/off (`discord_rich_presence`, off by default), started at launch when left on; status: showing / waiting for the Discord app / the last error *(GPUI: Settings › General under a "Discord Rich Presence" heading ("Show on my Discord profile", "What it shows"; the heading added 2026-12-19), the status beside the switch, asked every 2 s; built, hand-tested 2026-12-18)*
- [x] Detail level Modest / Rich (`discord_presence_detail`) *(GPUI: Settings › General; built, hand-tested 2026-12-18)*

### Logging settings (Settings → General → Data Logging)
- [x] Enable auto-record (`auto_record_enabled`) *(React: saved, never read)* *(changed: the Log page's three ways a recording starts (`record_mode`); built, hand-tested 2026-12-17)*
- [x] Key-on threshold 50–500 RPM (`key_on_threshold_rpm`, 100) *(GPUI: under "When the engine runs" on the Log page: 50 / 100 / 200 / 300 / 500; built, hand-tested 2026-12-17)*
- [x] Key-off timeout 1–10 s (`key_off_timeout_sec`, 2) *(React: half-second values fail to save; applies only after a stream restart)* *(GPUI: 1 / 2 / 3 / 5 / 10 s, applied at once; built, hand-tested 2026-12-17)*
- [x] *(new, asked 2026-12-18)* Settings › Data logging built: how a recording starts (with the engine limits), samples a second, the log folder with Show Folder; the same settings as the Log page, each showing the other's changes at once — *built, hand-tested 2026-12-18*
- [x] *(new)* Channels to log: the definition's channels with a switch each, a find field and All On; kept per ECU signature (the demo has no project), used from the next recording; turning all off keeps all — *built, hand-tested 2026-12-18*
- [x] *(new)* Also save a CSV (`log_csv_copy`, off): a finished recording is copied to `datalogs/csv/<name>.csv` (Time + channels, read back by Open a log file…), so the Log page lists it once — *built, hand-tested 2026-12-18*

## M7 — AutoTune and AFR delay test

### AutoTune tab — `components/tuner-ui/AutoTune.tsx`
- [x] DISCONNECTED badge; Start blocked offline with a toast — *built, hand-tested 2026-12-18 (M7 step 1): not connected, the heading says AutoTune needs the ECU and Start is disabled (no toast needed)*
- [x] Primary table picker (`list_tunable_tables`, trims labelled "per-cylinder trim"; picks the INI VeAnalyze table first) — *built, hand-tested 2026-12-18 (M7 step 1): the "Tune" picker, the definition's own first; locked while a session runs. Trim labels come with step 2*
- [x] Secondary table: enable + picker (other fuel tables incl. numbered siblings; "No other fuel tables"); Primary/Secondary view switch — *built, hand-tested 2026-12-18 (M7 step 1): "and" picker with None / the other fuel tables / "No other fuel tables", and a switch between the two tables' grids*
- [ ] Table change mid-session reconfigures live; "Unsent recommendations" prompt: Cancel / Discard & Switch / Send & Switch
- [x] Re-attaches to a running session when the tab reopens (`get_autotune_status`) — *built, hand-tested 2026-12-18 (M7 step 1): the session lives in the backend; the tab polls it twice a second and takes its tables when found running. The tables picked and the picked cell are saved with the view*
- [x] Preflight before Start (`preflight_autotune`) — dialog: — *built, hand-tested 2026-12-19 (M7 step 2): Start opens "Start AutoTune on …" in place of the grid (not a dialog), as the mockup; it reopens if left open (with its open row). Checked again a moment after each change*
  - [x] Verdict (won't work / worth checking / ready), resolved AFR target table and picker — *built, hand-tested 2026-12-19 (M7 step 2): "Won't work yet" / "Worth checking" with "N to fix" / "N worth checking" tags, nothing shown when ready; each row of "What AutoTune will do" marked ✓ / ⚠ / ✕ by its findings; "Aim for" names the table and its range, picked from the candidates; no table: one target everywhere*
  - [x] Hit weighting None / Soft / Medium / Hard; base weight; min change — *built, hand-tested 2026-12-19 (M7 step 2): "Weighting": every sample alike / nearer the centre / much more near / only near the centre (the four core modes, not None…Hard), full say after N samples, changes under N left alone*
  - [x] INI-declared filters with editable session values and "Use INI value" (`get_declared_analyze_filters`) — *built, hand-tested 2026-12-19 (M7 step 2): the definition's `[VeAnalyze]` filters, each a switch, on (the flag after a value means adjustable, not on); its coolant floor is the session's coolant filter. Now applied: before, no session used them. Values other than the coolant floor are not editable yet. Parser: a channel run into its operator (rusEFI family, `deltaTps  >  , 50`) is split, and an unreadable filter is left out, not read as `= 0`*
  - [x] Findings by severity with now → suggested; "Apply & re-check" for fixable ones — *built, hand-tested 2026-12-19 (M7 step 2): each in plain words with now → after, its fix one button ("Use 71 °C"), else Edit opens its row. Fixes are worked out by core and applied by the backend*
  - [x] Transport delay: fitted model summary or hint, scale with flow, idle anchor, floor, "Use fitted" (`save_delay_model`) — *built, hand-tested 2026-12-19 (M7 step 2): "Delay": Built in / Fixed / By flow, at idle + falling toward; "Use the Measured Delay" when a model is saved or measured (saving one is the delay test's, step 6)*
  - [x] Cancel / Start AutoTune / Start anyway — *built, hand-tested 2026-12-19 (M7 step 2): Cancel, then "Fix It (Both, N) and Start" with Start Anyway beside it (start without the fixes); nothing fixable: one button, Start, or Start Anyway when something stops it working; not connected: Connect…, the set-up can be made offline*
- [x] Controls: Start / Stop, Send to ECU (`send_autotune_recommendations`), Burn (`burn_autotune_recommendations`; no React button), Close — *built, hand-tested 2026-12-19 (M7 step 3): Stop ends in a review of the changes in place of Send: "Review changes to …", each change accepted (✓, written now) or rejected (✕, can be taken back) or all at once ("Accept N Changes", "Reject All", then "Done"); accepting writes to the ECU's memory (the tune, offline) as one AutoTune step of the change history, so the title bar's Undo takes it back; Burn is the title bar's. Close is the tab's*
- [x] *(new, asked 2026-12-18)* Side panels on AutoTune, Trigger and CAN bus: drag the left edge to resize (260–720 px, double-click for the default), a toggle at the heading's or toolbar's end hides it for a full-width view, sliding in and out as the tune sidebar does (the Log timeline's panel too, and its overview strip drops the "Whole" label); both kept with the tab (`ui::side`). Start/Stop (AutoTune) and Clear (CAN bus) get leading icons — *built, hand-tested 2026-12-18*
- [x] *(new, asked 2026-12-18)* Chrome's tab keys: ⌘1–⌘8 a tab, ⌘9 the last; next/previous on Ctrl+Tab / Ctrl+Shift+Tab, ⌥⌘→/← and ⌘}/⌘{ (macOS) or Ctrl+PgDn/PgUp (elsewhere); Ctrl+Shift+PgUp/PgDn moves the tab; ⌘⇧T reopens closed tabs in their places (kept with the layout, last 25). Next/previous pane moved to ⌃⌥→/← on macOS to free ⌥⌘→/← — *built, hand-tested 2026-12-18*
- [x] *(new, asked 2026-12-18)* Quit, Close Window and the close button ask first while AutoTune watches, a log records, a trigger capture runs or the CAN bus is heard (Keep Running is the default; Stop and Quit stops it cleanly); a burn in progress can't be quit at all. Closing a tab whose work ends with it (AutoTune, Trigger, CAN bus; by ×, middle click, ⌘W, its menu or Close Other Tabs) asks the same — *built, hand-tested 2026-12-18*
- [x] *(new, asked 2026-12-18)* Log markers: Space (outside text fields; on a focused timeline showing the recording too), Log › Add Marker or the Marker button above a recording puts "Marker N" in the log at that moment (`.ltlog` LTMK records, skipped by older readers). Shown as green lines with labels on the lanes and ticks on the overview, stepped through with a Markers chip; a toast says each one — *built, hand-tested 2026-12-18*
- [x] *(new, asked 2026-12-18)* Renaming logs: the pencil on a log's row, or a click on its name above the timeline (not while it records); its CSV copy, kept lanes and open tabs follow. Settings › Data logging "Name each log when it stops" (on by default) asks after Stop — *built, hand-tested 2026-12-18*
- [x] *(new, asked 2026-12-18)* Recordings are synced to the disk every 2 s (and on Stop), so a power cut loses a couple of seconds at most — *built, hand-tested 2026-12-18*
- [x] *(new, asked 2026-12-18)* Burning made plain: ~~"How AutoTune works" (Watch → Review → Burn) in the AutoTune tab~~ *(removed 2026-12-18 at the user's ask: the review's note says what accepting writes and that Burn keeps it, the tab's line before a session says the ECU is unchanged until you accept, and Burn is the title bar's)*; a "Not burned" item in the status bar while the ECU has changes it would lose at power-off; the Burn button's tooltip says why and when — *built, hand-tested 2026-12-18*
- [ ] Load Ref / Save Ref CSV *(React: the loaded reference is never used)*
- [x] Live counter: samples accepted, top rejection reasons ("count× reason", "+N more", tooltip), warning when nothing is accepted — *built, hand-tested 2026-12-18 (M7 step 1): "N samples used, M left out" under the heading; "Why samples were left out" lists the reasons in plain words with bars (`AutoTuneState::rejection_label`)*
- [x] Heatmap modes: Hit Weighting, Change Magnitude (richer blue / leaner red, shows recommended value), Value Only; legends (`get_autotune_heatmap`) — *built, hand-tested 2026-12-18 (M7 step 1): the grid shows the proposed values coloured by the change (−6 %…+6 %, blue richer, orange leaner), cells under 20 samples hatched, legend above. Coverage / Before views: built with step 3, hand-tested 2026-12-19 — the review's Changes / Coverage (samples per cell, 1…80+) / Before switch; rejected changes struck through*
- [x] Y-axis flip; trace line overlay; live current-cell highlight from the axis channels — *built, hand-tested 2026-12-18 (M7 step 1): follows the table setting for the first Y bin; the live cell from the table's axis channels (RPM and MAP when none). The trace line comes with step 4*
- [x] Cell hit-count badge (99+) and tooltip (beginning value, recommended, hits) — *built, hand-tested 2026-12-18 (M7 step 1): instead of a badge and tooltip, the side panel's Cell card shows the picked cell: proposed, was, change %, samples, weight*
- [x] Lock / Unlock cells sent to the backend (`lock_autotune_cells`, `unlock_autotune_cells`) *(React: lock is local only; buttons always disabled)* — *built, hand-tested 2026-12-19 (M7 step 3): Lock / Unlock in the Cell card while watching, and on a rejected change in the review; locked cells greyed on the grid, left alone by the running session and kept with the table's set-up for the next (`set_autotune_locks`)*
- [x] Statistics: total hits, cells with data, average change, locked cells — *built, hand-tested 2026-12-19 (M7 step 3): the review's line: "From N min of driving · N cells change, mean ±x %, largest ±y % · N rejected, N locked"; samples per cell in the Coverage view*
- [ ] Target: Target AFR (10–20), algorithm Simple / Weighted Average / PID, load source MAP / MAF / TPS with auto-detection hint
- [x] Filters: min/max RPM, min coolant (in project units), custom expression, max TPS rate, exclude accel enrich, require steady state + steady ms — *built, hand-tested 2026-12-19 (M7 step 2): in "Samples kept". The coolant unit now follows the coolant channel on a definition that never tests CELSIUS (rusEFI family read °C as °F, a 160 floor no warm engine passes)*
- [x] Authority: max change per cell (absolute and %), min/max cell value — *built, hand-tested 2026-12-19 (M7 step 2): in "At most"*
- [ ] Reference tables: target AFR table, lambda delay table; lambda delay ms (idle delay when flow-scaled), flow-scale + floor, strict delay match with warning
- [x] Settings remembered per table — *built, hand-tested 2026-12-19 (M7 step 2): kept in the project (`autotune.json`), or by definition signature with none open (the demo)*
- [x] *(new, M7 step 3)* Smooth the changes: each change evened with its neighbours' (weighted by their samples) before taking them, the table's own shape kept; a toggle in the review's heading (core `autotune::review::smooth`) — *built, hand-tested 2026-12-19*
- [x] *(new, M7 step 3)* The review's side panel: the changes largest first (cell, before → after, the change), ‹ › through them with "N of M", a picked one shown on the grid; the review (view, smoothing, the ones rejected, the drive's length) reopens as left — *built, hand-tested 2026-12-19*
- [x] *(new, M7 step 4)* The slice under the grid: the cell's row across X and its column across Y as lines, side by side on one Y scale, with the rows and columns either side faint and the proposed values dashed ("Proposed" while watching, "After" in the review: the changes still to take); through the picked cell, else the engine's; a toggle beside the side panel's hides it, kept with the tab (core `table_slice`, `table_slice_view.rs`) — *built, hand-tested 2026-12-19*
- [x] *(fix, M7 step 3)* After a stop, the second table's proposals were read from the first's (the session's config, gone at the stop, said which was which) — *built, hand-tested 2026-12-19*
- [ ] Tune health card: grade and score, coverage, anomaly/prediction badges, Refresh; tabs Regions (coverage, smoothness, monotonicity, recommendations) / Anomalies (type, cell, severity) / Predictions (method, confidence, current → predicted) (`get_tune_health_report`) — `components/tuner-ui/TuneHealth.tsx`

### AFR delay test — `components/dialogs/AfrDelayTestDialog.tsx`
- [x] Intro and safety box (enrich only, RAM only, WUE slot restored) *(GPUI: the side column's "What happens" (warm, steady, fuel steps, somewhere else, use in AutoTune, ticked as it goes), the safety note and the closed-road warning)* — *built, hand-tested 2026-12-19 from screenshots (a real run needs an engine and a definition with wueRates)*
- [x] Step size 3–20 %, hold 500–5000 ms, settle 500–10000 ms, repeats 1–200, run until stopped; time estimate *(GPUI: "Each test", kept with the tab; typed values held to the same limits)* — *built, hand-tested 2026-12-19 from screenshots (a real run needs an engine and a definition with wueRates)*
- [x] Live progress: bar, phase, message, WUE baseline → applied, measured ms @ rpm/load, rejection reason *(GPUI: "Step N of M · rpm, kPa" with the phase or why the step was left out; the WUE values aren't shown, the safety note says what is borrowed)* — *built, hand-tested 2026-12-19 from screenshots (a real run needs an engine and a definition with wueRates)*
- [x] Delay table rpm × load (mean · n, spread tooltip) with Clear (`get_afr_delay_table`, `clear_afr_delay_samples`) *(GPUI: "Measured so far", the engine's cell outlined, Clear asks once; the tests are kept with the project; the fit to them with "Use in AutoTune")* — *built, hand-tested 2026-12-19 from screenshots (a real run needs an engine and a definition with wueRates)*
- [x] AFR response overlay: per-step traces, median, half-excursion marker, "N usable of M" — `components/dialogs/DelayTraceOverlay.tsx` *(GPUI: the step now over the last six faint, the fuel step as a band, "Half-way: N ms" marked; the end says how many steps measured a delay)* — *built, hand-tested 2026-12-19 from screenshots (a real run needs an engine and a definition with wueRates)*
- [x] Start / Stop and restore / Close (`run_afr_delay_test`, `abort_afr_delay_test`) *(GPUI: Start the Test, disabled with the reason when it can't run; Stop the Test; the tab is busy while it runs, closing or quitting asks, and stops it)* — *built, hand-tested 2026-12-19 from screenshots (a real run needs an engine and a definition with wueRates)*

## M8 — the rest

### AI assistant — `components/agent/`
- [x] Docked right panel toggled from Tools (visibility saved); opens on `agent:ask` — `AgentSidePanel.tsx` — *GPUI: built 2026-12-20, hand-tested 2026-12-22: the window's right column, ⌘I, the title bar's sparkles or View › Show/Hide AI Assistant; shown and width kept in the layout*
- [x] Resizable width (280–640 px) — *GPUI: built 2026-12-20, hand-tested 2026-12-22: 300–680 px, double-click the edge for 420*
- [x] Header: token counter, Chat history, New chat, Pop out, Hide — *GPUI: built 2026-12-20, hand-tested 2026-12-22. Changed: the model and tier as tags; the token count moved under the composer; Pop out built in M9*
- [x] Chat history: open / delete; latest opens on start; saved on every change (`agent_list_chats`, `agent_load_chat`, `agent_save_chat`, `agent_delete_chat`) — *GPUI: built 2026-12-20, hand-tested 2026-12-22: per project, the chat open when you left reopens; the review's decisions and tokens are kept with the chat; none in the demo*
- [x] Table context from "Ask AI" with prefilled input — *GPUI: hand-tested 2026-12-22: the table's Ask button opens the panel with the table as a context tag and "About <table>: " typed*
- [x] Chat: disabled / needs-risk-ack / needs-provider states; examples; transcript; live progress ("reading X…"); Enter sends, Shift+Enter newline; Send ↔ Stop (`agent_send_message`, `agent_stop`) — `ChatPanel.tsx` — *GPUI: built 2026-12-20, hand-tested 2026-12-22: one "not set up" state that names what's missing and opens Settings; four suggestions; the steps it took in plain words (backend `reading_words`), kept in the chat; provider errors with Try Again and Settings…*
- [x] Review queue: tier badge (Safe/Caution/Dangerous), label, reason, clamp note, validation errors/warnings, Accept / Reject; Accept all valid, Reject all, "Stage N accepted changes (does not burn)"; applied summary (restore point, commit) for 8 s; batch-drift warnings shown *(React: cleared before they show)* (`agent_apply_proposals`) — `ProposalQueue.tsx` — *GPUI: built 2026-12-20, hand-tested 2026-12-22 (backend `agent_review`): table cells grouped per table with old → new and change %, settings with their risk tag; "Apply N" instead of Stage; the applied note stays in the chat with the restore point, the commit and drift warnings; proposed cells outlined on open tables, rejected ones struck through*
- AI settings (Settings → General → AI Assistant)
  - [x] Risk acknowledgement (`ai_risk_acknowledged`) gating Enable AI Assistant (`ai_assistant_enabled`) — *GPUI: built 2026-12-20 (Settings › AI Assistant), hand-tested 2026-12-22*
  - [x] Preset: OpenAI, Anthropic, Google, Ollama (local), LM Studio (local) *(React: old model ids)* — *GPUI: built 2026-12-20, hand-tested 2026-12-22: presets and providers are one list of choices (ChatGPT plan, Anthropic, OpenAI, Google, Ollama, LM Studio, another OpenAI-compatible server); the GPUI app keeps its key under its own keychain entry*
  - [x] Provider: ChatGPT plan / OpenAI-compatible / Anthropic / Google (`ai_provider`) — *GPUI: built 2026-12-20 (Settings › AI Assistant), hand-tested 2026-12-22*
  - [x] Base URL (`ai_base_url`), API key in the OS keychain (`ai_api_key`), model (`ai_model`) — *GPUI: built 2026-12-20 (Settings › AI Assistant), hand-tested 2026-12-22*
  - [x] ChatGPT plan: status, saved accounts, Continue/Reconnect, Add account, Sign out, Manage usage, model list (`chatgpt_*`, `ai_chatgpt_model`) — `ChatGptPlanSection.tsx` — *GPUI: built 2026-12-20 (Settings › AI Assistant), hand-tested 2026-12-22*
  - [x] Capability tier: Read / Tune / Config (`ai_capability_tier`) — *GPUI: built 2026-12-20 (Settings › AI Assistant), hand-tested 2026-12-22*
- MCP server settings (apply at once) — `components/tuner-ui/dialogs/McpServerSection.tsx`
  - [x] Expose tools over MCP: running on 127.0.0.1:PORT / stopped (`mcp_status`, `mcp_set_enabled`) — *GPUI: built 2026-12-20 (Settings › AI Assistant), hand-tested 2026-12-22*
  - [x] Port 1024–65535 (8765) with Apply port (`mcp_set_port`) — *GPUI: built 2026-12-20 (Settings › AI Assistant), hand-tested 2026-12-22*
  - [x] Access token: masked, Show, Regenerate (`mcp_get_token`, `mcp_regenerate_token`) — *GPUI: built 2026-12-20 (Settings › AI Assistant), hand-tested 2026-12-22*
  - [x] Ready-made `claude mcp add …` command, selected on focus — *GPUI: built 2026-12-20, hand-tested 2026-12-22: a Copy button instead of select-on-focus*

### Firmware — `components/dialogs/FirmwareUpdateDialog.tsx`
- [ ] Normal update: firmware Browse…, suggested file, companion note, guidance with risk level, switch to recommended method, flash address (.bin), high-risk ack, detected tools with install links (STM32CubeProgrammer, dfu-util, BootCommander, objcopy), connect-first and do-not-unplug warnings *(GPUI: a tab, Tools › Update ECU Firmware…; OpenBLT updates are written by LibreTune itself, so BootCommander and objcopy are gone, and OpenBLT is the recommended method; DFU is built in too (#445, 2026-12-24), with STM32CubeProgrammer and dfu-util only as a fallback; the write button says what it still needs; built 2026-12-21, waiting for the hand test)*
- [ ] *(new, #444)* Releases for the ECU's board, downloaded in the app (FOME, rusEFI) *(GPUI: built 2026-12-24, waiting for the hand test)*
- [ ] DFU recovery: OpenBLT bootloader + application files, address, full chip erase *(GPUI: the tab's Recovery mode; built 2026-12-21, waiting for the hand test)*
- [ ] Explicit method choice DFU / OpenBLT *(React: implicit)* *(GPUI: an OpenBLT / DFU switch when the INI has both; built 2026-12-21, waiting for the hand test)*
- [ ] Streaming log, result, automatic reconnect; Close / Reconnect / Update Firmware / Recover ECU *(GPUI: the log streams under the form, the result above it, and both stay with the tab; it connects again on its own; built 2026-12-21, waiting for the hand test)*
- [ ] Enter DFU / controller-command confirm: description, Cancel / Execute Once / Always Allow (remembered), 20 s timeout, toast — `components/console/ControllerCommandDialog.tsx` *(GPUI: Tools › Enter DFU Mode… asks (Enter DFU Mode / Cancel, no "Always Allow" for DFU, as on main), sends with a 20 s limit, a toast after; built 2026-12-21, waiting for the hand test)*

### Console and Lua — `components/console/`
- [x] ECU console tab: header with type, DISCONNECTED badge, Enter DFU, Clear History; styled command/response/error lines; persistent history; Enter sends, ↑/↓ history; quick commands help, status, hello, triggerinfo, tsinfo, tempinfo, tpsinfo, mapinfo, analoginfo, caninfo, sdinfo — `EcuConsole.tsx`
  - *GPUI: built 2026-12-19, hand-tested 2026-12-22.* Header with the ECU's type; why it can't be used instead of a badge; Clear and Save…; command / reply / error lines with the time; kept with the tab; Enter sends, ↑/↓ history, Tab completes. The quick commands became the Commands panel: the ECU's own `help`, grouped and described (status, triggerinfo, tempinfo, tpsinfo, mapinfo, analoginfo and sdinfo don't exist in FOME). Commands that change the ECU ask first. Enter DFU stays in Tools (firmware, later in M8).
- [ ] FOME fast comms toggle (backend `fome_fast_comms_enabled`) *(React: checkbox does nothing; no settings UI)* *(GPUI: not built, on purpose: on main the checkbox is local state, never saved or sent, and no backend code reads `fome_fast_comms_enabled`, so there is no faster path to switch. A switch that does nothing would mislead; it comes when FOME says what fast comms should be. 2026-12-21)*
- [x] Lua editor tab: unavailable message without a luaScript constant; DISCONNECTED / SYNCED; Load from ECU (on open), Run Snippet (selection or first line), Upload + Burn + Reset, Clear Output; quick luareset / luamemory / help; output log — `LuaConsole.tsx`
  - *GPUI: built 2026-12-20, hand-tested 2026-12-22.* Why it can't reach the ECU instead of a badge; "Changed here" instead of SYNCED; read on open, Read from ECU, Send to ECU (write, burn, luareset), Clear; the output is what the ECU prints, read while the tab is open (React only showed command replies). Run Snippet (React's sandbox runs it on the PC, not the ECU) and the quick commands are left to the console tab. New: highlighting, the error line marked, the size, Open / Save .lua, FOME's function reference; and (2026-12-20, hand-tested 2026-12-22) completion, hover cards and underlined problems as you type, with a confirm before sending a script that won't load (hand-tested in the demo 2026-12-20; the demo uses FOME's list; the ECU parts still wait for the FOME board).
  - *(new, M8 step 3b)* The assistant writes Lua: with the Lua tab in front, a turn carries the script and the ECU's latest output; the assistant reads the firmware's Lua reference and checks a script with the editor's own checks (backend `read_lua_reference`, `check_lua_script`) and, at the Config tier only, proposes the whole script (`propose_lua_script`, never an action: nothing runs it but Send to ECU). It lands in the editor with the new and changed lines green and a bar under them: "N lines from the assistant", Reject (puts the old text back) and Accept; a waiting script is kept with the tab. The panel shows "Writes Lua", the Lua script / Output tags and "Describe what the script should do…" — *built 2026-12-21, hand-tested 2026-12-22*

### Plugins — `components/PluginPanel.tsx`
- [x] Plugin manager: Load Plugin (.wasm), Refresh *(built 2026-12-21, hand-tested 2026-12-22)*
- [x] Permission consent: Read Tables / Write Constants / Subscribe Channels / Execute Actions *(built 2026-12-21, hand-tested 2026-12-22)*
- [x] Plugin cards and details (version, state, description, permissions, executions, last result); Execute, Unload *(React: action results "not wired up yet")* *(built 2026-12-21, hand-tested 2026-12-22)*

### Math channels — `components/dialogs/MathChannelsDialog.tsx`
- [x] Channel list with add; editor: name (locked when editing), units, expression with autocomplete (↑/↓, Tab/Enter, Esc) *(built 2026-12-21, hand-tested 2026-12-22: renames in place, decimals added)*
- [x] Live validation and preview value (`check_math_expression`, `preview_math_expression`) *(built 2026-12-21, hand-tested 2026-12-22: unknown names underlined, a 30 s graph)*
- [x] Save, Delete (confirm), Export / Import JSON, formula reference *(built 2026-12-21, hand-tested 2026-12-22: the functions are in completion; "Used in" is new)*

### Comparison and dyno
- [x] Table Compare: Table A/B, swap, Compare; cells changed / total / max / avg; High (≥10 %), Medium (5–10 %), Low groups (`compare_tables`) — `components/dialogs/TableComparisonDialog.tsx` *(GPUI: a tab; B offers only tables the size of A, it compares as soon as both are picked, and the result is the table itself (A's axes) with B − A on the diverging ramp, plus the High/Medium/Low counts; built 2026-12-21, hand-tested 2026-12-22)*
- [x] Tune File Diff: A/B paths with Browse (A prefilled with the current tune), Compare; summary; filters All/Scalar/Added/Removed, search, sort, severity colours, 200-row cap; select + "Merge N from B → Current" (`compare_tune_files`, `merge_from_tune`) — `components/dialogs/TuneFileDiffDialog.tsx` *(GPUI: a tab; A is the open tune as it is now unless a file is chosen (main compared file A, so merged rows stayed listed); lists show how many entries changed and by how much; a merge is one history entry and offers Write and Burn when connected; built 2026-12-21, hand-tested 2026-12-22)*
- [x] Dyno: import CSV/TXT/TSV, HP / Torque / Both, peak markers, run list with remove, compare A vs B (difference curves, average change) (`load_dyno_run`, `compare_dyno_runs`) — `components/tuner-ui/DynoOverlay.tsx` *(GPUI: a tab, several files at once, power and torque on their own axes, hp · lb·ft or kW · Nm, click a run to draw it and Compare another (dashed), the average change in a tile and the difference curves below; runs come back with the tab; built 2026-12-21, hand-tested 2026-12-22)*

### 3D table view — `components/tables/TableEditor3D.tsx`, `components/tables/3d/SceneComponents.tsx`
- [x] Toggle from the table editor; Back to 2D *(GPUI: Grid | 3D switch in the table's heading; built, hand-tested 2026-12-17)*
- [ ] Surface with heatmap colours, normalized axes; Wireframe and Show Cells toggles; fullscreen *(GPUI: drawn in 2D (core `table_surface` projects, farthest first, shaded by the light), heat hues of the theme; bins spaced by value; no wireframe/cells toggles or fullscreen yet)*
- [ ] Rotate, zoom, pan (damped); click a face selects the cell (also in 2D) *(GPUI: drag turns and tilts, scroll zooms, double-click resets; it starts from the low end of both axes, whichever way up the grid is (since 2026-12-24; before, it followed the grid); no pan or picking yet)*
- [ ] Selected-cell outline, live-cell marker, 3D trail *(GPUI: selected values as dots; the value being edited marked like TS's, with a value tag and a drop line, and its bins, value and value when opened in the corner; arrows move it, `<` `>` step it, typing sets it; live point with a drop line to the floor (moves at most 10×/s); no trail yet)*
- [ ] Axis box, floor grid, X/Y/Z labels with units, corner bin values; Y-axis-bottom mirroring
- [ ] Info bar (range, size, hint); hover tooltip (X, Y, value) *(React: dead)*
- [ ] Keys from the hotkey list: M/K yaw ±10°, N/J roll ±10°, Z top-down view *(React: listed in HotkeyManager, not implemented)*

### Help, onboarding, about
- [x] User manual viewer: TOC sidebar (`toc.json`, fallback), Home, sidebar toggle, Markdown sections, in-manual links, external links in browser, images, Prev/Next, Open Online — `components/dialogs/UserManualViewer.tsx` *(GPUI: a tab from Help › User Manual; contents from `SUMMARY.md`, grouped, resizes, hides, searches every page; "On this page" with the heading at the top marked; `#anchor` links land on their heading; Back as well as Home and Previous / Next; comes back where it was left; built 2026-12-21, hand-tested 2026-12-22)*
- [x] Onboarding at first start: 7 steps, progress dots, Previous / Next / Get Started, "don't show again", Open User Manual (`is_onboarding_completed`, `mark_onboarding_completed`) — `components/dialogs/OnboardingDialog.tsx` *(React: text names menu paths that don't exist)* *(GPUI: Start Here (M10), a tab that goes along from the first project to a burned tune, its steps ticked from what the project has; a one-page welcome when nothing is open; "Show this for new projects" is the "don't show again"; built 2026-12-22 in place of the seven-step dialog of 2026-12-21, hand-tested 2026-12-22)*
- [x] About: logo, version, build id, description, GitHub / Documentation links, licence — `components/tuner-ui/dialogs/AboutDialog.tsx` *(GPUI: Settings › About, as the boards place it; Help › About LibreTune opens it; built 2026-12-21, hand-tested 2026-12-22)*
- [ ] Update check in About: Check / Checking…, up to date, error, "Version X available" + notes, Install and restart / Later — `components/tuner-ui/dialogs/UpdateSection.tsx` *(GPUI: the same release feed as main's updater; a newer version shows its notes and Update and restart, or Download from GitHub for a .deb; built 2026-12-22, a bar with Later since 2026-12-25, waiting for the hand test)*
- [x] Quiet update check at startup with a 10 s toast *(GPUI: at every start, a toast when a newer version is out; built 2026-12-21, hand-tested 2026-12-22; since 2026-12-25 a bar that stays until it is answered)*

### Internationalization — `i18n/`
- [x] Language setting: English, Português (Brasil), Magyar (`language`) *(main offers these three; GPUI: Settings › Language (the board's list, with how much of the app each covers), else the system's language; built 2026-12-21, hand-tested 2026-12-22)*
- [x] App chrome (menus, toolbar, dialogs, errors) translated; INI text and channel names left as they are *(GPUI: every menu (GPUI's own labels added in `libretune-gpui/locales`, pt-BR and hu-HU drafted, for a native speaker to check), the top bar and the status bar; the rest of the app is English, as most of main's is; built 2026-12-21, hand-tested 2026-12-22)*
- [x] Locale namespaces common, menu, dialog, errors with English fallback *(GPUI: main's files embedded, English fallback per string (core `i18n`); built 2026-12-21, hand-tested 2026-12-22)*

## M9 — workspace

- [x] Command palette (#423) (no React equivalent; the sidebar search is closest). Waits for M9 so that everything it can go to exists — PLAN "Command palette and the search index" *(built 2026-12-21, hand-tested 2026-12-22)*
  - [ ] Search index in the backend: commands (with shortcuts), menu items, tables, curves, dialog fields, channels, settings; enable conditions kept and re-checked; replaces `get_searchable_index` *(GPUI: backend `search_index` holds the INI's part (menu entries, every dialog field with its value, units, help and the condition it misses, tables and curves drawn in dialogs, channels), checked against the tune each time the palette opens; commands come from the app menus with their keys, settings from `settings_model`)*
  - [ ] ⌘K opens it (taking ⌘K over from the sidebar search); typing ranks matches, recently used first *(GPUI: core `find_anything` on the fuzzy matcher; groups ordered by their best match; Tab narrows to one group, ">" to commands; recent picks kept per project)*
  - [ ] Running a command runs it; going to a field opens its dialog or table, scrolls to it and flashes it *(GPUI: also ⌘Enter opens it beside; Enter on a channel adds it to the status bar or takes it out)*
  - [ ] The sidebar search moves onto the same index *(GPUI: its words come from the same index; "/" focuses it)*
- [x] Drag/split panes (#424) — built ahead of M9 (`panes.rs`), hand-tested 2026-12-17
  - [x] Drop a tab on a pane's edge to split it (side by side or top and bottom), in the middle to move it there; the target half is previewed while dragging
  - [x] Reorder by drag within a pane and move between panes; a pane left without tabs closes (not the last)
  - [x] Dividers drag to resize (15–85 %), double-click for half and half
  - [x] Keyboard and View › Panes: Split Right ⌥⌘\\, Split Down ⌥⌘-, Focus Next/Previous Pane ⌥⌘→/←, Move Tab to Next/Previous Pane ⇧⌥⌘→/←, Merge All Panes
  - [x] Opening an item already open in another pane focuses it there; new items open in the focused pane *(changed 2026-12-17: picked on a new tab, a table or the Log already open (in any pane) becomes a fresh copy in that tab (a Log copy starts at its list); built, hand-tested 2026-12-17)*
  - [x] Layout saved per project (`panes/<project>.json`) and restored without items the INI no longer has
- [x] Pop a tab out into its own window (React: ↗ button or double-click a tab) — `hooks/useTabPopout.ts`, `PopOutWindow.tsx` *(GPUI: `workspace/popouts.rs`; the tab menu's Open in New Window, the ↗ on the active tab, or a double click; built 2026-12-21, hand-tested 2026-12-22)*
  - [ ] Pop-out header: Dock (returns the tab to the main window) and close; window title; loading/error states *(GPUI: the tab's icon and name, Burn, Dock; the window is titled "<tab> — LibreTune"; closing it closes the tab (⌘⇧T reopens it), asking first about work that ends with it; ⌘W and ⇧⌘W close the pop-out)*
  - [ ] All tab types can pop out *(React: console, loggers, port editor, datalog viewer show "Unsupported content type")* *(GPUI: all but a new tab)*
  - [ ] Live data and table/curve edits stay in sync both ways *(GPUI: the window draws the tab's own view, so there is one copy to keep in sync; live values reach popped tables, curves and dialogs)*
  - [ ] Burn and "open table" work from a pop-out *(React: events nobody listens to)* *(GPUI: Burn in its header; what a popped dialog opens goes to the main window)*
  - [ ] The Dashboard pops out without being duplicated *(React: duplicated)* *(GPUI: opening something that is popped out, the title bar's Dashboard too, brings its window forward)*
  - [ ] Window position and size remembered (`tauri-plugin-window-state`) *(GPUI: kept with the pane layout per project; popped tabs reopen in their windows at the next start; a docked tab's window place is kept for its next pop-out)*
- [x] AI assistant pop-out (460×720) with Dock, sharing the docked panel's chat *(React: separate, history-less AgentDock)* — `components/agent/AgentDock.tsx` *(GPUI: the header's ↗ moves the same chat into a 460 × 720 window whose title bar is the header, Dock in place of Hide; closing it hides the assistant; ⌘I and a table's Ask bring the window forward; popped and its place kept in the layout; built 2026-12-21, hand-tested 2026-12-22)*
- [x] Quit prompt (#425; React has none) — built ahead of M9 (`leaving.rs`), hand-tested 2026-12-17
  - [x] ⌘W closes the focused pane's tab (then the empty pane), never the window; Window › Close Window is ⇧⌘W
  - [x] Quit, Close Window and the close button ask when the tune isn't burned: Burn and Quit / Quit Without Burning / Cancel (Quit Anyway / Cancel with no ECU); a failed burn stays
  - [x] The same check on Close Project (M5)

## Decide: port or drop

Not reachable by users in React, saved but unused, or only documented.

- [ ] SettingsView tab (Demo Mode button, theme radio list, "Show help icons on all fields" `show_all_help_icons`). Only reachable by restoring a saved `settings` tab. Move `show_all_help_icons` into the Settings dialog — `components/SettingsView.tsx`
- [ ] Indicator panel settings: column count Auto/8–16 (`indicator_column_count`), fill empty cells (`indicator_fill_empty`), text fit Scale/Wrap (`indicator_text_fit`). Saved, never read; their `IndicatorRow` component is never imported — `components/dashboards/IndicatorRow.tsx`
- [ ] Heatmap custom colour stops (`update_heatmap_custom_stops`): no UI can pick or edit them — `utils/useHeatmapSettings.ts`
- [ ] Unit preferences for volume (L/gal) and fuel economy (L/100km, mpg): in the model, no UI — `contexts/useUnitPreferences.tsx`
- [ ] New Tune dialog (`new_tune`): mounted, never opened — `components/tuner-ui/dialogs/NewTuneDialog.tsx`
- [ ] Open Tune dialog: MSQ preview, INI match by signature, create a project from a tune — never imported — `components/dialogs/OpenTuneDialog.tsx`
- [ ] Performance fields dialog: vehicle specs, HP/torque, drag, 0-60, quarter mile — mounted, never opened — `components/dialogs/PerformanceFieldsDialog.tsx`
- [ ] Quick start guide (9 steps): never imported — `components/dialogs/QuickStartGuide.tsx`
- [ ] Action recorder (record/replay, `.ltaction` import/export, Lua insert): never imported; calls unregistered `validate_action_set`, `save_file_dialog`, `open_file_dialog` — `components/ActionRecorder.tsx`, `components/ActionManagement.ts`
- [ ] Tune annotations panel (notes with Info/Warning/Critical/Success/Todo tags; backend `*_annotation` commands): never imported — `components/tuner-ui/AnnotationsPanel.tsx`
- [ ] Apply predicted fills from tune health (`get_predicted_fills`; read-only in React)
- [ ] Tune health outside AutoTune (React shows it only in the AutoTune tab)
- [ ] Dyno overlay on VE tables (`get_dyno_table_overlay`, `detect_dyno_headers`; no UI); dyno AFR/boost columns; saving runs
- [ ] Export / import the whole tune as CSV (`export_tune_as_csv`, `import_tune_from_csv`; no UI)
- [ ] Sidebar leaves draggable onto the dashboard ("Drag to dashboard to create gauge"; leaves are menu targets, not channels)
- [ ] Shortcuts documented in `docs/src/reference/shortcuts.md` but not implemented in React: Ctrl+Shift+S Save As, Ctrl+Shift+C / Ctrl+Shift+D connect / disconnect, Ctrl+1–9 tab, Ctrl+W close tab, F11 full screen, Ctrl+D dashboard, Ctrl+L logging, F1 help, Ctrl+? shortcuts, Ctrl+Shift+V paste special, Delete clear cell, 3 toggle 3D, Enter confirm in dialogs
- [ ] Hotkey editor "Custom" category and scheme import (promised, missing) — `components/dialogs/HotkeyEditor.tsx`
- [ ] Debug hook `window.__libretune_debug()` (single realtime read, `debug_single_realtime_read`) — `App.tsx`
- [x] Dropped (decided 2026-12-12): Port editor tab (`std_port_edit` / `[PortEditor]`): function search, groups (Injectors/Ignition/Aux/Inputs), per-function pin dropdown, Required badge, unassigned-required warnings, pinout grid with legend, Reset, Save Configuration (`save_port_editor_assignments`), Cancel — `components/hardware/PortEditor.tsx` *(React: pins and functions are hardcoded, not from the INI)* *(GPUI: `std_port_edit` opens a note that pins are assigned in the ECU's own dialogs; the backend's port-editor store stays for the Tauri app until M10)*
- [x] Dropped (decided 2026-12-12, dashboard redesign): Legacy layout toggle (TS geometry; on automatically for `.dash`/`.gauge`) — `DashboardHeader.tsx`
- [x] Dropped (decided 2026-12-12, dashboard redesign): Dismissable compatibility banner for unsupported painters — `components/CompatibilityBar.tsx`
- [x] Dropped (decided 2026-12-12, dashboard redesign): Background colour, dither, embedded image (Stretch/Fit/Center/Tile); aspect from the gauges' bounding box — `components/DashboardCanvas.tsx`
- [x] Dropped (decided 2026-12-12, dashboard redesign): Fit-to-view scaling down to 0.78, then vertical scroll — `hooks/useDashboardScale.ts`
- [x] Dropped (decided 2026-12-12, dashboard redesign): Background ▸ Set Background Color, Set Dither Color
- [x] Dropped (decided 2026-12-12, dashboard redesign): Background ▸ Set Background Image…, Image Position Stretch / Tile / Center *(React: no handlers)*
- [x] Dropped (decided 2026-12-12, dashboard redesign): Antialiasing toggle *(React: no visible effect)*
- [x] Dropped (decided 2026-12-12, dashboard redesign): Asset manager: add PNG/GIF/TTF (several at once), thumbnail and size, edit id, delete — `AssetManager.tsx`
- [x] Dropped (decided 2026-12-12, dashboard redesign): Snap gauges to grid (`gauge_snap_to_grid`) *(React: saved, never read)*
- [x] Dropped (decided 2026-12-12, dashboard redesign): Free move, ignoring snap (`gauge_free_move`) *(React: never read)*
- [x] Dropped (decided 2026-12-12, dashboard redesign): Lock gauge positions (`gauge_lock`) *(React: never read)*
- [x] Dropped (decided 2026-12-12, dashboard redesign): Right-align gauge values (`gauge_right_align_values`)

## Appendix — backend commands

The Tauri commands registered in `src-tauri/src/lib.rs` (`invoke_handler`), 261 in all, grouped by the `src-tauri/src/commands/` module that defines them. Each one is a `Backend` method in `crates/libretune-backend`. **(unused)** means no file in `crates/libretune-app/src` names it (tests excluded); **(only in unreachable UI)** means only never-opened components name it. This list is for reference and is not ticked.

- **Connection**: `get_serial_ports`, `get_serial_ports_detailed`, `connect_to_ecu`, `sync_ecu_data`, `disconnect_ecu`, `get_connection_status`, `auto_load_last_ini` **(unused)**, `release_serial_port_blockers`, `get_build_info`
- **Adaptive timing**: `enable_adaptive_timing` **(unused)**, `disable_adaptive_timing` **(unused)**, `get_adaptive_timing_stats` **(unused)**
- **Realtime**: `get_realtime_data`, `debug_single_realtime_read`, `start_realtime_stream`, `stop_realtime_stream`
- **Demo**: `set_demo_mode`, `get_demo_mode`
- **Console / Lua**: `get_ecu_type`, `send_console_command`, `get_console_history`, `clear_console_history`, `run_lua_script` **(unused)**
- **SLCAN**: `slcan_start`, `slcan_stop`, `slcan_status`
- **INI loading / metadata**: `load_ini` **(unused)**, `get_available_inis` **(unused)**, `get_protocol_defaults`, `get_protocol_capabilities` **(unused)**, `get_ini_capabilities`, `get_ve_analyze_config`, `get_temperature_units_status`, `set_temperature_units`
- **INI menus and dialogs**: `get_menu_tree`, `get_searchable_index`, `get_dialog_definition`, `get_indicator_panel`, `get_readout_panel`, `get_help_topic`, `evaluate_expression`, `evaluate_string_expression`, `get_port_editor`, `get_port_editor_assignments`, `save_port_editor_assignments`
- **INI meta**: `get_tables`, `get_curves` **(unused)**, `get_gauge_configs`, `get_gauge_config`, `get_frontpage` **(unused; used by GPUI M0)**, `list_tunable_tables`, `list_trim_tables`
- **Channels**: `get_available_channels`, `get_output_channel_status`, `get_status_bar_defaults`
- **Constants**: `get_constant`, `get_constant_value`, `get_constant_string_value`, `get_all_constant_values`, `update_constant`, `update_constant_array` **(unused)**, `update_constant_string`
- **Tables and curves**: `get_table_data`, `get_table_info`, `update_table_data`, `get_curve_data`, `update_curve_data`, `export_table_to_file`, `import_table_from_file`, `compare_tables`, `generate_table_values`
- **Table ops**: `rebin_table`, `resize_table_size`, `smooth_table`, `interpolate_cells`, `interpolate_linear`, `add_offset`, `fill_region`, `scale_cells`, `set_cells_equal`
- **Tune files**: `get_tune_info`, `new_tune` **(only in unreachable UI)**, `save_tune`, `save_tune_as`, `load_tune`, `list_tune_files`, `burn_to_ecu`, `execute_controller_command`, `check_pin_conflicts`, `reset_tune_to_defaults`, `export_tune_as_csv` **(unused)**, `import_tune_from_csv` **(unused)**, `get_msq_info` **(only in unreachable UI)**
- **Tune sync / mismatch**: `use_project_tune`, `use_ecu_tune`, `mark_tune_modified` **(unused)**, `write_project_tune_to_ecu` **(unused)**, `save_tune_to_project` **(unused)**, `get_tune_mismatch_dialog_index`, `get_tune_mismatch_dialog_view`
- **Tune cache**: `get_tune_cache_status` **(unused)**, `load_all_pages` **(unused)**
- **Migration / audit**: `get_migration_report`, `clear_migration_report`, `get_tune_ini_metadata` **(unused)**, `get_tune_constant_manifest` **(unused)**, `get_load_audit`
- **Tune compare**: `compare_tune_files`, `merge_from_tune`
- **Tune health**: `get_tune_health_report`, `get_tune_anomalies`, `get_predicted_fills`, `get_dyno_table_overlay` **(unused)**
- **Annotations**: `set_annotation`, `get_annotation` **(unused)**, `get_table_annotations`, `delete_annotation`, `get_all_annotations` (all **only in unreachable UI**: AnnotationsPanel)
- **AutoTune**: `start_autotune`, `stop_autotune`, `get_autotune_status`, `get_autotune_recommendations`, `get_autotune_heatmap`, `send_autotune_recommendations`, `burn_autotune_recommendations` **(unused)**, `lock_autotune_cells`, `unlock_autotune_cells`, `preflight_autotune`, `save_delay_model` **(unused)**, `get_declared_analyze_filters`, `build_autotune_proposal` **(unused)**, `save_autotune_proposal` **(unused)**
- **AFR delay test**: `run_afr_delay_test`, `abort_afr_delay_test`, `get_afr_delay_table`, `clear_afr_delay_samples`
- **Data logging**: `start_logging`, `stop_logging`, `get_logging_status`, `get_log_entries`, `clear_log`, `save_log`, `load_log_file`, `read_text_file` **(unused)**, `write_text_file`
- **Log analysis**: `analyse_log`, `analyse_log_file`, `analyse_datalog`
- **Diagnostic loggers**: `start_tooth_capture`, `stop_tooth_capture`, `list_diagnostic_loggers`
- **File IO**: `read_file_contents`, `write_file_contents`
- **Dyno**: `load_dyno_run`, `detect_dyno_headers` **(unused)**, `compare_dyno_runs`
- **Math channels**: `get_math_channels`, `set_math_channel`, `delete_math_channel`, `validate_math_expression` **(unused)**, `check_math_expression`, `preview_math_expression`
- **Dashboards**: `get_dash_file`, `save_dash_file`, `validate_dashboard`, `create_new_dashboard`, `rename_dashboard`, `duplicate_dashboard`, `export_dashboard`, `delete_dashboard`, `list_available_dashes`, `check_dash_conflict`, `import_dash_file`, `get_dashboard_templates` **(unused)**, `reset_dashboards_to_defaults` **(unused)**
- **Sensor calibration**: `get_temperature_calibration_bins` **(unused)**, `list_calibration_presets`, `preview_afr_calibration`, `build_thermistor_curve`, `write_temperature_calibration`, `write_afr_calibration`, `get_tps_calibration_info`, `write_tps_calibration`
- **Firmware**: `get_firmware_flasher_info`, `get_firmware_update_guidance`, `suggest_firmware_companion`, `update_ecu_firmware`, `recover_ecu_firmware_dfu`
- **Projects**: `get_projects_path` **(unused)**, `list_projects`, `create_project`, `open_project`, `close_project`, `get_current_project`, `update_project_connection`, `update_project_auto_connect`, `delete_project`, `update_project_ini`, `find_matching_inis`
- **Restore points**: `create_restore_point`, `list_restore_points`, `load_restore_point`, `delete_restore_point`
- **TS import**: `preview_tunerstudio_import`, `import_tunerstudio_project`
- **Git**: `git_init_project`, `git_has_repo`, `git_commit`, `git_history`, `git_diff`, `git_checkout`, `git_list_branches`, `git_create_branch`, `git_switch_branch`, `git_current_branch`, `git_has_changes` **(unused)**
- **Base map**: `generate_base_map`, `apply_base_map`
- **INI repository**: `init_ini_repository`, `list_repository_inis`, `import_ini`, `scan_for_inis` **(unused)**, `remove_ini`
- **Online INI**: `check_internet_connectivity`, `search_online_inis`, `refresh_online_inis`, `refresh_online_inis_if_stale`, `download_ini`
- **AI assistant**: `agent_status`, `agent_send_message`, `agent_apply_proposals`, `agent_stop`, `agent_list_chats`, `agent_load_chat`, `agent_save_chat`, `agent_delete_chat`, `chatgpt_status`, `chatgpt_sign_in`, `chatgpt_select_account`, `chatgpt_sign_out`, `chatgpt_models`
- **MCP**: `mcp_status`, `mcp_set_enabled`, `mcp_set_port`, `mcp_get_token`, `mcp_regenerate_token`
- **Settings**: `get_settings`, `update_setting`, `update_settings`, `detect_ts_include_dirs`, `update_heatmap_custom_stops`, `get_hotkey_bindings`, `save_hotkey_bindings`, `is_onboarding_completed`, `mark_onboarding_completed`
- **WASM plugins**: `load_wasm_plugin`, `unload_wasm_plugin`, `list_wasm_plugins`, `execute_wasm_plugin`, `get_wasm_plugin_info` **(unused)**
- **Webview only (drop)**: `log_webview_message`

Called by React but **not registered** (the call always fails): `get_gauge_categories` (`components/dashboards/GaugeContextMenu.tsx`), `validate_action_set`, `save_file_dialog`, `open_file_dialog` (`components/ActionRecorder.tsx`, never mounted).
