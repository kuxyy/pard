<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-dark.svg">
    <img src="assets/brand/logo-light.svg" alt="pard" height="72">
  </picture>
</p>

<h3 align="center">less noise. more progress.</h3>

<p align="center">plan your work. see what needs you next.</p>

A keyboard-first GitHub client for developers with taste. Issues, pull requests, Actions and releases, with no setup: sign in, choose repositories, work. Free and without limits. Your data stays on GitHub; the app keeps only a cache and its own state on disk.

## Install

Download the latest build from [Releases](https://github.com/kuxyy/pard/releases/latest):

| System | File | First launch |
|---|---|---|
| Linux | `.AppImage` (updates itself) or `.deb` | Make the AppImage executable (`chmod +x`) and run it. |
| macOS (Apple silicon) | `.dmg` | Drag pard to Applications, then run `xattr -dr com.apple.quarantine /Applications/pard.app` once: the app is not notarized yet. |
| Windows | `_x64-setup.exe` | Installs for your user, no admin needed. If SmartScreen warns, choose **More info › Run anyway**: the installer is not code-signed yet. |

pard checks for a newer version at start and every few hours. When one is out, an **Update** button shows at the foot of the sidebar: it installs the update and restarts (macOS, Windows, AppImage), or opens the release page (`.deb`). Every update is signed and checked before it runs.

Sign in with your GitHub account in the app. The token is kept in the OS keychain; your data stays on GitHub.

## What works

- Issue list, board, timeline and split views grouped by status, with filters, saved views, bulk edits, a command palette and everything on the keyboard.
- Planning on the issue itself (status, priority, estimate, milestone) and pard projects that group issues across repositories.
- Optimistic writes through a persistent queue: the screen changes at once and GitHub confirms later. Create, edit, close, comment on and delete issues.
- Pull requests with checks and reviews, Actions runs, releases and an inbox for GitHub notifications.
- Generated and custom themes.

pard is in early development: see [progress.md](progress.md) for the current status, the [roadmap](docs/roadmap/README.md) for milestones, and [docs/README.md](docs/README.md) for the product and technical documentation.

## Running locally

Prerequisites: [Rust](https://rustup.rs/) (toolchain pinned in [rust-toolchain.toml](rust-toolchain.toml)), Node.js 24+, and the [Tauri 2 system prerequisites](https://v2.tauri.app/start/prerequisites/) for your OS.

```sh
npm --prefix ui ci
npx --prefix ui tauri dev
```

To run the test suites offline:

```sh
cargo test --workspace
npm --prefix ui test
npm --prefix ui run e2e
```

## License

Licensed under the GNU Affero General Public License v3.0 ([LICENSE](LICENSE), SPDX: `AGPL-3.0-only`).
