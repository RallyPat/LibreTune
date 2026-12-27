# Scripts

Run them from anywhere in the repository. Each starts with a comment that says
what it does and what it takes.

| Script | What it does |
|---|---|
| `setup-dev.sh` | Installs Rust and the Linux libraries a build needs |
| `setup-git-hooks.sh`, `.ps1` | Turns on the pre-commit format check |
| `pre-push.sh` | Runs CI's checks here; `--install-hook` runs them before every push |
| `package.sh` | Builds the app and its installers into `dist/` |
| `check-appimage-glibc.sh` | Fails if an AppImage needs a newer glibc than the one given |
| `check-backend-deps.sh` | Fails if the backend crate depends on a UI toolkit |
| `nightly-month-page.sh` | Makes the release page that keeps one month's nightlies (used by the nightly workflow) |
| `move-old-nightlies.sh` | Moves dated nightlies from the nightly page to their month; `--dry-run` only lists them |
| `coverage.sh` | Line coverage of the core and backend crates (`coverage-summary.py` writes the table) |
| `build-docs.sh` | Builds the user manual and the Rust API docs |
| `fetch-references.sh` | Fetches pinned firmware sources into `reference/` to check behaviour against |
| `ini-corpus-diff.sh` | Shows what a parser change does to every real INI |

To start the app: `cargo run -p libretune-gpui`.
