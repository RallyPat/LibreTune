# Contributing to LibreTune

Thank you for your interest in contributing to LibreTune! This document provides guidelines and instructions for contributing.

## Getting Started

### Prerequisites

- **Rust (latest stable)** - Install via [rustup](https://rustup.rs)
- Your platform's build tools: see [below](#platform-build-dependencies)

### Development Setup

1. Clone the repository:
   ```bash
   git clone https://github.com/RallyPat/LibreTune.git
   cd LibreTune
   ```

2. **Enable the pre-commit format hook (recommended):** This runs the same
   `cargo fmt --check` that CI enforces on every commit, so formatting
   failures never reach a PR. One-time setup, per clone:
   ```bash
   # Windows PowerShell:
   pwsh ./scripts/setup-git-hooks.ps1
   # macOS / Linux / Git Bash:
   ./scripts/setup-git-hooks.sh
   ```
   (What it does: `git config core.hooksPath .githooks`. The hook lives in
   `.githooks/pre-commit`. Skip it once with `git commit --no-verify`.)

3. Run the app:
   ```bash
   cargo run -p libretune-gpui            # debug: quick to rebuild, slow to run
   cargo run --release -p libretune-gpui  # as users get it
   ```
   No ECU? **Demo ECU** on the welcome screen runs a simulated engine.

> **Formatting:** Rust code must pass `cargo fmt --all -- --check` (the CI
> "Format Check" job). Run `cargo fmt --all` to auto-format before committing.
> The hook above does this automatically.

### Platform Build Dependencies

The app needs a few system libraries depending on your OS:

<details>
<summary><strong>Linux</strong></summary>

`scripts/setup-dev.sh` installs them with apt, dnf or pacman (the lists are at
its top), and Rust if it is missing. `scripts/setup-dev.sh --libs` installs only
the libraries. The app draws with Vulkan, or OpenGL without it, so it
needs a working graphics driver.

</details>

<details>
<summary><strong>Windows</strong></summary>

If `link.exe` is not found, install the Visual Studio Build Tools:

1. Download from [visualstudio.microsoft.com/downloads](https://visualstudio.microsoft.com/downloads/) → "Tools for Visual Studio" → "Build Tools for Visual Studio"
2. During installation, enable **Desktop development with C++**
3. Set the Rust toolchain: `rustup default stable-x86_64-pc-windows-msvc`
4. Restart your terminal, then build as above

The installers also need [NSIS](https://nsis.sourceforge.io) and WiX, which `cargo-packager` fetches.

</details>

<details>
<summary><strong>macOS</strong></summary>

Install the Xcode command-line tools:

```bash
xcode-select --install
```

No extra system packages are required.

</details>

## Project Structure

```
libretune/
├── crates/
│   ├── libretune-core/      # Rust library (ECU communication, INI parsing)
│   ├── libretune-backend/   # App state and operations, no UI toolkit
│   └── libretune-gpui/      # The desktop app: drawing and input
├── docs/                    # User manual (src/), technical pages, architecture
├── packaging/               # What the installers are made of
└── scripts/                 # Development helper scripts
```

## Lua Scripting Feature

LibreTune includes sandboxed Lua 5.4 scripting for advanced automation. The build uses **vendored Lua**, which means:

- ✅ No system Lua installation required
- ✅ Works consistently across Windows, macOS, and Linux
- ✅ First build takes ~30-60 seconds (Lua C code compiled), subsequent builds use cache

**Optional**: To use system Lua instead (faster rebuilds if already installed):
```bash
# Ubuntu/Debian
sudo apt-get install liblua5.4-dev

# macOS
brew install lua@5.4

# Fedora/RHEL
sudo dnf install lua-devel
```

For details on Lua scripting implementation, see [Technical Reference: Lua Scripting](./docs/technical/lua-scripting.md).

## Development Commands

### Pre-Push Testing (Recommended)

**Always run local CI checks before pushing to GitHub** to catch errors early:

```bash
# Run all CI checks locally (mirrors GitHub Actions)
./scripts/pre-push.sh

# Install as automatic Git pre-push hook (runs before every push)
./scripts/pre-push.sh --install-hook
```

The pre-push script checks the formatting, runs clippy and every test, and
checks that the backend doesn't depend on a UI toolkit.

**This prevents CI failures** by catching issues before they reach GitHub Actions.

### Backend (Rust)

```bash
# Build core library
cargo build -p libretune-core

# Run tests
cargo test -p libretune-core

# Run clippy lints
cargo clippy -p libretune-core

# Format code
cargo fmt
```

Tests that need an ECU use the simulator, and none may touch the network, the
keychain or your own app data. `cargo test -p libretune-gpui` covers the app's
own logic; it needs no window.

## Code Style

### Rust

- Follow standard Rust formatting (`cargo fmt`)
- Pass `cargo clippy` without warnings
- Write doc comments for public APIs
- Include unit tests for new functionality
- Comments should explain **why**, not restate **what** the code/test does.
  In tests, document fixture invariants (e.g. what state a helper guarantees)
  and the rationale behind each assertion rather than restating the test name.
  Module-level `//!` headers belong on every integration test file — see
  `crates/libretune-core/tests/{bit_extraction,f64_and_precision,plugin_api}.rs`
  for the target style.

### The app (`libretune-gpui`)

- Drawing and input only: a new calculation or operation is a `Backend` method,
  with its tests
- Build pages from the components in `src/ui/` (the table in `ui/mod.rs` lists
  them); a new one goes there and into `docs/gpui/lt.css`
- Say what's wrong in plain words, where it is wrong
- See [AGENTS.md](AGENTS.md) for the other house rules (icons on buttons, side
  panels, the app reopening as it was left)

## Submitting Changes

### Pull Request Process

1. **Fork the repository** and create a feature branch from `main`
2. **Make your changes** following the code style guidelines
3. **Test your changes** - run `cargo test` and verify the UI works
4. **Update the manual and the changelog** if users can notice the change: `docs/src/` and `CHANGELOG.md`
5. **Submit a pull request** with a clear description of the changes

### Commit Messages

Use clear, descriptive commit messages:
- `feat: Add AutoTune heatmap visualization`
- `fix: Resolve table editor cell selection bug`
- `docs: Update README with new screenshots`
- `refactor: Move log filtering into the backend`

### PR Checklist

- [ ] **Pre-push checks pass** (`./scripts/pre-push.sh`)
- [ ] Tests pass (`cargo test --workspace`)
- [ ] No new clippy warnings (`cargo clippy --workspace -- -D warnings`)
- [ ] Code is properly formatted (`cargo fmt --all -- --check`)
- [ ] UI changes tested in the app
- [ ] The manual (`docs/src/`) and `CHANGELOG.md` updated, if users can notice the change

## Version Management & Build Info

About LibreTune shows the version and the build id, for bug reports.

- **Version**: the workspace's (`Cargo.toml`), unless `LIBRETUNE_VERSION` is set
  when building. The workflows set it: a release's tag, or
  `<version>-nightly.<date>`, where the version is the next one to be released
  (`scripts/nightly-version.sh`).
- **Build id**: the commit's date and hash, `2026.12.11+g0042ec2`
  (`crates/libretune-gpui/build.rs`)

### Installers

`scripts/package.sh` builds the app and its installers for the system it runs
on, into `dist/`. The workflows run the same script. It needs
[cargo-packager](https://github.com/crabnebula-dev/cargo-packager):

```bash
cargo install cargo-packager --version 0.11.8 --locked
scripts/package.sh
```

What the installers contain is in `packaging/Packager.toml.in`.

### Release Builds

Push a tag `vX.Y.Z`. The workflow stamps `X.Y.Z` into the app, so the version in
the repository can stay as it is.

Tagged releases and nightlies are **signed**, and *Update and restart* installs
nothing that isn't. The release workflow refuses to run without the signing
key. The nightly one builds without it, but then writes no `latest.json`, so
nightlies aren't offered that build. A maintainer sets the key up once:

1. Generate a key pair. Keep the private key OUT of the repository and backed
   up: losing it means existing installs can never be updated again.
   ```bash
   cargo packager signer generate --path ~/.libretune/updater.key
   ```
2. Put the **public** key in `packaging/updater.pub` and commit it.
3. Add two repository secrets: `TAURI_SIGNING_PRIVATE_KEY` (the private key
   file's contents) and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` (its password,
   empty if none).

The key in use was made for the 0.1 releases, which were Tauri apps, hence the
secrets' names. Keep it: those copies trust only that key, and it is how they
update to this app.

`scripts/update-feed.sh` writes `latest.json` from the `.sig` files and checks
every signature against the public key first, so a key mismatch fails the
release instead of surfacing on users' machines. The notes in it are what the
app shows as new: GitHub's list of merged pull requests for a release, the last
features and fixes (`scripts/nightly-notes.sh`) for a nightly.

To try updating without a release, build with `LIBRETUNE_UPDATE_FEED` (the
address of a `latest.json`) and `LIBRETUNE_UPDATE_KEY` (a throwaway public key)
set, and `LIBRETUNE_UPDATE_NIGHTLY_FEED` too for a nightly's version.

## Reporting Issues

When reporting bugs, please include:
- Operating system and version
- ECU type (Speeduino, rusEFI, etc.)
- **Build ID** (from Settings → About, e.g., `2026.01.31+g3ab2a3f`)
- Steps to reproduce the issue
- Expected vs actual behavior
- Any error messages or logs

## Feature Requests

Feature requests are welcome! Please:
- Check existing issues to avoid duplicates
- Describe the use case and expected behavior
- Consider how it fits with existing functionality

## Questions?

Feel free to open a GitHub issue for questions or discussion.

## License

By contributing to LibreTune, you agree that your contributions will be licensed under the GPL-3.0-or-later license.
