# Waiting for the hand test

Everything built on the gpui branch that hasn't been tried by hand yet, in
one place. Each item is built and has passed its tests and a screenshot;
its parity row (`parity.md`) is ticked only once it's been tried here.
Build: `cargo build --release -p libretune-gpui`. Tick an item, or note what
was wrong under it, and it moves out of this list.

Items marked **FOME** need a FOME board connected; the rest work on the demo
ECU unless they say otherwise.

## Console and Lua (M8, 2026-12-19 – 2026-12-21)

- [ ] **ECU console** (FOME) — Tools › ECU Console. Run `help`, Tab-complete
  a command, ↑ ↓ through earlier ones, try `resetconfig` (it should ask
  first), Save… the transcript. Look for: the Commands panel grouped and
  searchable; error replies in warn colour; the transcript back after a
  restart.
- [ ] **Lua editor** (FOME) — Tools › ECU Lua Editor. Read from ECU, change a
  line, see "Changed here", Send to ECU; break a line on purpose and Send.
  Look for: the Output pane showing what the ECU prints; the error line
  marked.
- [ ] **Lua editor help** — type a misspelt function and `tostring(` .
  Look for: completion (Tab), hover cards, the underline, the signature.
- [ ] **Lua reference panel** — search "Timer"; hide and resize the panel.
- [ ] **The assistant writes Lua** (FOME, Config tier) — with the Lua tab in
  front, ask for a script. Look for: Accept / Reject in the editor; nothing
  runs until Send to ECU.

## AI assistant (M8, 2026-12-20)

- [ ] **Settings › AI Assistant** — the risk acknowledgement before Enable;
  set up a local Ollama, then a cloud key; switch the capability tier.
  Look for: the key never shown in full (it's in the keychain); the
  ChatGPT plan's accounts, Reconnect and Sign out.
- [ ] **Assistant panel** — ⌘I or the sparkles. Ask about the VE table, Stop
  mid-answer, start a New chat, reopen an old one from history, resize and
  hide the column. Look for: "reading X…" steps live; the token count under
  the composer; chats back after a restart.
- [ ] **Review of proposals** — get a proposal, accept some, reject some,
  Apply, then Undo. Look for: old → new per cell, risk tags, drift warnings;
  nothing burned; the proposed cells outlined on the open table, rejected
  ones struck through.
- [ ] **MCP server** — switch it on, change the port, Show / Regenerate the
  token, connect an MCP client with the copied command.

## Tools (M8, 2026-12-21)

- [ ] **Math channels** — Tools › Math Channels…. New channel, type a
  formula with a misspelt name, use completion, Save, rename it, Export /
  Import, Delete. Look for: the unknown name underlined; the live value and
  its 30 s graph; "Used in" listing a dashboard gauge that uses it; the new
  channel offered in dashboards and the log.
- [ ] **Plugins** — Tools › Plugins…. Add a `.wasm` file, tick one
  permission, Run, Remove. Look for: only the ticked permission listed;
  settings a plugin writes show as unburned.
- [ ] **Dyno** — Tools › Dyno Data…. Add two exports of the same car (CSV,
  TXT or TSV), click one, Compare the other, switch Power / Torque and
  kW · Nm, restart. Look for: peaks at the right RPM; the change's sign
  matching the curves; the runs back after a restart.
- [ ] **User manual** — Help › User Manual. Search "wideband", open a
  result, follow a link to another page and one to a heading, Back, Home,
  Previous / Next, hide and resize the contents. Look for:
  "On this page" following the scroll; web links opening the browser; the
  same page and place after a restart.
- [ ] **Firmware** (a board you're happy to re-flash) — Tools › Update
  ECU Firmware…: choose a `.hex`, check the tools list, Write firmware;
  try Recovery with the board in DFU mode; Tools › Enter DFU Mode…. Look
  for: the write button saying what's missing until it's ready; the log
  streaming; the reconnect afterwards (8 s, up to 10 tries).

- [ ] **Language** — Settings › Language: Português, then
  Magyar, then English. Look for: the menus, the top bar and the status
  bar change at once; nothing cut off; the choice kept after a restart.

- [ ] **Table Compare** — Tools › Table Compare: pick two tables of the
  same size, Swap. Look for: B offers only same-size tables; cells
  coloured where they differ; the picks kept after a restart.
- [ ] **Tune File Diff** — Tools › Tune File Diff…: choose a second tune
  for B, try the filters, search and sort; tick a few and Take them.
  Look for: they leave the list and the tables show them; Undo puts them
  back; with an ECU connected, the Write and Burn offer.

- [ ] **About** — Help › About LibreTune, then Check now; also Tools ›
  Check for Updates…. Look for: the version and build; GitHub and
  Documentation open the browser; the check answers (or, with Wi-Fi off,
  says it couldn't). At start, a toast only if a newer version exists.

## Workspace (M9, from 2026-12-21)

- [ ] **Find anything (⌘K)** — press ⌘K (or click the title bar's search),
  type "idle tar", move with ↑↓, Enter on a field; again with ⌘Enter on a
  table; Tab to narrow to one group; ">" then a command's name; Enter on a
  live channel. Look for: the dialog opens scrolled to the field and it
  lights briefly; the table opens in a pane on the right; the command runs
  where you were; the channel goes into the status bar (Enter again takes
  it out); what you picked comes first next time, also after a restart.
- [ ] **Tabs in their own windows** — pop the Dashboard out (↗ on its
  tab), a table (double-click its tab) and a dialog (tab menu › Open in
  New Window). Edit the table in its window, burn from its header, press
  the title bar's Dashboard. Quit with them open and start again; Dock
  one; close another with its red button, then ⌘⇧T. Look for: live values
  everywhere; the Dashboard's window coming forward (not a second one);
  the windows back where they were; Dock puts the tab last in the focused
  pane; a closed one reopens as a tab.
- [ ] **The assistant in its own window** — the assistant's ↗; chat in
  it, drag it by its header, quit and start again, then Dock. Also ⌘I and
  a table's Ask while it's out; close it with its red button. Look for:
  the same chat as the side panel; it comes back where it was; ⌘I and Ask
  bring it forward; closing hides it (⌘I shows it docked).
- [ ] **Sidebar search finds fields** — "/" then a word that's only a
  field's name (e.g. "dwell"), Enter. Look for: the dialog opens at that
  field, lit.

## Guidance (M10, from 2026-12-22)

- [ ] **Start Here** — Help › Start Here with nothing open (the welcome),
  then Try the Demo. Click steps in the list, skip one and take it up
  again, record a short log, press the status bar's "Next: …". Then open a
  project of your own. Look for: the log's step ticks a few seconds after
  Stop; the tab opens by itself once per project and not again; unticking
  the box under the list hides the status bar's item; the step you were on
  is there after a restart; in a narrow pane the step is above the list.
- [ ] **Sensor check** — Start Here › Check the sensors, with an ECU,
  ignition on, engine off. Look for: readings in your units; each verdict
  fits; press the throttle once and its row turns to a tick; Settings on a
  wrong one searches for its settings; Looks Right ticks the step.
- [ ] **Tour and Show me where** — Start Here › Tour the window (or
  Help › Tour of the Window): Next, Back, → ← and Esc; resize the window
  while a card is up; hide the sidebar first once. Then Show me where on
  the log step: press Log itself, then Start. Also press "Not connected"
  in the status bar. Look for: the ring on the control; the control works
  through the dimmed window and moves the hints on; the tour's controls
  can be tried without ending it; Connect… opens from the status bar.
- [ ] **Find my ECU** — in a project, disconnected: Start Here › Connect
  (or ECU › Connect… › Find My ECU…) with the ECU unplugged, then plug it
  in. Connect, then Check the Sensors. Again with other tuning software
  holding the port; with a project for another firmware; and with a board
  that has none. Look for: the port and its speed found by themselves; the
  rail moving on through matching and reading; a held port says so and its
  help opens; Bluetooth ports are only asked when pressed; nothing connects
  by itself behind the dialog.
- [ ] **The manual's own pages** — Help › User Manual: read Your First
  Project, Tables and Reviewing the Changes with the app beside them;
  rebind a key, then Help › Keyboard Shortcuts. Look for: anything the
  text names that isn't on screen, or that works differently; your own key
  in the list; pictures sharp.

## Themes (M11, from 2026-12-22)

- [ ] **Ten themes** — Settings › Appearance: pick each card, in Night and in
  Day, with a table, the dashboard, a log and AutoTune open in turn. Try an
  accent of your own on Carbon. Look for: anything hard to read; switches,
  sliders and pressed buttons (Follow) clear in Carbon and Contrast; Ember
  in a dark car and Contrast in the sun; the theme still there after a
  restart.

## The packaged app (M11, from 2026-12-22)

- [ ] **The Mac app** — `scripts/package.sh`, open the `.dmg` from `dist/`,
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
- [ ] **The new logo and icon** — the Mac app above, and Settings › About.
  Look for: the icon on its dark tile in the Dock, Finder, ⌘Tab and the
  `.dmg`, no grey box around it; the logo without a background in About, in a
  dark and a light theme. On Windows and Linux (other testers): no background
  in the taskbar, the Start menu and the installer.
- [ ] **Sign in with ChatGPT** — Settings › AI Assistant, ChatGPT plan,
  Continue. It never opened the browser before 2026-12-22. Look for: the
  sign-in page opening, and the account listed after it.
- [ ] **Windows and Linux** (for other testers; ask in the PR) — install and open it on each (Ubuntu 22.04 with a
  real graphics card too); the title-bar menus, a changed shortcut or language
  showing in them, the narrowest window, a serial connection, file dialogs. Look for: one LibreTune where the Tauri app
  was installed before.
- [ ] **Install and restart** — needs a signed release, or a build with a test
  feed (CONTRIBUTING.md, Release Builds). Change a value first. Look for: the
  question about unburned changes; the new version running with everything as
  it was.

## Hardware

- [ ] **CAN bus on a real SLCAN adapter** (from about 2026-12-31) — the CAN
  bus tab with an adapter plugged in: connect, see frames, filter.
