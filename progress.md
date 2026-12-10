# Progress

Session summary: current milestone, what is in progress, next step. The official status lives in the GitHub issues; milestones live in the [roadmap](docs/roadmap/README.md). Whoever closes the session updates this file.

Updated on 2026-12-09.

## Current milestone

0b. Skeleton (Tauri 2, `engine` crate, `FakeGithub`, SQLite, typed IPC, CI on three OSes).

## In progress

- Docs reorganized for agent work and translated to English: PRD, roadmap per milestone, architecture, API proof, glossary, design and ADRs.
- Figma file being converted to the project's own design system (semantic color tokens with theme modes, Geist, icon inventory).
- ADR review before code: ADR-0008 (passive engine, Replica with overlay, `rusqlite`, write queue states), ADR-0011 (secondary limits) and ADR-0012 (`createCommitOnBranch`), on branch `docs/adr-0008-engine-design`.

## Next step

- Merge the ADR branch, then start the milestone 0b code: workspace, `engine` crate with the facade, `db` writers and `FakeGithub`.
