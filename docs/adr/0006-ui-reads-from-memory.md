# ADR-0006: The UI reads from an in-memory store, patched by engine events

- **Date:** 2026-12-08
- **Status:** Accepted

## Context

The UI must react to the keyboard in under 50 ms with thousands of issues. There are two ways for it to read: ask the engine on every render (one IPC and SQL query per screen) or keep the entities in memory and receive only what changes. Fast issue trackers use the second: the client loads the object graph into memory and applies incoming changes.

## Decision

- On start, the engine hands the UI the workspace entities (issues including bodies and planning, pard projects, comments, open PRs, notifications) for the chosen sources. With thousands of issues this fits comfortably in memory.
- From then on, the engine emits `changed { entity, ids }`. The UI fetches only those ids and updates the store (an id omitted from `fetch` is dropped).
- Filtering, grouping and sorting happen in the UI's memory. Full-text search goes to the engine (FTS5).
- Large content (document bodies, job logs) is fetched on demand and is not part of the initial store.

## Alternatives considered

- **Query the engine on every render:** a single source, no duplicated state, but every keystroke pays IPC and SQL, and large lists sit at the edge of 50 ms. Rejected.
- **A database in the UI (SQLite in WASM):** duplicates the database and disk access. Rejected.

## Consequences

- There are two copies of the data (SQLite and memory). The engine owns the truth; the UI only applies optimistic previews for the user's own command until the engine's `changed` replaces them.
- Measured in milestone 2 (2,000 issues with 1 KB bodies, 2.6 MB JSON): snapshot ~20 ms, offline start to list ~197 ms (target 1 s), opening an issue ~25 ms (target 100 ms).

## Amendments

- **2026-12-10:** Issue bodies are included in the initial snapshot so issue details open without an IPC call (2,000 issues × 1 KB serialized in ~20 ms).
- **2026-12-17:** Pull request bodies are in the snapshot too (the list query reads `body`, no extra point), so a pull request opens with its description on the first frame. The rest of a PR's detail is read whole in one GraphQL query (`PrDetailAllQuery`: reviews, comments, timeline, files and checks, billed once) and stamped with the `updated_at` the PR had (`detail_updated_at`); the detail is `fresh` while that equals the PR's own `updated_at`, which the list's free `304` probe keeps current. Opening a fresh detail asks nothing; a stale one shows at once and is read again.
- **2026-12-17:** The UI asks the engine to revalidate a PR or Actions run detail in one place, `ui/src/detail/request.ts`, and only for a detail that is not fresh; `pard/detail-requests` flags any other call. A cached detail renders on the first frame (e2e `detail-kinds.spec.ts`, `instant-detail.spec.ts`).
