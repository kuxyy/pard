# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-09.

## Current milestone

0b. Skeleton (Tauri 2, `engine` crate, `FakeGithub`, SQLite, typed IPC, CI on three OSes).

## In progress

- Docs reorganized for agent work and translated to English: PRD, roadmap per milestone, architecture, API proof, glossary, design and ADRs.
- Figma file being converted to the project's own design system (semantic color tokens with theme modes, Geist, icon inventory).
- Milestone 0b: engine foundation merged; `Github` trait and `FakeGithub` (branch `feat/0b-github-port`) and the app shell with typed IPC (branch `feat/0b-app-shell`) waiting to merge.

## Next step

- Milestone 0b, next slices: semantic tokens with Ayu Dark and Gruvbox Dark, Geist and Geist Mono bundled, then the theme contrast test.
