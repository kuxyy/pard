# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-09.

## Current milestone

0b. Skeleton (Tauri 2, `engine` crate, `FakeGithub`, SQLite, typed IPC, CI on three OSes).

## In progress

- Docs reorganized for agent work and translated to English: PRD, roadmap per milestone, architecture, API proof, glossary, design and ADRs.
- Figma file being converted to the project's own design system (semantic color tokens with theme modes, Geist, icon inventory).
- Milestone 0b started: engine foundation (workspace, lints, SQLite storage, clock, architecture test, CI) on branch `feat/0b-engine-foundation`.

## Next step

- Milestone 0b, next slices: `Github` trait with `FakeGithub`, then Tauri with `src-tauri` and the UI, typed IPC, tokens, and CI for the app.
