# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-09.

## Current milestone

0b. Skeleton (Tauri 2, `engine` crate, `FakeGithub`, SQLite, typed IPC, CI on three OSes).

## In progress

- Docs reorganized for agent work and translated to English: PRD, roadmap per milestone, architecture, API proof, glossary, design and ADRs.
- Figma file being converted to the project's own design system (semantic color tokens with theme modes, Geist, icon inventory).
- Milestone 0b: everything merged (engine foundation, `Github` trait and `FakeGithub`, app shell with typed IPC, semantic tokens, write queue with its crash tests, Playwright UI tests). CI passes on Windows, macOS and Linux; the app opened on Windows.

## Next step

- Milestone 0b: open the app on macOS and Linux, the milestone's last check.
- Milestone 1 (read engine), in progress on local branches: the issues Reader with `since` and ETag, the Scheduler, the Budget and the simulated-day test, the Project items Reader and the links Reader (branches `feat/1-scheduler`, `feat/1-project-items` and `feat/1-links`, stacked). Sign-in with the device flow in `github::real::auth` (branch `feat/1-sign-in`, proven against GitHub). The Project items Reader reads with REST and `ETag` (branch `feat/1-project-items-rest`). The real adapter has every call of the port, proven read-only against GitHub (branch `feat/1-real-github`). The facade has `open(cfg, deps)`, the sources and `advance` (branch `feat/1-app-sync`). The app keeps the token in the OS keychain, signs in with the device flow and runs the `advance` loop (same branch). Next: the screens for sign-in, sources and sync status.
