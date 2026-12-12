<p align="center">
  <img src="assets/brand/icon.svg" alt="pard app icon" width="88">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/brand/logo-dark.svg">
    <img src="assets/brand/logo-light.svg" alt="pard" height="72">
  </picture>
</p>

<h3 align="center">less noise. more progress.</h3>

<p align="center">plan your work. see what needs you next.<br>A keyboard-first GitHub client for developers who work with coding agents.</p>

A desktop client for GitHub Issues, Projects, Pull Requests, Actions and Releases. GitHub is the whole backend; the app keeps only a cache and its own state on disk.

## Current status

pard is under active development. Milestones 1 (read engine), 2 (issue list and detail) and 3 (optimistic writes and Project setup) are complete; milestone 4 (bulk actions) is next.

The current app supports:

- GitHub sign-in with the device flow (token stored in the OS keychain) and a local SQLite cache.
- An issue list grouped by status, filtered by text, label, priority and cycle, with keyboard navigation (`J`/`K`, `/`, `Enter`, `Esc`).
- Issue details with Markdown rendering, Project fields, labels, assignees and comments.
- Optimistic writes through a persistent write queue: create (`C`), edit (`E`), close/reopen (`Shift+C`), status (`S`), priority (`P`) and comments (`R`).
- Project setup from Sources: create pard's default Project, map or adapt existing Projects, and auto-add open issues.

See [progress.md](progress.md) for the latest development status, the [roadmap](docs/roadmap/README.md) for milestones, and [docs/README.md](docs/README.md) for the product and technical documentation.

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
