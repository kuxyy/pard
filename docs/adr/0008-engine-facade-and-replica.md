# ADR-0008: A passive engine behind a small facade, and a Replica that overlays pending mutations

- **Date:** 2026-12-09
- **Status:** Accepted. Partially supersedes [ADR-0005](0005-optimistic-writes-without-refetch.md) (points 1 and 4) and amends [ADR-0003](0003-sqlite-cache-and-local-state.md).

## Context

Milestone 0b asked for the engine facade and the Replica to be designed twice, under different constraints, before any code. The constraints:

- The facade has two callers: `src-tauri` in production and the engine tests with `FakeGithub`. Both cross the same seam.
- Clock and ids are injected (architecture rule 9). A simulated-day test must run without real time.
- [ADR-0005](0005-optimistic-writes-without-refetch.md) asks for optimistic writes, rollback on rejection, retry on network failure and no event when a read brings back an `updatedAt` already stored.
- `cache.db` can be deleted at any time without losing anything ([ADR-0003](0003-sqlite-cache-and-local-state.md)).
- In WAL mode, a transaction over attached databases is atomic in each file, not across files ([SQLite WAL](https://www.sqlite.org/wal.html)). Confirming a write touches both files.
- GitHub has no idempotency key for creating an issue or a comment. After a timeout, the app can't know whether the object was created.

## Decision

### 1. The engine is passive: the caller drives time

The engine spawns no task of its own. `src-tauri` calls `advance` in a loop, sleeping until `next_wake` or until an action or a focus change wakes it.

```rust
impl Engine {
    pub fn open(cfg: Config, deps: Deps) -> Result<Engine, OpenError>;    // Deps { github, clock, ids }
    pub fn snapshot(&self) -> Result<Snapshot, ReadError>;
    pub fn fetch(&self, req: Fetch) -> Result<Fetched, ReadError>;        // ids, large content, full-text search
    pub fn execute(&self, action: Action) -> Result<ActionId, ActionError>;
    pub fn subscribe(&self) -> Receiver<Event>;
    pub async fn advance(&self, attention: Attention) -> Advanced;       // { next_wake, spent }
}
```

Invariants, part of the interface:

- `execute` never touches the network. It returns after the write queue entry is committed to `state.db`.
- One `advance` runs at a time. A second concurrent call returns at once with no work.
- `snapshot` is consistent: one read transaction on `cache.db` plus the pending overlay, under the Replica's lock.
- Events are coalesced per `advance` and per `execute`: one `changed { entity, ids }` per entity, with each id once.

### 2. The Replica overlays pending mutations on remote values

- `cache.db` holds only what GitHub returned. Nothing optimistic is written to it.
- Pending mutations live in the write queue (`state.db`) and in memory. Each one keeps the base value of every field it changes.
- The visible value is the remote value with the pending mutations applied in order. Rollback deletes the pending mutation; there is nothing to restore.
- Conflict: when the Sender asks for the next mutation, the Replica compares the remote value with the base value. If GitHub changed the field since, GitHub's value wins, the mutation is dropped and the app says so.
- An object created optimistically gets a temporary id from `IdGenerator`. On confirmation the Replica emits an event that replaces it with GitHub's `node_id`.

The Replica is an internal module with one interface, used by the facade, the Readers and the Sender:

```rust
fn read(&self, q: Query) -> Entities;
fn apply_remote(&self, batch: RemoteBatch) -> Changed;
fn propose(&self, m: Mutation) -> Result<(MutationId, Changed), WriteError>;
fn next_to_send(&self) -> Option<Pending>;
fn settle(&self, id: MutationId, outcome: Outcome) -> Changed;   // Confirmed(body) | Rejected | RetryLater | Unknown
```

Readers never write SQL: they return a `RemoteBatch`. The Sender never decides a rollback: it classifies GitHub's answer and calls `settle`.

### 3. The write queue has states, and no step spans two files

```text
pending → sending → confirmed → removed
             ├─ 4xx ──────→ rejected → removed (rollback event)
             ├─ network error → pending (backoff)
             └─ timeout → unknown → one cheap read → confirmed (found) | pending (not found)
```

Confirming a mutation takes three ordered steps, each safe to repeat after a crash:

1. `state.db`: the entry becomes `confirmed` and stores the response body.
2. `cache.db`: upsert of the response, only if its `updated_at` is newer.
3. `state.db`: the entry is deleted.

On `open`, every `confirmed` entry is applied again and deleted. Nothing is sent twice. A mutation that only sets fields goes straight to `confirmed` when the remote value already equals the target.

### 4. SQLite through `rusqlite`, with one writer per file

- `rusqlite` with the `bundled` feature. Each file has one writer: a thread that receives changes through a channel and commits them in batches. Its handle type is not `Clone` and doesn't leave the `db` module. Read connections set `query_only=ON`.
- Both files: `journal_mode=WAL`, `foreign_keys=ON`, `busy_timeout=5000`, `temp_store=MEMORY`, `STRICT` tables, `PRAGMA optimize` on close.
- `synchronous=NORMAL` on `cache.db` (a power cut may undo the last commits, and the cache is rebuilt anyway) and `FULL` on `state.db` (the write queue holds the user's actions).
- `cache.db` is not migrated: when its schema version differs, it is deleted and synced again. `state.db` has tested migrations, versioned by `PRAGMA user_version`.
- The primary key of every remote row is GitHub's `node_id`.
- ADR-0005 point 6 is enforced in SQL: `INSERT … ON CONFLICT(node_id) DO UPDATE … WHERE excluded.updated_at > <table>.updated_at RETURNING node_id`. Only rows that changed come back, and only those become events.
- Full-text search uses FTS5 external content tables (no duplicated text) with the `unicode61 remove_diacritics 2` tokenizer, so "decisao" finds "decisão".

### 5. Documents stay in the same two files

The split between files follows the data's lifecycle, not its type. A document's content from GitHub is cache; its draft is local state.

- The tree, the blobs (by `sha`) and their FTS index go to `cache.db`.
- Drafts go to `state.db`, debounced (about 300 ms), keeping only the latest text per document.
- Sending a document is a write queue entry like any other.

A separate cache file for documents is created only when documents pass 50% of `cache.db` or a document search passes 50 ms. The change stays inside the Replica. For scale: this repository's `docs/` is 30 files and 84 KB.

### 6. The engine is split by capability

```text
crates/engine/src/
  lib.rs     facade: Engine, Action, Event, Snapshot, Fetch
  model/     domain types
  replica/   cache.db schema and SQL, write queue, overlay, conflicts
  sync/      Scheduler, Budget, Readers (internal seam: interval, cost, run)
  send/      Sender: Mutation → GitHub call → settle
  github/    the Github port; real/ (reqwest, graphql_client) and fake/
  local/     the rest of state.db: preferences, snooze, drafts, themes
  db/        connection setup, one writer thread per file, migrations
```

### 7. Libraries confirmed from ADR-0002

`rusqlite` (bundled), `graphql_client` (queries in `.graphql` files that people and agents can read), and `tauri-specta` pinned to an exact release candidate, because it has no stable 2.0 yet. If it gets in the way, the fallback is `specta` or `ts-rs` for the types, with generated `invoke` wrappers.

## Alternatives considered

- **An active engine with its own tasks** (`start` returns a handle and an event stream): the app needs no loop, but tests depend on `tokio::time::pause()` and on task ordering. The tokio clock and `Clock` must agree, against rule 9, and the "no re-fetch" test needs a `wait_idle()` that exists only for tests. Rejected.
- **Write-through Replica** (the visible value written to `cache.db`, the previous value kept in the queue, as ADR-0005 first said): reads become plain SQL and search sees pending edits. But every remote read must re-apply the pending mutations, rollback must write back, and deleting `cache.db` with pending writes shows wrong values until confirmation. It also breaks "the cache holds only what came from GitHub". Rejected.
- **One transaction across both files with `ATTACH`:** not atomic in WAL mode. Rejected; the three ordered steps replace it.
- **`sqlx` over SQLite:** its connection pool works against the single writer, its compile-time checks need a database at build time, and SQLite has no async API for it to use. Rejected.
- **Diesel or SeaORM:** an ORM gets in the way exactly where the gains are: FTS5 virtual tables, `UPSERT … WHERE`, `RETURNING`. Rejected.
- **Turso (the Rust rewrite of SQLite):** not at 1.0 yet, and its concurrent writes are experimental. Our bottleneck is not concurrent writing. Rejected for now.
- **A third SQLite file for documents now:** it would either mix cache and local state or be a third cache file, for a volume SQLite handles easily. Deferred to the trigger in decision 5.
- **`tokio-rusqlite` for the writer:** it does the same job. A writer of our own is about 50 lines with no dependency, and its type enforces rule 3. Kept as a fallback.

## Consequences

- [ADR-0005](0005-optimistic-writes-without-refetch.md) points 1 and 4 no longer hold; points 2, 3, 5 and 6 do.
- [ADR-0003](0003-sqlite-cache-and-local-state.md) gains a rule: no operation depends on an atomic commit across `cache.db` and `state.db`.
- Architecture rule 3 becomes "one writer per file".
- A pending title edit reaches full-text search only when it is confirmed.
- The UI replaces temporary ids with `node_id` when the event arrives ([ADR-0006](0006-ui-reads-from-memory.md)).
- New tests in milestone 0b: FTS5 is present in the bundled SQLite; the tokenizer ignores diacritics; a crash between each of the three confirmation steps neither loses nor resends a mutation.
- [API proof, part 2](../api-proof.md#part-2) asks whether a create that timed out may have created the object.
