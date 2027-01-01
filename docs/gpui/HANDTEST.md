# Hand tests

What to try by hand on the gpui branch. Ticked items were tried on a Mac by
2026-12-22; what's open needs a board, another system or a release. Trying a
ticked one again, on your own ECU, is welcome.
Build: `cargo build --release -p libretune-gpui`.

Items marked **FOME** need a FOME board connected; the rest work on the demo
ECU unless they say otherwise.

## Console and Lua (M8, 2026-12-19 – 2026-12-21)

- [x] **ECU console** (FOME) — Tools › ECU Console. Run `help`, Tab-complete
  a command, ↑ ↓ through earlier ones, try `resetconfig` (it should ask
  first), Save… the transcript. Look for: the Commands panel grouped and
  searchable; error replies in warn colour; the transcript back after a
  restart.
- [x] **Lua editor** (FOME) — Tools › ECU Lua Editor. Read from ECU, change a
  line, see "Changed here", Send to ECU; break a line on purpose and Send.
  Look for: the Output pane showing what the ECU prints; the error line
  marked.
- [x] **Lua editor help** — type a misspelt function and `tostring(` .
  Look for: completion (Tab), hover cards, the underline, the signature.
- [x] **Lua reference panel** — search "Timer"; hide and resize the panel.
- [ ] **Lua functions of your version** — open the Lua tab with a FOME project
  whose definition names a build (the note under the reference should say "Read
  from FOME's source of …"), then with a rusEFI and an epicEFI one (epicEFI's
  may take 15 seconds). Type `hasS` in each. Look for: FOME's takes a name,
  the others an index; no underline on a function the ECU has.
- [ ] **Another app writes Lua** (MCP, FOME or the demo, Config tier) — connect
  Claude Code with the copied command, open another tab, and ask it to read the
  ECU's Lua context and propose a small script. Look for: a "Review" note that
  doesn't take the view away; the script in green in the Lua tab; Reject puts
  the old text back; on "Read only" it says it isn't allowed.
- [x] **The assistant writes Lua** (FOME, Config tier) — with the Lua tab in
  front, ask for a script. Look for: Accept / Reject in the editor; nothing
  runs until Send to ECU.

## AI assistant (M8, 2026-12-20)

- [x] **Settings › AI Assistant** — the risk acknowledgement before Enable;
  set up a local Ollama, then a cloud key; switch the capability tier.
  Look for: the key never shown in full (it's in the keychain); the
  ChatGPT plan's accounts, Reconnect and Sign out.
- [x] **Assistant panel** — ⌘I or the sparkles. Ask about the VE table, Stop
  mid-answer, start a New chat, reopen an old one from history, resize and
  hide the column. Look for: "reading X…" steps live; the token count under
  the composer; chats back after a restart.
- [x] **Review of proposals** — get a proposal, accept some, reject some,
  Apply, then Undo. Look for: old → new per cell, risk tags, drift warnings;
  nothing burned; the proposed cells outlined on the open table, rejected
  ones struck through.
- [x] **MCP server** — switch it on, change the port, Show / Regenerate the
  token, connect an MCP client with the copied command.

## Tools (M8, 2026-12-21)

- [x] **Math channels** — Tools › Math Channels…. New channel, type a
  formula with a misspelt name, use completion, Save, rename it, Export /
  Import, Delete. Look for: the unknown name underlined; the live value and
  its 30 s graph; "Used in" listing a dashboard gauge that uses it; the new
  channel offered in dashboards and the log.
- [x] **Plugins** — Tools › Plugins…. Add a `.wasm` file, tick one
  permission, Run, Remove. Look for: only the ticked permission listed;
  settings a plugin writes show as unburned.
- [x] **Dyno** — Tools › Dyno Data…. Add two exports of the same car (CSV,
  TXT or TSV), click one, Compare the other, switch Power / Torque and
  kW · Nm, restart. Look for: peaks at the right RPM; the change's sign
  matching the curves; the runs back after a restart.
- [x] **User manual** — Help › User Manual. Search "wideband", open a
  result, follow a link to another page and one to a heading, Back, Home,
  Previous / Next, hide and resize the contents. Look for:
  "On this page" following the scroll; web links opening the browser; the
  same page and place after a restart.
- [ ] **Firmware** (the page was tried, a real write not yet; a board you're happy to re-flash) — Tools › Update
  ECU Firmware…: choose a `.hex`, check the tools list, Write firmware;
  try Recovery with the board in DFU mode; Tools › Enter DFU Mode…. Look
  for: the write button saying what's missing until it's ready; the log
  streaming; the reconnect afterwards (8 s, up to 10 tries).
- [ ] **A raw `.bin` over USB (DFU)** (same board) — choose the release's
  `fome.bin` or `rusefi.bin`, Write firmware. Look for: the note that it
  holds the bootloader and the application; 0x08000000 in the log; the
  ECU starting afterwards.

- [x] **Language** — Settings › Language: Português, then
  Magyar, then English. Look for: the menus, the top bar and the status
  bar change at once; nothing cut off; the choice kept after a restart.

- [x] **Table Compare** — Tools › Table Compare: pick two tables of the
  same size, Swap. Look for: B offers only same-size tables; cells
  coloured where they differ; the picks kept after a restart.
- [x] **Tune File Diff** — Tools › Tune File Diff…: choose a second tune
  for B, try the filters, search and sort; tick a few and Take them.
  Look for: they leave the list and the tables show them; Undo puts them
  back; with an ECU connected, the Write and Burn offer.

- [x] **About** — Help › About LibreTune, then Check now; also Tools ›
  Check for Updates…. Look for: the version and build; GitHub and
  Documentation open the browser; the check answers (or, with Wi-Fi off,
  says it couldn't). At start, a bar only if a newer version exists.

## Workspace (M9, from 2026-12-21)

- [x] **⌘P finds anything too** — press ⌘P, and again; then ⌘P while typing in
  a table and in the Lua editor. Look for: the same search as ⌘K, opening and
  closing; the title bar and View menu still showing ⌘K.
- [x] **Find anything (⌘K)** — press ⌘K (or click the title bar's search),
  type "idle tar", move with ↑↓, Enter on a field; again with ⌘Enter on a
  table; Tab to narrow to one group; ">" then a command's name; Enter on a
  live channel. Look for: the dialog opens scrolled to the field and it
  lights briefly; the table opens in a pane on the right; the command runs
  where you were; the channel goes into the status bar (Enter again takes
  it out); what you picked comes first next time, also after a restart.
- [x] **Tabs in their own windows** — pop the Dashboard out (↗ on its
  tab), a table (double-click its tab) and a dialog (tab menu › Open in
  New Window). Edit the table in its window, burn from its header, press
  the title bar's Dashboard. Quit with them open and start again; Dock
  one; close another with its red button, then ⌘⇧T. Look for: live values
  everywhere; the Dashboard's window coming forward (not a second one);
  the windows back where they were; Dock puts the tab last in the focused
  pane; a closed one reopens as a tab.
- [x] **The assistant in its own window** — the assistant's ↗; chat in
  it, drag it by its header, quit and start again, then Dock. Also ⌘I and
  a table's Ask while it's out; close it with its red button. Look for:
  the same chat as the side panel; it comes back where it was; ⌘I and Ask
  bring it forward; closing hides it (⌘I shows it docked).
- [x] **Sidebar search finds fields** — "/" then a word that's only a
  field's name (e.g. "dwell"), Enter. Look for: the dialog opens at that
  field, lit.

## Guidance (M10, from 2026-12-22)

- [x] **Start Here** — Help › Start Here with nothing open (the welcome),
  then Try the Demo. Click steps in the list, skip one and take it up
  again, record a short log, press the status bar's "Next: …". Then open a
  project of your own. Look for: the log's step ticks a few seconds after
  Stop; the tab opens by itself once per project and not again; unticking
  the box under the list hides the status bar's item; the step you were on
  is there after a restart; in a narrow pane the step is above the list.
- [x] **Sensor check** — Start Here › Check the sensors, with an ECU,
  ignition on, engine off. Look for: readings in your units; each verdict
  fits; press the throttle once and its row turns to a tick; Settings on a
  wrong one searches for its settings; Looks Right ticks the step.
- [x] **Tour and Show me where** — Start Here › Tour the window (or
  Help › Tour of the Window): Next, Back, → ← and Esc; resize the window
  while a card is up; hide the sidebar first once. Then Show me where on
  the log step: press Log itself, then Start. Also press "Not connected"
  in the status bar. Look for: the ring on the control; the control works
  through the dimmed window and moves the hints on; the tour's controls
  can be tried without ending it; Connect… opens from the status bar.
- [x] **Find my ECU** — in a project, disconnected: Start Here › Connect
  (or ECU › Connect… › Find My ECU…) with the ECU unplugged, then plug it
  in. Connect, then Check the Sensors. Again with other tuning software
  holding the port; with a project for another firmware; and with a board
  that has none. Look for: the port and its speed found by themselves; the
  rail moving on through matching and reading; a held port says so and its
  help opens; Bluetooth ports are only asked when pressed; nothing connects
  by itself behind the dialog.
- [ ] **Linux: a refused port** (for testers on Linux) — as a user outside
  the port's group (`ls -l /dev/ttyACM0` shows it), use Find My ECU…, then
  Connect. Run the command it shows, try again, then log out and in and try
  once more. Look for: the group and the command fit your system; before the
  new login it says to log in again; after it, it connects.
- [x] **The manual's own pages** — Help › User Manual: read Your First
  Project, Tables and Reviewing the Changes with the app beside them;
  rebind a key, then Help › Keyboard Shortcuts. Look for: anything the
  text names that isn't on screen, or that works differently; your own key
  in the list; pictures sharp.

## Themes (M11, from 2026-12-22)

- [x] **Ten themes** — Settings › Appearance: pick each card, in Night and in
  Day, with a table, the dashboard, a log and AutoTune open in turn. Try an
  accent of your own on Carbon. Look for: anything hard to read; switches,
  sliders and pressed buttons (Follow) clear in Carbon and Contrast; Ember
  in a dark car and Contrast in the sun; the theme still there after a
  restart.

## From the PR's review (2026-12-23)

- [ ] **Gauges, lights and graphs in dialogs** — on the demo, Fuel › Long term
  fuel trims, then narrow the window; with a rusEFI, FOME or epicEFI ECU, a
  page with a live graph. Look for: the gauges following the ECU; whole words
  on the lights; no value drawn over another.
- [ ] **3D in a dialog** — Fuel › VE Table, press 3D. Look for: drag turning
  it; the wheel scrolling the page, and zooming with ⌘ (Ctrl) held; the 3D
  view still there after a restart.
- [ ] **Pages that use the width** — Setup › Trigger, Fuel › Long term fuel
  trims and Vehicle Information on the demo; a General Purpose PWM page and a
  user table on a real project. Make the window wide, then narrow. Look for:
  the settings beside their table on one screen; columns of about one height;
  a small page staying together in the middle; one column when it's narrow;
  a search (⌘K) for a setting still scrolling to it and lighting it.
- [ ] **Whole tables on screen** — open the VE table in a big window, in its
  page and as a tab, then make the window small. Look for: all rows at once
  when they fit; the usual size and scrolling when they don't; typing, the
  selection and the live cell still in the right place.
- [ ] **Flip a table** — VE table, ⋯ › Put the First Bin at the Bottom, then
  back. Look for: low load at the bottom, the arrows still going the way they
  point; other tables flipped too; no such row in 3D.
- [ ] **Table colours** — Settings › Appearance › Table colours: switch between
  Calm and Vivid with the VE table open, in Grid and 3D, night and day. Look
  for: Calm exactly as before; Vivid's numbers, selection and live trail easy
  to see; the choice kept after a restart.
- [ ] **One row per pin** — with a rusEFI ECU, its input/output page. Look
  for: name, pin and Test on one row; the warning naming the pin before a
  test is sent; the power icon explained by the page's top right corner.

## The packaged app (M11, from 2026-12-22)

- [x] **The Mac app** — `scripts/package.sh`, open the `.dmg` from `dist/`,
  drag LibreTune to Applications, start it. Look for: the icon in the Dock and
  Finder; the version in Settings › About; the Demo ECU opening; a plugin
  running (macOS used to end the signed app there); the manual's
  Open in browser (its pages are only on the web once this is merged).
- [ ] **Updating from 0.1.2** — on a computer with 0.1.2 and real projects:
  back up `Documents/LibreTuneProjects` and the `com.libretune.app` folder in
  the app data folder first, then install this version over it. Look for: the
  last project and its tune, your dashboards, settings and definitions; an old
  restore point (`restorePoints` in the project) opening through Load Tune…; the assistant's key still there (macOS may ask
  once to let the new app read it); no offer to "update" to 0.1.2.
- [x] **The new logo and icon** — the Mac app above, and Settings › About.
  Look for: the icon on its dark tile in the Dock, Finder, ⌘Tab and the
  `.dmg`, no grey box around it; the logo without a background in About, in a
  dark and a light theme. On Windows and Linux (other testers): no background
  in the taskbar, the Start menu and the installer.
- [x] **Sign in with ChatGPT** — Settings › AI Assistant, ChatGPT plan,
  Continue. It never opened the browser before 2026-12-22. Look for: the
  sign-in page opening, and the account listed after it.
- [ ] **Windows and Linux** (for other testers; ask in the PR) — install and open it on each (Ubuntu 22.04 with a
  real graphics card too); the app's icon in the taskbar and the installer, the title-bar menus, a changed shortcut or language
  showing in them, the narrowest window, a serial connection, file dialogs. Look for: one LibreTune where the Tauri app
  was installed before.
- [ ] **Update and restart** — needs a signed newer version, or a build with a
  test feed (CONTRIBUTING.md, Release Builds). First Later: the bar goes and
  "Update available" in the status bar brings it back. Then change a value
  and update. Look for: the
  question about unburned changes; the new version running with everything as
  it was.
- [ ] **Install updates automatically** — the same, with the setting on
  (Settings › About). Look for: the bar saying it is downloaded; nothing
  restarting by itself; after quitting and opening again, the new version.
- [ ] **Updating on Windows and Linux** (for other testers) — both ways, with
  the portable `.exe`, the setup `.exe` and the AppImage. Look for: the new
  version in the same place; after quitting, the setup `.exe` doesn't open the
  app again; `LibreTune….old` beside the portable `.exe` gone after the next
  start.

## Fixes before 1.0 (2026-12-28)

Tests against the simulated ECU cover these; what's here needs a real ECU, a
real engine or an account.

- [ ] **First burn after connecting** — connect, change one value, Burn. Look
  for: "Burned" only after the ECU answered; how long it takes, above all on a
  Speeduino (it writes every page the first time); a second burn right after.
- [ ] **Unburned changes after a reconnect** — change a value, don't burn,
  disconnect, connect again without turning the ECU off. Look for: "Not
  burned" coming back, and Burn keeping the value over a power cycle.
- [ ] **A cable pulled during an edit** — pull it, change a cell, plug it in,
  change another. Look for: the message about the first; both in the ECU after.
- [ ] **Decide Later** — connect with a changed offline tune, pick Decide
  Later, then edit and burn. Look for: both refused with the reason; "Different
  tune" in the status bar opening the question again.
- [ ] **Base map on a connected ECU** — Tools › Generate Base Map…, then Undo.
  Look for: the ECU following both.
- [ ] **Test buttons** — press an output's Test, then edit a value and read
  live data. Look for: gauges staying right.
- [ ] **One project in two copies** — open it in a second copy of LibreTune,
  on Windows and Linux too. Look for: "already open in another copy".
- [ ] **A tune that can't be saved** — make `CurrentTune.msq` read-only, change
  a value, quit. Look for: the question; Cancel keeping everything.
- [ ] **A new firmware version on an old project** — connect after an update,
  take the new definition. Look for: the report of what reads differently;
  values in the right settings.
- [ ] **AutoTune on E85 or flex fuel** — a wideband in petrol AFR. Look for:
  lean cells proposed richer.
- [ ] **AutoTune with Alpha-N** — Look for: samples landing in the row of the
  throttle position.
- [ ] **AutoTune with two tables** — with different axes. Look for: proposals
  that fit each table's own cells.
- [ ] **Recording at 50 and 100 Hz** — Settings › Data logging, record a
  minute over USB and over Bluetooth. Look for: the rate the link reaches, no
  holes.
- [ ] **The assistant with a key** — OpenAI, Anthropic and Google, each: ask
  about the VE table and for a small change. Look for: an answer after "Read
  VE Table"; cells listed one by one.
- [ ] **The assistant's key on Linux** — enter it, restart the computer. Look
  for: the key still there.
- [ ] **Log files** — Help › Show Log Files on Windows and Linux. Look for: the
  folder opening; no home folder name inside.
- [ ] **Firmware checks** — with the flashing tests: pick a file of another
  board, and try with the engine running. Look for: both refused, the ECU
  still running.

## Hardware

- [ ] **CAN bus on a real SLCAN adapter** (from about 2026-12-31) — the CAN
  bus tab with an adapter plugged in: connect, see frames, filter.
