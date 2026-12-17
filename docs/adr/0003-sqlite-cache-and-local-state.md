# ADR-0003: SQLite in two files: a disposable cache and local state

- **Date:** 2026-12-08
- **Status:** Accepted (removes the "nothing GitHub doesn't store" principle from the initial scope)

## Context

The initial scope forbade storing any data GitHub doesn't store. The rule guaranteed the database could be deleted without loss, but it blocked useful features: snoozing and muting notifications, comment and document drafts, saved views, themes. The owner decided the rule only held the product back.

The cache needs queries with filters and grouping over thousands of rows, full-text search and transactions for the write queue. In WAL mode, a transaction over attached databases is atomic in each file, not across files ([SQLite WAL](https://www.sqlite.org/wal.html)).

## Decision

### 1. Two SQLite files per account

- `cache.db`: only what comes from GitHub. Can be deleted and rebuilt at any time. Not migrated: when its schema version differs, it is deleted and synced again.
- `state.db`: only what the app knows (write queue, snooze, mute, drafts, sources, pard projects, preferences, themes). Sync never deletes it. Versioned with tested migrations via `PRAGMA user_version`.

No operation depends on an atomic commit across `cache.db` and `state.db`. Operations that touch both use ordered, crash-safe steps ([ADR-0008](0008-engine-facade-and-replica.md)).

### 2. SQLite through `rusqlite`, with one writer per file

- `rusqlite` with the `bundled` feature. Each file has one writer thread receiving changes through a channel and committing in batches; its handle type is not `Clone` and does not leave `db`. Read connections set `query_only=ON`.
- Both files: `journal_mode=WAL`, `foreign_keys=ON`, `busy_timeout=5000`, `temp_store=MEMORY`, `STRICT` tables, `PRAGMA optimize` on close.
- `synchronous=NORMAL` on `cache.db` (rebuildable) and `FULL` on `state.db` (holds the user's actions).
- Primary key of every remote row is GitHub's `node_id`.
- Full-text search uses FTS5 external content tables with `unicode61 remove_diacritics 2`, so "decisao" finds "decisão".

### 3. Documents stay in the same two files

The split follows data lifecycle, not type: a document's tree, blobs (by `sha`) and FTS index go to `cache.db`; debounced drafts (~300 ms, latest text per document) go to `state.db`. A separate cache file is only considered if documents exceed 50% of `cache.db` or document search exceeds 50 ms.

Tables live in [architecture.md](../architecture.md#data-model).

## Alternatives considered

- **One file, with tables flagged as local:** simpler, but deleting the cache becomes a selective operation that one day deletes what it shouldn't. Rejected.
- **Storing local state on GitHub (labels, hidden fields, gists):** keeps the old rule, but pollutes the repository and spends rate limit. Rejected. The one exception is the user's choice to sync pard projects through a private repository of their own ([ADR-0013](0013-pard-projects-group-issues.md)).
- **Embedded NoSQL (sled, redb, PoloDB):** screens need cross-entity queries (`JOIN`, `GROUP BY`, indexes, FTS5) and transactions. SQLite provides all of them in a single file; raw JSON can still sit in a `JSON` column. Rejected.
- **One transaction across both files with `ATTACH`:** not atomic in WAL mode. Rejected.
- **`sqlx` / Diesel / SeaORM / Turso:** connection pools fight the single writer, ORMs get in the way of FTS5 and `UPSERT … WHERE … RETURNING`, and Turso is not yet 1.0. Rejected.
- **A third SQLite file for documents now:** unnecessary for repo doc volumes (tens of files, ~100 KB). Deferred to the trigger above.

## Consequences

- What lives only in `state.db` is invisible to agents and to the website. Data agents need goes to GitHub.
- Losing `state.db` loses drafts and local preferences. Backup comes later.
- Architecture rule 3 ("one writer per file") is enforced by the non-`Clone` writer handle in `db`.

## Amendments

- **2026-12-09:** Added the no-cross-file-atomicity rule, `rusqlite` single-writer setup, PRAGMAs, FTS5 tokenizer, and keeping documents in the same two files (consolidated from ADR-0008 §§3–5).
- **2026-12-16:** pard projects live here; the mappings of GitHub Projects leave with them.
