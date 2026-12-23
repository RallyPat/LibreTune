---
name: launch-libretune
description: 'Launch the LibreTune desktop app for manual testing. Use for: running the app, testing UI changes, testing with the demo ECU without hardware, or keeping a test run away from the user\'s own projects and settings.'
argument-hint: '[demo|scratch|release]'
user-invocable: true
---

# Launch LibreTune for testing

Run everything from the repository root. The command blocks until the window
closes, so start it in the background.

| For | Command |
|---|---|
| A quick look at a change | `cargo run -p libretune-gpui` |
| Speed, smoothness, a user's hand test | `cargo run --release -p libretune-gpui` |

The first build takes several minutes, later ones seconds. Compile errors show in
the terminal, not in a window.

## Keep out of the user's data

The app uses the user's real projects, settings and keychain. For your own runs,
point a **debug** build at a scratch folder; it then keeps the assistant's API key
in memory too:

```bash
LIBRETUNE_DEBUG_DATA=/some/scratch/folder cargo run -p libretune-gpui
```

Release builds ignore every `LIBRETUNE_DEBUG_*` variable. Never delete the user's
app data or project folder, and stop only a copy you started, by its process id.

## Without an ECU

**Demo ECU** on the welcome screen opens a simulated engine (an epicEFI
definition, about 850 rpm with throttle blips), so tables, the dashboard, logging
and AutoTune all have live data.

In debug builds, for screenshots or to land on a page:

- `LIBRETUNE_DEBUG_START=demo` (or `welcome`, `last`, or a project folder)
- `LIBRETUNE_DEBUG_OPEN=<page>`: a menu item, table or `Settings:Appearance`,
  `Manual:<page>`, `About`, `Palette:<query>`, … (the list is in
  `crates/libretune-gpui/src/workspace/debug.rs`)
- `LIBRETUNE_APPEARANCE=night|day`, `LIBRETUNE_LANG=pt-BR`

## When it doesn't start

- Nothing appears: read the terminal, a compile error stops the launch.
- On Linux, a missing library or graphics driver: run `scripts/setup-dev.sh`; the
  app needs Vulkan or OpenGL.
- It closed by itself: the next start shows the crash report.
