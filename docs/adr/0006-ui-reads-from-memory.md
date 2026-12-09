# ADR-0006: The UI reads from an in-memory store, patched by engine events

- **Date:** 2026-12-08
- **Status:** Accepted

## Context

The UI must react to the keyboard in under 50 ms with thousands of issues. There are two ways for it to read: ask the engine on every render (one IPC and SQL query per screen) or keep the entities in memory and receive only what changes. Fast issue trackers use the second: the client loads the object graph into memory and applies incoming changes.

## Decision

- On start, the engine hands the UI the workspace entities (issues, items, open PRs, notifications). With thousands of issues this fits comfortably in memory.
- From then on, the engine emits `changed { entity, ids }`. The UI fetches only those ids and updates the store.
- Filtering, grouping and sorting happen in the UI's memory. Full-text search goes to the engine (FTS5).
- Large content (document bodies, job logs, old comments) is fetched on demand and is not part of the initial store.

## Alternatives considered

- **Query the engine on every render:** a single source, no duplicated state, but every keystroke pays IPC and SQL, and large lists sit at the edge of 50 ms. Rejected.
- **A database in the UI (SQLite in WASM):** duplicates the database and disk access. Rejected.

## Consequences

- There are two copies of the data (SQLite and memory). The engine owns it, and the UI never writes to the store without going through a command.
- The initial load must fit in 1 s. Measure in milestone 2 with 2,000 issues.
