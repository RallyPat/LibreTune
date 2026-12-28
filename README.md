<div align="center">

<img src="branding/libretune-logo.svg" alt="The LibreTune logo" width="128" height="128">

# LibreTune

**Modern, open-source ECU tuning software**

[![License: GPL v3](https://img.shields.io/badge/License-GPL_v3-blue.svg)](https://www.gnu.org/licenses/gpl-3.0)
[![CI](https://github.com/RallyPat/LibreTune/actions/workflows/ci.yml/badge.svg)](https://github.com/RallyPat/LibreTune/actions/workflows/ci.yml)
[![Nightly](https://img.shields.io/badge/download-nightly-blue)](https://github.com/RallyPat/LibreTune/releases/tag/nightly)

[![](https://dcbadge.limes.pink/api/server/5X7tFUfqCr)](https://discord.gg/5X7tFUfqCr)

<picture>
  <source media="(prefers-color-scheme: light)" srcset="docs/screenshots/split-light.png">
  <img src="docs/screenshots/split-dark.png" alt="LibreTune: the live dashboard beside the VE table, with the engine's trail across the cells">
</picture>

</div>

LibreTune tunes Speeduino, rusEFI, epicEFI, and other INI-compatible aftermarket engine control units. Written in Rust, with a native desktop UI drawn on the graphics card (GPUI): no browser inside.

> ⚠️ **Pre-release software.** LibreTune is under active development and has not shipped a stable release yet. The [nightly build](https://github.com/RallyPat/LibreTune/releases/tag/nightly) is the recommended way to run it — it is rebuilt whenever there are new commits and published only after the full test suite passes. Expect rough edges, and keep backups of your tunes. Contributions are welcome — see [CONTRIBUTING.md](CONTRIBUTING.md) and the [CHANGELOG](CHANGELOG.md) for what's landed recently.

## Get LibreTune

<!-- No stable release yet. When one ships, add it here and re-add a Stable column to the table below, and the stable badge at the top. -->

These links always get the newest [nightly build](https://github.com/RallyPat/LibreTune/releases/tag/nightly):

| Your computer | Download | How to run |
|----------|----------|------------|
| **Windows** | **[LibreTune for Windows](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-windows-x86_64.exe)** | Open it — no installer needed |
| **Mac with Apple Silicon** (M1 or newer) | **[LibreTune for Apple Silicon](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-macos-apple-silicon.dmg)** | Drag **LibreTune** to `Applications`, then see the first-run note below |
| **Mac with Intel** | **[LibreTune for Intel Macs](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-macos-intel.dmg)** | The same |
| **Linux** | **[AppImage](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-linux-x86_64.AppImage)** (any distribution) or [.deb](https://github.com/RallyPat/LibreTune/releases/download/nightly/LibreTune-nightly-linux-x86_64.deb) (Debian, Ubuntu) | `chmod +x LibreTune-nightly-linux-x86_64.AppImage`, then run it — no install needed |

No ECU at hand? Pick **Demo ECU** on the welcome screen.

<details>
<summary><strong>First-run notes</strong></summary>

- **macOS**: builds are ad-hoc signed but not notarized, so macOS may report the app as damaged or from an unidentified developer. Open **System Settings → Privacy & Security** and click **Open Anyway**, or run:
  ```
  xattr -dr com.apple.quarantine /Applications/LibreTune.app
  ```
- **Windows**: the EXE is unsigned, so SmartScreen may warn on first launch — click **More info → Run anyway**.
- **Linux (AppImage)**: if it will not launch, make sure it is executable and that FUSE is available (most desktop distros ship it).

</details>

## Features

### Base Map Generator
Starting from a blank tune? Describe your engine — cylinders, displacement, injector size, fuel type, aspiration — and LibreTune generates a conservative, driveable starting tune: VE, ignition, and AFR tables plus cranking and warmup enrichment curves. Available from the new-project flow or **Tools → Generate Base Map**; individual tables can also be regenerated in place via the table editor's **Generate…** action.

### Table Editing
A grid editor with a heatmap, 3D surface, slice view, keyboard navigation and the live operating point with its trail. Set Equal, Scale, Interpolate, Smooth, Re-bin, Copy/Paste, table comparison, per-table generation, `.table` files, undo, and Burn.

### Dashboards & Gauges
Live instrument cards on a grid that fits the window. Import existing `.dash` files, or edit the layout: drag to swap, resize, and pick any channel. Three default dashboards included.

### AutoTune
Live fuel table recommendations based on AFR targets with heat map visualization, cell locking, authority limits, transient filtering, lambda delay compensation (fixed, flow-scaled, or measured via the built-in AFR Delay Test), and fuel-cut / railed-sensor exclusion.

### Diagnostics & Logging
Data logger with configurable sample rates, playback controls, CSV import/export, math channels, and alert rules. Tooth logger and composite logger for trigger pattern analysis. Text-based ECU console for rusEFI/FOME/epicEFI.

### Data Management
Projects with autosave and a change history: every edit can be undone, compared or restored, and checkpoints named. CSV and per-table `.table` import/export, TunerStudio project import, tune comparison, and tune migration between INI versions. Online INI search in the Speeduino, rusEFI and FOME GitHub repositories, offered when the ECU's signature doesn't match.

### Additional
- **AI Assistant**: Bring-your-own-LLM co-pilot (OpenAI / Anthropic / Google / local Ollama or LM Studio, with one-click presets) that reads your tables, realtime data, and datalogs, diagnoses problems, and *proposes* changes for explicit review. Every number, in bulk edits too, moves by at most 10 units or 20 % (whichever is less) and stays in the range the ECU definition gives it, checked when it's proposed and again when it's applied. Dangerous settings (pins, trigger, protection limits, any switch or mode) each need their own click. Nothing is applied without your approval (restore point first) or burned automatically. OS-keychain API-key storage, capability tiers, pin-conflict warnings, and an "Ask AI" button on every table editor.
- **MCP Server** (local, read-only): expose the same tune-inspection tools to external agents (Claude Code, Claude Desktop, any MCP client) over a loopback HTTP server with bearer auth. Off by default; no tool can edit a tune or touch the ECU.
- **Discord Rich Presence** (opt-in): show what you're tuning on your Discord profile — the project and RPM, or with MAP/AFR/coolant at the Rich detail level. Talks only to the Discord desktop app on your own machine; no bot, token, or account link; never shows file paths or serial ports. Off by default.
- **Guidance**: Start Here walks a newcomer from connecting to a first tune, with a sensor check, *Find my ECU*, and a tour of the window
- **Find anything**: ⌘K / Ctrl+K opens any command, table, field, channel or setting
- **Workspace**: split panes, tabs in their own windows, and everything back as you left it
- **Ten themes**, each with a night and a day side
- **Unit preferences**: temperature (°C/°F/K), pressure (kPa/PSI/bar/inHg), AFR/Lambda
- **Dyno data**: load dyno runs and compare them
- **ECU Lua editor** for FOME, with completion, hover help and a function reference
- **Plugins**: sandboxed WASM plugins with permissions
- **Languages**: English, with menus and more in Brazilian Portuguese (`pt-BR`) and Hungarian (`hu-HU`); the texts are in `crates/libretune-gpui/locales/`
- **Demo mode**: try everything without an ECU, on a simulated engine (**Demo ECU** on the welcome screen)

For full documentation, open the manual (**Help → User Manual**, no internet needed; the same pages are in [docs/src](docs/src/introduction.md)), or read the [architecture overview](docs/architecture.md).

## Screenshots

| Dashboard | Tables |
|:---------:|:------:|
| ![The dashboard: instrument cards, with the engine traces below](docs/screenshots/dashboard-light.png) | ![The VE table as a heatmap, with the live cell and its trail](docs/screenshots/table-light.png) |
| **AutoTune** | **Data log** |
| ![AutoTune's proposed changes, why samples were left out, and the slice through a cell](docs/screenshots/autotune-light.png) | ![A log while recording: lanes of channels and the values at the cursor](docs/screenshots/log-light.png) |
| **Start Here** | **Find my ECU** |
| ![Start Here: the steps from a new project to a tuned engine](docs/src/screenshots/start-here.png) | ![Find my ECU: the ports, and the one that answered](docs/src/screenshots/find-ecu.png) |
| **AI assistant** | **Lua editor** |
| ![The assistant's proposed changes, accepted or rejected one by one](docs/src/screenshots/assistant-review.png) | ![The Lua editor with completion and the function reference](docs/src/screenshots/lua.png) |

## Supported ECUs

| ECU | INI Support | Serial Protocol |
|-----|:-----------:|:---------------:|
| **Speeduino** | ✅ | ✅ |
| **rusEFI** | ✅ | ✅ |
| **FOME** | ✅ | ✅ |
| **epicEFI** | ✅ | ✅ |
| **MegaSquirt MS2/MS3** | ✅ | Partial |

Any ECU using the standard INI definition format should be compatible.

## Build from Source

Prefer to compile it yourself? The same procedure works on Windows, macOS, and Linux.

<details>
<summary><strong>Show build instructions</strong></summary>

You will need **Rust (stable)** via [rustup](https://rustup.rs) and your platform's build tools: a few libraries on Linux (`scripts/setup-dev.sh` installs them), Visual Studio Build Tools on Windows, or the Xcode command-line tools on macOS. See [CONTRIBUTING.md](CONTRIBUTING.md).

```bash
git clone https://github.com/RallyPat/LibreTune.git
cd LibreTune
cargo run --release -p libretune-gpui
```

The first build takes several minutes. `scripts/package.sh` makes the installers.

</details>

## Project Structure

```
libretune/
├── crates/
│   ├── libretune-core/         # Core Rust library
│   │   └── src/
│   │       ├── ini/            # INI file parsing
│   │       ├── protocol/       # Serial communication
│   │       ├── ecu/            # ECU memory model
│   │       ├── datalog/        # Data logging
│   │       ├── autotune/       # AutoTune algorithms
│   │       ├── tune/           # Tune file management
│   │       ├── dash/           # Dashboard format (incl. templates.rs defaults)
│   │       ├── agent/          # AI assistant orchestrator, tools, safety tiers
│   │       ├── llm/            # LLM provider trait + OpenAI/Anthropic/Google impls
│   │       └── project/        # Project, restore points, Git versioning
│   ├── libretune-backend/      # App state and operations, no UI toolkit
│   │   └── src/                # One module per topic: connection, tables,
│   │                           # AutoTune, logging, dashboards, … (Backend,
│   │                           # Host trait, Event), tested against the ECU simulator
│   └── libretune-gpui/         # The desktop app (GPUI): drawing and input only
│       ├── src/                # One module per view, workspace.rs, ui/ (components)
│       ├── locales/            # Translations
│       └── assets/             # Fonts and icons
├── docs/                       # src/ (the user manual), technical/, architecture.md
├── packaging/                  # What the installers are made of
├── scripts/                    # Build and development scripts
├── CHANGELOG.md                # Keep-a-Changelog history
└── Cargo.toml                  # Workspace root
```

For a deeper dive into module boundaries and history, see [docs/architecture.md](docs/architecture.md) and [CHANGELOG.md](CHANGELOG.md).

## Development

See [CONTRIBUTING.md](CONTRIBUTING.md) for development setup and guidelines, and [docs/architecture.md](docs/architecture.md) for a tour of the codebase.

```bash
cargo run -p libretune-gpui                    # the app
cargo test --workspace                         # tests
cargo clippy --workspace -- -D warnings        # lints
cargo fmt --all -- --check                     # formatting
```

[scripts/pre-push.sh](scripts/pre-push.sh) runs all of CI's checks. Both Git hooks are opt-in: `scripts/setup-git-hooks.ps1` (or `.sh`) turns on the pre-commit format check, and `./scripts/pre-push.sh --install-hook` runs the checks before every push.

## Logo

A cam lobe and a rotary engine's rotor in one shape: piston or rotary, LibreTune tunes both. Blue and orange are the colours of a heatmap's cool and hot cells. The files, and which one to use where, are in [branding](branding/README.md).

## License

This program is free software; you can redistribute it and/or modify it under
the terms of the GNU General Public License as published by the Free Software
Foundation, either version 3 of the License, or (at your option) any later
version.

See [LICENSE](LICENSE) for the full license text.

## Contributing

Contributions are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) before submitting PRs.

## Acknowledgments

LibreTune is an independent open-source project and is not affiliated with EFI Analytics.
